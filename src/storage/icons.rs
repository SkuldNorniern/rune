//! Site icons, kept per profile so a tab shows its icon before its page
//! loads. Private windows keep them in memory only and never write to disk.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, params};

use crate::browser::{Favicon, ProfileId, origin};

/// Most sites kept on disk per profile; the least recently seen go first.
pub const MAX_SITES: i64 = 500;

const MIGRATIONS: &[&str] = &["CREATE TABLE icons (
        site TEXT PRIMARY KEY,
        width INTEGER NOT NULL,
        height INTEGER NOT NULL,
        rgba BLOB NOT NULL,
        used INTEGER NOT NULL
    );"];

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

/// Every stored site and its icon, most recently seen first.
pub fn load(conn: &Connection) -> rusqlite::Result<Vec<(String, Favicon)>> {
    let mut query = conn.prepare("SELECT site, width, height, rgba FROM icons ORDER BY used DESC LIMIT ?1")?;
    let rows = query.query_map(params![MAX_SITES], |row| {
        let width: i64 = row.get(1)?;
        let height: i64 = row.get(2)?;
        let rgba: Vec<u8> = row.get(3)?;
        Ok((row.get::<_, String>(0)?, width, height, rgba))
    })?;
    let mut icons = Vec::new();
    for row in rows {
        let (site, width, height, rgba) = row?;
        // A row that does not hold a valid icon is skipped, not fatal.
        if let (Ok(width), Ok(height)) = (u32::try_from(width), u32::try_from(height))
            && let Some(icon) = Favicon::new(width, height, rgba)
        {
            icons.push((site, icon));
        }
    }
    Ok(icons)
}

/// Stores one site's icon and drops the least recently seen sites beyond `MAX_SITES`.
pub fn save(conn: &mut Connection, site: &str, icon: &Favicon, used: i64) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT OR REPLACE INTO icons (site, width, height, rgba, used) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![site, i64::from(icon.width), i64::from(icon.height), &icon.rgba[..], used],
    )?;
    tx.execute(
        "DELETE FROM icons WHERE site NOT IN (SELECT site FROM icons ORDER BY used DESC LIMIT ?1)",
        params![MAX_SITES],
    )?;
    tx.commit()
}

struct Write {
    path: PathBuf,
    site: String,
    icon: Favicon,
}

/// Writes icons on its own thread, one database per profile, opened on first use.
struct IconWriter {
    tx: Option<Sender<Write>>,
    thread: Option<JoinHandle<()>>,
}

impl IconWriter {
    fn spawn() -> Option<Self> {
        let (tx, rx) = channel::<Write>();
        let thread = std::thread::Builder::new()
            .name("rune-icons".into())
            .spawn(move || {
                let mut open_dbs: HashMap<PathBuf, Connection> = HashMap::new();
                while let Ok(write) = rx.recv() {
                    if !open_dbs.contains_key(&write.path) {
                        if let Some(dir) = write.path.parent() {
                            let _ = std::fs::create_dir_all(dir);
                        }
                        match open(&write.path) {
                            Ok(conn) => {
                                open_dbs.insert(write.path.clone(), conn);
                            }
                            Err(e) => {
                                log::warn!(target: "storage", "icon database unavailable: {e}");
                                continue;
                            }
                        }
                    }
                    let Some(conn) = open_dbs.get_mut(&write.path) else { continue };
                    if let Err(e) = save(conn, &write.site, &write.icon, now()) {
                        log::warn!(target: "storage", "saving a site icon failed: {e}");
                    }
                }
            })
            .ok()?;
        Some(Self {
            tx: Some(tx),
            thread: Some(thread),
        })
    }

    fn save(&self, write: Write) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(write);
        }
    }
}

impl Drop for IconWriter {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// The icons a window shows. A profile's stored icons are read the first time
/// one of its tabs needs one; icons seen since are kept in memory too.
pub struct IconStore {
    /// Whether icons are written to disk: normal windows only.
    persist: bool,
    sites: HashMap<(Option<ProfileId>, String), Favicon>,
    loaded: HashSet<ProfileId>,
    writer: Option<IconWriter>,
}

impl IconStore {
    pub fn new(persist: bool) -> Self {
        Self {
            persist,
            sites: HashMap::new(),
            loaded: HashSet::new(),
            writer: if persist { IconWriter::spawn() } else { None },
        }
    }

    /// The icon for the site of `url` in `profile` (`None` is private).
    pub fn get(&mut self, profile: Option<ProfileId>, url: &str) -> Option<&Favicon> {
        if let Some(profile) = profile
            && self.persist
            && self.loaded.insert(profile)
        {
            match open(&crate::paths::icons_db(profile)).and_then(|conn| load(&conn)) {
                Ok(icons) => {
                    for (site, icon) in icons {
                        self.sites.entry((Some(profile), site)).or_insert(icon);
                    }
                }
                Err(e) => log::warn!(target: "storage", "could not read site icons: {e}"),
            }
        }
        self.sites.get(&(profile, origin(url).to_string()))
    }

    /// Remembers the icon of the site of `url`, and writes it to the profile's
    /// database when this window keeps icons on disk.
    pub fn put(&mut self, profile: Option<ProfileId>, url: &str, icon: Favicon) {
        let site = origin(url).to_string();
        if let (Some(writer), Some(profile)) = (&self.writer, profile) {
            writer.save(Write {
                path: crate::paths::icons_db(profile),
                site: site.clone(),
                icon: icon.clone(),
            });
        }
        self.sites.insert((profile, site), icon);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rune-icons-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir.join("icons.sqlite")
    }

    fn icon(v: u8) -> Favicon {
        Favicon::new(2, 2, vec![v; 16]).expect("icon")
    }

    #[test]
    fn icons_survive_reopening() {
        let path = temp_db("reopen");
        let mut conn = open(&path).expect("open");
        save(&mut conn, "https://example.com", &icon(9), 1).expect("save");
        drop(conn);
        let loaded = load(&open(&path).expect("reopen")).expect("load");
        assert_eq!(loaded, vec![("https://example.com".to_string(), icon(9))]);
    }

    #[test]
    fn only_the_newest_sites_are_kept() {
        let path = temp_db("bounded");
        let mut conn = open(&path).expect("open");
        for i in 0..(MAX_SITES + 5) {
            save(&mut conn, &format!("https://site{i}.test"), &icon(1), i).expect("save");
        }
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM icons", [], |r| r.get(0)).expect("count");
        assert_eq!(count, MAX_SITES);
        let oldest: i64 = conn.query_row("SELECT MIN(used) FROM icons", [], |r| r.get(0)).expect("min");
        assert_eq!(oldest, 5);
    }

    #[test]
    fn private_stores_keep_nothing_on_disk() {
        let mut store = IconStore::new(false);
        store.put(Some(ProfileId::new(77)), "https://example.com/a", icon(3));
        assert_eq!(store.get(Some(ProfileId::new(77)), "https://example.com/b"), Some(&icon(3)));
        assert!(!crate::paths::icons_db(ProfileId::new(77)).exists());
    }
}
