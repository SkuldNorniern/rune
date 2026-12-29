//! The developer tools: a card beside or under the page with its console, elements, requests,
//! storage and speed. The panel asks the engine for what it shows and draws the last answers;
//! drawing notes where everything is, and clicks read those places.

use std::collections::{HashMap, HashSet, VecDeque};

use aurea::render::{Color, DrawingContext, Font, Rect};
use aurea::{AureaResult, KeyCode, MouseButton, WindowEvent};

use super::draw::{self, Area, Theme};
use super::icons::{self, Icon};
use super::lang::{Lang, Text};
use super::text_input::{Edit, TextInput};
use super::{Shell, view};
use crate::app::Command;
use crate::browser::TabId;
use crate::engine::inspect::{CookieFacts, InspectAsk, InspectReply, NodeEdit, NodeFacts, NodeRow, RequestEntry, RowKind, SpeedFacts, StorageFacts};
use crate::storage::settings::ToolsSide;

/// Console messages kept per tab.
const MAX_LINES: usize = 500;
/// Lines typed at the prompt that are kept.
const MAX_HISTORY: usize = 100;
const HEAD: f32 = 40.0;
const ROW: f32 = 20.0;
const PAD: f32 = 12.0;
/// The width that puts a pane's own controls beside the tabs, and the one that has room for a
/// second column.
const WIDE: f32 = 860.0;
const TWO_COLUMNS: f32 = 560.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Pane {
    #[default]
    Console,
    Elements,
    Network,
    Storage,
    Speed,
}

const PANES: [(Pane, Text); 5] = [
    (Pane::Console, Text::Console),
    (Pane::Elements, Text::ToolsElements),
    (Pane::Network, Text::ToolsNetwork),
    (Pane::Storage, Text::ToolsStorage),
    (Pane::Speed, Text::ToolsSpeed),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// The console's prompt.
    Prompt,
    /// The filter of the console and the requests, and the search in the elements.
    Filter,
    /// A declaration for the selected element.
    Style,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    #[default]
    All,
    Errors,
    Warnings,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Store {
    #[default]
    Local,
    Session,
    Cookies,
}

const KINDS: [(&str, Text); 6] = [
    ("", Text::ToolsAll),
    ("document", Text::ToolsDocument),
    ("script", Text::ToolsScript),
    ("style", Text::ToolsStyle),
    ("picture", Text::ToolsPicture),
    ("fetch", Text::ToolsFetch),
];

/// A scrolled part of the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum List {
    Main(Pane),
    Beside(Pane),
}

/// What a click on a part of the panel does.
#[derive(Clone, Debug, PartialEq)]
enum Act {
    /// Nothing: the card itself.
    Card,
    Edge,
    Pane(Pane),
    Side(ToolsSide),
    Close,
    Clear,
    Level(Level),
    Kind(usize),
    Store(Store),
    Field(Field),
    Line(u64),
    Node(usize),
    Fold(usize),
    Pick,
    Computed(bool),
    Unset(String),
    Request(u64),
    Reply(bool),
    Forget(usize),
}

/// A console message.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    number: u64,
    level: String,
    text: String,
    /// How often it came in a row.
    times: u32,
}

/// The console of a tab.
#[derive(Debug, Default)]
pub struct Console {
    lines: VecDeque<Line>,
    next: u64,
}

impl Console {
    pub fn push(&mut self, level: String, text: String) {
        if level == "clear" {
            self.lines.clear();
            return;
        }
        let typed = matches!(level.as_str(), "input" | "result");
        if let Some(last) = self.lines.back_mut().filter(|last| !typed && last.level == level && last.text == text) {
            last.times += 1;
            return;
        }
        if self.lines.len() == MAX_LINES {
            self.lines.pop_front();
        }
        self.next += 1;
        self.lines.push_back(Line { number: self.next, level, text, times: 1 });
    }

    fn count(&self, level: &str) -> usize {
        self.lines.iter().filter(|line| line.level == level).count()
    }
}

#[derive(Default)]
pub struct DevTools {
    pub open: bool,
    pub pane: Pane,
    pub consoles: HashMap<TabId, Console>,
    /// The tab the engine was told is looked at.
    told: Option<TabId>,
    /// Console messages shown whole.
    opened: HashSet<u64>,
    /// The message clicked last, for copying.
    marked: Option<u64>,
    level: Level,
    pub prompt: TextInput,
    history: Vec<String>,
    recalled: Option<usize>,
    filter: TextInput,
    style: TextInput,
    field: Option<Field>,
    tree: Vec<NodeRow>,
    unfolded: HashSet<usize>,
    node: Option<usize>,
    facts: Option<Box<NodeFacts>>,
    /// What the search in the elements found, and which of them is shown.
    found: Vec<usize>,
    found_at: usize,
    computed: bool,
    /// The next click on the page picks an element.
    picking: bool,
    /// Scroll the tree to the selected node with the next drawing.
    reveal: bool,
    requests: Vec<RequestEntry>,
    request: Option<u64>,
    /// The reply of the selected request is shown, not its headers.
    show_reply: bool,
    reply: Option<String>,
    kind: usize,
    storage: StorageFacts,
    store: Store,
    speed: Option<SpeedFacts>,
    scroll: HashMap<List, f32>,
    /// What was drawn where; the last one under a point is on top.
    regions: Vec<(Area, Act)>,
    /// The scrolled parts and how far each goes.
    lists: Vec<(Area, List, f32)>,
    resizing: bool,
}

impl DevTools {
    pub(super) fn new(open: bool) -> Self {
        Self { open, ..Self::default() }
    }

    fn act_at(&self, at: (f32, f32)) -> Option<&Act> {
        self.regions.iter().rev().find(|(area, _)| area.contains(at)).map(|(_, act)| act)
    }

    /// The element to mark on the page: the tree's row under the pointer.
    fn marked_node(&self, at: (f32, f32)) -> Option<usize> {
        match self.act_at(at) {
            Some(Act::Node(node) | Act::Fold(node)) => Some(*node),
            _ => None,
        }
    }

    /// Forgets what belonged to the page before.
    fn forget_page(&mut self) {
        self.tree.clear();
        self.unfolded.clear();
        (self.node, self.facts, self.speed, self.request, self.reply) = Default::default();
        self.found.clear();
        self.requests.clear();
        self.storage = StorageFacts::default();
        self.picking = false;
        self.scroll.retain(|list, _| matches!(list, List::Main(Pane::Console)));
    }

    fn input(&mut self, field: Field) -> &mut TextInput {
        match field {
            Field::Prompt => &mut self.prompt,
            Field::Filter => &mut self.filter,
            Field::Style => &mut self.style,
        }
    }

    fn shows(&self, line: &Line) -> bool {
        let level = match self.level {
            Level::All => true,
            Level::Errors => line.level == "error",
            Level::Warnings => line.level == "warn",
        };
        let wanted = self.filter.text.trim().to_lowercase();
        level && (wanted.is_empty() || line.text.to_lowercase().contains(&wanted))
    }

    fn wanted_requests(&self) -> Vec<&RequestEntry> {
        let wanted = self.filter.text.trim().to_lowercase();
        let kind = KINDS[self.kind].0;
        self.requests.iter().filter(|r| (kind.is_empty() || r.kind == kind) && (wanted.is_empty() || r.url.to_lowercase().contains(&wanted))).collect()
    }
}

/// Input and answers.
impl Shell {
    pub(super) fn tools_card(&self) -> Option<Area> {
        view::layout(self.size, self.shown_now(), self.sidebar_w()).console
    }

    fn ask(&mut self, ask: InspectAsk) {
        if let Some(tab) = self.selected() {
            self.command(Command::Inspect { tab, ask });
        }
    }

    /// Opens or closes the panel.
    pub(super) fn toggle_tools(&mut self) -> bool {
        self.tools.open = !self.tools.open;
        self.tools.picking = false;
        self.tools.field = None;
        if self.tools.open {
            self.focus_tools_field(Field::Prompt, Pane::Console);
        }
        self.sync_tools();
        true
    }

    /// Starts or ends picking an element on the page.
    pub(super) fn toggle_picking(&mut self) -> bool {
        self.tools.picking = !(self.tools.open && self.tools.picking);
        if self.tools.picking {
            self.tools.open = true;
            self.tools.pane = Pane::Elements;
            self.tools.field = None;
            self.sync_tools();
            self.refresh_pane();
        }
        true
    }

    /// Shows the element at `node` in the panel.
    pub(super) fn inspect_node(&mut self, node: usize) -> bool {
        self.tools.open = true;
        self.tools.pane = Pane::Elements;
        self.sync_tools();
        self.select_node(node);
        true
    }

    fn select_node(&mut self, node: usize) {
        self.tools.node = Some(node);
        self.tools.reveal = true;
        self.tools.scroll.remove(&List::Beside(Pane::Elements));
        self.ask(InspectAsk::Node(node));
    }

    fn focus_tools_field(&mut self, field: Field, pane: Pane) {
        if self.tools.pane == pane {
            self.tools.field = Some(field);
            self.page_focus = false;
            self.editing = false;
            self.focus = None;
        }
    }

    /// Tells the engine which page is looked at.
    pub(super) fn sync_tools(&mut self) {
        let wanted = self.tools.open.then(|| self.selected()).flatten();
        if self.tools.told == wanted {
            return;
        }
        if let Some(tab) = std::mem::replace(&mut self.tools.told, wanted) {
            self.command(Command::Inspect { tab, ask: InspectAsk::Open(false) });
        }
        self.tools.forget_page();
        if wanted.is_some() {
            self.ask(InspectAsk::Open(true));
            self.refresh_pane();
        }
    }

    /// Asks for what the pane on screen shows.
    fn refresh_pane(&mut self) {
        match self.tools.pane {
            Pane::Console => {}
            Pane::Elements => {
                self.ask(InspectAsk::Tree(self.tools.unfolded.clone()));
                if let Some(node) = self.tools.node {
                    self.ask(InspectAsk::Node(node));
                }
            }
            Pane::Network => self.ask(InspectAsk::Requests),
            Pane::Storage => self.ask(InspectAsk::Storage),
            Pane::Speed => self.ask(InspectAsk::Speed),
        }
    }

    /// The page of `tab` was replaced by another.
    pub(super) fn tools_page_changed(&mut self, tab: TabId) {
        if self.tools.told == Some(tab) {
            self.tools.forget_page();
            self.refresh_pane();
        }
    }

