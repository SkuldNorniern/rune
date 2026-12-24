//! Window layout, hit testing and drawing.

use aurea::AureaResult;
use aurea::render::{Color, DrawingContext, Font, FontWeight, Rect};

use super::dock::Shown;
use crate::storage::settings::BarStyle;
use super::draw::{self, Area, CARD_GAP, FOCUS_RING, PAGE_RADIUS, POPUP_RADIUS, RADIUS, Theme};
use super::icons::{self, Icon};
use super::lang::Text;
use super::text_input::TextInput;
use super::suggest::{self, Pick, Row};
use super::{RenameTarget, Shell};
use crate::app::{Snapshot, TabSnapshot, WorkspaceSnapshot};
use crate::browser::downloads::{Download, DownloadState};
use crate::browser::{LoadState, ProfileId, TabId};

/// Width of the sidebar when it only shows its icons.
pub const COLLAPSED: f32 = 56.0;
/// How fast hover highlights fade in and out, per second.
/// How fast the context menu settles in.

/// What eases on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Anim {
    Hover(Hit),
    /// The memory notice, fading in.
    Notice,
    Menu,
    /// The suggestion popup, fading in.
    Popup,
    /// A tab just added: its title fades in.
    TabIn(TabId),
    /// A tab just closed: its row fades out where it was.
    Ghost(u64),
    /// The window's caption buttons, fading in while the pointer is near them.
    Caption,
}

/// The hover highlight of `hit`, eased: 0 untouched, 1 under the pointer.
fn hover(shell: &mut Shell, hit: Hit, hovered: Option<Hit>) -> f32 {
    instant_hover(shell, hit, hovered == Some(hit))
}

/// The hover highlight of `hit`: at once, with no fade, so a hover costs one frame
/// and never keeps the window redrawing. Returns 1 when on, else 0.
pub(super) fn instant_hover(shell: &mut Shell, hit: Hit, on: bool) -> f32 {
    let t = if on { 1.0 } else { 0.0 };
    shell.anim.set(Anim::Hover(hit), t);
    t
}

/// Fills `area` with the hover colour faded in by `t`, over `under`.
fn highlight(
    ctx: &mut dyn DrawingContext,
    area: Area,
    under: Color,
    t: f32,
    theme: &Theme,
) -> AureaResult<()> {
    highlight_in(ctx, area, under, t, theme.hover)
}

/// The hover fill of a tab row. In the dark theme it sits below the selected
/// tab's raised fill, so the selected tab stays the brighter of the two.
pub(super) fn tab_hover(theme: &Theme) -> Color {
    if theme.is_dark { draw::mix(theme.surface, theme.raised, 0.55) } else { theme.hover }
}

/// Fills `area` with `hover` faded in by `t`, over `under`.
pub(super) fn highlight_in(
    ctx: &mut dyn DrawingContext,
    area: Area,
    under: Color,
    t: f32,
    hover: Color,
) -> AureaResult<()> {
    if t <= 0.0 {
        return Ok(());
    }
    draw::round(ctx, area, RADIUS, draw::mix(under, hover, t))
}

pub const TOOLBAR: f32 = 44.0;
const BUTTON: f32 = 32.0;
/// Pitch of the tab rows; each row is two pixels shorter.
pub const ROW: f32 = 36.0;
const NEW_TAB_TOP: f32 = 48.0;
const ROWS_TOP: f32 = 84.0;
const CLOSE: f32 = 24.0;
/// Where a row's text starts, after its icon.
const TEXT_LEFT: f32 = 32.0;
/// Where a row's text starts when site icons are off.
const TEXT_LEFT_NO_ICON: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    Back,
    /// The zoom indicator: a click resets the page's zoom.
    Zoom,
    Forward,
    Reload,
    Omnibox,
    NewTab,
    Tab(TabId),
    CloseTab(TabId),
    /// The workspace switcher: lists workspaces, profiles, and workspace tools.
    Profile,
    /// The one-line layout's downloads button: a list of the downloads.
    Downloads,
    /// The Reload button on the bar of a page stopped for memory.
    MemoryReload,
    Download(u64),
    /// A remembered page on the new tab page, by its place in the grid.
    Tile(usize),
    /// The buttons of an error page.
    ErrorReload,
    ErrorBack,
    ErrorDetails,
    /// The main menu button.
    Menu,
    /// The button that collapses the sidebar.
    Sidebar,
    /// A site cell of the dock, by its place in the sites.
    Site(usize),
    /// A page card in an open site's panel.
    SitePage(TabId),
    /// The console panel's Clear and close buttons.
    ConsoleClear,
    ConsoleClose,
    /// The notice's close cross.
    NoticeClose,
}

pub struct Layout {
    pub sidebar: Area,
    pub new_tab: Area,
    pub back: Area,
    pub forward: Area,
    pub reload: Area,
    pub omnibox: Area,
    /// The main menu button, at the right end of the toolbar.
    pub menu: Area,
    /// The page as a card: inset from the sidebar and the window's edges.
    pub page: Area,
    /// The console panel, when open: under the page, clear of the other chrome.
    pub console: Option<Area>,
    /// The memory notice, when the page was stopped for memory.
    pub notice: Option<Area>,
    /// The page's room left by the notice and the console: panels and the find bar go here.
    pub room: Area,
}

/// The widest the title button gets.
const TITLE_MAX: f32 = 440.0;

pub fn layout((w, h): (f32, f32), shown: Shown, sb: f32) -> Layout {
    if let Some((frame, controls)) = super::dock::controls((w, h)) {
        return dock_layout(h, frame, &controls);
    }
    let content_x = sb;
    let top = (TOOLBAR - BUTTON) / 2.0;
    let button = |i: f32| Area::new(content_x + 8.0 + i * (BUTTON + 4.0), top, BUTTON, BUTTON);
    let omnibox_x = content_x + 8.0 + 3.0 * (BUTTON + 4.0) + 6.0;
    // The title is centred over the page, as far as the buttons on either side allow.
    let left = omnibox_x;
    let right = w - CARD_GAP - CAPTIONS - BUTTON - 6.0;
    let mid = (content_x + w - CAPTIONS) / 2.0;
    let half = (mid - left).min(right - mid).clamp(0.0, TITLE_MAX / 2.0);
    let title = if half * 2.0 < TITLE_CENTRED_MIN {
        // Too narrow to centre: it takes all the room between the buttons.
        Area::new(left, top, (right - left).clamp(0.0, TITLE_MAX), BUTTON)
    } else {
        Area::new(mid - half, top, half * 2.0, BUTTON)
    };
    let full = Area::new(content_x, TOOLBAR, (w - content_x).max(0.0), (h - TOOLBAR).max(0.0));
    let cards = super::dock::cards_in(full, shown);
    Layout {
        sidebar: Area::new(0.0, 0.0, sb, h),
        new_tab: Area::new(8.0, NEW_TAB_TOP, sb - 16.0, ROW - 4.0),
        back: button(0.0),
        forward: button(1.0),
        reload: button(2.0),
        omnibox: title,
        menu: Area::new(w - CARD_GAP - CAPTIONS - BUTTON, top, BUTTON, BUTTON),
        page: cards.page,
        console: cards.console,
        notice: cards.notice,
        room: cards.room,
    }
}

/// The layout while the dock shows: its page and the controls the toolbar would have.
fn dock_layout(h: f32, frame: super::dock::Frame, controls: &[(super::dock::Control, Area)]) -> Layout {
    use super::dock::Control;
    let find = |c: Control| controls.iter().find(|(k, _)| *k == c).map_or(Area::new(0.0, 0.0, 0.0, 0.0), |(_, a)| *a);
    Layout {
        sidebar: Area::new(0.0, 0.0, 0.0, h),
        new_tab: find(Control::Plus),
        back: find(Control::Back),
        forward: find(Control::Forward),
        reload: find(Control::Reload),
        omnibox: find(Control::Address),
        menu: find(Control::Menu),
        page: frame.page,
        console: frame.console,
        notice: frame.notice,
        room: frame.room,
    }
}

/// Below this width the title no longer keeps to the middle of the page.
const TITLE_CENTRED_MIN: f32 = 280.0;
/// The host shows as long as this much of the title still fits.
const TITLE_READABLE: f32 = 140.0;

/// Tab row `index` as it sits when the list is scrolled down by `scroll`.
pub fn row(index: usize, scroll: f32, sb: f32) -> Area {
    Area::new(
        8.0,
        ROWS_TOP + index as f32 * ROW - scroll,
        sb - 16.0,
        ROW - 4.0,
    )
}

/// How many downloads the foot of the sidebar lists; older ones drop off.
const DOWNLOAD_ROWS: usize = 3;
const DOWNLOADS_HEADER: f32 = 24.0;

/// The download rows, newest at the top, for a window `height` tall.
fn download_rows(height: f32, downloads: &[Download], sb: f32) -> impl Iterator<Item = (Area, &Download)> {
    let shown = downloads.len().min(DOWNLOAD_ROWS);
    downloads.iter().take(shown).enumerate().map(move |(i, d)| {
        let y = height - 8.0 - (shown - i) as f32 * ROW;
        (Area::new(8.0, y, sb - 16.0, ROW - 4.0), d)
    })
}

/// Where the downloads section starts; tabs stop above it.
fn downloads_top(height: f32, downloads: &[Download]) -> f32 {
    match downloads.len().min(DOWNLOAD_ROWS) {
        0 => height,
        shown => height - 8.0 - shown as f32 * ROW - DOWNLOADS_HEADER,
    }
}

/// The area the tab rows are clipped to and scroll within.
pub fn tab_list(height: f32, downloads: &[Download], sb: f32) -> Area {
    if is_collapsed(sb) {
        // The rail's foot cells are not part of the list.
        return Area::new(0.0, ROWS_TOP, sb, (height - 2.0 * RAIL_CELL - ROWS_TOP).max(0.0));
    }
    let end = if downloads.is_empty() {
        height
    } else {
        downloads_top(height, downloads) - 8.0
    };
    Area::new(0.0, ROWS_TOP, sb, (end - ROWS_TOP).max(0.0))
}

/// How far the tab list can scroll for `count` tabs in a window `height` tall.
pub fn max_tab_scroll(height: f32, downloads: &[Download], count: usize, sb: f32) -> f32 {
    let content = count as f32 * ROW - 4.0;
    (content - tab_list(height, downloads, sb).h).max(0.0)
}

/// Whether the sidebar only shows its icons.
pub fn is_collapsed(sb: f32) -> bool {
    sb <= COLLAPSED + 0.5
}

/// The button that collapses and opens the sidebar: top right, or centred when collapsed.
pub fn sidebar_toggle(sb: f32) -> Area {
    if is_collapsed(sb) {
        Area::new((sb - 24.0) / 2.0, (TOOLBAR - 24.0) / 2.0, 24.0, 24.0)
    } else {
        Area::new(sb - 32.0, (TOOLBAR - 24.0) / 2.0, 24.0, 24.0)
    }
}

/// The rail's foot: one 40 px cell for the workspace, one for the downloads, at the bottom.
const RAIL_CELL: f32 = 40.0;

/// The workspace and profile button: at the top of the sidebar, or in the rail's
/// foot cell (`height` is the window's height).
pub fn profile_area(sb: f32, height: f32) -> Area {
    if is_collapsed(sb) {
        Area::new(8.0, height - 2.0 * RAIL_CELL + 4.0, (sb - 16.0).max(0.0), 32.0)
    } else {
        Area::new(8.0, (TOOLBAR - 32.0) / 2.0, (sb - 44.0).max(0.0), 32.0)
    }
}

/// The rail's downloads button, in the foot cell under the workspace.
pub fn rail_downloads(sb: f32, height: f32) -> Area {
    Area::new(8.0, height - RAIL_CELL + 4.0, (sb - 16.0).max(0.0), 32.0)
}

/// What a workspace is called: its name, or "Workspace n".
pub fn workspace_label(shell: &Shell, workspace: &WorkspaceSnapshot, index: usize) -> String {
    if workspace.name.is_empty() {
        shell
            .lang
            .text(Text::WorkspaceNumber)
            .replace("{}", &(index + 1).to_string())
    } else {
        workspace.name.clone()
    }
}

