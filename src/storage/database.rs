//! The per-profile metadata database: Rune's own data only. Cookies, cache
//! and site storage belong to the engine.

use std::path::Path;

use rusqlite::{Connection, params};

use crate::browser::session::{Session, TabRecord};

/// Schema steps, applied in order. The schema version is `user_version`;
/// step `i` takes the database from version `i` to `i + 1`.
const MIGRATIONS: &[&str] = &["CREATE TABLE tabs (
        position INTEGER PRIMARY KEY,
        url TEXT NOT NULL,
        title TEXT NOT NULL,
        pinned INTEGER NOT NULL,
        selected INTEGER NOT NULL
    );"];

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let mut conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    migrate(&mut conn)?;
    Ok(conn)
}

/// Brings the schema up to date, each step in its own transaction so a
/// crash leaves the database at the last completed version.
fn migrate(conn: &mut Connection) -> rusqlite::Result<()> {
    let version = schema_version(conn)?;
    if version > MIGRATIONS.len() {
        log::warn!(
            target: "storage",
            "database is newer than this build (version {version}); leaving it alone"
        );
        return Ok(());
    }
    for (index, step) in MIGRATIONS.iter().enumerate().skip(version) {
        let tx = conn.transaction()?;
        tx.execute_batch(step)?;
        tx.pragma_update(None, "user_version", (index + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

pub fn schema_version(conn: &Connection) -> rusqlite::Result<usize> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    Ok(usize::try_from(version).unwrap_or(0))
}

/// Replaces the saved session in one transaction.
pub fn save_session(conn: &mut Connection, session: &Session) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM tabs", [])?;
    {
        let mut insert = tx.prepare(
            "INSERT INTO tabs (position, url, title, pinned, selected) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for (i, tab) in session.tabs.iter().enumerate() {
            let selected = session.selected == Some(i);
            insert.execute(params![i as i64, tab.url, tab.title, tab.pinned, selected])?;
        }
    }
    tx.commit()
}

pub fn load_session(conn: &Connection) -> rusqlite::Result<Session> {
    let mut query =
        conn.prepare("SELECT url, title, pinned, selected FROM tabs ORDER BY position")?;
    let rows = query.query_map([], |row| {
        Ok((
            TabRecord {
                url: row.get(0)?,
                title: row.get(1)?,
                pinned: row.get(2)?,
            },
            row.get::<_, bool>(3)?,
        ))
    })?;
    let mut session = Session::default();
    for (i, row) in rows.enumerate() {
        let (tab, selected) = row?;
        if selected {
            session.selected = Some(i);
        }
        session.tabs.push(tab);
    }
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("rune-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir.join("metadata.sqlite")
    }

    fn session() -> Session {
        Session {
            tabs: vec![
                TabRecord {
                    url: "https://a.com".into(),
                    title: "A".into(),
                    pinned: true,
                },
                TabRecord {
                    url: "rune://newtab".into(),
                    title: String::new(),
                    pinned: false,
                },
            ],
            selected: Some(1),
        }
    }

    #[test]
    fn fresh_database_is_migrated_to_the_latest_version() {
        let conn = open(&temp_db("migrate")).expect("open");
        assert_eq!(schema_version(&conn).expect("version"), MIGRATIONS.len());
    }

    #[test]
    fn session_survives_reopening() {
        let path = temp_db("reopen");
        {
            let mut conn = open(&path).expect("open");
            save_session(&mut conn, &session()).expect("save");
        }
        let conn = open(&path).expect("reopen");
        assert_eq!(load_session(&conn).expect("load"), session());
    }

    #[test]
    fn saving_replaces_the_previous_session() {
        let mut conn = open(&temp_db("replace")).expect("open");
        save_session(&mut conn, &session()).expect("save");
        save_session(&mut conn, &Session::default()).expect("save empty");
        assert_eq!(load_session(&conn).expect("load"), Session::default());
    }
}
