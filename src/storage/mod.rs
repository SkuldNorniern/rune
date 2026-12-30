//! Saving browser state off the UI thread.

pub mod database;
pub mod history;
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

/// Opens the database at `path`, with its folder made first: a new user or profile has none.
fn connect(path: &std::path::Path) -> rusqlite::Result<rusqlite::Connection> {
    if let Some(dir) = path.parent()
        && let Err(e) = std::fs::create_dir_all(dir)
    {
        log::warn!(target: "storage", "could not make {}: {e}", dir.display());
    }
    let conn = rusqlite::Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    Ok(conn)
}

/// Applies writes to per-profile databases on its own thread. Each write names its
/// database file; files are opened on first use and kept open until shutdown.
pub struct DbWriter<T: Send + 'static> {
    tx: Option<Sender<(PathBuf, T)>>,
    thread: Option<JoinHandle<()>>,
}

impl<T: Send + 'static> DbWriter<T> {
    pub fn spawn(
        name: &str,
        open: fn(&std::path::Path) -> rusqlite::Result<rusqlite::Connection>,
        apply: fn(&mut rusqlite::Connection, T) -> rusqlite::Result<()>,
    ) -> Option<Self> {
        let (tx, rx) = channel::<(PathBuf, T)>();
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let mut conns: std::collections::HashMap<PathBuf, rusqlite::Connection> = Default::default();
                while let Ok((path, value)) = rx.recv() {
                    if !conns.contains_key(&path) {
                        match open(&path) {
                            Ok(conn) => {
                                conns.insert(path.clone(), conn);
                            }
                            Err(e) => {
                                log::warn!(target: "storage", "database unavailable: {e}");
                                continue;
                            }
                        }
                    }
                    if let Some(conn) = conns.get_mut(&path)
                        && let Err(e) = apply(conn, value)
                    {
                        log::warn!(target: "storage", "saving to {} failed: {e}", path.display());
                    }
                }
            })
            .ok()?;
        Some(Self { tx: Some(tx), thread: Some(thread) })
    }

    pub fn send(&self, path: PathBuf, value: T) {
        if let Some(tx) = &self.tx {
            let _ = tx.send((path, value));
        }
    }
}

impl<T: Send + 'static> Drop for DbWriter<T> {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