fn close_button(row: Area) -> Area {
    Area::new(
        row.right() - CLOSE - 4.0,
        row.y + (row.h - CLOSE) / 2.0,
        CLOSE,
        CLOSE,
    )
}

/// The visible controls from the last frame, reused for pointer motion.
#[derive(Default)]
pub struct Hits {
    regions: Vec<(Area, Hit)>,
}

impl Hits {
    pub(super) fn new(size: (f32, f32), snapshot: &Snapshot, downloads: &[Download], zoom: f32, tab_scroll: f32, sb: f32, open_site: Option<&str>, shown: Shown) -> Self {
        let l = layout(size, shown, sb);
        // The cards come first: what they cover is not reachable below them.
        let mut regions: Vec<(Area, Hit)> = Vec::new();
        if let Some(notice) = l.notice {
            regions.push((super::dock::notice_reload(notice), Hit::MemoryReload));
            regions.push((super::dock::notice_close(notice), Hit::NoticeClose));
        }
        if let Some(console) = l.console {
            let parts = super::dock::console_parts(console);
            regions.push((parts.clear, Hit::ConsoleClear));
            regions.push((parts.close, Hit::ConsoleClose));
        }
        if super::dock::active() {
            use super::dock::Control;
            let controls = super::dock::controls(size).map_or_else(Vec::new, |(_, c)| c);
            if let Some(open) = super::dock_view::pages(size, snapshot, open_site) {
                for (id, card, close) in open.cards {
                    regions.push((close, Hit::CloseTab(id)));
                    regions.push((card, Hit::SitePage(id)));
                }
            }
            regions.extend(controls.into_iter().filter_map(|(control, area)| {
                let hit = match control {
                    Control::Back => Hit::Back,
                    Control::Forward => Hit::Forward,
                    Control::Reload => Hit::Reload,
                    Control::Address => Hit::Omnibox,
                    Control::Menu => Hit::Menu,
                    Control::Downloads => Hit::Downloads,
                    Control::Plus => Hit::NewTab,
                    Control::Site(i) => Hit::Site(i),
                    Control::Sites => return None,
                };
                Some((area, hit))
            }));
            return Self { regions };
        }
        if super::line::active(sb) {
            regions.extend([(l.back, Hit::Back), (l.forward, Hit::Forward), (l.reload, Hit::Reload), (l.menu, Hit::Menu)]);
            regions.extend(super::line::hits(size, snapshot, tab_scroll, zoom != 1.0, !downloads.is_empty()));
            return Self { regions };
        }
        regions.extend([
            (l.back, Hit::Back),
            (l.forward, Hit::Forward),
            (l.reload, Hit::Reload),
            (l.omnibox, Hit::Omnibox),
            (l.menu, Hit::Menu),
            (l.new_tab, Hit::NewTab),
            (sidebar_toggle(sb), Hit::Sidebar),
        ]);
        let collapsed = is_collapsed(sb);
        regions.push((profile_area(sb, size.1), Hit::Profile));
        if collapsed && !downloads.is_empty() {
            regions.push((rail_downloads(sb, size.1), Hit::Downloads));
        }
        for (area, download) in download_rows(size.1, downloads, sb).filter(|_| !collapsed) {
            regions.push((area, Hit::Download(download.id)));
        }
        if zoom != 1.0 {
            regions.insert(0, (zoom_area(&l), Hit::Zoom));
        }
        let list = tab_list(size.1, downloads, sb);
        for (i, tab) in snapshot.tabs.iter().enumerate() {
            // Only the part of a row inside the list can be pointed at.
            let full = row(i, tab_scroll, sb);
            let visible = full.clipped(list);
            if visible.h <= 0.0 {
                continue;
            }
            if !collapsed {
                regions.push((close_button(full).clipped(list), Hit::CloseTab(tab.id)));
            }
            regions.push((visible, Hit::Tab(tab.id)));
        }
        Self { regions }
    }

    pub fn at(&self, point: (f32, f32)) -> Option<Hit> {
        self.regions
            .iter()
            .find(|(area, _)| area.contains(point))
            .map(|(_, hit)| *hit)
    }
}

pub fn hit_test(
    size: (f32, f32),
    snapshot: &Snapshot,
    downloads: &[Download],
    zoom: f32,
    tab_scroll: f32,
    sb: f32,
    open_site: Option<&str>,
    shown: Shown,
    point: (f32, f32),
) -> Option<Hit> {
    Hits::new(size, snapshot, downloads, zoom, tab_scroll, sb, open_site, shown).at(point)
}

/// The zoom indicator at the right end of the address field.
fn zoom_area(l: &Layout) -> Area {
    Area::new(l.omnibox.right() - 64.0, l.omnibox.y + 4.0, 56.0, (l.omnibox.h - 8.0).max(0.0))
}

/// Moves the tab list so the selected row is on screen, when the selection has changed.
fn reveal(shell: &mut Shell, snapshot: &Snapshot, list: Area) {
    if shell.revealed == snapshot.selected {
        return;
    }
    shell.revealed = snapshot.selected;
    let Some(index) = snapshot
        .selected
        .and_then(|id| snapshot.tabs.iter().position(|t| t.id == id))
    else {
        return;
    };
    let top = index as f32 * ROW;
    let bottom = top + ROW - 4.0;
    if top < shell.tab_scroll {
        shell.tab_scroll = top;
    } else if bottom > shell.tab_scroll + list.h {
        shell.tab_scroll = bottom - list.h;
    }
}

pub fn draw(ctx: &mut dyn DrawingContext, shell: &mut Shell) -> AureaResult<()> {
    shell.anim.frame();
    let size = (ctx.width() as f32, ctx.height() as f32);
    shell.size = size;
    let sb = shell.sidebar_w();
    let theme = shell.theme();
    let snapshot = shell.controller.snapshot();
    shell.sync_dock(&snapshot);
    let shown = shell.shown_of(&snapshot);
    let l = layout(size, shown, sb);
    shell.sync_viewport(l.page);
    track_tabs(shell, &snapshot);
    shell.images.retain(&snapshot.tabs);
    let family = shell.lang.font_family();
    let ui = Font::new(family, 13.0);
    let zoom = shell.zoom_of(snapshot.selected_tab().map(|t| t.id));
    let dock = super::dock::active();
    let floating = super::dock::state().is_some_and(|st| st.settings.bar_style == BarStyle::Floating || st.settings.sites_style == BarStyle::Floating);
    let one_line = super::line::active(sb);
    if one_line {
        // Along the line, the scroll follows the selection only when the selection changes.
        if shell.revealed != snapshot.selected {
            shell.revealed = snapshot.selected;
            let selected = snapshot.selected.and_then(|id| snapshot.tabs.iter().position(|t| t.id == id));
            shell.tab_scroll = super::line::reveal(size, snapshot.tabs.len(), selected, shell.tab_scroll);
        }
    } else {
        let list = tab_list(size.1, shell.downloads.items(), sb);
        reveal(shell, &snapshot, list);
    }
    shell.tab_scroll = shell.tab_scroll.clamp(0.0, shell.max_tab_scroll_now(snapshot.tabs.len()));
    shell.hits = Hits::new(size, &snapshot, shell.downloads.items(), zoom, shell.tab_scroll, sb, shell.open_site.as_deref(), shown);
    let hovered = shell.hits.at(shell.mouse);

    draw::fill(ctx, Area::new(0.0, 0.0, size.0, size.1), theme.surface)?;
    if dock {
        // The dock is drawn after the page: a floating bar covers the page.
    } else if one_line {
        super::line::draw(ctx, size, &snapshot, shell, hovered, &ui, &theme)?;
    } else {
        sidebar(ctx, &l, &snapshot, shell, hovered, &ui, &theme)?;
    }
    if !dock {
        toolbar(ctx, &l, &snapshot, shell, hovered, &ui, &theme)?;
    }
    if let Some(caret) = rename_field(ctx, shell, &ui, &theme)? {
        shell.ime_area = Some(caret);
    }
    page(ctx, l.page, &snapshot, shell, &theme)?;
    // The notice fades in whenever it appears, and out of sight when it goes.
    let fade = shell.anim.to(Anim::Notice, if l.notice.is_some() { 1.0 } else { 0.0 });
    if let Some(card) = l.notice {
        let reload = shell.anim.to(Anim::Hover(Hit::MemoryReload), if hovered == Some(Hit::MemoryReload) { 1.0 } else { 0.0 });
        let close = shell.anim.to(Anim::Hover(Hit::NoticeClose), if hovered == Some(Hit::NoticeClose) { 1.0 } else { 0.0 });
        notice(ctx, card, shell, fade, (reload, close), &theme)?;
    }
    if snapshot.selected_tab().is_some_and(|t| t.state == LoadState::Internal)
        && let Some(caret) = new_tab_content(ctx, &l, &snapshot, shell, &ui, &theme)?
    {
        shell.ime_area = Some(caret);
    }
    // The dock comes after the page and its new tab content, so nothing they draw shows over it.
    if dock {
        super::dock_view::draw(ctx, size, shell, &snapshot, hovered, &ui, &theme)?;
    }
    if !one_line && !dock {
        zoom_indicator(ctx, &l, shell, hovered, &ui, &theme)?;
    }
    // A focused page field places the input method's candidate window beside it.
    #[cfg(feature = "celeris")]
    if shell.page_focus
        && !shell.editing
        && shell.rename.is_none()
        && let Some(tab) = shell.selected()
        && let Some([x, y, w, h]) = shell.surfaces.as_ref().and_then(|s| s.caret(tab))
    {
        let scroll = shell.scroll_of(tab);
        shell.ime_area = Some(Rect::new(l.page.x + x, l.page.y + y - scroll, w, h));
    }
    find_bar(ctx, &l, &snapshot, shell, &ui, &theme)?;
    loading_bar(ctx, l.page, &snapshot, shell, &theme)?;
    if let Some(area) = l.console {
        console(ctx, area, &snapshot, shell, floating, hovered, &ui, &theme)?;
    }
    if let Some(caret) = suggestions(ctx, &l, &snapshot, shell, &ui, &theme)? {
        shell.ime_area = Some(caret);
    }
    tooltip(ctx, &l, &snapshot, shell, hovered, size, &ui, &theme)?;
    let caption = caption_shown(shell);
    caption_bar(ctx, shell, &theme, caption)?;
    // Keyboard focus: an accent ring. The omnibox shows its own while typing.
    if let Some(hit) = shell.focus.filter(|h| !(*h == Hit::Omnibox && shell.editing)) {
        let tiles = shell.history.most_visited(snapshot.profile, 8).len();
        if let Some(area) = focus_area(hit, &snapshot, size, shown, sb, shell.tab_scroll, shell.downloads.items(), tiles) {
            draw::round_outline(ctx, area, RADIUS, FOCUS_RING, theme.accent)?;
        }
    }
    if shell.settings_open {
        let hot = super::settings::item_at(size, shell.mouse, shell.settings_scroll);
        super::settings::draw(ctx, size, shell, hot, &ui, &theme)?;
    }
    if let Some(window) = &shell.window {
        // The native maximize area (snap layouts, and its "Maximize" tooltip) is only the drawn
        // maximize button, and none while the buttons are faded out or absent.
        let area = if caption > 0.0 { caption_buttons(size).get(1).map(|(_, a)| a.rect()) } else { None };
        window.set_maximize_area(area)?;
    }
    if shell.menu.is_some() {
        let t = shell.anim.to(Anim::Menu, 1.0);
        if let Some(menu) = &shell.menu {
            menu.draw(ctx, size, shell.mouse, &ui, t, &theme)?;
        }
    }
    Ok(())
}

/// Size of one of the window's own caption buttons, drawn over the top right
/// corner when the title bar is merged with the toolbar (Windows).
pub const CAPTION_W: f32 = 46.0;
pub const CAPTION_H: f32 = TOOLBAR;
/// Width the caption buttons take from the toolbar's right side.
pub const CAPTIONS: f32 = if cfg!(windows) { 3.0 * CAPTION_W } else { 0.0 };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caption {
    Minimize,
    Maximize,
    Close,
}