    pub(super) fn tools_answer(&mut self, tab: TabId, reply: InspectReply) -> bool {
        if self.tools.told != Some(tab) {
            return false;
        }
        match reply {
            InspectReply::Changed { page, network } => {
                if page && matches!(self.tools.pane, Pane::Elements | Pane::Storage) || network && matches!(self.tools.pane, Pane::Network) || self.tools.pane == Pane::Speed {
                    self.refresh_pane();
                }
                return false;
            }
            InspectReply::Tree(rows) => {
                if self.tools.unfolded.is_empty() && !rows.is_empty() {
                    // The page's own element and its body show what they hold from the start.
                    self.tools.unfolded.insert(rows[0].id);
                    self.ask(InspectAsk::Tree(self.tools.unfolded.clone()));
                } else if self.tools.unfolded.len() == 1
                    && let Some(body) = rows.iter().find(|row| matches!(&row.kind, RowKind::Element { tag, .. } if tag == "body"))
                {
                    self.tools.unfolded.insert(body.id);
                    self.ask(InspectAsk::Tree(self.tools.unfolded.clone()));
                }
                self.tools.tree = rows;
            }
            InspectReply::Node(facts) => {
                if let Some(facts) = &facts
                    && self.tools.reveal
                {
                    let around = facts.path.len().saturating_sub(1);
                    let before = self.tools.unfolded.len();
                    self.tools.unfolded.extend(facts.path[..around].iter().map(|(id, _)| *id));
                    if self.tools.unfolded.len() != before || self.tools.tree.is_empty() {
                        self.ask(InspectAsk::Tree(self.tools.unfolded.clone()));
                    }
                }
                self.tools.node = facts.as_ref().and(self.tools.node);
                self.tools.facts = facts;
            }
            InspectReply::Found(nodes) => {
                self.tools.found = nodes;
                self.tools.found_at = 0;
                if let Some(&first) = self.tools.found.first() {
                    self.select_node(first);
                }
            }
            InspectReply::Requests(requests) => self.tools.requests = requests,
            InspectReply::Reply { id, text } => {
                if self.tools.request == Some(id) {
                    self.tools.reply = text;
                }
            }
            InspectReply::Storage(facts) => self.tools.storage = facts,
            InspectReply::Speed(facts) => self.tools.speed = Some(facts),
        }
        true
    }

    /// Whether the pointer moved onto another part of the panel, or over the page while picking.
    pub(super) fn tools_hover(&self, before: (f32, f32), after: (f32, f32)) -> bool {
        self.tools.open && (self.tools.act_at(before) != self.tools.act_at(after) || self.tools.picking && self.page.contains(after))
    }

    /// The panel's share of an event. `None` lets it through.
    pub(super) fn tools_event(&mut self, event: &WindowEvent) -> Option<bool> {
        if !self.tools.open || self.menu.is_some() || self.settings_open {
            return None;
        }
        match event {
            WindowEvent::MouseMove { x, y, .. } if self.tools.resizing => {
                self.mouse = (*x as f32, *y as f32);
                let card = self.tools_card()?;
                let side = self.registry.borrow().settings().tools_side;
                let size = match side {
                    ToolsSide::Bottom => card.bottom() - self.mouse.1,
                    ToolsSide::Left => self.mouse.0 - card.x,
                    ToolsSide::Right => card.right() - self.mouse.0,
                };
                let size = size.round().clamp(120.0, 2000.0) as u32;
                self.registry.borrow_mut().change_settings(|s| if side == ToolsSide::Bottom { s.tools_height = size } else { s.tools_width = size });
                Some(true)
            }
            WindowEvent::MouseButton { button: MouseButton::Left, pressed: false, .. } if self.tools.resizing => {
                self.tools.resizing = false;
                Some(true)
            }
            WindowEvent::MouseButton { button, pressed: true, x, y, .. } => {
                let at = (*x as f32, *y as f32);
                if self.over_tools(at) {
                    self.tools.field = None;
                    return None;
                }
                self.mouse = at;
                if let Some(act) = self.tools.act_at(at).cloned() {
                    self.page_focus = false;
                    self.editing = false;
                    self.focus = None;
                    if act != Act::Card {
                        self.tools.field = None;
                    }
                    return Some(*button != MouseButton::Left || self.tools_act(act));
                }
                self.tools.field = None;
                if self.tools.picking && *button == MouseButton::Left && self.on_page(at) {
                    self.tools.picking = false;
                    if let Some(node) = self.node_under_pointer() {
                        self.select_node(node);
                    }
                    return Some(true);
                }
                None
            }
            WindowEvent::Scroll(scroll) => {
                if self.over_tools(self.mouse) {
                    return None;
                }
                let &(_, list, max) = self.tools.lists.iter().rev().find(|(area, ..)| area.contains(self.mouse))?;
                // The console holds on to its newest line, so it counts from the end.
                let turn = if list == List::Main(Pane::Console) { scroll.delta_y } else { -scroll.delta_y } as f32;
                let place = self.tools.scroll.entry(list).or_default();
                let before = *place;
                *place = (*place + turn).clamp(0.0, max);
                Some(*place != before)
            }
            WindowEvent::KeyInput { key: KeyCode::Escape, pressed: true, .. } if self.tools.picking => {
                self.tools.picking = false;
                Some(true)
            }
            WindowEvent::KeyInput { key: KeyCode::C, pressed: true, modifiers } if modifiers.command() && !modifiers.shift && !self.editing && !self.page_focus && self.tools.field.is_none_or(|field| !self.tools_input(field).edit.has_selection()) => {
                let text = self.marked_text()?;
                let _ = aurea::window::clipboard::set_text(&text);
                Some(false)
            }
            WindowEvent::KeyInput { .. } | WindowEvent::TextInput { .. } | WindowEvent::ImePreedit { .. } => self.tools_typing(event),
            _ => None,
        }
    }

    /// Whether a site's panel or the address bar's list lies over the panel at `at`.
    fn over_tools(&self, at: (f32, f32)) -> bool {
        self.hits.at(at).is_some() || self.page_panel().is_some_and(|(panel, _)| panel.contains(at))
    }

    fn tools_input(&self, field: Field) -> &TextInput {
        match field {
            Field::Prompt => &self.tools.prompt,
            Field::Filter => &self.tools.filter,
            Field::Style => &self.tools.style,
        }
    }

    fn marked_text(&self) -> Option<String> {
        let number = self.tools.marked.filter(|_| self.tools.pane == Pane::Console)?;
        self.tools.consoles.get(&self.selected()?)?.lines.iter().find(|line| line.number == number).map(|line| line.text.clone())
    }

    fn tools_typing(&mut self, event: &WindowEvent) -> Option<bool> {
        let field = self.tools.field.filter(|_| !self.editing && !self.page_focus && self.rename.is_none())?;
        if let WindowEvent::KeyInput { key, pressed: true, modifiers } = event
            && self.tools.prompt.edit.preedit().is_empty()
        {
            match key {
                KeyCode::Up | KeyCode::Down if field == Field::Prompt => return Some(self.recall(*key == KeyCode::Up)),
                KeyCode::Tab | KeyCode::Right if field == Field::Prompt && !modifiers.shift => {
                    let ending = self.suggested().filter(|_| self.tools.prompt.edit.caret() == self.tools.prompt.text.len());
                    if let Some(ending) = ending {
                        self.tools.prompt = TextInput::at_end(&format!("{}{ending}", self.tools.prompt.text));
                        return Some(true);
                    }
                    if *key == KeyCode::Tab {
                        return Some(false);
                    }
                }
                KeyCode::L if field == Field::Prompt && modifiers.command() => return Some(self.tools_act(Act::Clear)),
                _ => {}
            }
        }
        match self.tools.input(field).event(event)? {
            Edit::Submit => Some(self.submit_tools(field)),
            Edit::Cancel => {
                self.tools.field = None;
                Some(true)
            }
            Edit::Changed => {
                if field == Field::Prompt {
                    self.tools.recalled = None;
                }
                Some(true)
            }
            Edit::Quiet => Some(false),
        }
    }

    fn submit_tools(&mut self, field: Field) -> bool {
        match field {
            Field::Prompt => {
                let source = std::mem::take(&mut self.tools.prompt).text;
                if source.trim().is_empty() {
                    return true;
                }
                if let Some(tab) = self.selected() {
                    self.tools.consoles.entry(tab).or_default().push("input".into(), source.clone());
                }
                if self.tools.history.last() != Some(&source) {
                    self.tools.history.push(source.clone());
                    if self.tools.history.len() > MAX_HISTORY {
                        self.tools.history.remove(0);
                    }
                }
                self.tools.recalled = None;
                self.tools.scroll.remove(&List::Main(Pane::Console));
                self.ask(InspectAsk::Run { source, node: self.tools.node });
            }
            Field::Filter if self.tools.pane == Pane::Elements => {
                // Enter again goes on to the next one found.
                let known = self.tools.found.get(self.tools.found_at).is_some_and(|node| Some(*node) == self.tools.node);
                if known && self.tools.found.len() > 1 {
                    self.tools.found_at = (self.tools.found_at + 1) % self.tools.found.len();
                    self.select_node(self.tools.found[self.tools.found_at]);
                } else {
                    self.ask(InspectAsk::Find(self.tools.filter.text.clone()));
                }
            }
            Field::Filter => {}
            Field::Style => {
                let text = self.tools.style.text.trim().trim_end_matches(';').to_string();
                if let (Some((name, value)), Some(facts)) = (text.split_once(':'), &self.tools.facts) {
                    let edit = NodeEdit::Style(name.trim().to_string(), value.trim().to_string());
                    let node = facts.id;
                    self.tools.style = TextInput::default();
                    self.ask(InspectAsk::Edit { node, edit });
                    self.refresh_pane();
                }
            }
        }
        true
    }

    /// Puts an earlier line in the prompt.
    fn recall(&mut self, back: bool) -> bool {
        let count = self.tools.history.len();
        let at = match (self.tools.recalled, back) {
            (None, true) => count.checked_sub(1),
            (None, false) => None,
            (Some(at), true) => Some(at.saturating_sub(1)),
            (Some(at), false) => Some(at + 1).filter(|at| *at < count),
        };
        if at.is_none() && self.tools.recalled.is_none() {
            return false;
        }
        self.tools.recalled = at;
        self.tools.prompt = TextInput::at_end(at.map_or("", |at| &self.tools.history[at]));
        true
    }

    /// How an earlier line that starts like the prompt goes on.
    fn suggested(&self) -> Option<String> {
        let typed = &self.tools.prompt.text;
        if typed.is_empty() {
            return None;
        }
        self.tools.history.iter().rev().find_map(|line| line.strip_prefix(typed.as_str()).filter(|rest| !rest.is_empty())).map(str::to_string)
    }

