//! One-line browser fields, edited by Aurea's shared text engine.

use aurea::ui::text_edit::{Direction, Rules, Step, TextEdit};
use aurea::{KeyCode, WindowEvent};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Changed,
    Submit,
    Cancel,
    Quiet,
}

#[derive(Clone, Debug, Default)]
pub struct TextInput {
    pub text: String,
    pub edit: TextEdit,
}

impl TextInput {
    pub fn start(text: &str) -> Self {
        let mut input = Self {
            text: text.to_owned(),
            edit: TextEdit::new(),
        };
        input.edit.select_all(&input.text);
        input
    }

    /// Starts editing `text` with the caret after it, as clicking into a
    /// page's field does.
    pub fn at_end(text: &str) -> Self {
        let mut input = Self {
            text: text.to_owned(),
            edit: TextEdit::new(),
        };
        input.edit.move_caret(&input.text, Step::Line, Direction::Forward, false);
        input
    }

    /// Inserts a line break at the caret (multi-line fields).
    pub fn newline(&mut self) -> bool {
        self.edit.clamp(&self.text);
        self.edit.insert(&mut self.text, "\n", Rules::default().multiline(true))
    }

    fn changed(changed: bool) -> Option<Edit> {
        Some(if changed { Edit::Changed } else { Edit::Quiet })
    }

    pub fn event(&mut self, event: &WindowEvent) -> Option<Edit> {
        self.edit.clamp(&self.text);
        match event {
            WindowEvent::ImePreedit { text, cursor } => {
                self.edit.set_preedit(&mut self.text, text, *cursor);
                Some(Edit::Changed)
            }
            WindowEvent::TextInput { text } => {
                Self::changed(self.edit.insert(&mut self.text, text, Rules::default()))
            }
            WindowEvent::KeyInput {
                key,
                pressed: true,
                modifiers,
            } => {
                if !self.edit.preedit().is_empty() {
                    if *key == KeyCode::Escape {
                        self.edit.set_preedit(&mut self.text, "", None);
                        return Some(Edit::Changed);
                    }
                    return Some(Edit::Quiet);
                }
                let command = modifiers.command();
                let step = if command { Step::Word } else { Step::Char };
                match key {
                    KeyCode::Enter => Some(Edit::Submit),
                    KeyCode::Escape => Some(Edit::Cancel),
                    KeyCode::Backspace => {
                        Self::changed(self.edit.delete(&mut self.text, step, Direction::Back))
                    }
                    KeyCode::Delete => {
                        Self::changed(self.edit.delete(&mut self.text, step, Direction::Forward))
                    }
                    KeyCode::A if command => {
                        self.edit.select_all(&self.text);
                        Some(Edit::Changed)
                    }
                    KeyCode::C if command => {
                        if self.edit.has_selection() {
                            let _ = aurea::window::clipboard::set_text(self.edit.selected(&self.text));
                        }
                        Some(Edit::Quiet)
                    }
                    KeyCode::X if command => {
                        if self.edit.has_selection()
                            && aurea::window::clipboard::set_text(self.edit.selected(&self.text)).is_ok()
                        {
                            self.edit.cut(&mut self.text);
                            Some(Edit::Changed)
                        } else {
                            Some(Edit::Quiet)
                        }
                    }
                    KeyCode::V if command => {
                        let pasted = aurea::window::clipboard::text().ok().flatten().unwrap_or_default();
                        Self::changed(self.edit.insert(&mut self.text, &pasted, Rules::default()))
                    }
                    KeyCode::Z if command && modifiers.shift => {
                        Self::changed(self.edit.redo(&mut self.text))
                    }
                    KeyCode::Z if command => Self::changed(self.edit.undo(&mut self.text)),
                    KeyCode::Y if command => Self::changed(self.edit.redo(&mut self.text)),
                    KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End => {
                        let step = if matches!(key, KeyCode::Home | KeyCode::End) {
                            Step::Line
                        } else {
                            step
                        };
                        let direction = if matches!(key, KeyCode::Left | KeyCode::Home) {
                            Direction::Back
                        } else {
                            Direction::Forward
                        };
                        self.edit
                            .move_caret(&self.text, step, direction, modifiers.shift);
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
        assert_eq!((input.text.as_str(), input.edit.preedit()), ("old", "ㅎ"));
        input.event(&typed("한"));
        input.event(&WindowEvent::ImePreedit {
            text: String::new(),
            cursor: None,
        });
        assert_eq!((input.text.as_str(), input.edit.preedit()), ("한", ""));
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

    #[test]
    fn caret_moves_and_inserts_inside_korean_text() {
        let mut input = TextInput::start("한국");
        input.event(&key(KeyCode::End));
        input.event(&key(KeyCode::Left));
        input.event(&typed("어"));
        assert_eq!(input.text, "한어국");
        input.event(&key(KeyCode::Delete));
        assert_eq!(input.text, "한어");
    }

    #[test]
    fn cancelling_composition_keeps_the_selected_text() {
        let mut input = TextInput::start("original");
        input.event(&WindowEvent::ImePreedit {
            text: "한".into(),
            cursor: Some(3),
        });
        assert_eq!(input.event(&key(KeyCode::Enter)), Some(Edit::Quiet));
        assert_eq!(input.event(&key(KeyCode::Escape)), Some(Edit::Changed));
        assert_eq!(input.text, "original");
        assert!(input.edit.preedit().is_empty());
        assert_eq!(input.edit.selected(&input.text), "original");
    }

    #[test]
    fn shift_selection_and_undo_restore_replaced_text() {
        let mut input = TextInput::start("abcd");
        input.event(&key(KeyCode::Home));
        let mut event = key(KeyCode::Right);
        if let WindowEvent::KeyInput { modifiers, .. } = &mut event {
            modifiers.shift = true;
        }
        input.event(&event);
        input.event(&event);
        assert_eq!(input.edit.selected(&input.text), "ab");
        input.event(&typed("X"));
        assert_eq!(input.text, "Xcd");
        assert!(input.edit.undo(&mut input.text));
        assert_eq!(input.text, "abcd");
    }

    #[test]
    fn page_fields_start_with_the_caret_after_their_text() {
        let mut input = TextInput::at_end("안녕");
        input.event(&typed("하세요"));
        assert_eq!(input.text, "안녕하세요");
        assert!(input.newline());
        input.event(&typed("x"));
        assert_eq!(input.text, "안녕하세요
x");
    }

    #[test]
    fn a_pasted_line_break_becomes_a_space_in_a_one_line_field() {
        let mut input = TextInput::at_end("go ");
        input.event(&typed("first\r\nsecond\nthird"));
        assert_eq!(input.text, "go first second third");
    }
}