/// The caption buttons of a window of `size`, left to right: in the island of a floating
/// dock, else in the band at the top right.
pub fn caption_buttons(size: (f32, f32)) -> Vec<(Caption, Area)> {
    if CAPTIONS == 0.0 {
        return Vec::new();
    }
    let island = super::dock::controls(size).map(|(f, _)| f.caption).filter(|a| a.w > 0.0 && super::dock::floating_island());
    let (x, y, h) = match island {
        Some(a) => (a.x, a.y, a.h),
        None => (size.0 - CAPTIONS, 0.0, CAPTION_H),
    };
    [Caption::Minimize, Caption::Maximize, Caption::Close]
        .into_iter()
        .enumerate()
        .map(|(i, c)| (c, Area::new(x + i as f32 * CAPTION_W, y, CAPTION_W, h)))
        .collect()
}

/// How far the caption buttons have faded in, 0 hidden to 1 shown. They fade in over
/// `DURATION` while the pointer is in the corner beside them and out once it leaves;
/// the timer runs only during the fade, so an idle window keeps no frames busy.
pub(super) fn caption_shown(shell: &mut Shell) -> f32 {
    let buttons = caption_buttons(shell.size);
    let near = match (buttons.first(), buttons.last()) {
        (Some((_, first)), Some((_, last))) => {
            let zone = Area::new(first.x - CAPTION_NEAR_X, 0.0, last.right() - first.x + CAPTION_NEAR_X, first.bottom() + CAPTION_NEAR_Y);
            zone.contains(shell.mouse)
        }
        _ => false,
    };
    shell.anim.to(Anim::Caption, if near { 1.0 } else { 0.0 })
}

/// How far left of and below the caption buttons the pointer still reveals them.
const CAPTION_NEAR_X: f32 = 96.0;
const CAPTION_NEAR_Y: f32 = 24.0;

/// The caption button under `point`, if any.
pub fn caption_at(size: (f32, f32), point: (f32, f32)) -> Option<Caption> {
    caption_buttons(size).into_iter().find(|(_, a)| a.contains(point)).map(|(c, _)| c)
}