    fn tools_act(&mut self, act: Act) -> bool {
        match act {
            Act::Card => {}
            Act::Edge => self.tools.resizing = true,
            Act::Pane(pane) => {
                self.tools.pane = pane;
                self.tools.picking = false;
                self.tools.filter = TextInput::default();
                self.focus_tools_field(Field::Prompt, Pane::Console);
                self.refresh_pane();
            }
            Act::Side(side) => self.registry.borrow_mut().change_settings(|s| s.tools_side = side),
            Act::Close => {
                self.toggle_tools();
            }
            Act::Clear => {
                self.tools.scroll.remove(&List::Main(self.tools.pane));
                match self.tools.pane {
                    Pane::Network => {
                        self.tools.request = None;
                        self.ask(InspectAsk::ClearRequests);
                    }
                    _ => {
                        if let Some(tab) = self.selected() {
                            self.tools.consoles.remove(&tab);
                        }
                    }
                }
            }
            Act::Level(level) => self.tools.level = level,
            Act::Kind(kind) => self.tools.kind = kind,
            Act::Store(store) => self.tools.store = store,
            Act::Field(field) => self.focus_tools_field(field, self.tools.pane),
            Act::Line(number) => {
                self.tools.marked = Some(number);
                if !self.tools.opened.remove(&number) {
                    self.tools.opened.insert(number);
                }
            }
            Act::Node(node) => {
                self.select_node(node);
                self.tools.reveal = false;
            }
            Act::Fold(node) => {
                if !self.tools.unfolded.remove(&node) {
                    self.tools.unfolded.insert(node);
                }
                self.ask(InspectAsk::Tree(self.tools.unfolded.clone()));
            }
            Act::Pick => {
                self.toggle_picking();
            }
            Act::Computed(on) => {
                self.tools.computed = on;
                self.tools.scroll.remove(&List::Beside(Pane::Elements));
            }
            Act::Unset(property) => {
                if let Some(node) = self.tools.facts.as_ref().map(|facts| facts.id) {
                    self.ask(InspectAsk::Edit { node, edit: NodeEdit::Style(property, String::new()) });
                    self.refresh_pane();
                }
            }
            Act::Request(id) => {
                let again = self.tools.request == Some(id);
                self.tools.request = (!again).then_some(id);
                self.tools.reply = None;
                self.tools.scroll.remove(&List::Beside(Pane::Network));
                if !again {
                    self.ask(InspectAsk::Reply(id));
                }
            }
            Act::Reply(on) => {
                self.tools.show_reply = on;
                self.tools.scroll.remove(&List::Beside(Pane::Network));
            }
            Act::Forget(at) => {
                let facts = &self.tools.storage;
                let ask = match self.tools.store {
                    Store::Local => facts.local.get(at).map(|(key, _)| InspectAsk::RemoveItem { key: key.clone(), session: false }),
                    Store::Session => facts.session.get(at).map(|(key, _)| InspectAsk::RemoveItem { key: key.clone(), session: true }),
                    Store::Cookies => facts.cookies.get(at).cloned().map(InspectAsk::RemoveCookie),
                };
                if let Some(ask) = ask {
                    self.ask(ask);
                    self.refresh_pane();
                }
            }
        }
        true
    }

    /// The pointer over the panel, or while an element is picked.
    pub(super) fn tools_cursor(&self) -> Option<aurea::CursorIcon> {
        if !self.tools.open {
            return None;
        }
        if self.tools.picking && self.on_page(self.mouse) {
            return Some(aurea::CursorIcon::Crosshair);
        }
        let bottom = self.registry.borrow().settings().tools_side == ToolsSide::Bottom;
        match self.tools.act_at(self.mouse)? {
            Act::Edge if bottom => Some(aurea::CursorIcon::ResizeVertical),
            Act::Edge => Some(aurea::CursorIcon::ResizeHorizontal),
            Act::Field(_) => Some(aurea::CursorIcon::Text),
            _ => None,
        }
    }

    fn node_under_pointer(&self) -> Option<usize> {
        self.node_at_point(self.mouse)
    }

    pub(super) fn node_at_point(&self, at: (f32, f32)) -> Option<usize> {
        let frame = self.surfaces.as_ref()?.frame(self.selected()?)?;
        frame.node_at(self.page_point_at(at)?)
    }

    /// The box of the element to mark on the page, in the window.
    fn marked_box(&self) -> Option<(usize, Area)> {
        let node = if self.tools.picking && self.on_page(self.mouse) { self.node_under_pointer() } else { self.tools.marked_node(self.mouse) }?;
        let tab = self.selected()?;
        let frame = self.surfaces.as_ref()?.frame(tab)?;
        let scroll = self.scroll_of(tab);
        let of = |wanted: usize| {
            frame.element_boxes().iter().filter(|(id, _)| *id == wanted).map(|(_, [x, y, w, h])| Area::new(self.page.x + x, self.page.y + y - scroll, *w, *h)).reduce(|a, b| a.union(b))
        };
        Some((node, of(node)?))
    }
}

/// The box and name of the element the pointer is on, over the page.
pub(super) fn draw_mark(ctx: &mut dyn DrawingContext, shell: &Shell, page: Area, theme: &Theme) -> AureaResult<()> {
    let Some((_, area)) = shell.tools.open.then(|| shell.marked_box()).flatten() else { return Ok(()) };
    let shown = area.clipped(page);
    if shown.w <= 0.0 || shown.h <= 0.0 {
        return Ok(());
    }
    draw::fill(ctx, shown, draw::tint(theme.accent, 60))?;
    draw::outline(ctx, shown, 1.0, theme.accent)?;
    let font = Font::new(mono_family(), 11.0);
    let size = format!("{:.0} × {:.0}", area.w, area.h);
    let w = ctx.measure_text(&size, &font)?.width + 12.0;
    let y = if shown.y - 20.0 >= page.y { shown.y - 20.0 } else { (shown.bottom() + 2.0).min(page.bottom() - 18.0) };
    let tag = Area::new(shown.x.min(page.right() - w).max(page.x), y, w, 18.0);
    draw::round(ctx, tag, 4.0, theme.accent)?;
    draw::centred(ctx, &size, tag, &font, theme.on_accent)
}

fn mono_family() -> &'static str {
    if cfg!(windows) {
        "Consolas"
    } else if cfg!(target_os = "macos") {
        "Menlo"
    } else {
        "DejaVuSansMono"
    }
}

/// The colours markup and styles are written in.
struct Inks {
    tag: Color,
    name: Color,
    value: Color,
}

impl Inks {
    fn of(theme: &Theme) -> Self {
        if theme.is_dark {
            Self { tag: Color::rgb(125, 180, 255), name: Color::rgb(200, 160, 250), value: Color::rgb(150, 210, 150) }
        } else {
            Self { tag: Color::rgb(30, 90, 190), name: Color::rgb(125, 55, 175), value: Color::rgb(25, 115, 55) }
        }
    }
}

/// Draws the panel and notes what is where.
struct Pen<'a> {
    ctx: &'a mut dyn DrawingContext,
    theme: &'a Theme,
    inks: Inks,
    lang: Lang,
    ui: Font,
    mono: Font,
    /// The width of a character of `mono`.
    column: f32,
    mouse: (f32, f32),
    regions: Vec<(Area, Act)>,
    lists: Vec<(Area, List, f32)>,
    caret: Option<Rect>,
}

impl Pen<'_> {
    fn hot(&self, area: Area) -> bool {
        area.contains(self.mouse)
    }

    /// `text` in the code font, centred on the row at `y`; returns where it ends.
    fn code(&mut self, text: &str, x: f32, y: f32, right: f32, ink: Color) -> AureaResult<f32> {
        if x >= right || text.is_empty() {
            return Ok(x);
        }
        let ascii = text.is_ascii();
        // Only what fits is shaped: a row can hold a very long value.
        let room = ((right - x) / self.column) as usize + 1;
        let cut = if ascii { text.len() > room } else { text.chars().count() > room };
        let shown: std::borrow::Cow<'_, str> = if cut { text.chars().take(room.saturating_sub(1)).chain(['…']).collect::<String>().into() } else { text.into() };
        draw::text(self.ctx, &shown, x, y + (ROW - self.mono.size) / 2.0, &self.mono, ink)?;
        let w = if shown.is_ascii() { shown.len() as f32 * self.column } else { self.ctx.measure_text(&shown, &self.mono)?.width };
        Ok(x + w)
    }

    fn word(&mut self, text: &str) -> AureaResult<f32> {
        Ok(self.ctx.measure_text(text, &self.ui)?.width)
    }

    /// A button with words on it, ending at `right`; returns its left edge.
    fn chip_left_of(&mut self, right: f32, y: f32, text: &str, active: bool, act: Act) -> AureaResult<f32> {
        let w = self.word(text)? + 20.0;
        let area = Area::new(right - w, y, w, 26.0);
        self.chip(area, text, active, act)?;
        Ok(area.x)
    }

    fn chip(&mut self, area: Area, text: &str, active: bool, act: Act) -> AureaResult<()> {
        let hot = self.hot(area);
        if active || hot {
            draw::round(self.ctx, area, 7.0, if active { self.theme.pressed } else { self.theme.hover })?;
        }
        draw::centred(self.ctx, text, area, &self.ui, if active { self.theme.text } else { self.theme.dim })?;
        self.regions.push((area, act));
        Ok(())
    }

    /// Chips in a row from `x`; returns where they end.
    fn chips(&mut self, mut x: f32, y: f32, right: f32, items: Vec<(String, bool, Act)>) -> AureaResult<f32> {
        for (text, active, act) in items {
            let w = self.word(&text)? + 20.0;
            if x + w > right {
                break;
            }
            self.chip(Area::new(x, y, w, 26.0), &text, active, act)?;
            x += w + 2.0;
        }
        Ok(x)
    }

    fn field(&mut self, area: Area, input: &mut TextInput, field: Field, focused: Option<Field>, hint: &str, code: bool) -> AureaResult<()> {
        let font = if code { self.mono.clone() } else { self.ui.clone() };
        let active = focused == Some(field);
        draw::round(self.ctx, area, 7.0, self.theme.field)?;
        if active {
            draw::round_outline(self.ctx, area, 7.0, 1.0, self.theme.accent)?;
        }
        let inner = Area::new(area.x + 10.0, area.y, (area.w - 20.0).max(0.0), area.h);
        if active {
            self.caret = Some(view::text_field(self.ctx, area, inner, input, hint, &font, self.theme)?);
        } else if input.text.is_empty() {
            draw::label(self.ctx, hint, inner, &font, self.theme.faint)?;
        } else {
            draw::label(self.ctx, &input.text, inner, &font, self.theme.text)?;
        }
        self.regions.push((area, Act::Field(field)));
        Ok(())
    }

    /// Clips to `body` and runs `rows` with the first row, one past the last, and the offset of
    /// the rows, for `count` rows scrolled by the list's place.
    fn list(&mut self, body: Area, list: List, count: usize, place: &mut HashMap<List, f32>, mut row: impl FnMut(&mut Self, usize, f32) -> AureaResult<()>) -> AureaResult<()> {
        let max = (count as f32 * ROW - body.h).max(0.0);
        let scroll = place.entry(list).or_default();
        *scroll = scroll.clamp(0.0, max);
        let scroll = *scroll;
        self.lists.push((body, list, max));
        self.ctx.save()?;
        let drawn = (|| {
            self.ctx.clip_rect(body.rect())?;
            let first = (scroll / ROW) as usize;
            let last = (((scroll + body.h) / ROW).ceil() as usize).min(count);
            let known = self.regions.len();
            for i in first..last {
                row(self, i, body.y + i as f32 * ROW - scroll)?;
            }
            // What is scrolled out is not there to click.
            for (area, _) in &mut self.regions[known..] {
                *area = area.clipped(body);
            }
            if max > 0.0 {
                let h = (body.h * body.h / (body.h + max)).max(24.0);
                let bar = Area::new(body.right() - 5.0, body.y + (body.h - h) * scroll / max, 3.0, h);
                draw::round(self.ctx, bar, 1.5, self.theme.border)?;
            }
            Ok(())
        })();
        self.ctx.restore()?;
        drawn
    }

    fn line_under(&mut self, area: Area) -> AureaResult<()> {
        draw::fill(self.ctx, Area::new(area.x, area.bottom() - 1.0, area.w, 1.0), self.theme.border)
    }

    fn empty(&mut self, body: Area, text: Text) -> AureaResult<()> {
        let words = self.lang.text(text);
        draw::label(self.ctx, words, Area::new(body.x + PAD, body.y + 4.0, (body.w - 2.0 * PAD).max(0.0), 28.0), &self.ui, self.theme.faint)
    }
}

