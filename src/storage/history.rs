//! Visited pages, per profile, for omnibox suggestions and the new tab page.
//! Private windows keep their visits in memory only and never write to disk.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, params};

use super::DbWriter;
use crate::browser::ProfileId;

/// Most pages kept on disk per profile; the least recently visited go first.
const MAX_PAGES: i64 = 5000;
/// Most pages read back into memory per profile.
const LOAD_PAGES: i64 = 2000;

const MIGRATIONS: &[&str] = &["CREATE TABLE history (
        url TEXT PRIMARY KEY,
        title TEXT NOT NULL,
        last INTEGER NOT NULL,
        count INTEGER NOT NULL
    );"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub url: String,
    pub title: String,
    pub last: i64,
    pub count: i64,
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

pub fn load(conn: &Connection) -> rusqlite::Result<Vec<Entry>> {
    let mut query = conn.prepare("SELECT url, title, last, count FROM history ORDER BY last DESC LIMIT ?1")?;
    let rows = query.query_map(params![LOAD_PAGES], |row| {
        Ok(Entry {
            url: row.get(0)?,
            title: row.get(1)?,
            last: row.get(2)?,
            count: row.get(3)?,
        })
    })?;
    rows.collect()
}

/// Counts one visit to `url`, keeps the newest title, and prunes old pages.
pub fn save(conn: &mut Connection, url: &str, title: &str, now: i64) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO history (url, title, last, count) VALUES (?1, ?2, ?3, 1)
         ON CONFLICT(url) DO UPDATE SET
            title = CASE WHEN excluded.title <> '' THEN excluded.title ELSE history.title END,
            last = excluded.last,
            count = history.count + 1",
        params![url, title, now],
    )?;
    tx.execute(
        "DELETE FROM history WHERE url NOT IN (SELECT url FROM history ORDER BY last DESC LIMIT ?1)",
        params![MAX_PAGES],
    )?;
    tx.commit()
}

/// One visit: the page, its title and when it was seen.
type Visit = (String, String, i64);

fn apply_visit(conn: &mut Connection, (url, title, now): Visit) -> rusqlite::Result<()> {
    save(conn, &url, &title, now)
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Whether a URL is a web page worth remembering.
fn remembered(url: &str) -> bool {
    (url.starts_with("http://") || url.starts_with("https://")) && !crate::browser::navigation::is_internal(url)
}

/// The visits a window knows: a profile's stored pages, read the first time
/// the profile is needed, plus visits made since.
pub struct HistoryStore {
    persist: bool,
    pages: HashMap<Option<ProfileId>, Vec<Entry>>,
    loaded: HashSet<ProfileId>,
    writer: Option<DbWriter<Visit>>,
}

impl HistoryStore {
    pub fn new(persist: bool) -> Self {
        Self {
            persist,
            pages: HashMap::new(),
            loaded: HashSet::new(),
            writer: if persist { DbWriter::spawn("rune-history", open, apply_visit) } else { None },
        }
    }

    fn pages(&mut self, profile: Option<ProfileId>) -> &mut Vec<Entry> {
        if let Some(p) = profile
            && self.persist
            && self.loaded.insert(p)
        {
            match open(&crate::paths::history_db(p)).and_then(|conn| load(&conn)) {
                Ok(entries) => self.pages.entry(profile).or_default().extend(entries),
                Err(e) => log::warn!(target: "storage", "could not read history: {e}"),
            }
        }
        self.pages.entry(profile).or_default()
    }

    /// Records a visit to `url` titled `title` in `profile` (`None` is private).
    pub fn record(&mut self, profile: Option<ProfileId>, url: &str, title: &str) {
        if !remembered(url) {
            return;
        }
        let now = now();
        if let (Some(writer), Some(p)) = (&self.writer, profile) {
            writer.send(crate::paths::history_db(p), (url.to_string(), title.to_string(), now));
        }
        let pages = self.pages(profile);
        match pages.iter_mut().find(|e| e.url == url) {
            Some(entry) => {
                entry.count += 1;
                entry.last = now;
                if !title.is_empty() {
                    entry.title = title.to_string();
                }
            }
            None => pages.push(Entry { url: url.to_string(), title: title.to_string(), last: now, count: 1 }),
        }
    }

    /// Up to `limit` pages whose title or address contains `query` (any case),
    /// most visited first.
    pub fn matching(&mut self, profile: Option<ProfileId>, query: &str, limit: usize) -> Vec<Entry> {
        let needle = query.to_lowercase();
        let mut found: Vec<Entry> = self
            .pages(profile)
            .iter()
            .filter(|e| e.url.to_lowercase().contains(&needle) || e.title.to_lowercase().contains(&needle))
            .cloned()
            .collect();
        found.sort_by(|a, b| b.count.cmp(&a.count).then(b.last.cmp(&a.last)));
        found.truncate(limit);
        found
    }

    /// Up to `limit` most visited pages, for the new tab page.
    pub fn most_visited(&mut self, profile: Option<ProfileId>, limit: usize) -> Vec<Entry> {
        self.matching(profile, "", limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> Connection {
        let conn = Connection::open_in_memory().expect("memory db");
        conn.execute_batch(MIGRATIONS[0]).expect("schema");
        conn
    }

    #[test]
    fn repeat_visits_count_and_keep_the_newest_title() {
        let mut conn = memory();
        save(&mut conn, "https://a.test/", "First", 1).expect("save");
        save(&mut conn, "https://a.test/", "", 2).expect("save");
        save(&mut conn, "https://a.test/", "Second", 3).expect("save");
        let entries = load(&conn).expect("load");
        assert_eq!(entries, vec![Entry { url: "https://a.test/".into(), title: "Second".into(), last: 3, count: 3 }]);
    }

    #[test]
    fn private_visits_are_not_written_and_internal_pages_are_skipped() {
        let mut store = HistoryStore::new(false);
        store.record(Some(ProfileId::new(9)), "https://b.test/", "B");
        store.record(None, "rune://newtab", "New tab");
        assert_eq!(store.matching(Some(ProfileId::new(9)), "b.test", 5).len(), 1);
        assert!(store.matching(None, "", 5).is_empty());
        assert!(!crate::paths::history_db(ProfileId::new(9)).exists());
    }

    #[test]
    fn matching_is_case_blind_and_most_visited_first() {
        let mut store = HistoryStore::new(false);
        store.record(None, "https://Docs.Rust-lang.org/", "Docs");
        store.record(None, "https://news.test/", "Rust news");
        store.record(None, "https://news.test/", "Rust news");
        let found = store.matching(None, "RUST", 5);
        assert_eq!(found.iter().map(|e| e.url.as_str()).collect::<Vec<_>>(), ["https://news.test/", "https://Docs.Rust-lang.org/"]);
    }
}
