//! App-wide settings, kept in the registry database as key and value pairs.

use std::collections::BTreeMap;

use rusqlite::{Connection, params};

/// Which tab layout the window uses: the sidebar, one line under the toolbar,
/// or the site dock with the address bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TabLayout {
    /// Tabs in a sidebar, open or as a rail of icons.
    Sidebar,
    /// Tabs in the top line; the selected one holds the address.
    OneLine,
    /// Sites and the address bar on window edges; pages open from each site.
    #[default]
    Dock,
}

impl TabLayout {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sidebar => "sidebar",
            Self::OneLine => "one_line",
            Self::Dock => "dock",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "sidebar" => Some(Self::Sidebar),
            "one_line" => Some(Self::OneLine),
            "dock" => Some(Self::Dock),
            _ => None,
        }
    }
}

/// A window edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edge {
    Left,
    Top,
    Right,
    Bottom,
}

impl Edge {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Top => "top",
            Self::Right => "right",
            Self::Bottom => "bottom",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "left" => Some(Self::Left),
            "top" => Some(Self::Top),
            "right" => Some(Self::Right),
            "bottom" => Some(Self::Bottom),
            _ => None,
        }
    }
}

/// Whether the bar takes its own space at the edge or floats over the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BarStyle {
    /// The page gets the rest of the window.
    #[default]
    Fixed,
    /// The bar floats over the page, away from the edges.
    Floating,
}

impl BarStyle {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Floating => "floating",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "fixed" => Some(Self::Fixed),
            "floating" => Some(Self::Floating),
            _ => None,
        }
    }
}

/// Where a floating bar sits along its edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Place {
    Start,
    #[default]
    Middle,
    End,
}

impl Place {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Middle => "middle",
            Self::End => "end",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "start" => Some(Self::Start),
            "middle" => Some(Self::Middle),
            "end" => Some(Self::End),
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
    /// The edge the site icons sit on, in the dock layout.
    pub sites_edge: Edge,
    /// The edge the address bar sits on, in the dock layout.
    pub bar_edge: Edge,
    pub bar_style: BarStyle,
    /// Where a floating bar sits along its edge.
    pub bar_place: Place,
    /// Whether the bar hides while the page scrolls down.
    pub hide_on_scroll: bool,
    /// The same choices for the sites; on the bar's edge and in its style they share its strip.
    pub sites_style: BarStyle,
    pub sites_place: Place,
    pub sites_hide: bool,
    /// Whether sites on a side edge are a wide list with the names of pages.
    pub sites_names: bool,
    /// Whether a joined bar takes the colour of the page.
    pub blend: bool,
    /// Whether the page cards show a small picture of each page.
    pub page_pictures: bool,
    /// Where the developer tools stand, and how much room they take there.
    pub tools_side: ToolsSide,
    pub tools_height: u32,
    pub tools_width: u32,
}

/// The side of the page the developer tools stand at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolsSide {
    Left,
    #[default]
    Bottom,
    Right,
}

