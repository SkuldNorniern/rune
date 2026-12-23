//! Saving browser state off the UI thread.

pub mod database;
pub mod icons;
pub mod registry;
pub mod settings;

use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;

use crate::browser::session::Session;

/// Loads the saved session, or an empty one when there is none or it
/// cannot be read. Runs once at startup, before the window exists.
pub fn load(path: &std::path::Path) -> Session {
    match database::open(path).and_then(|conn| database::load_session(&conn)) {
        Ok(session) => session,
        Err(e) => {
            log::warn!(target: "storage", "could not read saved session: {e}");
            Session::default()
        }
    }
}

/// Writes sessions on its own thread. Sends are cheap; when several
/// arrive while a write is running, only the newest is written.
pub struct SessionWriter {
    tx: Option<Sender<Session>>,
    thread: Option<JoinHandle<()>>,
}

impl SessionWriter {
    pub fn spawn(path: PathBuf) -> std::io::Result<Self> {
        let (tx, rx) = channel::<Session>();
        let thread = std::thread::Builder::new()
            .name("rune-session".into())
            .spawn(move || {
                let mut conn = match database::open(&path) {
                    Ok(conn) => conn,
                    Err(e) => {
                        log::error!(target: "storage", "session database unavailable: {e}");
                        return;
                    }
                };
                while let Ok(mut session) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        session = newer;
                    }
                    if let Err(e) = database::save_session(&mut conn, &session) {
                        log::error!(target: "storage", "saving session failed: {e}");
                    }
                }
            })?;
        Ok(Self {
            tx: Some(tx),
            thread: Some(thread),
        })
    }

    pub fn save(&self, session: Session) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(session);
        }
    }

    /// Writes everything queued and stops. Blocks; for shutdown.
    pub fn finish(&mut self) {
        self.tx = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for SessionWriter {
    fn drop(&mut self) {
        self.finish();
    }
}