/// The panel in `card`. Returns the caret of the field being typed in.
pub(super) fn draw_panel(ctx: &mut dyn DrawingContext, card: Area, shell: &mut Shell, floating: bool, ui: &Font, theme: &Theme) -> AureaResult<Option<Rect>> {
    let settings = shell.registry.borrow().settings();
    let side = settings.tools_side;
    if floating {
        draw::shadow(ctx, card, super::dock_view::ISLAND_RADIUS, theme.shadow)?;
        draw::round(ctx, card, super::dock_view::ISLAND_RADIUS, theme.surface)?;
        draw::round_outline(ctx, card, super::dock_view::ISLAND_RADIUS, 1.0, theme.border)?;
    } else {
        draw::fill(ctx, card, theme.surface)?;
        let edge = match side {
            ToolsSide::Bottom => Area::new(card.x, card.y, card.w, 1.0),
            ToolsSide::Left => Area::new(card.right() - 1.0, card.y, 1.0, card.h),
            ToolsSide::Right => Area::new(card.x, card.y, 1.0, card.h),
        };
        draw::fill(ctx, edge, theme.border)?;
    }
    let mono = Font::new(mono_family(), 12.0);
    let column = ctx.measure_text("0000000000", &mono)?.width / 10.0;
    let suggested = shell.suggested();
    let selected = shell.selected();
    let mouse = shell.mouse;
    let tools = &mut shell.tools;
    let mut pen = Pen { ctx, theme, inks: Inks::of(theme), lang: shell.lang, ui: ui.clone(), mono, column, mouse, regions: vec![(card, Act::Card)], lists: Vec::new(), caret: None };
    let empty = Console::default();
    let console = selected.and_then(|tab| tools.consoles.remove(&tab)).unwrap_or(empty);

    pen.ctx.save()?;
    let drawn = (|| {
        pen.ctx.clip_rect(card.rect())?;
        let body = head(&mut pen, card, tools, &console, side)?;
        match tools.pane {
            Pane::Console => console_pane(&mut pen, body, tools, &console, suggested.as_deref()),
            Pane::Elements => elements_pane(&mut pen, body, tools),
            Pane::Network => network_pane(&mut pen, body, tools),
            Pane::Storage => storage_pane(&mut pen, body, tools),
            Pane::Speed => speed_pane(&mut pen, body, tools),
        }
    })();
    pen.ctx.restore()?;
    // The edge that resizes the panel lies over everything else.
    let edge = match side {
        ToolsSide::Bottom => Area::new(card.x, card.y - 2.0, card.w, 6.0),
        ToolsSide::Left => Area::new(card.right() - 4.0, card.y, 6.0, card.h),
        ToolsSide::Right => Area::new(card.x - 2.0, card.y, 6.0, card.h),
    };
    pen.regions.push((edge, Act::Edge));
    tools.regions = pen.regions;
    tools.lists = pen.lists;
    if let Some(tab) = selected {
        tools.consoles.insert(tab, console);
    }
    drawn?;
    Ok(pen.caret)
}

/// The tabs, the pane's own controls and the panel's buttons. Returns the room below.
fn head(pen: &mut Pen<'_>, card: Area, tools: &mut DevTools, console: &Console, side: ToolsSide) -> AureaResult<Area> {
    let y = card.y + (HEAD - 26.0) / 2.0;
    let button = |right: f32| Area::new(right - 26.0, y, 26.0, 26.0);
    let close = button(card.right() - 8.0);
    let hot = if pen.hot(close) { 1.0 } else { 0.0 };
    view::button(pen.ctx, close, Icon::Close, true, hot, pen.theme)?;
    pen.regions.push((close, Act::Close));
    let mut right = close.x - 2.0;
    for (to, own) in [(ToolsSide::Right, 2), (ToolsSide::Bottom, 1), (ToolsSide::Left, 0)] {
        let area = button(right);
        if pen.hot(area) {
            draw::round(pen.ctx, area, 7.0, pen.theme.hover)?;
        }
        // A small window with the panel's part filled.
        let ink = if side == to { pen.theme.accent } else { pen.theme.dim };
        let mark = Area::new(area.x + 7.0, area.y + 7.5, 12.0, 11.0);
        draw::round_outline(pen.ctx, mark, 2.0, 1.0, ink)?;
        let part = match own {
            0 => Area::new(mark.x, mark.y, 4.5, mark.h),
            1 => Area::new(mark.x, mark.y + 6.5, mark.w, 4.5),
            _ => Area::new(mark.x + 7.5, mark.y, 4.5, mark.h),
        };
        draw::fill(pen.ctx, part, ink)?;
        pen.regions.push((area, Act::Side(to)));
        right = area.x;
    }
    right -= 6.0;

    let errors = console.count("error");
    let mut x = card.x + 8.0;
    // The tabs stand closer when the panel is narrow.
    let mut words = if errors > 0 { 26.0 } else { 0.0 };
    for (_, name) in PANES {
        words += pen.word(pen.lang.text(name))? + 2.0;
    }
    let side_pad = ((right - x - words) / 10.0 - 0.5).clamp(5.0, 11.0);
    for (pane, name) in PANES {
        let name = pen.lang.text(name);
        let badge = if pane == Pane::Console && errors > 0 { errors.min(99).to_string() } else { String::new() };
        let words = pen.word(name)?;
        let extra = if badge.is_empty() { 0.0 } else { pen.word(&badge)? + 16.0 };
        let area = Area::new(x, y, words + extra + 2.0 * side_pad, 26.0);
        if area.right() > right {
            break;
        }
        let active = tools.pane == pane;
        if active {
            draw::round(pen.ctx, area, 7.0, pen.theme.raised)?;
            draw::round(pen.ctx, Area::new(area.x + side_pad, area.bottom() - 1.0, area.w - 2.0 * side_pad, 2.0), 1.0, pen.theme.accent)?;
        } else if pen.hot(area) {
            draw::round(pen.ctx, area, 7.0, pen.theme.hover)?;
        }
        let ink = if active { pen.theme.text } else { pen.theme.dim };
        draw::label(pen.ctx, name, Area::new(area.x + side_pad, area.y, words + 1.0, area.h), &pen.ui, ink)?;
        if !badge.is_empty() {
            let spot = Area::new(area.x + side_pad + words + 6.0, area.y + 5.0, extra - 6.0, 16.0);
            draw::round(pen.ctx, spot, 8.0, draw::mix(pen.theme.surface, pen.theme.error, 0.16))?;
            draw::centred(pen.ctx, &badge, spot, &pen.ui, pen.theme.error)?;
        }
        pen.regions.push((area, Act::Pane(pane)));
        x = area.right() + 2.0;
    }
    pen.line_under(Area::new(card.x, card.y, card.w, HEAD))?;
    let mut body = Area::new(card.x, card.y + HEAD, card.w, (card.h - HEAD).max(0.0));
    if tools.pane == Pane::Speed {
        return Ok(body);
    }
    // The pane's own controls stand beside the tabs when they fit, else in a row of their own.
    let (left, right, y) = if card.w >= WIDE {
        (x + 12.0, right, y)
    } else {
        let row = Area::new(body.x, body.y, body.w, 36.0);
        pen.line_under(row)?;
        body = Area::new(body.x, row.bottom(), body.w, (body.h - row.h).max(0.0));
        (card.x + 8.0, card.right() - 8.0, row.y + 5.0)
    };
    let word = |pen: &Pen<'_>, text: Text| pen.lang.text(text).to_string();
    let (mut items, mut end) = (Vec::new(), right);
    match tools.pane {
        Pane::Console => {
            end = pen.chip_left_of(right, y, pen.lang.text(Text::ConsoleClear), false, Act::Clear)? - 4.0;
            let counted = |name: String, count: usize| if count > 0 { format!("{name} {count}") } else { name };
            items = vec![
                (word(pen, Text::ToolsAll), tools.level == Level::All, Act::Level(Level::All)),
                (counted(word(pen, Text::ToolsErrors), errors), tools.level == Level::Errors, Act::Level(Level::Errors)),
                (counted(word(pen, Text::ToolsWarnings), console.count("warn")), tools.level == Level::Warnings, Act::Level(Level::Warnings)),
            ];
        }
        Pane::Elements => end = pen.chip_left_of(right, y, pen.lang.text(Text::ToolsPick), tools.picking, Act::Pick)? - 4.0,
        Pane::Network => {
            end = pen.chip_left_of(right, y, pen.lang.text(Text::ConsoleClear), false, Act::Clear)? - 4.0;
            items = KINDS.iter().enumerate().map(|(i, (_, name))| (word(pen, *name), tools.kind == i, Act::Kind(i))).collect();
        }
        Pane::Storage => {
            items = [(Store::Local, Text::ToolsLocal), (Store::Session, Text::ToolsSession), (Store::Cookies, Text::ToolsCookies)].into_iter().map(|(store, name)| (word(pen, name), tools.store == store, Act::Store(store))).collect();
        }
        Pane::Speed => {}
    }
    let mut widths = 0.0;
    for (text, ..) in &items {
        widths += pen.word(text)? + 22.0;
    }
    let start = (end - widths).max(left);
    if tools.pane != Pane::Storage {
        let room = (start - 6.0 - left).min(220.0);
        if room >= 70.0 {
            let hint = pen.lang.text(if tools.pane == Pane::Elements { Text::ToolsFind } else { Text::ToolsFilter });
            let area = Area::new(start - 6.0 - room, y, room, 26.0);
            let focused = tools.field;
            pen.field(area, &mut tools.filter, Field::Filter, focused, hint, false)?;
        }
    }
    pen.chips(start, y, end, items)?;
    Ok(body)
}

