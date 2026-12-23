//! App-wide settings, kept in the registry database as key and value pairs.

use rusqlite::{Connection, params};

/// Which colours the window uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeChoice {
    /// Dark or light, as the system says.
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "system" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Site icons in tabs; off puts titles at the left edge.
    pub show_icons: bool,
    pub theme: ThemeChoice,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            show_icons: true,
            theme: ThemeChoice::System,
        }
    }
}

/// Reads the settings; anything missing or unknown keeps its default.
pub fn load(conn: &Connection) -> rusqlite::Result<Settings> {
    let mut settings = Settings::default();
    let mut query = conn.prepare("SELECT key, value FROM settings")?;
    let pairs = query
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (key, value) in pairs {
        match key.as_str() {
            "show_icons" => settings.show_icons = value != "0",
            "theme" => settings.theme = ThemeChoice::parse(&value).unwrap_or_default(),
            _ => {}
        }
    }
    Ok(settings)
}

/// Writes every setting in one transaction.
pub fn save(conn: &mut Connection, settings: &Settings) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('show_icons', ?1)", params![if settings.show_icons { "1" } else { "0" }])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('theme', ?1)", params![settings.theme.as_str()])?;
    tx.commit()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_save_and_load() {
        let mut conn = Connection::open_in_memory().expect("memory db");
        conn.execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);").expect("schema");
        assert_eq!(load(&conn).expect("load"), Settings::default());
        let changed = Settings {
            show_icons: false,
            theme: ThemeChoice::Dark,
        };
        save(&mut conn, &changed).expect("save");
        assert_eq!(load(&conn).expect("load"), changed);
    }

    #[test]
    fn unknown_theme_names_fall_back_to_system() {
        assert_eq!(ThemeChoice::parse("neon"), None);
        assert_eq!(ThemeChoice::parse("light"), Some(ThemeChoice::Light));
    }
}