/// The window's caption buttons: a hover fill (red for close) and their icons.
fn caption_bar(ctx: &mut dyn DrawingContext, shell: &Shell, theme: &Theme, shown: f32) -> AureaResult<()> {
    let maximized = shell.window.as_ref().is_some_and(|w| w.is_maximized());
    // A blended window band takes the page colour; the island of a floating dock keeps the theme.
    let blend = super::dock_view::blended(shell, shell.size).filter(|_| !super::dock::floating_island());
    let buttons = caption_buttons(shell.size);
    let theme = &match blend {
        Some(colour) => {
            let band = super::dock_view::blend_theme(theme, colour);
            if let (Some((_, first)), Some((_, last))) = (buttons.first(), buttons.last()) {
                let corner = first.union(*last);
                match super::dock::top_strip(shell.size) {
                    // The strip along the top goes on behind the buttons.
                    Some(h) => draw::fill(ctx, Area::new(corner.x, 0.0, corner.w, h.max(corner.h)), band.surface)?,
                    // Over the page the band comes and goes with its buttons.
                    None if shown > 0.0 => draw::fill(ctx, corner, draw::tint(band.surface, (255.0 * shown).round() as u8))?,
                    None => {}
                }
            }
            band
        }
        None => *theme,
    };
    for (caption, a) in buttons {
        if shown <= 0.0 {
            break;
        }
        let hot = a.contains(shell.mouse);
        let (fill, ink) = match caption {
            Caption::Close if hot => (Color::rgb(196, 43, 28), Color::rgb(255, 255, 255)),
            _ if hot => (theme.hover, theme.text),
            _ => (theme.surface, theme.dim),
        };
        // Fill and ink fade from the surface behind them.
        let ink = draw::mix(theme.surface, ink, shown);
        if hot {
            draw::fill(ctx, a, draw::mix(theme.surface, fill, shown))?;
        }
        let icon = match caption {
            Caption::Minimize => Icon::Minimize,
            Caption::Maximize if maximized => Icon::Restore,
            Caption::Maximize => Icon::Maximize,
            Caption::Close => Icon::Close,
        };
        let glyph = Area::new(a.x + (CAPTION_W - icons::SIZE) / 2.0, a.y + (a.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE);
        icons::draw(ctx, glyph, icon, ink)?;
    }
    Ok(())
}

/// How long the pointer rests on an icon button before its tooltip shows.
const TIP_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

/// The tooltip of an icon button and its shortcut (empty when it has none).
fn tip_of(hit: Hit, loading: bool) -> Option<(Text, &'static str)> {
    Some(match hit {
        Hit::Back => (Text::TipBack, "Alt+Left"),
        Hit::Forward => (Text::TipForward, "Alt+Right"),
        Hit::Reload if loading => (Text::TipStop, ""),
        Hit::Reload => (Text::TipReload, "Ctrl+R"),
        Hit::NewTab => (Text::TipNewTab, "Ctrl+T"),
        Hit::Profile => (Text::TipProfile, ""),
        Hit::Sidebar => (Text::TipSidebar, "Ctrl+B"),
        Hit::Menu => (Text::TipMenu, ""),
        Hit::Downloads => (Text::Downloads, ""),
        _ => return None,
    })
}

/// A small label under an icon button, once the pointer has rested there for
/// `TIP_DELAY`. Waiting frames are kept busy so the tooltip appears on time.
fn tooltip(
    ctx: &mut dyn DrawingContext,
    l: &Layout,
    snapshot: &Snapshot,
    shell: &mut Shell,
    hovered: Option<Hit>,
    size: (f32, f32),
    ui: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    let sb = shell.sidebar_w();
    let loading = snapshot.selected_tab().is_some_and(|t| t.state == LoadState::Loading);
    let Some(hit) = hovered.filter(|&h| tip_of(h, loading).is_some()) else {
        shell.tip = None;
        return Ok(());
    };
    let since = match shell.tip {
        Some((shown, at)) if shown == hit => at,
        _ => {
            let now = std::time::Instant::now();
            shell.tip = Some((hit, now));
            now
        }
    };
    if since.elapsed() < TIP_DELAY {
        shell.anim.keep_busy();
        return Ok(());
    }
    if shell.menu.is_some() {
        return Ok(());
    }
    let Some((text, shortcut)) = tip_of(hit, loading) else { return Ok(()) };
    let anchor = match hit {
        Hit::Back => l.back,
        Hit::Forward => l.forward,
        Hit::Reload => l.reload,
        Hit::NewTab if super::line::active(shell.sidebar_w()) => super::line::new_tab_area(shell.size),
        Hit::NewTab => l.new_tab,
        Hit::Downloads => super::line::downloads_area(shell.size),
        Hit::MemoryReload => l.notice.map_or(l.page, super::dock::notice_reload),
        Hit::Sidebar => sidebar_toggle(shell.sidebar_w()),
        Hit::Menu => l.menu,
        _ => profile_area(sb, size.1),
    };
    let label = shell.lang.text(text);
    let label_w = ctx.measure_text(label, ui)?.width;
    let (gap, key_w) = if shortcut.is_empty() {
        (0.0, 0.0)
    } else {
        (16.0, ctx.measure_text(shortcut, ui)?.width)
    };
    let width = label_w + gap + key_w + 20.0;
    let height = 26.0;
    let x = (anchor.x + anchor.w / 2.0 - width / 2.0).clamp(4.0, (size.0 - width - 4.0).max(4.0));
    let y = anchor.bottom() + 6.0;
    let area = Area::new(x, y, width, height);
    draw::shadow(ctx, area, RADIUS, theme.shadow)?;
    draw::round(ctx, area, RADIUS, theme.raised)?;
    draw::round_outline(ctx, area, RADIUS, 1.0, theme.border)?;
    draw::label(ctx, label, Area::new(x + 10.0, y, label_w + 1.0, height), ui, theme.text)?;
    if !shortcut.is_empty() {
        let key_x = x + width - 10.0 - key_w;
        draw::text(ctx, shortcut, key_x, y + (height - ui.size) / 2.0, ui, theme.faint)?;
    }
    Ok(())
}

/// Height of one suggestion row.
pub const SUGGEST_ROW: f32 = 40.0;
/// The panel's width over the page, its field's height, and the space around both.
pub const PANEL_W: f32 = 640.0;
const PANEL_FIELD: f32 = 36.0;
const PANEL_PAD: f32 = 8.0;

/// Where the panel's rows start, from its top edge.
fn panel_rows_top(new_tab: bool) -> f32 {
    if new_tab { PANEL_PAD } else { PANEL_PAD * 2.0 + PANEL_FIELD }
}

/// The panel: over the page under the title, or under the large field on a new
/// tab (where the field itself is the input). It shows `rows` rows.
pub fn panel(l: &Layout, new_tab: bool, rows: usize) -> Area {
    let list = rows as f32 * SUGGEST_ROW;
    if new_tab {
        let field = new_tab_field(l.page);
        let h = if rows == 0 { 0.0 } else { list + 2.0 * PANEL_PAD };
        return Area::new(field.x, field.bottom() + PANEL_PAD, field.w, h);
    }
    let w = (l.page.w - 24.0).clamp(0.0, PANEL_W);
    let x = l.page.x + (l.page.w - w) / 2.0;
    Area::new(x, TOOLBAR + PANEL_PAD, w, panel_rows_top(false) + list + PANEL_PAD)
}

/// Whether the pointer is on the panel, field included.
pub fn panel_contains(l: &Layout, new_tab: bool, rows: usize, point: (f32, f32)) -> bool {
    panel(l, new_tab, rows).contains(point)
}

/// The row under `point`, if the panel of `rows` rows is there.
pub fn suggestion_at(l: &Layout, new_tab: bool, rows: usize, point: (f32, f32)) -> Option<usize> {
    let area = panel(l, new_tab, rows);
    if rows == 0 || !area.contains(point) {
        return None;
    }
    let index = ((point.1 - area.y - panel_rows_top(new_tab)) / SUGGEST_ROW).floor();
    (index >= 0.0 && (index as usize) < rows).then_some(index as usize)
}

/// The panel: the address field (typed text, with its caret) and the rows
/// below it. Returns the caret's place for the input method, when the field is shown.
fn suggestions(
    ctx: &mut dyn DrawingContext,
    l: &Layout,
    snapshot: &Snapshot,
    shell: &mut Shell,
    ui: &Font,
    theme: &Theme,
) -> AureaResult<Option<Rect>> {
    if !shell.editing {
        shell.anim.set(Anim::Popup, 0.0);
        return Ok(None);
    }
    let new_tab = snapshot.selected_tab().is_some_and(|t| t.state == LoadState::Internal);
    let rows = shell.suggestion_rows();
    if new_tab && rows.is_empty() {
        return Ok(None);
    }
    // The panel fades in and drops into place, like the menus.
    let shown = shell.anim.to(Anim::Popup, 1.0);
    let rest = panel(l, new_tab, rows.len());
    let area = Area::new(rest.x, rest.y - (1.0 - shown) * 6.0, rest.w, rest.h);
    draw::shadow(ctx, area, POPUP_RADIUS, theme.shadow)?;
    draw::round(ctx, area, POPUP_RADIUS, draw::mix(theme.surface, theme.raised, shown))?;
    draw::round_outline(ctx, area, POPUP_RADIUS, 1.0, theme.border)?;

    let mut caret = None;
    if !new_tab {
        // The field has no frame of its own: a search icon, the text, and a hairline under it.
        let field = Area::new(area.x + PANEL_PAD, area.y + PANEL_PAD, area.w - 2.0 * PANEL_PAD, PANEL_FIELD);
        let glyph = Area::new(field.x + 8.0, field.y + (field.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE);
        icons::draw(ctx, glyph, Icon::Search, theme.dim)?;
        draw::fill(ctx, Area::new(field.x, field.bottom(), field.w, 1.0), theme.border)?;
        let inner = Area::new(field.x + 32.0, field.y, field.w - 40.0, field.h);
        let hint = shell.lang.text(Text::OmniboxPlaceholder);
        caret = Some(text_field(ctx, field, inner, &mut shell.omnibox, hint, ui, theme)?);
    }

    let query = shell.omnibox.text.trim().to_string();
    let bold = Font::new(shell.lang.font_family(), 13.0).weight(FontWeight::Bold);
    let top = area.y + panel_rows_top(new_tab);
    for (i, row) in rows.iter().enumerate() {
        let r = Area::new(area.x + PANEL_PAD / 2.0, top + i as f32 * SUGGEST_ROW, area.w - PANEL_PAD, SUGGEST_ROW);
        if shell.suggest_highlight.unwrap_or(0) == i || r.contains(shell.mouse) {
            draw::round(ctx, r, RADIUS, theme.hover)?;
        }
        let icon = Area::new(r.x + 10.0, r.y + (r.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE);
        suggestion_icon(ctx, icon, row, snapshot, shell, theme)?;
        let kind = match row.pick {
            Pick::Tab(_) => shell.lang.text(Text::SuggestTab),
            Pick::Visit(_) => shell.lang.text(Text::KindHistory),
            Pick::Command(_) => shell.lang.text(Text::KindCommand),
            Pick::Search => shell.lang.text(Text::SuggestSearch),
        };
        let kind_w = ctx.measure_text(kind, ui)?.width;
        let text = Area::new(r.x + 40.0, r.y, r.w - 40.0 - kind_w - 24.0, r.h);
        emphasised(ctx, &row.title, &query, text, ui, &bold, theme)?;
        let y = r.y + (r.h - ui.size) / 2.0;
        draw::text(ctx, kind, r.right() - 12.0 - kind_w, y, ui, theme.faint)?;
    }
    Ok(caret)
}

/// A suggestion's icon: the open tab's site icon, a remembered page's icon or
/// letter, or a magnifier for the search row.
fn suggestion_icon(
    ctx: &mut dyn DrawingContext,
    a: Area,
    row: &Row,
    snapshot: &Snapshot,
    shell: &mut Shell,
    theme: &Theme,
) -> AureaResult<()> {
    match &row.pick {
        Pick::Tab(id) => match snapshot.tabs.iter().find(|t| t.id == *id) {
            Some(tab) => site_icon(ctx, a, tab, snapshot.profile, shell, theme),
            None => Ok(()),
        },
        Pick::Visit(url) => {
            if let Some(icon) = shell.icons.get(snapshot.profile, url).cloned() {
                let image = aurea::render::Image::new((icon.width, icon.height), icon.rgba.to_vec());
                return draw_icon(ctx, a, &icon, &image, theme);
            }
            match host_of(url) {
                Some(host) => {
                    let font = Font::new(shell.lang.font_family(), 10.0).weight(FontWeight::Bold);
                    letter_tile(ctx, a, host, &font, theme)
                }
                None => icons::draw(ctx, a, Icon::Globe, theme.dim),
            }
        }
        Pick::Command(_) => icons::draw(ctx, a, Icon::Menu, theme.dim),
        Pick::Search => icons::draw(ctx, a, Icon::Search, theme.dim),
    }
}

/// `text` with the first match of `query` in bold. Falls back to plain text
/// when the emphasised text does not fit `area`.
fn emphasised(
    ctx: &mut dyn DrawingContext,
    text: &str,
    query: &str,
    area: Area,
    ui: &Font,
    bold: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    let span = suggest::matched_span(text, query);
    let (Some((start, end)), true) = (span, area.w > 0.0) else {
        return draw::label(ctx, text, area, ui, theme.text);
    };
    let (pre, mid, post) = (&text[..start], &text[start..end], &text[end..]);
    let w_pre = ctx.measure_text(pre, ui)?.width;
    let w_mid = ctx.measure_text(mid, bold)?.width;
    let w_post = ctx.measure_text(post, ui)?.width;
    if w_pre + w_mid + w_post > area.w {
        return draw::label(ctx, text, area, ui, theme.text);
    }
    let y = area.y + (area.h - ui.size) / 2.0;
    draw::text(ctx, pre, area.x, y, ui, theme.text)?;
    draw::text(ctx, mid, area.x + w_pre, y, bold, theme.text)?;
    draw::text(ctx, post, area.x + w_pre + w_mid, y, ui, theme.text)
}

fn sidebar(
    ctx: &mut dyn DrawingContext,
    l: &Layout,
    snapshot: &Snapshot,
    shell: &mut Shell,
    hovered: Option<Hit>,
    ui: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    let sb = shell.sidebar_w();
    let collapsed = is_collapsed(sb);
    let toggle = sidebar_toggle(sb);
    let t = hover(shell, Hit::Sidebar, hovered);
    highlight(ctx, toggle, theme.surface, t, theme)?;
    icons::draw(ctx, toggle, Icon::Sidebar, theme.dim)?;

    let profile = profile_area(sb, l.sidebar.h);
    let t = hover(shell, Hit::Profile, hovered);
    highlight(ctx, profile, theme.surface, t, theme)?;
    let workspaces = snapshot.workspaces.len();
    if collapsed {
        // The rail shows the current workspace's initial.
        let name = shell.workspace_name(snapshot);
        let initial: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
        draw::centred(ctx, &initial, profile, ui, theme.text)?;
    } else {
        // Profile dots show only when there is more than one profile to tell apart.
        let several = shell.registry.borrow().profiles().len() > 1;
        let dot = Area::new(profile.x + 8.0, profile.y + profile.h / 2.0 - 4.0, 8.0, 8.0);
        if several {
            draw::round(ctx, dot, 4.0, draw::profile_color(theme, snapshot.profile))?;
        }
        // With several workspaces the button names the workspace; otherwise the profile.
        let name = if workspaces > 1 { shell.workspace_name(snapshot) } else { shell.profile_label() };
        // With one profile its dot is gone, so the name starts on the icons column.
        let lead = if several { 24.0 } else { 16.0 };
        let label = Area::new(profile.x + lead, profile.y, profile.w - lead - 24.0, profile.h);
        draw::label(ctx, &name, label, ui, theme.text)?;
        let caret = Area::new(profile.right() - 24.0, profile.y, 16.0, profile.h);
        icons::draw(ctx, caret, Icon::ChevronDown, theme.dim)?;
    }

    let t = hover(shell, Hit::NewTab, hovered);
    highlight(ctx, l.new_tab, theme.surface, t, theme)?;
    let quiet = draw::mix(theme.dim, theme.text, t);
    if collapsed {
        let plus = Area::new(l.new_tab.x + (l.new_tab.w - icons::SIZE) / 2.0, l.new_tab.y, icons::SIZE, l.new_tab.h);
        icons::draw(ctx, plus, Icon::Plus, quiet)?;
    } else {
        let plus = Area::new(l.new_tab.x + 8.0, l.new_tab.y, icons::SIZE, l.new_tab.h);
        icons::draw(ctx, plus, Icon::Plus, quiet)?;
        let text = Area::new(
            l.new_tab.x + TEXT_LEFT,
            l.new_tab.y,
            l.new_tab.w - TEXT_LEFT - 8.0,
            l.new_tab.h,
        );
        draw::label(ctx, shell.lang.text(Text::NewTab), text, ui, quiet)?;
    }

    let list = tab_list(l.sidebar.h, shell.downloads.items(), sb);
    ctx.save()?;
    ctx.clip_rect(list.rect())?;
    let sb_now = shell.sidebar_w();
    let result = tab_rows(ctx, &list, snapshot, shell, hovered, ui, theme).and_then(|_| {
        if is_collapsed(sb_now) { Ok(()) } else { ghost_rows(ctx, shell, shell.tab_scroll, sb_now, ui, theme) }
    });
    let restored = ctx.restore();
    result?;
    restored?;
    tab_scroll_thumb(ctx, list, snapshot.tabs.len(), shell, theme)?;
    // The dragged tab lifts off the list and follows the pointer.
    if let Some(press) = shell.tab_press.filter(|p| p.active)
        && let Some(index) = snapshot.tabs.iter().position(|t| t.id == press.tab)
    {
        let tab = &snapshot.tabs[index];
        let base = row(index, shell.tab_scroll, sb);
        let y = (base.y + shell.mouse.1 - press.origin.1).clamp(list.y, (list.bottom() - base.h).max(list.y));
        let lifted = Area::new(base.x, y, base.w, base.h);
        draw::shadow(ctx, lifted, RADIUS, theme.shadow)?;
        draw::round(ctx, lifted, RADIUS, theme.raised)?;
        draw::round_outline(ctx, lifted, RADIUS, 1.0, theme.border)?;
        let show_icons = shell.registry.borrow().settings().show_icons;
        let text_left = if show_icons { TEXT_LEFT } else { TEXT_LEFT_NO_ICON };
        if show_icons {
            let icon = Area::new(lifted.x + 8.0, lifted.y + (lifted.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE);
            site_icon(ctx, icon, tab, snapshot.profile, shell, theme)?;
        }
        let label = Area::new(lifted.x + text_left, lifted.y, lifted.w - text_left - 8.0, lifted.h);
        draw::label(ctx, &tab_label(shell, tab), label, ui, theme.text)?;
    }
    if collapsed {
        rail_foot_downloads(ctx, l.sidebar.h, shell, hovered, theme)
    } else {
        downloads(sb, ctx, l.sidebar.h, shell, hovered, ui, theme)
    }
}

/// Remembers the tab list between frames. A tab that appears fades its title
/// in; a tab that is closed leaves a row that fades out where it was.
fn track_tabs(shell: &mut Shell, snapshot: &Snapshot) {
    let now: Vec<(TabId, String)> = snapshot.tabs.iter().map(|t| (t.id, t.label().to_string())).collect();
    if let Some(before) = shell.known_tabs.take() {
        for (id, _) in &now {
            if !before.iter().any(|(b, _)| b == id) {
                shell.anim.set(Anim::TabIn(*id), 0.0);
            }
        }
        for (row, (id, title)) in before.iter().enumerate() {
            if !now.iter().any(|(n, _)| n == id) {
                let key = shell.next_ghost;
                shell.next_ghost += 1;
                shell.anim.set(Anim::Ghost(key), 1.0);
                shell.ghosts.push((key, row, title.clone()));
            }
        }
    }
    shell.known_tabs = Some(now);
}

/// The fading rows of closed tabs; a row is dropped once it has faded out.
fn ghost_rows(
    ctx: &mut dyn DrawingContext,
    shell: &mut Shell,
    scroll: f32,
    sb: f32,
    ui: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    let ghosts = std::mem::take(&mut shell.ghosts);
    let mut kept = Vec::new();
    for (key, row, title) in ghosts {
        let alpha = shell.anim.to(Anim::Ghost(key), 0.0);
        if alpha <= 0.01 {
            continue;
        }
        let area = Area::new(8.0, ROWS_TOP + row as f32 * ROW - scroll, sb - 16.0, ROW - 4.0);
        let label = Area::new(area.x + TEXT_LEFT, area.y, area.w - TEXT_LEFT - 8.0, area.h);
        draw::label(ctx, &title, label, ui, draw::mix(theme.surface, theme.text, alpha))?;
        kept.push((key, row, title));
    }
    shell.ghosts = kept;
    Ok(())
}

/// The tab rows that fall inside `list`; the caller clips to it.
fn tab_rows(
    ctx: &mut dyn DrawingContext,
    list: &Area,
    snapshot: &Snapshot,
    shell: &mut Shell,
    hovered: Option<Hit>,
    ui: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    let sb = shell.sidebar_w();
    let collapsed = is_collapsed(sb);
    // A dragged tab leaves its row, and the others make room where it would land.
    let dragged = shell.tab_press.filter(|p| p.active).and_then(|p| snapshot.tabs.iter().position(|t| t.id == p.tab));
    let landing = drop_index(shell.mouse.1, shell.tab_scroll, snapshot.tabs.len());
    for (i, tab) in snapshot.tabs.iter().enumerate() {
        if dragged == Some(i) {
            continue;
        }
        let slot = dragged.map_or(i, |from| slot_while_dragging(i, from, landing));
        let full = row(slot, shell.tab_scroll, sb);
        if full.clipped(*list).h <= 0.0 {
            continue;
        }
        let selected = snapshot.selected == Some(tab.id);
        let hot = matches!(hovered, Some(Hit::Tab(id) | Hit::CloseTab(id)) if id == tab.id);
        let row_hover = if hot { Some(Hit::Tab(tab.id)) } else { None };
        let t = hover(shell, Hit::Tab(tab.id), row_hover);
        if selected {
            draw::round(ctx, full, RADIUS, theme.raised)?;
        } else {
            highlight_in(ctx, full, theme.surface, t, tab_hover(theme))?;
        }
        let show_icons = shell.registry.borrow().settings().show_icons;
        let text_left = if show_icons { TEXT_LEFT } else { TEXT_LEFT_NO_ICON };
        if collapsed {
            // Only the icon: centred in the narrow strip, no title and no close button.
            let icon = Area::new(full.x + (full.w - icons::SIZE) / 2.0, full.y + (full.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE);
            site_icon(ctx, icon, tab, snapshot.profile, shell, theme)?;
            continue;
        }
        if show_icons {
            let icon = Area::new(full.x + 8.0, full.y + (full.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE);
            site_icon(ctx, icon, tab, snapshot.profile, shell, theme)?;
        }
        let shown_close = selected || hot;
        let close_w = if shown_close { CLOSE + 4.0 } else { 0.0 };
        let label = Area::new(full.x + text_left, full.y, full.w - text_left - close_w - 4.0, full.h);
        let k = shell.anim.to(Anim::TabIn(tab.id), 1.0);
        // The selected title uses the text colour; the others are dim, as on the board.
        let ink = if selected { theme.text } else { theme.dim };
        draw::label(ctx, &tab_label(shell, tab), label, ui, draw::mix(theme.surface, ink, k))?;
        if shown_close {
            let close = close_button(full);
            let t = hover(shell, Hit::CloseTab(tab.id), hovered);
            let under = if selected { theme.raised } else { theme.hover };
            if t > 0.0 {
                draw::round(ctx, close, RADIUS, draw::mix(under, theme.pressed, t))?;
            }
            icons::draw(ctx, close, Icon::Close, theme.dim)?;
        }
    }
    Ok(())
}

/// A thin thumb on the list's right edge while the pointer is over the list and it scrolls.
fn tab_scroll_thumb(
    ctx: &mut dyn DrawingContext,
    list: Area,
    count: usize,
    shell: &Shell,
    theme: &Theme,
) -> AureaResult<()> {
    let content = count as f32 * ROW - 4.0;
    if content <= list.h || !list.contains(shell.mouse) {
        return Ok(());
    }
    const INSET: f32 = 4.0;
    const WIDTH: f32 = 4.0;
    let track = (list.h - 2.0 * INSET).max(0.0);
    let thumb_h = (list.h / content * track).max(24.0).min(track);
    let fraction = (shell.tab_scroll / (content - list.h)).clamp(0.0, 1.0);
    let y = list.y + INSET + fraction * (track - thumb_h);
    let thumb = Area::new(list.right() - WIDTH - 2.0, y, WIDTH, thumb_h);
    draw::round(ctx, thumb, WIDTH / 2.0, draw::mix(theme.surface, theme.dim, 0.5))
}

/// The rail's downloads button: an icon in its foot cell, accented while a download runs.
fn rail_foot_downloads(
    ctx: &mut dyn DrawingContext,
    height: f32,
    shell: &mut Shell,
    hovered: Option<Hit>,
    theme: &Theme,
) -> AureaResult<()> {
    let any = !shell.downloads.items().is_empty();
    let active = shell.downloads.items().iter().any(|d| d.state == DownloadState::Active);
    let sb = shell.sidebar_w();
    let area = rail_downloads(sb, height);
    let t = hover(shell, Hit::Downloads, if any { hovered } else { None });
    highlight(ctx, area, theme.surface, t, theme)?;
    let icon = Area::new(area.x + (area.w - icons::SIZE) / 2.0, area.y + (area.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE);
    let ink = if active { theme.accent } else if any { theme.dim } else { theme.faint };
    icons::draw(ctx, icon, Icon::Download, ink)
}

/// The latest downloads at the foot of the sidebar.
fn downloads(
    sb: f32,
    ctx: &mut dyn DrawingContext,
    height: f32,
    shell: &mut Shell,
    hovered: Option<Hit>,
    ui: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    let items: Vec<Download> = shell
        .downloads
        .items()
        .iter()
        .take(DOWNLOAD_ROWS)
        .cloned()
        .collect();
    if items.is_empty() {
        return Ok(());
    }
    let top = downloads_top(height, &items);
    let small = Font::new(shell.lang.font_family(), 12.0);
    let header = Area::new(16.0, top + 4.0, sb - 32.0, DOWNLOADS_HEADER - 4.0);
    draw::label(ctx, shell.lang.text(Text::Downloads), header, &small, theme.dim)?;
    for (r, download) in download_rows(height, &items, sb) {
        let t = hover(shell, Hit::Download(download.id), hovered);
        highlight(ctx, r, theme.surface, t, theme)?;
        let (icon, mut tint, status) = match download.state {
            DownloadState::Active => (Icon::Download, theme.accent, Some(Text::Downloading)),
            DownloadState::Done => (Icon::Download, theme.dim, None),
            DownloadState::Failed => (Icon::Warning, theme.error, Some(Text::DownloadFailed)),
        };
        if download.state == DownloadState::Active && !shell.reduced_motion {
            shell.anim.keep_busy();
            let pulse = (shell.anim.time() * 5.0).sin() * 0.5 + 0.5;
            tint = draw::mix(tint, theme.surface, pulse * 0.5);
        }
        let glyph = Area::new(r.x + 8.0, r.y + (r.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE);
        icons::draw(ctx, glyph, icon, tint)?;
        let status_w = if status.is_some() { 76.0 } else { 0.0 };
        let name = Area::new(r.x + TEXT_LEFT, r.y, r.w - TEXT_LEFT - status_w - 4.0, r.h);
        draw::label(ctx, &download.name(), name, ui, theme.text)?;
        if let Some(status) = status {
            let ink = if download.state == DownloadState::Failed {
                theme.error
            } else {
                theme.dim
            };
            let at = Area::new(r.right() - status_w, r.y, status_w - 8.0, r.h);
            draw::label(ctx, shell.lang.text(status), at, &small, ink)?;
        }
    }
    Ok(())
}

/// A tab's favicon. Until it arrives, a loading ring while the page loads
/// (still when reduced motion is on), and a globe otherwise.
pub(super) fn site_icon(
    ctx: &mut dyn DrawingContext,
    a: Area,
    tab: &TabSnapshot,
    profile: Option<ProfileId>,
    shell: &mut Shell,
    theme: &Theme,
) -> AureaResult<()> {
    if tab.state != LoadState::Internal {
        let known = tab
            .favicon
            .clone()
            .or_else(|| shell.icons.get(profile, &tab.url).cloned());
        if let Some(icon) = known {
            let image = shell.images.favicon(tab.id, &icon).clone();
            return draw_icon(ctx, a, &icon, &image, theme);
        }
    }
    if tab.state == LoadState::Loading {
        let start = if shell.reduced_motion {
            0.0
        } else {
            shell.anim.keep_busy();
            (shell.anim.time() * 360.0 * 1.5) % 360.0
        };
        return icons::spinner(ctx, a, start, theme.accent);
    }
    // Rune's own pages (the new tab) have no site: a globe, never a letter.
    let host = if tab.state == LoadState::Internal { None } else { host_of(&tab.url) };
    match host {
        Some(host) => {
            let font = Font::new(shell.lang.font_family(), 10.0).weight(FontWeight::Bold);
            letter_tile(ctx, a, host, &font, theme)
        }
        None => icons::draw(ctx, a, Icon::Globe, theme.dim),
    }
}

/// A site with no icon: its first letter on a soft tinted square, the tint
/// taken from the host name.
fn letter_tile(ctx: &mut dyn DrawingContext, a: Area, host: &str, font: &Font, theme: &Theme) -> AureaResult<()> {
    let base = draw::site_color(host);
    let (tint, ink) = if theme.is_dark {
        (draw::mix(theme.surface, base, 0.28), draw::mix(base, Color::rgb(255, 255, 255), 0.35))
    } else {
        (draw::mix(theme.surface, base, 0.18), draw::mix(base, Color::rgb(0, 0, 0), 0.25))
    };
    draw::round(ctx, a, 4.0, tint)?;
    let letter = host
        .trim_start_matches("www.")
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_default();
    draw::centred(ctx, &letter, a, font, ink)
}

/// The host name of a URL, without user, port or path; `None` without one.
pub(super) fn host_of(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?.split(':').next()?;
    (!host.is_empty()).then_some(host)
}

/// A thin bar under the toolbar while the page loads.
fn loading_bar(
    ctx: &mut dyn DrawingContext,
    page: Area,
    snapshot: &Snapshot,
    shell: &mut Shell,
    theme: &Theme,
) -> AureaResult<()> {
    if !snapshot
        .selected_tab()
        .is_some_and(|t| t.state == LoadState::Loading)
    {
        return Ok(());
    }
    shell.anim.keep_busy();
    // Inside the card's top edge, clipped to its rounded corners.
    let track = Area::new(page.x, page.y, page.w, 2.0);
    let phase = if shell.reduced_motion { 0.5 } else { (shell.anim.time() * 0.8).fract() };
    let width = page.w * 0.3;
    let x = page.x + (phase * 1.3 - 0.3) * page.w;
    let left = x.max(track.x);
    let right = (x + width).min(track.right());
    if right > left {
        ctx.save()?;
        draw::clip_round(ctx, page, RADIUS)?;
        // The line sits on the page's top edge: its colour must read on the page colour behind it.
        let ground = super::dock_view::blended(shell, shell.size).map_or(theme.page, |(r, g, b)| aurea::render::Color::rgb(r, g, b));
        let result = draw::fill(ctx, Area::new(left, track.y, right - left, track.h), draw::mark_on(theme.accent, ground));
        let restored = ctx.restore();
        result?;
        restored?;
    }
    Ok(())
}

pub(super) fn tab_label(shell: &Shell, tab: &TabSnapshot) -> String {
    if tab.state == LoadState::Internal {
        shell.lang.text(Text::NewTabTitle).to_string()
    } else {
        tab.label().to_string()
    }
}

fn toolbar(
    ctx: &mut dyn DrawingContext,
    l: &Layout,
    snapshot: &Snapshot,
    shell: &mut Shell,
    hovered: Option<Hit>,
    ui: &Font,
    theme: &Theme,
) -> AureaResult<Option<Rect>> {
    let tab = snapshot.selected_tab();
    let can_back = tab.is_some_and(|t| t.can_go_back);
    let can_forward = tab.is_some_and(|t| t.can_go_forward);
    let loading = tab.is_some_and(|t| t.state == LoadState::Loading);
    let t = hover(shell, Hit::Back, hovered);
    button(ctx, l.back, Icon::Back, can_back, t, theme)?;
    let t = hover(shell, Hit::Forward, hovered);
    button(ctx, l.forward, Icon::Forward, can_forward, t, theme)?;
    let reload = if loading { Icon::Stop } else { Icon::Reload };
    let can_reload = tab.is_some_and(|t| t.state != LoadState::Internal);
    let t = hover(shell, Hit::Reload, hovered);
    button(ctx, l.reload, reload, can_reload, t, theme)?;
    let t = hover(shell, Hit::Menu, hovered);
    button(ctx, l.menu, Icon::Menu, true, t, theme)?;
    // While editing, the address is typed in the panel (see `suggestions`).
    if !shell.editing && !super::line::active(l.sidebar.w) {
        title_button(ctx, l, snapshot, shell, hovered, ui, theme)?;
    }
    Ok(None)
}

/// The title of the page and its host, centred over the page, as one button
/// that opens the panel. An insecure page shows a warning and its word first.
fn title_button(
    ctx: &mut dyn DrawingContext,
    l: &Layout,
    snapshot: &Snapshot,
    shell: &mut Shell,
    hovered: Option<Hit>,
    ui: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    let area = l.omnibox;
    let t = hover(shell, Hit::Omnibox, hovered);
    highlight(ctx, area, theme.surface, t, theme)?;
    let Some(tab) = snapshot.selected_tab().filter(|t| t.state != LoadState::Internal) else {
        return Ok(());
    };
    let title = tab_label(shell, tab);
    let host = suggest::host(&tab.url);
    let host = if host == tab.url { "" } else { host };
    let insecure = tab.url.starts_with("http://");
    let tag = shell.lang.text(Text::NotSecure);
    const GAP: f32 = 8.0;
    let tag_w = if insecure { icons::SIZE + 4.0 + ctx.measure_text(tag, ui)?.width } else { 0.0 };
    const PAD: f32 = 8.0;
    let lead = tag_w + if insecure { GAP } else { 0.0 };
    let room = (area.w - 2.0 * PAD - lead).max(0.0);
    let full_w = ctx.measure_text(&title, ui)?.width;
    let host_w = if host.is_empty() { 0.0 } else { GAP + ctx.measure_text(host, ui)?.width };
    // Short of room, a long title is cut first, down to a readable length; then the host goes.
    let host_fits = !host.is_empty() && full_w.min(TITLE_READABLE) + host_w <= room;
    let host_w = if host_fits { host_w } else { 0.0 };
    let title_w = full_w.min(room - host_w);
    let title_area = |x: f32| Area::new(x, area.y, title_w, area.h);
    let mut x = area.x + PAD + (room - title_w - host_w) / 2.0;
    let y = area.y + (area.h - ui.size) / 2.0;
    if insecure {
        let icon = Area::new(x, area.y + (area.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE);
        icons::draw(ctx, icon, Icon::Warning, theme.warn)?;
        draw::text(ctx, tag, x + icons::SIZE + 4.0, y, ui, theme.warn)?;
        x += tag_w + GAP;
    }
    draw::label(ctx, &title, title_area(x), ui, theme.text)?;
    if host_fits {
        draw::text(ctx, host, x + title_w + GAP, y, ui, theme.dim)?;
    }
    Ok(())
}

/// A field being typed in: its text, the input method's composition
/// underlined after it, and the caret. Returns the caret area.
fn text_field(
    ctx: &mut dyn DrawingContext,
    field: Area,
    inner: Area,
    input: &mut TextInput,
    placeholder: &str,
    ui: &Font,
    theme: &Theme,
) -> AureaResult<Rect> {
    input.edit.clamp(&input.text);
    let preedit = input.edit.preedit();
    let selection = input.edit.selection();
    let composing = !preedit.is_empty();
    let before = if composing {
        selection.start
    } else {
        input.edit.caret()
    };
    let after = if composing { selection.end } else { before };
    let shown = if composing {
        format!(
            "{}{}{}",
            &input.text[..before],
            preedit,
            &input.text[after..]
        )
    } else {
        input.text.clone()
    };
    let shaped = aurea::render::shape_text(&shown, ui)?;
    let in_preedit = input.edit.preedit_caret().unwrap_or(preedit.len());
    let preedit_bytes = preedit.len();
    let caret = shaped.caret_x(before + in_preedit);
    let width = inner.w.max(0.0);
    let scroll = input
        .edit
        .scroll
        .min(caret)
        .max(caret - (width - 1.0).max(0.0));
    input.edit.scroll = scroll.clamp(0.0, (shaped.width - width + 1.0).max(0.0));
    let x = inner.x - input.edit.scroll;
    let line = Area::new(inner.x, field.y + 7.0, width, (field.h - 14.0).max(0.0));
    let caret_x = (x + caret).clamp(inner.x, inner.x + width);

    ctx.save()?;
    let result = (|| {
        ctx.clip_rect(inner.rect())?;
        if input.edit.has_selection() && !composing {
            for (left, right) in shaped.selection_spans(selection) {
                draw::fill(
                    ctx,
                    Area::new(x + left, line.y, right - left, line.h),
                    draw::mix(theme.field, theme.accent, 0.3),
                )?;
            }
        }
        if shown.is_empty() {
            draw::label(ctx, placeholder, inner, ui, theme.faint)?;
        } else {
            draw::text(
                ctx,
                &shown,
                x,
                inner.y + (inner.h - ui.size) / 2.0,
                ui,
                theme.text,
            )?;
        }
        if composing {
            for (left, right) in shaped.selection_spans(before..before + preedit_bytes) {
                draw::fill(
                    ctx,
                    Area::new(x + left, line.bottom() - 2.0, right - left, 2.0),
                    theme.text,
                )?;
            }
        }
        draw::fill(ctx, Area::new(caret_x, line.y, 1.0, line.h), theme.text)
    })();
    let restored = ctx.restore();
    result?;
    restored?;
    Ok(Rect::new(caret_x, line.y, 1.0, line.h))
}

/// The page's zoom, when it is not 100%, at the end of the address field; hovering
/// it shows that a click resets it.
fn zoom_indicator(
    ctx: &mut dyn DrawingContext,
    l: &Layout,
    shell: &Shell,
    hovered: Option<Hit>,
    ui: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    let zoom = shell.zoom_of(shell.selected());
    if zoom == 1.0 {
        return Ok(());
    }
    let area = zoom_area(l);
    let hover = hovered == Some(Hit::Zoom);
    draw::round(ctx, area, RADIUS, if hover { theme.hover } else { theme.field })?;
    let percent = format!("{}%", (zoom * 100.0).round());
    draw::centred(ctx, &percent, area, ui, theme.accent)?;
    if hover {
        let tip = Area::new(area.right() - 200.0, TOOLBAR + 6.0, 200.0, 32.0);
        draw::shadow(ctx, tip, POPUP_RADIUS, theme.shadow)?;
        draw::round(ctx, tip, POPUP_RADIUS, theme.raised)?;
        let hint = shell.lang.text(Text::ZoomReset);
        draw::label(ctx, hint, Area::new(tip.x + 12.0, tip.y, tip.w - 24.0, tip.h), ui, theme.text)?;
    }
    Ok(())
}

/// The find bar at the top right of the page, with its matches outlined and
/// the count beside the field. Returns nothing; the caret becomes the IME area.
/// The find bar: the top right of the page's room, 8 px down. Where an open site's panel is
/// in the way, the bottom right of the room.
pub fn find_area(room: Area, panel: Option<Area>) -> Area {
    let w = 296.0_f32.min((room.w - 2.0 * super::dock::CARD_INSET).max(0.0));
    let x = room.right() - super::dock::CARD_INSET - w;
    let top = Area::new(x, room.y + 8.0, w, 32.0);
    let bottom = Area::new(x, room.bottom() - 8.0 - 32.0, w, 32.0);
    let hits = |a: Area, p: Area| a.x < p.right() && p.x < a.right() && a.y < p.bottom() && p.y < a.bottom();
    let Some(p) = panel else { return top };
    if !hits(top, p) {
        return top;
    }
    if !hits(bottom, p) {
        return bottom;
    }
    // Beside the panel, when the room keeps a usable width there.
    let beside_x = p.right() + 8.0;
    let beside_w = (room.right() - super::dock::CARD_INSET - beside_x).min(296.0);
    if beside_w >= 120.0 {
        return Area::new(beside_x, top.y, beside_w, 32.0);
    }
    top
}

fn find_bar(
    ctx: &mut dyn DrawingContext,
    l: &Layout,
    snapshot: &Snapshot,
    shell: &mut Shell,
    ui: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    let scroll = snapshot.selected_tab().map_or(0.0, |t| shell.scroll_of(t.id));
    let placeholder = shell.lang.text(Text::FindPlaceholder);
    let none = shell.lang.text(Text::FindNoMatches);
    let Some(find) = shell.find.as_mut() else { return Ok(()) };
    let page = l.page;
    for (index, m) in find.matches.iter().enumerate() {
        let area = Area::new(page.x + m.x, page.y + m.y - scroll, m.width, m.height);
        if area.y < page.y || area.bottom() > page.bottom() {
            continue;
        }
        // Matches carry a soft tint of the accent; the current one is stronger.
        let alpha = if index == find.current { 150 } else { 60 };
        draw::round(ctx, area, 3.0, draw::tint(theme.accent, alpha))?;
    }
    let panel = super::dock_view::pages(shell.size, snapshot, shell.open_site.as_deref()).map(|p| p.panel);
    let bar = find_area(l.room, panel);
    draw::shadow(ctx, bar, POPUP_RADIUS, theme.shadow)?;
    draw::round(ctx, bar, POPUP_RADIUS, theme.raised)?;
    draw::round_outline(ctx, bar, POPUP_RADIUS, FOCUS_RING, theme.accent)?;
    let inner = Area::new(bar.x + 10.0, bar.y, bar.w - 110.0, bar.h);
    let caret = text_field(ctx, bar, inner, &mut find.input, placeholder, ui, theme)?;
    let count = if find.input.text.is_empty() {
        String::new()
    } else if find.matches.is_empty() {
        none.to_string()
    } else {
        format!("{}/{}", find.current + 1, find.matches.len())
    };
    let w = ctx.measure_text(&count, ui)?.width;
    let count_area = Area::new(bar.right() - 12.0 - w, bar.y, w, bar.h);
    draw::label(ctx, &count, count_area, ui, theme.dim)?;
    shell.ime_area = Some(caret);
    Ok(())
}

/// Where a rename field goes: over the profile label, or over the new-tab
/// row just under the workspace strip.
pub fn rename_area(target: RenameTarget, sb: f32, height: f32) -> Area {
    match target {
        RenameTarget::Profile(_) => profile_area(sb, height),
        RenameTarget::Workspace(_) => Area::new(8.0, NEW_TAB_TOP, sb - 16.0, ROW - 4.0),
    }
}

/// The rename field, when one is open. Returns its caret area.
fn rename_field(
    ctx: &mut dyn DrawingContext,
    shell: &mut Shell,
    ui: &Font,
    theme: &Theme,
) -> AureaResult<Option<Rect>> {
    let sb = shell.sidebar_w();
    let Some(rename) = &mut shell.rename else {
        return Ok(None);
    };
    let field = rename_area(rename.target, sb, shell.size.1);
    draw::round(ctx, field, RADIUS, theme.field)?;
    draw::round_outline(ctx, field, RADIUS, FOCUS_RING, theme.accent)?;
    let inner = Area::new(field.x + 12.0, field.y, field.w - 24.0, field.h);
    let hint = match rename.target {
        RenameTarget::Profile(_) => shell.lang.text(Text::ProfileName),
        RenameTarget::Workspace(_) => shell.lang.text(Text::WorkspaceName),
    };
    text_field(ctx, field, inner, &mut rename.input, hint, ui, theme).map(Some)
}

/// A toolbar button; `hot` is its eased hover, 0..1.
pub(super) fn button(
    ctx: &mut dyn DrawingContext,
    a: Area,
    icon: Icon,
    enabled: bool,
    hot: f32,
    theme: &Theme,
) -> AureaResult<()> {
    if enabled {
        if hot > 0.0 {
            draw::round(ctx, a, RADIUS, draw::mix(theme.surface, theme.pressed, hot))?;
        }
    }
    let c = if enabled { theme.text } else { theme.faint };
    icons::draw(ctx, a, icon, c)
}

/// The page card: its shadow, what the page shows, and a hairline edge.
fn page(
    ctx: &mut dyn DrawingContext,
    a: Area,
    snapshot: &Snapshot,
    shell: &Shell,
    theme: &Theme,
) -> AureaResult<()> {
    // A corner is rounded only where chrome touches both of its sides; a corner on the
    // window's edge stays square, so no notch shows against the window.
    const EDGE: f32 = 0.5;
    let (w, h) = shell.size;
    let (left, top) = (a.x > EDGE, a.y > EDGE);
    let (right, bottom) = (a.right() < w - EDGE, a.bottom() < h - EDGE);
    let corners = [left && top, right && top, right && bottom, left && bottom];
    draw::round_corners(ctx, a, PAGE_RADIUS, corners, theme.page)?;
    ctx.save()?;
    draw::clip_corners(ctx, a, PAGE_RADIUS, corners)?;
    let shown = page_content(ctx, a, snapshot, shell, theme);
    let restored = ctx.restore();
    shown.and(restored)
}

fn page_content(
    ctx: &mut dyn DrawingContext,
    a: Area,
    snapshot: &Snapshot,
    shell: &Shell,
    theme: &Theme,
) -> AureaResult<()> {
    let family = shell.lang.font_family();
    let Some(tab) = snapshot.selected_tab() else {
        return draw::round(ctx, a, RADIUS, theme.page);
    };
    match &tab.state {
        LoadState::Internal => new_tab_page(ctx, a, theme),
        LoadState::Failed(message) => {
            message_page(ctx, a, shell.lang.text(Text::LoadFailed), message, shell.details_open, shell, theme)
        }
        LoadState::Crashed => message_page(ctx, a, shell.lang.text(Text::Crashed), "", shell.details_open, shell, theme),
        LoadState::Loading | LoadState::Ready | LoadState::Unloaded => {
            if !shell.paint_frame(ctx, a, tab.id, family, theme)? {
                draw::round(ctx, a, RADIUS, theme.page)?;
                let ui = Font::new(family, 14.0);
                draw::centred(ctx, shell.lang.text(Text::Loading), a, &ui, theme.dim)?;
            }
            Ok(())
        }
    }
}

/// The memory notice: a small island card with a warning icon, one line of text, a quiet Reload
/// and a close cross. `fade` is 0 hidden to 1 shown; the card slides down as it fades in.
fn notice(ctx: &mut dyn DrawingContext, card: Area, shell: &Shell, fade: f32, hot: (f32, f32), theme: &Theme) -> AureaResult<()> {
    let card = Area::new(card.x, card.y - (1.0 - fade) * 6.0, card.w, card.h);
    let radius = super::dock_view::ISLAND_RADIUS;
    draw::shadow(ctx, card, radius, theme.shadow)?;
    draw::round(ctx, card, radius, draw::mix(theme.page, theme.surface, fade))?;
    draw::round_outline(ctx, card, radius, 1.0, draw::mix(theme.page, theme.border, fade))?;
    let ui = Font::new(shell.lang.font_family(), 13.0);
    let reload = super::dock::notice_reload(card);
    let close = super::dock::notice_close(card);
    icons::draw(ctx, super::dock::notice_icon(card), Icon::Warning, theme.warn)?;
    draw::label(ctx, shell.lang.text(Text::MemoryStopped), super::dock::notice_text(card), &ui, theme.text)?;
    // The Reload button is quiet: text in the accent, a faint fill only under the pointer.
    if hot.0 > 0.0 {
        draw::round(ctx, reload, RADIUS, draw::mix(theme.surface, theme.hover, hot.0))?;
    }
    draw::centred(ctx, shell.lang.text(Text::ButtonReload), reload, &ui, theme.accent)?;
    if hot.1 > 0.0 {
        draw::round(ctx, close, RADIUS, draw::mix(theme.surface, theme.hover, hot.1))?;
    }
    icons::draw(ctx, centred_in(close, icons::SIZE), Icon::Close, theme.dim)
}

/// A square of `side` centred in `a`.
fn centred_in(a: Area, side: f32) -> Area {
    Area::new(a.x + (a.w - side) / 2.0, a.y + (a.h - side) / 2.0, side, side)
}

/// A card's surface: an island with a shadow and border when floating, else a flat strip with
/// a hairline under it.
fn surface(ctx: &mut dyn DrawingContext, a: Area, floating: bool, theme: &Theme) -> AureaResult<()> {
    if floating {
        draw::shadow(ctx, a, super::dock_view::ISLAND_RADIUS, theme.shadow)?;
        draw::round(ctx, a, super::dock_view::ISLAND_RADIUS, theme.surface)?;
        draw::round_outline(ctx, a, super::dock_view::ISLAND_RADIUS, 1.0, theme.border)
    } else {
        draw::fill(ctx, a, theme.surface)?;
        draw::fill(ctx, Area::new(a.x, a.bottom() - 1.0, a.w, 1.0), theme.border)
    }
}

/// The console panel: a title row with Clear and close, and the messages of the selected page,
/// newest at the bottom. Lines are cut to the panel; the wheel moves them.
fn console(ctx: &mut dyn DrawingContext, a: Area, snapshot: &Snapshot, shell: &Shell, floating: bool, hover: Option<Hit>, ui: &Font, theme: &Theme) -> AureaResult<()> {
    surface(ctx, a, floating, theme)?;
    let parts = super::dock::console_parts(a);
    let title = Area::new(a.x + super::dock::CARD_INSET, a.y, (parts.clear.x - 8.0 - a.x - super::dock::CARD_INSET).max(0.0), super::dock::CONSOLE_HEAD);
    draw::label(ctx, shell.lang.text(Text::Console), title, ui, theme.dim)?;
    let clear_hot = if hover == Some(Hit::ConsoleClear) { theme.pressed } else { theme.field };
    draw::round(ctx, parts.clear, RADIUS, clear_hot)?;
    draw::centred(ctx, shell.lang.text(Text::ConsoleClear), parts.clear, ui, theme.text)?;
    let close_hot = if hover == Some(Hit::ConsoleClose) { 1.0 } else { 0.0 };
    button(ctx, parts.close, Icon::Close, true, close_hot, theme)?;

    let mono_family = if cfg!(windows) {
        "Consolas"
    } else if cfg!(target_os = "macos") {
        "Menlo"
    } else {
        "DejaVuSansMono"
    };
    let mono = Font::new(mono_family, 12.0);
    let body = parts.body;
    let lines = snapshot
        .selected
        .and_then(|t| shell.console.get(&t))
        .map_or(&[][..], Vec::as_slice);
    if lines.is_empty() {
        let empty = shell.lang.text(Text::NoConsoleMessages);
        return draw::label(ctx, empty, body, &mono, theme.faint);
    }
    let line = super::dock::CONSOLE_LINE;
    let scroll = shell.console_scroll.clamp(0.0, super::dock::console_max(lines.len(), body.h));
    ctx.save()?;
    ctx.clip_rect(body.rect())?;
    let mut result = Ok(());
    for (i, (level, message)) in lines.iter().enumerate() {
        // Line i's top, with the newest line at the bottom and the wheel moving the lines.
        let y = body.bottom() - (lines.len() - i) as f32 * line + scroll;
        if y + line < body.y || y > body.bottom() {
            continue;
        }
        let tint = match level.as_str() {
            "error" => theme.error,
            "warn" => theme.warn,
            _ => theme.text,
        };
        // One row per message: line breaks inside it become spaces, and a long one ends with an ellipsis.
        let flat = message.replace(['\r', '\n'], " ");
        let text = draw::fit(ctx, &flat, body.w, &mono);
        result = match text {
            Ok(text) => draw::text(ctx, &text, body.x, y, &mono, tint),
            Err(e) => Err(e),
        };
        if result.is_err() {
            break;
        }
    }
    ctx.restore()?;
    result
}

/// The new tab page's background; its content is drawn by `new_tab_content`.
fn new_tab_page(ctx: &mut dyn DrawingContext, a: Area, theme: &Theme) -> AureaResult<()> {
    draw::round(ctx, a, RADIUS, theme.page)
}

/// Corner radius of the new tab page's search field.
const NEW_TAB_FIELD_RADIUS: f32 = 12.0;
/// The new tab tiles: a square well for the icon, then the title.
const TILE_W: f32 = 120.0;
const TILE_H: f32 = 96.0;
const TILE_GAP: f32 = 12.0;
const TILE_WELL: f32 = 56.0;
const TILES_PER_ROW: usize = 4;

/// The large search field on a new tab: 48 px high, centred, a little above the middle.
pub fn new_tab_field(page: Area) -> Area {
    let w = (page.w - 96.0).clamp(240.0, 560.0);
    Area::new(page.x + (page.w - w) / 2.0, page.y + page.h * 0.3, w, 48.0)
}

/// Tiles of the most visited pages under the search field, four to a row. Each
/// row is centred, the last one too when it is incomplete.
pub fn new_tab_tiles(page: Area, count: usize) -> Vec<Area> {
    let field = new_tab_field(page);
    let y0 = field.bottom() + 48.0;
    (0..count)
        .map(|i| {
            let row = i / TILES_PER_ROW;
            let col = i % TILES_PER_ROW;
            let in_row = (count - row * TILES_PER_ROW).min(TILES_PER_ROW);
            let row_w = in_row as f32 * TILE_W + (in_row as f32 - 1.0) * TILE_GAP;
            let x0 = page.x + (page.w - row_w) / 2.0;
            Area::new(
                x0 + col as f32 * (TILE_W + TILE_GAP),
                y0 + row as f32 * (TILE_H + TILE_GAP),
                TILE_W,
                TILE_H,
            )
        })
        .collect()
}

/// The new tab page's search field and its most visited tiles. Returns the
/// caret rectangle when the field takes typing.
fn new_tab_content(
    ctx: &mut dyn DrawingContext,
    l: &Layout,
    snapshot: &Snapshot,
    shell: &mut Shell,
    ui: &Font,
    theme: &Theme,
) -> AureaResult<Option<Rect>> {
    let field = new_tab_field(l.page);
    draw::round(ctx, field, NEW_TAB_FIELD_RADIUS, theme.field)?;
    let glyph = Area::new(field.x + 16.0, field.y + (field.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE);
    icons::draw(ctx, glyph, Icon::Search, theme.dim)?;
    let inner = Area::new(field.x + 44.0, field.y, field.w - 60.0, field.h);
    let caret = if shell.editing {
        draw::round_outline(ctx, field, NEW_TAB_FIELD_RADIUS, FOCUS_RING, theme.accent)?;
        let hint = shell.lang.text(Text::OmniboxPlaceholder);
        Some(text_field(ctx, field, inner, &mut shell.omnibox, hint, ui, theme)?)
    } else {
        draw::label(ctx, shell.lang.text(Text::OmniboxPlaceholder), inner, ui, theme.faint)?;
        None
    };

    let profile = snapshot.profile;
    let visits = shell.history.most_visited(profile, 8);
    let small = Font::new(shell.lang.font_family(), 12.0);
    for (cell, entry) in new_tab_tiles(l.page, visits.len()).into_iter().zip(&visits) {
        let hot = cell.contains(shell.mouse);
        if hot {
            draw::round(ctx, cell, RADIUS, theme.hover)?;
        }
        let well = Area::new(cell.x + (cell.w - TILE_WELL) / 2.0, cell.y, TILE_WELL, TILE_WELL);
        draw::round(ctx, well, RADIUS, draw::mix(theme.page, theme.text, 0.06))?;
        let icon = Area::new(well.x + (TILE_WELL - 28.0) / 2.0, well.y + (TILE_WELL - 28.0) / 2.0, 28.0, 28.0);
        match shell.icons.get(profile, &entry.url).cloned() {
            Some(known) => {
                let image = aurea::render::Image::new((known.width, known.height), known.rgba.to_vec());
                draw_icon(ctx, icon, &known, &image, theme)?;
            }
            None => match suggest::host(&entry.url) {
                host if host != entry.url => {
                    let font = Font::new(shell.lang.font_family(), 12.0).weight(FontWeight::Bold);
                    letter_tile(ctx, icon, host, &font, theme)?;
                }
                _ => icons::draw(ctx, icon, Icon::Globe, theme.dim)?,
            },
        }
        let title = if entry.title.is_empty() { suggest::host(&entry.url).to_string() } else { entry.title.clone() };
        let label = Area::new(cell.x + 6.0, cell.y + TILE_WELL + 8.0, cell.w - 12.0, 20.0);
        let shown = draw::fit(ctx, &title, label.w, &small)?;
        draw::centred(ctx, &shown, label, &small, theme.text)?;
    }
    Ok(caret)
}

/// Where an error page's controls sit inside the page card `a`: everything is
/// centred in the card, the block a little above the middle.
pub struct ErrorControls {
    pub reload: Area,
    pub back: Area,
    pub details: Area,
    /// The technical detail, shown under the link once it is opened.
    pub detail_box: Area,
}

pub fn error_controls(a: Area) -> ErrorControls {
    let cx = a.x + a.w / 2.0;
    let w = 640.0f32.min(a.w - 96.0);
    let y = a.y + a.h * 0.3;
    ErrorControls {
        reload: Area::new(cx - 112.0, y + 92.0, 104.0, 32.0),
        back: Area::new(cx + 8.0, y + 92.0, 104.0, 32.0),
        details: Area::new(cx - 60.0, y + 140.0, 120.0, 24.0),
        detail_box: Area::new(cx - w / 2.0, y + 172.0, w, 88.0),
    }
}

/// An error page: a plain sentence, Reload and Go back, and the technical
/// detail behind a "Details" link with a chevron.
fn message_page(
    ctx: &mut dyn DrawingContext,
    a: Area,
    headline: &str,
    detail: &str,
    details_open: bool,
    shell: &Shell,
    theme: &Theme,
) -> AureaResult<()> {
    draw::round(ctx, a, RADIUS, theme.page)?;
    let family = shell.lang.font_family();
    let big = Font::new(family, 20.0).weight(FontWeight::Bold);
    let small = Font::new(family, 13.0);
    let c = error_controls(a);
    let y = a.y + a.h * 0.3;
    let line = |top: f32| Area::new(a.x, top, a.w, 24.0);
    draw::centred(ctx, headline, line(y), &big, theme.text)?;
    draw::centred(ctx, shell.lang.text(Text::ErrorAdvice), line(y + 40.0), &small, theme.dim)?;

    for (area, text, primary) in [
        (c.reload, Text::ButtonReload, true),
        (c.back, Text::ButtonBack, false),
    ] {
        let (fill, ink) = if primary { (theme.accent, theme.on_accent) } else { (theme.raised, theme.text) };
        draw::round(ctx, area, RADIUS, fill)?;
        if !primary {
            draw::round_outline(ctx, area, RADIUS, 1.0, theme.border)?;
        }
        draw::centred(ctx, shell.lang.text(text), area, &small, ink)?;
    }

    let chevron = if details_open { Icon::ChevronDown } else { Icon::ChevronRight };
    let glyph = Area::new(c.details.x + 24.0, c.details.y + (c.details.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE);
    icons::draw(ctx, glyph, chevron, theme.dim)?;
    let label = Area::new(c.details.x + 44.0, c.details.y, c.details.w - 44.0, c.details.h);
    draw::label(ctx, shell.lang.text(Text::ButtonDetails), label, &small, theme.dim)?;
    if details_open && !detail.is_empty() {
        draw::round(ctx, c.detail_box, RADIUS, theme.field)?;
        draw::label(
            ctx,
            detail,
            Area::new(c.detail_box.x + 12.0, c.detail_box.y + 10.0, c.detail_box.w - 24.0, 20.0),
            &small,
            theme.error,
        )?;
    }
    Ok(())
}

/// Messages from the selected page's scripts, newest at the bottom.
#[cfg(test)]
mod tests {
    /// The default sidebar width the geometry tests lay out with.
    const SB: f32 = 232.0;
    use super::*;
    use crate::app::Command;
    use crate::browser::DEFAULT_PROFILE;
    use crate::browser::session::{Session, TabRecord, WorkspaceRecord};
    use crate::ui::lang::Lang;

    const WINDOW: (f32, f32) = (1280.0, 820.0);

    fn workspace(name: &str, tabs: usize, selected: usize) -> WorkspaceRecord {
        WorkspaceRecord {
            name: name.to_string(),
            profile: Some(DEFAULT_PROFILE),
            tabs: (0..tabs)
                .map(|i| TabRecord {
                    url: format!("https://t{i}.example/"),
                    title: format!("Tab {i}"),
                    pinned: false,
                })
                .collect(),
            selected: Some(selected),
        }
    }

    fn shell_with_tabs(count: usize, selected: usize) -> Shell {
        let session = Session { workspaces: vec![workspace("", count, selected)], current: 0 };
        let (mut shell, _) = Shell::for_test(session, Lang::En);
        shell.size = WINDOW;
        shell
    }

    #[test]
    fn the_last_of_forty_tabs_is_reachable_by_scrolling() {
        let mut shell = shell_with_tabs(40, 0);
        let last = shell.controller.snapshot().tabs[39].id;
        let list = tab_list(WINDOW.1, &[], SB);
        // Unscrolled, the last row lies below the list.
        let below = (100.0, list.bottom() + 40.0);
        assert_eq!(hit_test(WINDOW, &shell.controller.snapshot(), &[], 1.0, 0.0, SB, None, Shown::default(), below), None);
        assert!(shell.scroll_tabs(10_000.0));
        assert_eq!(shell.tab_scroll, max_tab_scroll(WINDOW.1, &[], 40, SB));
        let snapshot = shell.controller.snapshot();
        let point = (100.0, list.bottom() - 10.0);
        assert_eq!(hit_test(WINDOW, &snapshot, &[], 1.0, shell.tab_scroll, SB, None, Shown::default(), point), Some(Hit::Tab(last)));
    }

    #[test]
    fn clicks_on_scrolled_rows_select_their_tab() {
        let mut shell = shell_with_tabs(40, 0);
        assert!(shell.scroll_tabs(300.0));
        let snapshot = shell.controller.snapshot();
        let target = snapshot.tabs[20].id;
        let r = row(20, shell.tab_scroll, SB);
        shell.mouse = (r.x + 40.0, r.y + r.h / 2.0);
        assert!(shell.click(aurea::MouseButton::Left, aurea::Modifiers::default(), 1));
        assert_eq!(shell.controller.selected(), Some(target));
    }

    #[test]
    fn a_selected_tab_is_scrolled_into_view() {
        let mut shell = shell_with_tabs(40, 0);
        let list = tab_list(WINDOW.1, &[], SB);
        let far = shell.controller.snapshot().tabs[35].id;
        shell.command(Command::SelectTab(far));
        let snapshot = shell.controller.snapshot();
        reveal(&mut shell, &snapshot, list);
        let r = row(35, shell.tab_scroll, SB);
        assert_eq!(r.clipped(list).h, r.h, "the row is wholly inside the list");
    }

    #[test]
    fn a_short_list_does_not_scroll() {
        assert_eq!(max_tab_scroll(WINDOW.1, &[], 3, SB), 0.0);
    }
}

/// A site icon in `a`. Where the icon would disappear into the surface (dark
/// on the dark theme, white on the light one) a faint plate of the opposite
/// tone sits behind it, 2 px larger each side, so the icon keeps its size.
pub fn draw_icon(
    ctx: &mut dyn DrawingContext,
    a: Area,
    icon: &crate::browser::Favicon,
    image: &aurea::render::Image,
    theme: &Theme,
) -> AureaResult<()> {
    // A plate sits inside the icon's own square, so every site icon has the same outer size.
    if theme.is_dark && icon.is_dark() {
        draw::round(ctx, a, 4.0, Color::rgba(255, 255, 255, 30))?;
    } else if !theme.is_dark && icon.is_light() {
        // A light icon on the light surface gets a dark tile behind it, so it stays visible.
        draw::round(ctx, a, 4.0, Color::rgb(52, 58, 70))?;
    }
    let plated = (theme.is_dark && icon.is_dark()) || (!theme.is_dark && icon.is_light());
    let inset = if plated { 2.0 } else { 0.0 };
    ctx.draw_image_rect(image, Area::new(a.x + inset, a.y + inset, a.w - 2.0 * inset, a.h - 2.0 * inset).rect())
}

/// The row tab `i` shows in while tab `from` is dragged over row `to`.
fn slot_while_dragging(i: usize, from: usize, to: usize) -> usize {
    let without = if i > from { i - 1 } else { i };
    if without >= to { without + 1 } else { without }
}

/// Where a tab dragged to height `y` would land among `count` tabs, scrolled by `scroll`.
pub fn drop_index(y: f32, scroll: f32, count: usize) -> usize {
    if count == 0 {
        return 0;
    }
    let at = ((y - ROWS_TOP + scroll) / ROW + 0.5).floor();
    at.clamp(0.0, (count - 1) as f32) as usize
}

/// Where keyboard focus shows on `hit`, for the current window state. `None`
/// when the control is not on screen.
/// The hit a dock control answers to, for keyboard focus and clicks.
pub(super) fn dock_hit(control: super::dock::Control) -> Option<Hit> {
    use super::dock::Control;
    Some(match control {
        Control::Back => Hit::Back,
        Control::Forward => Hit::Forward,
        Control::Reload => Hit::Reload,
        Control::Address => Hit::Omnibox,
        Control::Menu => Hit::Menu,
        Control::Downloads => Hit::Downloads,
        Control::Plus => Hit::NewTab,
        Control::Site(i) => Hit::Site(i),
        Control::Sites => return None,
    })
}

pub fn focus_area(hit: Hit, snapshot: &Snapshot, size: (f32, f32), shown: Shown, sb: f32, tab_scroll: f32, downloads: &[Download], tiles: usize) -> Option<Area> {
    let l = layout(size, shown, sb);
    match hit {
        Hit::MemoryReload => return l.notice.map(super::dock::notice_reload),
        Hit::NoticeClose => return l.notice.map(super::dock::notice_close),
        Hit::ConsoleClear => return l.console.map(|c| super::dock::console_parts(c).clear),
        Hit::ConsoleClose => return l.console.map(|c| super::dock::console_parts(c).close),
        _ => {}
    }
    if let Some((_, controls)) = super::dock::controls(size) {
        // The ring goes round the dock's own control for the hit.
        return controls.iter().find(|(c, _)| dock_hit(*c) == Some(hit)).map(|(_, a)| *a);
    }
    let list = tab_list(size.1, downloads, sb);
    let new_tab = snapshot.selected_tab().is_some_and(|t| t.state == LoadState::Internal);
    let index_of = |id: TabId| snapshot.tabs.iter().position(|t| t.id == id);
    let area = match hit {
        Hit::Back => l.back,
        Hit::Forward => l.forward,
        Hit::Reload => l.reload,
        Hit::Menu => l.menu,
        Hit::Omnibox if new_tab => new_tab_field(l.page),
        Hit::Omnibox => l.omnibox,
        Hit::NewTab if super::line::active(sb) => super::line::new_tab_area(size),
        Hit::NewTab => l.new_tab,
        Hit::Downloads if is_collapsed(sb) && !super::line::active(sb) => rail_downloads(sb, size.1),
        Hit::Downloads => super::line::downloads_area(size),
        Hit::Sidebar => sidebar_toggle(sb),
        Hit::Profile => profile_area(sb, size.1),
        Hit::Tab(id) => {
            let i = index_of(id)?;
            let full = row(i, tab_scroll, sb);
            let visible = full.clipped(list);
            if visible.h <= 0.0 {
                return None;
            }
            visible
        }
        Hit::Tile(i) if i < tiles => *new_tab_tiles(l.page, tiles).get(i)?,
        Hit::ErrorReload => error_controls(l.page).reload,
        Hit::ErrorBack => error_controls(l.page).back,
        Hit::ErrorDetails => error_controls(l.page).details,
        _ => return None,
    };
    Some(area)
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn the_title_keeps_clear_of_the_buttons_at_every_width() {
        for w in (420..2000).step_by(20) {
            for sb in [56.0, 180.0, 232.0] {
                let l = layout((w as f32, 700.0), Shown::default(), sb);
                assert!(l.omnibox.x >= l.reload.right(), "{w} {sb}");
                assert!(l.omnibox.w == 0.0 || l.omnibox.right() <= l.menu.x, "{w} {sb}");
            }
        }
    }

    #[test]
    fn rows_make_room_for_a_dragged_tab() {
        let slots = |from, to| (0..5).filter(|i| *i != from).map(|i| slot_while_dragging(i, from, to)).collect::<Vec<_>>();
        assert_eq!(slots(1, 1), [0, 2, 3, 4]);
        assert_eq!(slots(1, 3), [0, 1, 2, 4]);
        assert_eq!(slots(4, 0), [1, 2, 3, 4]);
    }
}