/// `text` cut into rows of at most `columns`, wide letters counting twice.
fn wrapped(text: &str, columns: usize) -> Vec<&str> {
    let columns = columns.max(8);
    let mut out = Vec::new();
    for line in text.split('\n') {
        let line = line.trim_end_matches('\r');
        let (mut start, mut used) = (0, 0);
        for (at, c) in line.char_indices() {
            let w = if c as u32 >= 0x1100 { 2 } else { 1 };
            if used + w > columns {
                out.push(&line[start..at]);
                (start, used) = (at, 0);
            }
            used += w;
        }
        out.push(&line[start..]);
    }
    out
}

fn console_pane(pen: &mut Pen<'_>, body: Area, tools: &mut DevTools, console: &Console, suggested: Option<&str>) -> AureaResult<()> {
    let prompt = Area::new(body.x, body.bottom() - 34.0, body.w, 34.0);
    let list = Area::new(body.x, body.y, body.w, (body.h - prompt.h).max(0.0));
    let left = list.x + 30.0;
    let right = list.right() - PAD;
    let columns = ((right - left) / pen.column) as usize;
    let shown: Vec<(&Line, Vec<&str>)> = console
        .lines
        .iter()
        .filter(|line| tools.shows(line))
        .map(|line| {
            let whole = tools.opened.contains(&line.number);
            let first = line.text.split('\n').next().unwrap_or_default();
            (line, if whole { wrapped(&line.text, columns) } else { vec![first] })
        })
        .collect();
    let rows: usize = shown.iter().map(|(_, rows)| rows.len()).sum();
    let max = (rows as f32 * ROW - list.h).max(0.0);
    let scroll = tools.scroll.entry(List::Main(Pane::Console)).or_default();
    *scroll = scroll.clamp(0.0, max);
    // Few messages start at the top; many keep the newest at the bottom.
    let mut y = if max > 0.0 { list.bottom() - rows as f32 * ROW + *scroll } else { list.y };
    pen.lists.push((list, List::Main(Pane::Console), max));
    if shown.is_empty() {
        pen.empty(list, Text::NoConsoleMessages)?;
    }
    pen.ctx.save()?;
    let drawn = (|| -> AureaResult<()> {
        pen.ctx.clip_rect(list.rect())?;
        for (line, rows) in &shown {
            let area = Area::new(list.x, y, list.w, rows.len() as f32 * ROW);
            y = area.bottom();
            if area.bottom() < list.y || area.y > list.bottom() {
                continue;
            }
            let (ground, ink, mark) = match line.level.as_str() {
                "error" => (Some(pen.theme.error), pen.theme.error, Some(Icon::Close)),
                "warn" => (Some(pen.theme.warn), pen.theme.warn, Some(Icon::Warning)),
                "input" => (None, pen.theme.dim, Some(Icon::ChevronRight)),
                "result" => (None, pen.inks.value, None),
                "debug" => (None, pen.theme.dim, None),
                _ => (None, pen.theme.text, None),
            };
            let visible = area.clipped(list);
            if let Some(ground) = ground {
                draw::fill(pen.ctx, visible, draw::mix(pen.theme.surface, ground, 0.1))?;
            }
            if pen.hot(visible) {
                draw::fill(pen.ctx, visible, draw::tint(pen.theme.hover, 90))?;
            }
            let more = rows.len() == 1 && (line.text.contains('\n') || line.text.chars().count() > columns);
            let spot = Area::new(area.x + 9.0, area.y + 3.0, 14.0, 14.0);
            if line.times > 1 {
                draw::centred(pen.ctx, &line.times.min(999).to_string(), Area::new(area.x + 2.0, area.y, 26.0, ROW), &pen.ui, pen.theme.dim)?;
            } else if let Some(mark) = mark {
                icons::draw(pen.ctx, spot, mark, ink)?;
            } else if more || rows.len() > 1 {
                icons::draw(pen.ctx, spot, if more { Icon::ChevronRight } else { Icon::ChevronDown }, pen.theme.dim)?;
            }
            for (i, row) in rows.iter().enumerate() {
                let top = area.y + i as f32 * ROW;
                if top + ROW >= list.y && top <= list.bottom() {
                    pen.code(row, left, top, right, ink)?;
                }
            }
            pen.regions.push((visible, Act::Line(line.number)));
        }
        Ok(())
    })();
    pen.ctx.restore()?;
    drawn?;

    draw::fill(pen.ctx, Area::new(prompt.x, prompt.y, prompt.w, 1.0), pen.theme.border)?;
    icons::draw(pen.ctx, Area::new(prompt.x + 9.0, prompt.y + 10.0, 14.0, 14.0), Icon::ChevronRight, pen.theme.accent)?;
    let inner = Area::new(left, prompt.y, (right - left).max(0.0), prompt.h);
    if tools.field == Some(Field::Prompt) {
        if let Some(rest) = suggested {
            let start = left + pen.ctx.measure_text(&tools.prompt.text, &pen.mono)?.width;
            pen.code(rest, start, prompt.y + 7.0, right, pen.theme.faint)?;
        }
        pen.caret = Some(view::text_field(pen.ctx, prompt, inner, &mut tools.prompt, "", &pen.mono, pen.theme)?);
    } else if tools.prompt.text.is_empty() {
        let hint = pen.lang.text(Text::ToolsPrompt);
        draw::label(pen.ctx, hint, inner, &pen.ui, pen.theme.faint)?;
    } else {
        draw::label(pen.ctx, &tools.prompt.text, inner, &pen.mono, pen.theme.text)?;
    }
    pen.regions.push((prompt, Act::Field(Field::Prompt)));
    Ok(())
}

/// Splits `body` into the main part and the one beside it, or under it when it is narrow.
fn split(pen: &mut Pen<'_>, body: Area, share: f32) -> AureaResult<(Area, Area)> {
    if body.w >= TWO_COLUMNS {
        let w = (body.w * share).round();
        draw::fill(pen.ctx, Area::new(body.x + w, body.y, 1.0, body.h), pen.theme.border)?;
        Ok((Area::new(body.x, body.y, w, body.h), Area::new(body.x + w + 1.0, body.y, body.w - w - 1.0, body.h)))
    } else {
        let h = (body.h * 0.5).round();
        draw::fill(pen.ctx, Area::new(body.x, body.y + h, body.w, 1.0), pen.theme.border)?;
        Ok((Area::new(body.x, body.y, body.w, h), Area::new(body.x, body.y + h + 1.0, body.w, (body.h - h - 1.0).max(0.0))))
    }
}

fn elements_pane(pen: &mut Pen<'_>, body: Area, tools: &mut DevTools) -> AureaResult<()> {
    let (mut tree, beside) = split(pen, body, 0.56)?;
    if let Some(facts) = &tools.facts
        && tree.h > 80.0
    {
        // The way to the selected element, the nearest at the right when not all fit.
        let row = Area::new(tree.x, tree.bottom() - 26.0, tree.w, 26.0);
        tree.h -= row.h;
        draw::fill(pen.ctx, Area::new(row.x, row.y, row.w, 1.0), pen.theme.border)?;
        let (mut from, mut used) = (facts.path.len(), 0.0);
        while from > 0 {
            let w = facts.path[from - 1].1.chars().count() as f32 * pen.column + 24.0;
            if used + w > row.w - 2.0 * PAD && from < facts.path.len() {
                break;
            }
            used += w;
            from -= 1;
        }
        let mut x = row.x + PAD;
        for (i, (node, name)) in facts.path.iter().enumerate().skip(from) {
            let ink = if i + 1 == facts.path.len() { pen.theme.text } else { pen.theme.dim };
            let end = pen.code(name, x, row.y + 3.0, row.right() - PAD, ink)?;
            pen.regions.push((Area::new(x, row.y, end - x, row.h), Act::Node(*node)));
            x = end + 5.0;
            if i + 1 < facts.path.len() {
                icons::draw(pen.ctx, Area::new(x, row.y + 7.0, 12.0, 12.0), Icon::ChevronRight, pen.theme.faint)?;
                x += 17.0;
            }
        }
    }
    let selected = tools.node;
    if std::mem::take(&mut tools.reveal)
        && let Some(node) = selected
    {
        match tools.tree.iter().position(|row| row.id == node) {
            Some(at) => {
                let top = at as f32 * ROW;
                let place = tools.scroll.entry(List::Main(Pane::Elements)).or_default();
                if top < *place || top + ROW > *place + tree.h {
                    *place = (top - tree.h / 3.0).max(0.0);
                }
            }
            // It is not in the tree yet: once more when the tree is here.
            None => tools.reveal = true,
        }
    }
    let rows = &tools.tree;
    let list = Area::new(tree.x, tree.y + 4.0, tree.w, (tree.h - 4.0).max(0.0));
    pen.list(list, List::Main(Pane::Elements), rows.len(), &mut tools.scroll, |pen, i, y| {
        let row = &rows[i];
        let area = Area::new(list.x, y, list.w, ROW);
        if selected == Some(row.id) && !matches!(row.kind, RowKind::End(_)) {
            draw::fill(pen.ctx, area, draw::mix(pen.theme.surface, pen.theme.accent, 0.16))?;
            draw::fill(pen.ctx, Area::new(area.x, area.y, 2.0, area.h), pen.theme.accent)?;
        } else if pen.hot(area) {
            draw::fill(pen.ctx, area, pen.theme.hover)?;
        }
        pen.regions.push((area, Act::Node(row.id)));
        let fold = Area::new(list.x + 6.0 + (row.depth.min(40) as f32) * 14.0, y, 16.0, ROW);
        let mut x = fold.right() + 1.0;
        let right = area.right() - 8.0;
        let (tag_ink, text_ink, dim) = (pen.inks.tag, pen.theme.text, pen.theme.dim);
        let opened = match &row.kind {
            RowKind::Element { parts: true, open, .. } | RowKind::Shadow { open } => Some(*open),
            _ => None,
        };
        if let Some(open) = opened {
            icons::draw(pen.ctx, Area::new(fold.x + 2.0, y + 4.0, 12.0, 12.0), if open { Icon::ChevronDown } else { Icon::ChevronRight }, dim)?;
            pen.regions.push((fold, Act::Fold(row.id)));
        }
        match &row.kind {
            RowKind::Element { tag, attributes, parts, open, text } => {
                x = pen.code(&format!("<{tag}"), x, y, right, tag_ink)?;
                for (name, value) in attributes {
                    x = pen.code(&format!(" {name}"), x, y, right, pen.inks.name)?;
                    if !value.is_empty() {
                        x = pen.code("=", x, y, right, dim)?;
                        x = pen.code(&format!("\"{value}\""), x, y, right, pen.inks.value)?;
                    }
                }
                x = pen.code(">", x, y, right, tag_ink)?;
                if let Some(text) = text {
                    x = pen.code(text, x, y, right, text_ink)?;
                    pen.code(&format!("</{tag}>"), x, y, right, tag_ink)?;
                } else if *parts && !open {
                    x = pen.code("…", x, y, right, dim)?;
                    pen.code(&format!("</{tag}>"), x, y, right, tag_ink)?;
                }
            }
            RowKind::End(tag) => {
                pen.code(&format!("</{tag}>"), x, y, right, tag_ink)?;
            }
            RowKind::Text(text) => {
                pen.code(text, x, y, right, text_ink)?;
            }
            RowKind::Comment(text) => {
                pen.code(&format!("<!-- {text} -->"), x, y, right, dim)?;
            }
            RowKind::Shadow { .. } => {
                pen.code("#shadow-root", x, y, right, dim)?;
            }
        }
        Ok(())
    })?;
    if tools.tree.is_empty() {
        pen.empty(tree, Text::ToolsNoPage)?;
    }
    styles_part(pen, beside, tools)
}

