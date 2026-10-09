//! The per-profile metadata database: Rune's own data only. Cookies, cache
//! and site storage belong to the engine.

use std::path::Path;

use rusqlite::{Connection, params};

use crate::browser::ProfileId;
use crate::browser::session::{Session, TabRecord, WorkspaceRecord};

/// Schema steps, applied in order. The schema version is `user_version`;
/// step `i` takes the database from version `i` to `i + 1`.
const MIGRATIONS: &[&str] = &[
    "CREATE TABLE tabs (
        position INTEGER PRIMARY KEY,
        url TEXT NOT NULL,
        title TEXT NOT NULL,
        pinned INTEGER NOT NULL,
        selected INTEGER NOT NULL
    );",
    // Workspaces. Existing tabs land in one unnamed, current workspace.
    "CREATE TABLE workspaces (
        position INTEGER PRIMARY KEY,
        name TEXT NOT NULL,
        current INTEGER NOT NULL
    );
    INSERT INTO workspaces (position, name, current)
        SELECT 0, '', 1 WHERE EXISTS (SELECT 1 FROM tabs);
    ALTER TABLE tabs ADD COLUMN workspace INTEGER NOT NULL DEFAULT 0;",
    // A profile per workspace; 0 is none. Older workspaces were the default's.
    "ALTER TABLE workspaces ADD COLUMN profile INTEGER NOT NULL DEFAULT 1;",
];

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
/// Replaces the saved session in one transaction. A tab's `selected` means
/// selected within its workspace.
pub fn save_session(conn: &mut Connection, session: &Session) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM tabs", [])?;
    tx.execute("DELETE FROM workspaces", [])?;
    {
        let mut insert_workspace = tx.prepare(
            "INSERT INTO workspaces (position, name, current, profile) VALUES (?1, ?2, ?3, ?4)",
        )?;
        let mut insert_tab = tx.prepare(
            "INSERT INTO tabs (position, url, title, pinned, selected, workspace)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        let mut position = 0i64;
        for (w, workspace) in session.workspaces.iter().enumerate() {
            let w = w as i64;
            let profile = workspace.profile.map_or(0, |p| p.get() as i64);
            insert_workspace.execute(params![
                w,
                workspace.name,
                session.current as i64 == w,
                profile
            ])?;
            for (i, tab) in workspace.tabs.iter().enumerate() {
                let selected = workspace.selected == Some(i);
                insert_tab.execute(params![
                    position, tab.url, tab.title, tab.pinned, selected, w
                ])?;
                position += 1;
            }
        }
    }
    tx.commit()
}

pub fn load_session(conn: &Connection) -> rusqlite::Result<Session> {
    let mut session = Session::default();
    let mut workspaces =
        conn.prepare("SELECT name, current, profile FROM workspaces ORDER BY position")?;
    let rows = workspaces.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, bool>(1)?,
            row.get::<_, i64>(2)?,
        ))
    })?;
    for (w, row) in rows.enumerate() {
        let (name, current, profile) = row?;
        if current {
            session.current = w;
        }
        let profile = u64::try_from(profile)
            .ok()
            .filter(|p| *p != 0)
            .map(ProfileId::new);
        session.workspaces.push(WorkspaceRecord {
            name,
            profile,
            ..WorkspaceRecord::default()
        });
    }

    let mut tabs =
        conn.prepare("SELECT url, title, pinned, selected, workspace FROM tabs ORDER BY position")?;
    let rows = tabs.query_map([], |row| {
        Ok((
            TabRecord {
                url: row.get(0)?,
                title: row.get(1)?,
                pinned: row.get(2)?,
            },
            row.get::<_, bool>(3)?,
            row.get::<_, i64>(4)?,
        ))
    })?;
    for row in rows {
        let (tab, selected, workspace) = row?;
        // A tab pointing at no workspace still comes back, in the first.
        let index = usize::try_from(workspace)
            .ok()
            .filter(|w| *w < session.workspaces.len())
            .unwrap_or(0);
        if session.workspaces.is_empty() {
            session.workspaces.push(WorkspaceRecord::default());
        }
        let workspace = &mut session.workspaces[index];
        if selected {
            workspace.selected = Some(workspace.tabs.len());
        }
        workspace.tabs.push(tab);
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

    fn tab(url: &str, pinned: bool) -> TabRecord {
        TabRecord {
            url: url.into(),
            title: format!("title of {url}"),
            pinned,
        }
    }

    fn session() -> Session {
        Session {
            workspaces: vec![
                WorkspaceRecord {
                    name: String::new(),
                    profile: Some(ProfileId::new(1)),
                    tabs: vec![tab("https://a.com", true), tab("rune://newtab", false)],
                    selected: Some(1),
                },
                WorkspaceRecord {
                    name: "Work".into(),
                    profile: Some(ProfileId::new(2)),
                    tabs: vec![tab("https://w.com", false)],
                    selected: Some(0),
                },
            ],
            current: 1,
        }
    }

    #[test]
    fn a_version_one_session_moves_into_a_workspace() {
        let path = temp_db("v1");
        {
            let conn = Connection::open(&path).expect("open raw");
            conn.execute_batch(MIGRATIONS[0]).expect("v1 schema");
            conn.pragma_update(None, "user_version", 1i64)
                .expect("version");
            conn.execute(
                "INSERT INTO tabs (position, url, title, pinned, selected) VALUES (0, 'https://old.com', 'Old', 0, 1)",
                [],
            )
            .expect("v1 row");
        }
        let conn = open(&path).expect("migrate");
        let loaded = load_session(&conn).expect("load");
        assert_eq!(loaded.workspaces.len(), 1);
        assert_eq!(loaded.current, 0);
        assert_eq!(loaded.workspaces[0].tabs[0].url, "https://old.com");
        assert_eq!(loaded.workspaces[0].selected, Some(0));
        assert_eq!(loaded.workspaces[0].profile, Some(ProfileId::new(1)));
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
