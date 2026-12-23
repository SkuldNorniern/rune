//! The profile registry: which profiles exist. One small database for the
//! whole app; each profile's own data lives in its folder.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;

use rusqlite::{Connection, params};

use crate::browser::{DEFAULT_PROFILE, ProfileId};
use super::settings::{self, Settings};

const MIGRATIONS: &[&str] = &[
    "CREATE TABLE profiles (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL
    );",
    "CREATE TABLE settings (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileRecord {
    pub id: ProfileId,
    /// Empty for the default profile, which the UI labels itself.
    pub name: String,
}

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let mut conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let version = usize::try_from(version).unwrap_or(0);
    for (index, step) in MIGRATIONS.iter().enumerate().skip(version) {
        let tx = conn.transaction()?;
        tx.execute_batch(step)?;
        tx.pragma_update(None, "user_version", (index + 1) as i64)?;
        tx.commit()?;
    }
    Ok(conn)
}

/// Every profile, oldest first. There is always at least the default one.
pub fn load(conn: &Connection) -> rusqlite::Result<Vec<ProfileRecord>> {
    let mut query = conn.prepare("SELECT id, name FROM profiles ORDER BY id")?;
    let mut profiles = query
        .query_map([], |row| {
            let id: i64 = row.get(0)?;
            Ok(ProfileRecord {
                id: ProfileId::new(u64::try_from(id).unwrap_or(0)),
                name: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !profiles.iter().any(|p| p.id == DEFAULT_PROFILE) {
        profiles.insert(
            0,
            ProfileRecord {
                id: DEFAULT_PROFILE,
                name: String::new(),
            },
        );
    }
    Ok(profiles)
}

pub fn save(conn: &mut Connection, profiles: &[ProfileRecord]) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM profiles", [])?;
    {
        let mut insert = tx.prepare("INSERT INTO profiles (id, name) VALUES (?1, ?2)")?;
        for profile in profiles {
            insert.execute(params![profile.id.get() as i64, profile.name])?;
        }
    }
    tx.commit()
}

/// The profiles in memory, saved on a background thread when they change.
pub struct Registry {
    profiles: Vec<ProfileRecord>,
    settings: Settings,
    site_zooms: BTreeMap<String, u32>,
    tx: Option<Sender<(Vec<ProfileRecord>, Settings, BTreeMap<String, u32>)>>,
    thread: Option<JoinHandle<()>>,
}

impl Registry {
    /// Reads the registry at `path`; without one, starts with only the
    /// default profile and saves nothing.
    pub fn open(path: PathBuf) -> Self {
        let loaded = open(&path).and_then(|conn| Ok((load(&conn)?, settings::load(&conn)?, settings::load_site_zooms(&conn)?)));
        let (profiles, settings, site_zooms) = match loaded {
            Ok(loaded) => loaded,
            Err(e) => {
                log::warn!(target: "storage", "could not read profiles: {e}");
                return Self::in_memory();
            }
        };
        let (tx, rx) = channel::<(Vec<ProfileRecord>, Settings, BTreeMap<String, u32>)>();
        let thread = std::thread::Builder::new()
            .name("rune-registry".into())
            .spawn(move || {
                let Ok(mut conn) = open(&path) else {
                    return;
                };
                while let Ok(mut newest) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        newest = newer;
                    }
                    let (profiles, settings, zooms) = newest;
                    if let Err(e) = save(&mut conn, &profiles) {
                        log::error!(target: "storage", "saving profiles failed: {e}");
                    }
                    if let Err(e) = settings::save(&mut conn, &settings) {
                        log::error!(target: "storage", "saving settings failed: {e}");
                    }
                    if let Err(e) = settings::save_site_zooms(&mut conn, &zooms) {
                        log::error!(target: "storage", "saving site zoom failed: {e}");
                    }
                }
            })
            .ok();
        Self {
            profiles,
            settings,
            site_zooms,
            tx: thread.as_ref().map(|_| tx),
            thread,
        }
    }

    /// Only the default profile, nothing saved. For tests and read failures.
    pub fn in_memory() -> Self {
        Self {
            profiles: vec![ProfileRecord {
                id: DEFAULT_PROFILE,
                name: String::new(),
            }],
            settings: Settings::default(),
            site_zooms: BTreeMap::new(),
            tx: None,
            thread: None,
        }
    }

    pub fn profiles(&self) -> &[ProfileRecord] {
        &self.profiles
    }

    pub fn get(&self, id: ProfileId) -> Option<&ProfileRecord> {
        self.profiles.iter().find(|p| p.id == id)
    }

    pub fn create(&mut self, name: &str) -> ProfileId {
        let next = self.profiles.iter().map(|p| p.id.get()).max().unwrap_or(0) + 1;
        let id = ProfileId::new(next);
        self.profiles.push(ProfileRecord {
            id,
            name: name.to_string(),
        });
        self.persist();
        id
    }

    /// Renames a profile; an empty name is the default label again.
    pub fn rename(&mut self, id: ProfileId, name: &str) -> bool {
        match self.profiles.iter_mut().find(|p| p.id == id) {
            Some(profile) if profile.name != name => {
                profile.name = name.to_string();
                self.persist();
                true
            }
            _ => false,
        }
    }

    /// The app-wide settings.
    pub fn settings(&self) -> Settings {
        self.settings
    }

    /// The zoom each site keeps, in percent, by host.
    pub fn site_zooms(&self) -> &BTreeMap<String, u32> {
        &self.site_zooms
    }

    /// Replaces the per-site zoom and saves it when something changed.
    pub fn set_site_zooms(&mut self, zooms: BTreeMap<String, u32>) {
        if zooms != self.site_zooms {
            self.site_zooms = zooms;
            self.persist();
        }
    }

    /// Changes the settings and saves them when something changed.
    pub fn change_settings(&mut self, change: impl FnOnce(&mut Settings)) {
        let before = self.settings;
        change(&mut self.settings);
        if self.settings != before {
            self.persist();
        }
    }

    fn persist(&self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send((self.profiles.clone(), self.settings, self.site_zooms.clone()));
        }
    }
}

impl Drop for Registry {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rune-reg-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir.join("registry.sqlite")
    }

    #[test]
    fn a_new_registry_has_the_default_profile() {
        let conn = open(&temp("fresh")).expect("open");
        let profiles = load(&conn).expect("load");
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].id, DEFAULT_PROFILE);
    }

    #[test]
    fn created_profiles_survive_a_restart() {
        let path = temp("restart");
        let work = {
            let mut registry = Registry::open(path.clone());
            registry.create("Work")
        };
        let registry = Registry::open(path);
        assert_eq!(registry.profiles().len(), 2);
        assert_eq!(registry.get(work).map(|p| p.name.as_str()), Some("Work"));
        assert_ne!(work, DEFAULT_PROFILE);
    }
}