/// A row of the styles beside the tree.
enum StyleRow<'a> {
    Rule(&'a str, &'a str, Option<&'a str>),
    Value { name: &'a str, value: &'a str, important: bool, lost: bool, own: bool },
    Field,
    End,
}

fn styles_part(pen: &mut Pen<'_>, area: Area, tools: &mut DevTools) -> AureaResult<()> {
    let Some(facts) = tools.facts.take() else {
        return pen.empty(area, Text::ToolsNoNode);
    };
    let drawn = (|| {
        let mut area = area;
        // The box stands beside the styles in a wide panel, and under them when there is height.
        if area.w >= 420.0 {
            let w = 190.0;
            draw::fill(pen.ctx, Area::new(area.right() - w, area.y, 1.0, area.h), pen.theme.border)?;
            box_part(pen, Area::new(area.right() - w + 10.0, area.y + 10.0, w - 20.0, (area.h - 20.0).min(130.0)), &facts)?;
            area.w -= w;
        } else if area.h >= 320.0 {
            let part = Area::new(area.x + PAD, area.bottom() - 136.0, (area.w - 2.0 * PAD).min(260.0), 126.0);
            draw::fill(pen.ctx, Area::new(area.x, part.y - 10.0, area.w, 1.0), pen.theme.border)?;
            box_part(pen, part, &facts)?;
            area.h -= 146.0;
        }
        let names = vec![(pen.lang.text(Text::ToolsStyles).to_string(), !tools.computed, Act::Computed(false)), (pen.lang.text(Text::ToolsComputed).to_string(), tools.computed, Act::Computed(true))];
        pen.chips(area.x + 6.0, area.y + 4.0, area.right(), names)?;
        let list = Area::new(area.x, area.y + 34.0, area.w, (area.h - 34.0).max(0.0));
        let (left, right) = (list.x + PAD, list.right() - PAD);
        if tools.computed {
            let split = left + ((right - left) * 0.5).min(200.0);
            let rows = &facts.computed;
            return pen.list(list, List::Beside(Pane::Elements), rows.len(), &mut tools.scroll, |pen, i, y| {
                pen.code(&rows[i].0, left, y, split - 8.0, pen.inks.name)?;
                pen.code(&rows[i].1, split, y, right, pen.theme.text)?;
                Ok(())
            });
        }
        let mut rows = vec![StyleRow::Rule("style", "", None)];
        rows.extend(facts.inline.iter().map(|d| StyleRow::Value { name: &d.property, value: &d.value, important: d.important, lost: d.lost, own: true }));
        rows.extend([StyleRow::Field, StyleRow::End]);
        for rule in &facts.rules {
            rows.push(StyleRow::Rule(&rule.selector, &rule.source, rule.from.as_deref()));
            rows.extend(rule.declarations.iter().map(|d| StyleRow::Value { name: &d.property, value: &d.value, important: d.important, lost: d.lost, own: false }));
            rows.push(StyleRow::End);
        }
        let (style, focused) = (&mut tools.style, tools.field);
        pen.list(list, List::Beside(Pane::Elements), rows.len(), &mut tools.scroll, |pen, i, y| {
            match &rows[i] {
                StyleRow::Rule(selector, source, from) => {
                    let mut end = right;
                    if !source.is_empty() {
                        let w = source.chars().count() as f32 * pen.column;
                        if w < (right - left) * 0.5 {
                            pen.code(source, right - w, y, right + 1.0, pen.theme.dim)?;
                            end = right - w - 8.0;
                        }
                    }
                    let mut x = left;
                    if let Some(from) = from {
                        x = pen.code(from, x, y, end, pen.theme.dim)?;
                        x = pen.code(" › ", x, y, end, pen.theme.faint)?;
                    }
                    let x = pen.code(selector, x, y, end - 2.0 * pen.column, pen.inks.tag)?;
                    pen.code(" {", x, y, end, pen.theme.text)?;
                }
                StyleRow::Value { name, value, important, lost, own } => {
                    let start = left + 18.0;
                    let mut x = pen.code(name, start, y, right, if *lost { pen.theme.faint } else { pen.inks.name })?;
                    x = pen.code(": ", x, y, right, pen.theme.dim)?;
                    if let Some((r, g, b, a)) = celeris::css_color(value).filter(|_| !value.contains(' ') || value.starts_with("rgb")) {
                        let swatch = Area::new(x, y + 5.0, 10.0, 10.0);
                        draw::round(pen.ctx, swatch, 2.0, Color::rgba(r, g, b, a))?;
                        draw::round_outline(pen.ctx, swatch, 2.0, 1.0, pen.theme.border)?;
                        x += 14.0;
                    }
                    let tail = if *important { " !important;" } else { ";" };
                    let ink = if *lost { pen.theme.faint } else { pen.theme.text };
                    let x = pen.code(&format!("{value}{tail}"), x, y, right, ink)?;
                    if *lost {
                        draw::fill(pen.ctx, Area::new(start, y + ROW / 2.0, x - start, 1.0), pen.theme.faint)?;
                    }
                    if *own {
                        let spot = Area::new(left, y + 3.0, 14.0, 14.0);
                        let ink = if pen.hot(spot) { pen.theme.error } else { pen.theme.faint };
                        icons::draw(pen.ctx, spot, Icon::Close, ink)?;
                        pen.regions.push((spot, Act::Unset(name.to_string())));
                    }
                }
                StyleRow::Field => {
                    let hint = pen.lang.text(Text::ToolsAddStyle);
                    pen.field(Area::new(left + 12.0, y, (right - left - 12.0).min(280.0), ROW), style, Field::Style, focused, hint, true)?;
                }
                StyleRow::End => {
                    pen.code("}", left, y, right, pen.theme.text)?;
                }
            }
            Ok(())
        })
    })();
    tools.facts = Some(facts);
    drawn
}

/// The margin, border, padding and content of an element, one in the other.
fn box_part(pen: &mut Pen<'_>, area: Area, facts: &NodeFacts) -> AureaResult<()> {
    let small = Font::new(&pen.ui.family, 11.0);
    let show = |value: f32| if value.fract().abs() < 0.05 { format!("{value:.0}") } else { format!("{value:.1}") };
    let rings = [(Text::ToolsMargin, Some(facts.margin), 0.0), (Text::ToolsBorder, Some(facts.border), 0.10), (Text::ToolsPadding, Some(facts.padding), 0.22)];
    let step = ((area.h - 22.0) / 6.0).clamp(12.0, 20.0);
    let mut ring = area;
    for (name, sides, strength) in rings {
        if strength > 0.0 {
            draw::round(pen.ctx, ring, 4.0, draw::mix(pen.theme.surface, pen.theme.accent, strength))?;
        }
        draw::round_outline(pen.ctx, ring, 4.0, 1.0, pen.theme.border)?;
        let [top, right, bottom, left] = sides.unwrap_or_default();
        let words = format!("{} {}", pen.lang.text(name), show(top));
        draw::centred(pen.ctx, &words, Area::new(ring.x, ring.y, ring.w, step), &small, pen.theme.dim)?;
        draw::centred(pen.ctx, &show(bottom), Area::new(ring.x, ring.bottom() - step, ring.w, step), &small, pen.theme.dim)?;
        draw::centred(pen.ctx, &show(left), Area::new(ring.x, ring.y + step, 18.0, ring.h - 2.0 * step), &small, pen.theme.dim)?;
        draw::centred(pen.ctx, &show(right), Area::new(ring.right() - 18.0, ring.y + step, 18.0, ring.h - 2.0 * step), &small, pen.theme.dim)?;
        ring = Area::new(ring.x + 18.0, ring.y + step, (ring.w - 36.0).max(0.0), (ring.h - 2.0 * step).max(0.0));
    }
    draw::round(pen.ctx, ring, 3.0, pen.theme.page)?;
    let inner = facts.area.map(|[_, _, w, h]| {
        let across = facts.border[1] + facts.border[3] + facts.padding[1] + facts.padding[3];
        let down = facts.border[0] + facts.border[2] + facts.padding[0] + facts.padding[2];
        format!("{}×{}", show((w - across).max(0.0)), show((h - down).max(0.0)))
    });
    draw::centred(pen.ctx, inner.as_deref().unwrap_or("–"), ring, &small, pen.theme.text)
}

fn size_text(bytes: usize) -> String {
    match bytes {
        0..1000 => format!("{bytes} B"),
        1000..1_000_000 => format!("{:.1} KB", bytes as f64 / 1000.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_000_000.0),
    }
}

fn time_text(ms: f64) -> String {
    if ms < 1000.0 { format!("{ms:.0} ms") } else { format!("{:.2} s", ms / 1000.0) }
}

/// The last part of an address, or its site when it has none.
fn short_name(url: &str) -> &str {
    let bare = url.split('#').next().unwrap_or(url);
    let path = bare.split('?').next().unwrap_or(bare).trim_end_matches('/');
    let at = path.rfind('/').map_or(0, |at| at + 1);
    if at <= bare.find("://").map_or(0, |at| at + 3) { &bare[at..] } else { &bare[at.min(bare.len())..] }
}

