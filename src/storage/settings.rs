//! App-wide settings, kept in the registry database as key and value pairs.

use std::collections::BTreeMap;

use rusqlite::{Connection, params};

/// Which tab layout the window uses: the sidebar, or one line under the toolbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TabLayout {
    /// Tabs in a sidebar, open or as a rail of icons.
    #[default]
    Sidebar,
    /// Tabs in the top line; the selected one holds the address.
    OneLine,
}

impl TabLayout {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sidebar => "sidebar",
            Self::OneLine => "one_line",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "sidebar" => Some(Self::Sidebar),
            "one_line" => Some(Self::OneLine),
            _ => None,
        }
    }
}

/// The language of menus, settings and Rune's own pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LanguageChoice {
    /// The system's language.
    #[default]
    System,
    English,
    Korean,
}

impl LanguageChoice {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::English => "en",
            Self::Korean => "ko",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "system" => Some(Self::System),
            "en" => Some(Self::English),
            "ko" => Some(Self::Korean),
            _ => None,
        }
    }
}

/// Which colours the window uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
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

/// The sidebar's width range and its default, in pixels.
pub const SIDEBAR_MIN: u32 = 180;
pub const SIDEBAR_MAX: u32 = 360;
pub const SIDEBAR_DEFAULT: u32 = 232;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Site icons in tabs; off puts titles at the left edge.
    pub show_icons: bool,
    pub theme: ThemeChoice,
    /// Width of the sidebar in pixels, 180 to 360.
    pub sidebar_width: u32,
    /// Whether the sidebar shows only its icons.
    pub sidebar_collapsed: bool,
    pub tabs: TabLayout,
    pub language: LanguageChoice,
    /// Whether pages are told to prefer a dark colour scheme while Rune is dark.
    pub dark_pages: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            show_icons: true,
            theme: ThemeChoice::System,
            sidebar_width: SIDEBAR_DEFAULT,
            sidebar_collapsed: false,
            tabs: TabLayout::Sidebar,
            language: LanguageChoice::System,
            dark_pages: true,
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
            "sidebar_width" => {
                if let Ok(width) = value.parse::<u32>() {
                    settings.sidebar_width = width.clamp(SIDEBAR_MIN, SIDEBAR_MAX);
                }
            }
            "sidebar_collapsed" => settings.sidebar_collapsed = value == "1",
            "tabs" => settings.tabs = TabLayout::parse(&value).unwrap_or_default(),
            "language" => settings.language = LanguageChoice::parse(&value).unwrap_or_default(),
            "dark_pages" => settings.dark_pages = value != "0",
            _ => {}
        }
    }
    Ok(settings)
}

/// The page zoom each site keeps, in percent, by host. Kept as `zoom:<host>` rows.
pub fn load_site_zooms(conn: &Connection) -> rusqlite::Result<BTreeMap<String, u32>> {
    let mut query = conn.prepare("SELECT key, value FROM settings WHERE key LIKE 'zoom:%'")?;
    let rows = query
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(key, value)| {
            let host = key.strip_prefix("zoom:")?.to_string();
            let percent = value.parse::<u32>().ok()?;
            (25..=500).contains(&percent).then_some((host, percent))
        })
        .collect())
}

/// Replaces the stored per-site zoom with `zooms`.
pub fn save_site_zooms(conn: &mut Connection, zooms: &BTreeMap<String, u32>) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM settings WHERE key LIKE 'zoom:%'", [])?;
    for (host, percent) in zooms {
        tx.execute("INSERT INTO settings (key, value) VALUES (?1, ?2)", params![format!("zoom:{host}"), percent.to_string()])?;
    }
    tx.commit()
}

/// Writes every setting in one transaction.
pub fn save(conn: &mut Connection, settings: &Settings) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('show_icons', ?1)", params![if settings.show_icons { "1" } else { "0" }])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('theme', ?1)", params![settings.theme.as_str()])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('sidebar_width', ?1)", params![settings.sidebar_width.to_string()])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('sidebar_collapsed', ?1)", params![if settings.sidebar_collapsed { "1" } else { "0" }])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('tabs', ?1)", params![settings.tabs.as_str()])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('language', ?1)", params![settings.language.as_str()])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('dark_pages', ?1)", params![if settings.dark_pages { "1" } else { "0" }])?;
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
            sidebar_width: 300,
            sidebar_collapsed: true,
            tabs: TabLayout::OneLine,
            language: LanguageChoice::Korean,
            dark_pages: false,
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

#[cfg(test)]
mod site_zoom_tests {
    use super::*;

    #[test]
    fn site_zoom_survives_a_save_and_drops_values_out_of_range() {
        let mut conn = Connection::open_in_memory().expect("memory db");
        conn.execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);").expect("schema");
        let zooms = BTreeMap::from([("example.com".to_string(), 150), ("rust-lang.org".to_string(), 80)]);
        save_site_zooms(&mut conn, &zooms).expect("save");
        assert_eq!(load_site_zooms(&conn).expect("load"), zooms);
        conn.execute("INSERT INTO settings (key, value) VALUES ('zoom:huge.example', '9000')", []).expect("insert");
        assert!(!load_site_zooms(&conn).expect("load").contains_key("huge.example"));
    }
}