impl ToolsSide {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Bottom => "bottom",
            Self::Right => "right",
        }
    }

    fn parse(text: &str) -> Self {
        [Self::Left, Self::Right].into_iter().find(|side| side.as_str() == text).unwrap_or_default()
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            show_icons: true,
            theme: ThemeChoice::System,
            sidebar_width: SIDEBAR_DEFAULT,
            sidebar_collapsed: false,
            tabs: TabLayout::Dock,
            language: LanguageChoice::System,
            dark_pages: true,
            sites_edge: Edge::Bottom,
            bar_edge: Edge::Bottom,
            bar_style: BarStyle::Fixed,
            bar_place: Place::Middle,
            hide_on_scroll: false,
            sites_style: BarStyle::Fixed,
            sites_place: Place::Start,
            sites_hide: false,
            sites_names: false,
            blend: true,
            page_pictures: true,
            tools_side: ToolsSide::Bottom,
            tools_height: 320,
            tools_width: 480,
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
    // Before the sites had their own style, the bar's was for both.
    let old = !pairs.iter().any(|(key, _)| key == "sites_style");
    for (key, value) in pairs {
        match key.as_str() {
            "sites_style" => settings.sites_style = BarStyle::parse(&value).unwrap_or_default(),
            "sites_place" => settings.sites_place = Place::parse(&value).unwrap_or(Place::Start),
            "sites_hide" => settings.sites_hide = value == "1",
            "sites_names" => settings.sites_names = value == "1",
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
            "sites_edge" => settings.sites_edge = Edge::parse(&value).unwrap_or(settings.sites_edge),
            "bar_edge" => settings.bar_edge = Edge::parse(&value).unwrap_or(settings.bar_edge),
            "bar_style" => settings.bar_style = BarStyle::parse(&value).unwrap_or_default(),
            "bar_place" => settings.bar_place = Place::parse(&value).unwrap_or_default(),
            "hide_on_scroll" => settings.hide_on_scroll = value == "1",
            "blend" => settings.blend = value != "0",
            "page_pictures" => settings.page_pictures = value != "0",
            "tools_side" => settings.tools_side = ToolsSide::parse(&value),
            "tools_height" => settings.tools_height = value.parse().unwrap_or(settings.tools_height),
            "tools_width" => settings.tools_width = value.parse().unwrap_or(settings.tools_width),
            _ => {}
        }
    }
    if old {
        settings.sites_style = settings.bar_style;
        settings.sites_hide = settings.hide_on_scroll;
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
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('sites_edge', ?1)", params![settings.sites_edge.as_str()])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('bar_edge', ?1)", params![settings.bar_edge.as_str()])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('bar_style', ?1)", params![settings.bar_style.as_str()])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('bar_place', ?1)", params![settings.bar_place.as_str()])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('hide_on_scroll', ?1)", params![if settings.hide_on_scroll { "1" } else { "0" }])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('sites_style', ?1)", params![settings.sites_style.as_str()])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('sites_place', ?1)", params![settings.sites_place.as_str()])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('sites_hide', ?1)", params![if settings.sites_hide { "1" } else { "0" }])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('sites_names', ?1)", params![if settings.sites_names { "1" } else { "0" }])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('blend', ?1)", params![if settings.blend { "1" } else { "0" }])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('page_pictures', ?1)", params![if settings.page_pictures { "1" } else { "0" }])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('tools_side', ?1)", params![settings.tools_side.as_str()])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('tools_height', ?1)", params![settings.tools_height.to_string()])?;
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('tools_width', ?1)", params![settings.tools_width.to_string()])?;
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
            sites_edge: Edge::Left,
            bar_edge: Edge::Top,
            bar_style: BarStyle::Floating,
            bar_place: Place::End,
            hide_on_scroll: true,
            sites_style: BarStyle::Fixed,
            sites_place: Place::Middle,
            sites_hide: false,
            sites_names: true,
            blend: false,
            page_pictures: false,
            tools_side: ToolsSide::Right,
            tools_height: 200,
            tools_width: 500,
        };
        save(&mut conn, &changed).expect("save");
        assert_eq!(load(&conn).expect("load"), changed);
    }

    #[test]
    fn unknown_theme_names_fall_back_to_system() {
        assert_eq!(ThemeChoice::parse("neon"), None);
        assert_eq!(ThemeChoice::parse("light"), Some(ThemeChoice::Light));
    }

    #[test]
    fn saved_files_without_layout_keys_load_with_layout_defaults() {
        let conn = Connection::open_in_memory().expect("memory db");
        conn.execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL); INSERT INTO settings VALUES ('tabs', 'one_line'); INSERT INTO settings VALUES ('bar_edge', 'sideways');").expect("schema");
        let loaded = load(&conn).expect("load");
        assert_eq!(loaded.tabs, TabLayout::OneLine);
        assert_eq!(loaded.bar_edge, Edge::Bottom);
        assert_eq!(loaded.sites_edge, Edge::Bottom);
        assert!(loaded.blend);
        assert_eq!(loaded.bar_style, BarStyle::Fixed);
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