fn network_pane(pen: &mut Pen<'_>, body: Area, tools: &mut DevTools) -> AureaResult<()> {
    let chosen = tools.request.and_then(|id| tools.requests.iter().find(|r| r.id == id)).cloned();
    let (main, beside) = match chosen {
        Some(_) => {
            let (main, beside) = split(pen, body, 0.6)?;
            (main, Some(beside))
        }
        None => (body, None),
    };
    let requests: Vec<RequestEntry> = tools.wanted_requests().into_iter().cloned().collect();
    let start = tools.requests.iter().map(|r| r.started).fold(f64::INFINITY, f64::min);
    let end = tools.requests.iter().map(|r| r.ended.unwrap_or(r.started)).fold(start, f64::max);
    // The columns: name, status, kind, size, time.
    let inner = main.w - 2.0 * PAD;
    let bars = main.w >= 480.0;
    let widths = [48.0, 64.0, 70.0];
    let name_w = if bars { (inner * 0.34).max(120.0) } else { (inner - widths.iter().sum::<f32>()).max(60.0) };
    let mut at = [main.x + PAD; 5];
    at[1] = at[0] + name_w;
    for i in 0..3 {
        at[i + 2] = at[i + 1] + widths[i];
    }
    let right = main.right() - PAD;
    let names = [Text::ToolsName, Text::ToolsStatus, Text::ToolsKind, Text::ToolsSize, Text::ToolsTime];
    for (i, name) in names.into_iter().enumerate().take(if bars { 5 } else { 4 }) {
        let next = if i < 4 { at[i + 1] } else { right };
        draw::label(pen.ctx, pen.lang.text(name), Area::new(at[i], main.y, (next - at[i] - 6.0).max(0.0), 24.0), &pen.ui, pen.theme.dim)?;
    }
    let foot = Area::new(main.x, main.bottom() - 26.0, main.w, 26.0);
    let list = Area::new(main.x, main.y + 24.0, main.w, (main.h - 50.0).max(0.0));
    pen.line_under(Area::new(main.x, main.y, main.w, 24.0))?;
    let selected = tools.request;
    let span = (end - start).max(1.0);
    pen.list(list, List::Main(Pane::Network), requests.len(), &mut tools.scroll, |pen, i, y| {
        let r = &requests[i];
        let area = Area::new(list.x, y, list.w, ROW);
        if selected == Some(r.id) {
            draw::fill(pen.ctx, area, draw::mix(pen.theme.surface, pen.theme.accent, 0.16))?;
        } else if pen.hot(area) {
            draw::fill(pen.ctx, area, pen.theme.hover)?;
        }
        pen.regions.push((area, Act::Request(r.id)));
        let failed = r.error.is_some() || r.status >= 400;
        let ink = if failed { pen.theme.error } else { pen.theme.text };
        pen.code(short_name(&r.url), at[0], y, at[1] - 8.0, ink)?;
        let status = match (r.status, &r.error) {
            (_, Some(_)) => "×".to_string(),
            (0, _) => "…".to_string(),
            (status, _) => status.to_string(),
        };
        pen.code(&status, at[1], y, at[2] - 4.0, ink)?;
        pen.code(r.kind, at[2], y, at[3] - 4.0, pen.theme.dim)?;
        let size = if r.cached { pen.lang.text(Text::ToolsCached).to_string() } else { size_text(r.size) };
        pen.code(&size, at[3], y, if bars { at[4] - 4.0 } else { right }, pen.theme.dim)?;
        if bars {
            let room = f64::from(right - at[4]).max(1.0);
            let from = (r.started - start) / span * room;
            let long = ((r.ended.unwrap_or(end) - r.started) / span * room).max(4.0);
            let bar = Area::new(at[4] + from as f32, y + 7.0, long as f32, 6.0);
            let ink = if r.cached { pen.theme.border } else if failed { pen.theme.error } else { pen.theme.accent };
            draw::round(pen.ctx, bar.clipped(Area::new(at[4], y, right - at[4], ROW)), 3.0, ink)?;
        }
        Ok(())
    })?;
    if requests.is_empty() {
        pen.empty(list, Text::ToolsNoRequests)?;
    }
    draw::fill(pen.ctx, Area::new(foot.x, foot.y, foot.w, 1.0), pen.theme.border)?;
    let total: usize = requests.iter().filter(|r| !r.cached).map(|r| r.size).sum();
    let took = if requests.is_empty() { 0.0 } else { end - start };
    let words = format!("{}{} · {} · {}", requests.len(), pen.lang.text(Text::ToolsRequests), size_text(total), time_text(took));
    draw::label(pen.ctx, &words, Area::new(foot.x + PAD, foot.y, (foot.w - 2.0 * PAD).max(0.0), foot.h), &pen.ui, pen.theme.dim)?;

    let (Some(area), Some(r)) = (beside, chosen) else { return Ok(()) };
    let names = vec![(pen.lang.text(Text::ToolsHeaders).to_string(), !tools.show_reply, Act::Reply(false)), (pen.lang.text(Text::ToolsReply).to_string(), tools.show_reply, Act::Reply(true))];
    pen.chips(area.x + 6.0, area.y + 4.0, area.right(), names)?;
    let list = Area::new(area.x, area.y + 34.0, area.w, (area.h - 34.0).max(0.0));
    let (left, right) = (list.x + PAD, list.right() - PAD);
    if tools.show_reply {
        let Some(text) = &tools.reply else { return pen.empty(list, Text::ToolsNoReply) };
        let rows = wrapped(text, ((right - left) / pen.column) as usize);
        return pen.list(list, List::Beside(Pane::Network), rows.len(), &mut tools.scroll, |pen, i, y| pen.code(rows[i], left, y, right, pen.theme.text).map(|_| ()));
    }
    let columns = ((right - left) / pen.column) as usize;
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut add = |name: &str, value: &str| {
        // A long value goes on below, under its name.
        for (i, part) in wrapped(value, columns.saturating_sub(18)).into_iter().enumerate() {
            rows.push((if i == 0 { name.to_string() } else { String::new() }, part.to_string()));
        }
    };
    add(pen.lang.text(Text::ToolsAddress), &format!("{} {}", r.method, r.url));
    if let Some(error) = &r.error {
        add(pen.lang.text(Text::ToolsErrors), error);
    } else {
        add(pen.lang.text(Text::ToolsStatus), &r.status.to_string());
    }
    if let Some(ended) = r.ended {
        add(pen.lang.text(Text::ToolsTime), &time_text(ended - r.started));
    }
    if r.received.is_empty() {
        add("", pen.lang.text(Text::ToolsNoHeaders));
    }
    for (name, value) in &r.received {
        add(name, value);
    }
    if !r.sent.is_empty() {
        add("", "");
        for (name, value) in &r.sent {
            add(&format!("> {}", name.to_lowercase()), value);
        }
    }
    let split = left + 17.0 * pen.column;
    pen.list(list, List::Beside(Pane::Network), rows.len(), &mut tools.scroll, |pen, i, y| {
        pen.code(&rows[i].0, left, y, split - 6.0, pen.theme.dim)?;
        pen.code(&rows[i].1, split, y, right, pen.theme.text)?;
        Ok(())
    })
}

fn storage_pane(pen: &mut Pen<'_>, body: Area, tools: &mut DevTools) -> AureaResult<()> {
    let facts = &tools.storage;
    let cookie = |c: &CookieFacts| {
        let mut marks = vec![format!("{}{}", c.domain, c.path)];
        marks.extend(c.http_only.then(|| "HttpOnly".to_string()));
        marks.extend(c.secure.then(|| "Secure".to_string()));
        (c.name.clone(), c.value.clone(), marks.join(" · "))
    };
    let rows: Vec<(String, String, String)> = match tools.store {
        Store::Local => facts.local.iter().map(|(k, v)| (k.clone(), v.clone(), String::new())).collect(),
        Store::Session => facts.session.iter().map(|(k, v)| (k.clone(), v.clone(), String::new())).collect(),
        Store::Cookies => facts.cookies.iter().map(cookie).collect(),
    };
    let foot = Area::new(body.x, body.bottom() - 26.0, body.w, 26.0);
    let list = Area::new(body.x, body.y + 4.0, body.w, (body.h - 30.0).max(0.0));
    let left = list.x + PAD;
    let gone = list.right() - PAD - 14.0;
    let split = left + (list.w * 0.3).min(260.0);
    let last = if tools.store == Store::Cookies && list.w > 640.0 { gone - 240.0 } else { gone };
    pen.list(list, List::Main(Pane::Storage), rows.len(), &mut tools.scroll, |pen, i, y| {
        let area = Area::new(list.x, y, list.w, ROW);
        if pen.hot(area) {
            draw::fill(pen.ctx, area, pen.theme.hover)?;
        }
        let (key, value, note) = &rows[i];
        pen.code(key, left, y, split - 8.0, pen.inks.name)?;
        pen.code(&value.replace('\n', " "), split, y, last - 8.0, pen.theme.text)?;
        if last < gone {
            pen.code(note, last, y, gone - 8.0, pen.theme.dim)?;
        }
        let spot = Area::new(gone, y + 3.0, 14.0, 14.0);
        let ink = if pen.hot(spot) { pen.theme.error } else { pen.theme.faint };
        icons::draw(pen.ctx, spot, Icon::Close, ink)?;
        pen.regions.push((spot, Act::Forget(i)));
        Ok(())
    })?;
    if rows.is_empty() {
        pen.empty(list, Text::ToolsNothingKept)?;
    }
    draw::fill(pen.ctx, Area::new(foot.x, foot.y, foot.w, 1.0), pen.theme.border)?;
    let bytes: usize = rows.iter().map(|(k, v, _)| k.len() + v.len()).sum();
    let words = format!("{} · {} · {}", facts.origin, rows.len(), size_text(bytes));
    draw::label(pen.ctx, &words, Area::new(foot.x + PAD, foot.y, (foot.w - 2.0 * PAD).max(0.0), foot.h), &pen.ui, pen.theme.dim)
}

fn speed_pane(pen: &mut Pen<'_>, body: Area, tools: &mut DevTools) -> AureaResult<()> {
    let Some(facts) = &tools.speed else { return pen.empty(body, Text::ToolsNoPage) };
    let named = |name: &str| match name {
        "responseStart" => Text::SpeedFirstByte,
        "responseEnd" => Text::SpeedDocument,
        "first-paint" => Text::SpeedFirstPaint,
        "first-contentful-paint" => Text::SpeedFirstContent,
        "domInteractive" => Text::SpeedParsed,
        "domContentLoadedEventEnd" => Text::SpeedScripts,
        "domComplete" => Text::SpeedComplete,
        _ => Text::SpeedLoaded,
    };
    let end = facts.marks.iter().map(|(_, at)| *at).fold(1.0, f64::max);
    let mut rows: Vec<(Text, String, Option<f32>)> = facts.marks.iter().map(|(name, at)| (named(name), time_text(*at), Some((at / end) as f32))).collect();
    rows.extend([
        (Text::SpeedScriptMemory, size_text(facts.script_bytes as usize), None),
        (Text::ToolsElements, facts.elements.to_string(), None),
        (Text::SpeedLayouts, facts.layouts.to_string(), None),
        (Text::SpeedRequests, facts.requests.to_string(), None),
        (Text::SpeedReceived, size_text(facts.received), None),
    ]);
    let list = Area::new(body.x, body.y + 8.0, body.w, (body.h - 8.0).max(0.0));
    let left = list.x + PAD;
    let (value, bar) = (left + 190.0, left + 280.0);
    let right = list.right() - PAD;
    pen.list(list, List::Main(Pane::Speed), rows.len(), &mut tools.scroll, |pen, i, y| {
        let (name, text, share) = &rows[i];
        draw::label(pen.ctx, pen.lang.text(*name), Area::new(left, y, value - left - 8.0, ROW), &pen.ui, pen.theme.dim)?;
        pen.code(text, value, y, right, pen.theme.text)?;
        if let Some(share) = share
            && right - bar > 40.0
        {
            draw::round(pen.ctx, Area::new(bar, y + 7.0, ((right - bar) * share).max(4.0), 6.0), 3.0, pen.theme.accent)?;
        }
        Ok(())
    })
}

