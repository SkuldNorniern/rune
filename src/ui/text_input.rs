//! A one-line text field's editing state: typed text, what an input method
//! is still composing, and whether the next key replaces everything.

use aurea::{KeyCode, WindowEvent};

/// What an event did to a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Changed,
    /// Enter: the text is done.
    Submit,
    /// Escape: leave without using the text.
    Cancel,
    /// Handled, nothing to redraw (copy).
    Quiet,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextInput {
    pub text: String,
    /// Text the input method is composing, not yet typed.
    pub preedit: String,
    /// The text is selected: the first key typed replaces it.
    pub select_all: bool,
}

impl TextInput {
    /// Starts editing `text`, all selected.
    pub fn start(text: &str) -> Self {
        Self {
            text: text.to_string(),
            preedit: String::new(),
            select_all: true,
        }
    }

    fn take_selection(&mut self) {
        if std::mem::take(&mut self.select_all) {
            self.text.clear();
        }
    }

    /// Applies one event. `None` lets it fall through to other handlers.
    pub fn event(&mut self, event: &WindowEvent) -> Option<Edit> {
        match event {
            WindowEvent::ImePreedit { text, .. } => {
                if !text.is_empty() {
                    self.take_selection();
                }
                self.preedit.clone_from(text);
                Some(Edit::Changed)
            }
            WindowEvent::TextInput { text } => {
                self.take_selection();
                self.text.push_str(text);
                Some(Edit::Changed)
            }
            WindowEvent::KeyInput {
                key,
                pressed: true,
                modifiers,
            } => {
                let ctrl = modifiers.ctrl || modifiers.meta;
                match key {
                    KeyCode::Enter => {
                        self.preedit.clear();
                        Some(Edit::Submit)
                    }
                    KeyCode::Escape => {
                        self.preedit.clear();
                        Some(Edit::Cancel)
                    }
                    KeyCode::Backspace => {
                        if std::mem::take(&mut self.select_all) || ctrl {
                            self.text.clear();
                        } else {
                            self.text.pop();
                        }
                        Some(Edit::Changed)
                    }
                    KeyCode::A if ctrl => {
                        self.select_all = true;
                        Some(Edit::Changed)
                    }
                    KeyCode::C if ctrl => {
                        let _ = aurea::set_clipboard_text(&self.text);
                        Some(Edit::Quiet)
                    }
                    KeyCode::V if ctrl => {
                        if let Some(pasted) = aurea::clipboard_text() {
                            self.take_selection();
                            self.text.push_str(pasted.trim());
                        }
                        Some(Edit::Changed)
                    }
                    KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End => {
                        self.select_all = false;
                        Some(Edit::Changed)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aurea::Modifiers;

    fn key(key: KeyCode) -> WindowEvent {
        WindowEvent::KeyInput {
            key,
            pressed: true,
            modifiers: Modifiers::default(),
        }
    }

    fn typed(text: &str) -> WindowEvent {
        WindowEvent::TextInput {
            text: text.to_string(),
        }
    }

    #[test]
    fn typing_replaces_a_selection_then_appends() {
        let mut input = TextInput::start("old");
        input.event(&typed("n"));
        input.event(&typed("ew"));
        assert_eq!(input.text, "new");
    }

    #[test]
    fn composition_replaces_the_selection_and_commits_as_text() {
        let mut input = TextInput::start("old");
        input.event(&WindowEvent::ImePreedit {
            text: "ㅎ".into(),
            cursor: None,
        });
        assert_eq!((input.text.as_str(), input.preedit.as_str()), ("", "ㅎ"));
        input.event(&typed("한"));
        input.event(&WindowEvent::ImePreedit {
            text: String::new(),
            cursor: None,
        });
        assert_eq!((input.text.as_str(), input.preedit.as_str()), ("한", ""));
    }

    #[test]
    fn enter_and_escape_finish() {
        let mut input = TextInput::start("x");
        assert_eq!(input.event(&key(KeyCode::Enter)), Some(Edit::Submit));
        assert_eq!(input.event(&key(KeyCode::Escape)), Some(Edit::Cancel));
        assert_eq!(input.event(&key(KeyCode::F5)), None);
    }

    #[test]
    fn backspace_clears_a_selection_or_drops_one_character() {
        let mut input = TextInput::start("abc");
        input.event(&key(KeyCode::Backspace));
        assert_eq!(input.text, "");
        input.event(&typed("xy"));
        input.event(&key(KeyCode::Backspace));
        assert_eq!(input.text, "x");
    }
}
