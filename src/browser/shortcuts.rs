//! Browser keyboard shortcuts, in one place so that keys typed into the
//! window and keys an engine forwards from a focused page mean the same.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    NewTab,
    CloseTab,
    ReopenClosedTab,
    Find,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    FocusOmnibox,
    NextTab,
    PreviousTab,
    Reload,
    /// Reloads without the copies of the page the engine kept.
    ReloadFresh,
    Back,
    Forward,
    NextWorkspace,
    PreviousWorkspace,
    /// No key: offered in the command panel and the profile menu.
    NewWorkspace,
    /// No key: offered in the command panel.
    RenameWorkspace,
    ToggleSidebar,
    MoveTabUp,
    MoveTabDown,
    DevTools,
    /// Picks an element on the page for the developer tools.
    PickElement,
    Settings,
    Fullscreen,
    /// Selects the tab at this place on the line, 1 to 9; 9 is the last tab.
    SelectTab(u8),
}

/// The keys shortcuts use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    C,
    I,
    J,
    T,
    W,
    L,
    R,
    F,
    Tab,
    F5,
    Left,
    Right,
    F11,
    F12,
    Equals,
    Minus,
    Zero,
    B,
    K,
    D,
    F6,
    Comma,
    /// A digit key, 1 to 9.
    Num(u8),
    Up,
    Down,
}

/// Held modifiers. `ctrl` is Command on macOS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

const KEYS: [Key; 33] = [
    Key::T,
    Key::W,
    Key::L,
    Key::R,
    Key::F,
    Key::Tab,
    Key::F5,
    Key::Left,
    Key::Right,
    Key::F11,
    Key::F12,
    Key::Equals,
    Key::Minus,
    Key::Zero,
    Key::B,
    Key::Up,
    Key::Down,
    Key::K,
    Key::D,
    Key::F6,
    Key::Comma,
    Key::C,
    Key::I,
    Key::J,
    Key::Num(1),
    Key::Num(2),
    Key::Num(3),
    Key::Num(4),
    Key::Num(5),
    Key::Num(6),
    Key::Num(7),
    Key::Num(8),
    Key::Num(9),
];

/// Every key and modifier combination that is a shortcut.
pub fn all() -> Vec<(Key, Mods)> {
    let mut found = Vec::new();
    for key in KEYS {
        for bits in 0..8u8 {
            let mods = Mods {
                ctrl: bits & 1 != 0,
                shift: bits & 2 != 0,
                alt: bits & 4 != 0,
            };
            if shortcut(key, mods).is_some() {
                found.push((key, mods));
            }
        }
    }
    found
}

pub fn shortcut(key: Key, mods: Mods) -> Option<Shortcut> {
    let Mods { ctrl, shift, alt } = mods;
    match (key, ctrl, shift, alt) {
        (Key::T, true, true, false) => Some(Shortcut::ReopenClosedTab),
        (Key::T, true, false, false) => Some(Shortcut::NewTab),
        (Key::W, true, false, false) => Some(Shortcut::CloseTab),
        (Key::L, true, false, false) | (Key::K, true, false, false) | (Key::D, false, false, true) | (Key::F6, false, false, false) => Some(Shortcut::FocusOmnibox),
        (Key::F, true, false, false) => Some(Shortcut::Find),
        (Key::Equals, true, false, false) | (Key::Equals, true, true, false) => Some(Shortcut::ZoomIn),
        (Key::Minus, true, false, false) => Some(Shortcut::ZoomOut),
        (Key::Zero, true, false, false) => Some(Shortcut::ZoomReset),
        (Key::Tab, true, false, false) => Some(Shortcut::NextTab),
        (Key::Tab, true, true, false) => Some(Shortcut::PreviousTab),
        (Key::R, true, false, false) | (Key::F5, false, false, false) => Some(Shortcut::Reload),
        (Key::R, true, true, false) => Some(Shortcut::ReloadFresh),
        (Key::Left, false, false, true) => Some(Shortcut::Back),
        (Key::Right, false, false, true) => Some(Shortcut::Forward),
        (Key::Left, true, false, true) => Some(Shortcut::PreviousWorkspace),
        (Key::Right, true, false, true) => Some(Shortcut::NextWorkspace),
        (Key::F11, false, false, false) => Some(Shortcut::Fullscreen),
        (Key::F12, false, false, false) | (Key::I | Key::J, true, true, false) => Some(Shortcut::DevTools),
        (Key::C, true, true, false) => Some(Shortcut::PickElement),
        (Key::B, true, false, false) => Some(Shortcut::ToggleSidebar),
        (Key::Comma, true, false, false) => Some(Shortcut::Settings),
        (Key::Num(n), true, false, false) => Some(Shortcut::SelectTab(n)),
        (Key::Up, true, true, false) => Some(Shortcut::MoveTabUp),
        (Key::Down, true, true, false) => Some(Shortcut::MoveTabDown),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: Mods = Mods {
        ctrl: true,
        shift: false,
        alt: false,
    };

    #[test]
    fn all_lists_every_shortcut_once() {
        let all = all();
        assert_eq!(all.len(), 39);
        assert!(all.iter().all(|&(k, m)| shortcut(k, m).is_some()));
    }

    #[test]
    fn modifiers_must_match_exactly() {
        assert_eq!(shortcut(Key::T, CTRL), Some(Shortcut::NewTab));
        assert_eq!(shortcut(Key::F, CTRL), Some(Shortcut::Find));
        assert_eq!(shortcut(Key::Equals, CTRL), Some(Shortcut::ZoomIn));
        assert_eq!(shortcut(Key::Zero, CTRL), Some(Shortcut::ZoomReset));
        assert_eq!(
            shortcut(
                Key::T,
                Mods {
                    shift: true,
                    ..CTRL
                }
            ),
            Some(Shortcut::ReopenClosedTab)
        );
        assert_eq!(shortcut(Key::T, Mods::default()), None);
        assert_eq!(shortcut(Key::Left, CTRL), None);
        assert_eq!(
            shortcut(
                Key::Left,
                Mods {
                    alt: true,
                    ..Mods::default()
                }
            ),
            Some(Shortcut::Back)
        );
    }
}