#[cfg(test)]
impl DevTools {
    /// Something in every pane, for pictures.
    pub(super) fn fill_for_test(&mut self, tab: TabId) {
        use crate::engine::inspect::{DeclaredValue, MatchedRule};
        self.told = Some(tab);
        let console = self.consoles.entry(tab).or_default();
        for (level, text) in [
            ("log", "Ready in 412 ms"),
            ("warn", "Deprecated option: use the new loader"),
            ("error", "Uncaught TypeError: cannot read properties of undefined (reading 'length')\n    at render (app.js:88:14)\n    at start (app.js:12:3)"),
            ("log", "{user: 'eira', tabs: (3) [1, 2, 3], dark: true}\n{\n  user: 'eira'\n}"),
            ("log", "콘솔 메시지: 한글도 그대로 보입니다"),
            ("log", "tick"),
            ("log", "tick"),
            ("input", "document.title"),
            ("result", "'Rune sample page'"),
        ] {
            console.push(level.into(), text.into());
        }
        let element = |id, depth, tag: &str, attributes: &[(&str, &str)], parts, open, text: Option<&str>| NodeRow {
            id,
            depth,
            kind: RowKind::Element { tag: tag.into(), attributes: attributes.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), parts, open, text: text.map(str::to_string) },
        };
        self.tree = vec![
            element(1, 0, "html", &[("lang", "en")], true, true, None),
            element(2, 1, "head", &[], true, false, None),
            element(3, 1, "body", &[("class", "home")], true, true, None),
            element(4, 2, "header", &[], true, true, None),
            element(5, 3, "h1", &[], false, false, Some("Rune sample page")),
            NodeRow { id: 4, depth: 2, kind: RowKind::End("header".into()) },
            element(6, 2, "main", &[("id", "content")], true, false, None),
            NodeRow { id: 3, depth: 1, kind: RowKind::End("body".into()) },
            NodeRow { id: 1, depth: 0, kind: RowKind::End("html".into()) },
        ];
        self.unfolded = [1, 3, 4].into();
        self.node = Some(5);
        let value = |property: &str, value: &str, lost| DeclaredValue { property: property.into(), value: value.into(), important: false, lost };
        self.facts = Some(Box::new(NodeFacts {
            id: 5,
            path: [(1, "html"), (3, "body.home"), (4, "header"), (5, "h1")].map(|(id, name)| (id, name.to_string())).to_vec(),
            inline: vec![value("color", "#ffffff", false)],
            rules: vec![
                MatchedRule { selector: "h1".into(), source: "style.css".into(), from: None, declarations: vec![value("font-size", "30px", false), value("color", "red", true)] },
                MatchedRule { selector: "body".into(), source: "style.css".into(), from: Some("body.home".into()), declarations: vec![value("font-family", "Arial, sans-serif", false)] },
            ],
            computed: vec![("color".into(), "rgb(255, 255, 255)".into()), ("display".into(), "block".into())],
            area: Some([24.0, 16.0, 1232.0, 34.0]),
            margin: [0.0; 4],
            border: [0.0; 4],
            padding: [16.0, 24.0, 16.0, 24.0],
        }));
        let request = |id, url: &str, status, kind, size, started, ended| RequestEntry { id, url: url.into(), method: "GET".into(), status, kind, size, started, ended: Some(ended), ..Default::default() };
        self.requests = vec![
            request(1, "https://rune.example/watch?v=sample", 200, "document", 41_000, 0.0, 140.0),
            request(2, "https://rune.example/styles.css", 200, "style", 12_000, 140.0, 220.0),
            RequestEntry { received: vec![("content-type".into(), "text/javascript".into()), ("cache-control".into(), "max-age=3600".into())], ..request(3, "https://rune.example/static/app.js", 200, "script", 318_000, 140.0, 400.0) },
            request(4, "https://rune.example/api/next", 404, "fetch", 300, 420.0, 520.0),
            RequestEntry { cached: true, ..request(5, "https://rune.example/font.woff2", 200, "font", 24_000, 430.0, 431.0) },
        ];
        self.request = Some(3);
        self.storage = StorageFacts {
            origin: "https://rune.example".into(),
            local: vec![("theme".into(), "dark".into()), ("recent".into(), "[\"rust\",\"한글\"]".into())],
            session: Vec::new(),
            cookies: vec![CookieFacts { name: "sid".into(), value: "abc".into(), domain: "rune.example".into(), path: "/".into(), secure: true, http_only: true }],
        };
        self.speed = Some(SpeedFacts {
            marks: vec![("responseStart".into(), 92.0), ("first-contentful-paint".into(), 310.0), ("loadEventEnd".into(), 640.0)],
            script_bytes: 18_400_000,
            elements: 412,
            layouts: 7,
            requests: 5,
            received: 395_300,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_console_counts_repeats_and_clears() {
        let mut console = Console::default();
        for _ in 0..3 {
            console.push("log".into(), "same".into());
        }
        console.push("error".into(), "same".into());
        assert_eq!(console.lines.iter().map(|line| line.times).collect::<Vec<_>>(), [3, 1]);
        for i in 0..MAX_LINES + 5 {
            console.push("log".into(), i.to_string());
        }
        assert_eq!(console.lines.len(), MAX_LINES);
        console.push("clear".into(), String::new());
        assert!(console.lines.is_empty());
    }

    fn press(shell: &mut Shell, at: (f32, f32), pressed: bool) {
        shell.event(&WindowEvent::MouseButton {
            button: MouseButton::Left,
            pressed,
            x: at.0 as _,
            y: at.1 as _,
            modifiers: Default::default(),
            click_count: 1,
            pointer: aurea::window::PointerKind::Mouse,
            time: std::time::Duration::ZERO,
        });
    }

    fn key(shell: &mut Shell, key: KeyCode) {
        shell.event(&WindowEvent::KeyInput { key, pressed: true, modifiers: Default::default() });
    }

    fn click(shell: &mut Shell, act: &Act) {
        let area = shell.tools.regions.iter().rev().find(|(_, a)| a == act).unwrap_or_else(|| panic!("{act:?} is on screen")).0;
        press(shell, (area.x + area.w / 2.0, area.y + area.h / 2.0), true);
    }

    #[test]
    fn the_panel_takes_clicks_and_typing() {
        use super::super::shots;
        use crate::engine::EngineCommand;
        const SIZE: (u32, u32) = (1280, 800);
        let (mut shell, log) = shots::sample(Lang::En, crate::storage::settings::ThemeChoice::Dark);
        shell.registry.borrow_mut().change_settings(|s| s.tabs = crate::storage::settings::TabLayout::Dock);
        let asks = |log: &crate::engine::fake::FakeLog| -> Vec<InspectAsk> { log.take().into_iter().filter_map(|c| if let EngineCommand::Inspect { ask, .. } = c { Some(ask) } else { None }).collect() };
        key(&mut shell, KeyCode::F12);
        assert_eq!(asks(&log), [InspectAsk::Open(true)]);
        shots::render(&mut shell, SIZE);

        // The prompt has the keyboard at once, and remembers its lines.
        shell.event(&WindowEvent::TextInput { text: "1 + 1".into() });
        key(&mut shell, KeyCode::Enter);
        assert_eq!(asks(&log), [InspectAsk::Run { source: "1 + 1".into(), node: None }]);
        assert_eq!(shell.tools.prompt.text, "");
        key(&mut shell, KeyCode::Up);
        assert_eq!(shell.tools.prompt.text, "1 + 1");
        key(&mut shell, KeyCode::Down);
        assert_eq!(shell.tools.prompt.text, "");

        click(&mut shell, &Act::Pane(Pane::Elements));
        assert_eq!(asks(&log), [InspectAsk::Tree(HashSet::new())]);
        let tab = shell.selected().expect("a tab");
        shell.tools.fill_for_test(tab);
        shots::render(&mut shell, SIZE);
        click(&mut shell, &Act::Fold(6));
        assert!(matches!(&asks(&log)[..], [InspectAsk::Tree(open)] if open.contains(&6)));
        click(&mut shell, &Act::Field(Field::Style));
        shell.event(&WindowEvent::TextInput { text: "color: red;".into() });
        key(&mut shell, KeyCode::Enter);
        assert_eq!(asks(&log)[0], InspectAsk::Edit { node: 5, edit: NodeEdit::Style("color".into(), "red".into()) });

        // Its edge resizes it, the side buttons move it, and F12 closes it.
        let before = shell.tools_card().expect("the panel shows");
        press(&mut shell, (before.x + 300.0, before.y), true);
        shell.event(&WindowEvent::MouseMove { x: f64::from(before.x + 300.0) as _, y: f64::from(before.y - 60.0) as _, buttons: Default::default(), modifiers: Default::default(), pointer: aurea::window::PointerKind::Mouse, time: std::time::Duration::ZERO });
        press(&mut shell, (before.x + 300.0, before.y - 60.0), false);
        shots::render(&mut shell, SIZE);
        assert_eq!(shell.tools_card().expect("the panel shows").h, before.h + 60.0);
        click(&mut shell, &Act::Side(ToolsSide::Right));
        shots::render(&mut shell, SIZE);
        assert!(shell.tools_card().expect("the panel shows").x > 640.0);
        log.take();
        key(&mut shell, KeyCode::F12);
        shots::render(&mut shell, SIZE);
        assert!(shell.tools_card().is_none());
        assert_eq!(asks(&log), [InspectAsk::Open(false)]);
    }

    #[test]
    fn long_lines_wrap_by_the_width_of_their_letters() {
        assert_eq!(wrapped("abcdefghij\nk", 8), ["abcdefgh", "ij", "k"]);
        assert_eq!(wrapped("가나다라마", 8), ["가나다라", "마"]);
        assert_eq!(wrapped("", 8), [""]);
    }

    #[test]
    fn addresses_show_their_last_part() {
        assert_eq!(short_name("https://a.example/x/app.js?v=1#top"), "app.js?v=1");
        assert_eq!(short_name("https://a.example/"), "a.example/");
        assert_eq!(short_name("https://a.example/watch?v=a/b"), "watch?v=a/b");
    }
}
