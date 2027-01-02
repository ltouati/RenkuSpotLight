// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Shared single-line keyboard text editing dispatcher for `TextInputState`,
//! used by both `RenkuSpotLight` and `Spotlight Preferences` to eliminate
//! duplicated shortcut handling (`Ctrl+A/E/U/K/W`, `Ctrl/Alt+V`, navigation,
//! deletion, and printable character insertion).

use renku_kit::TextInputState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEditOutcome {
    /// Key was not a text-editing keystroke; caller should handle it.
    Ignored,
    /// Caret moved (view needs redraw, text unchanged).
    CursorMoved,
    /// Text content changed (view needs redraw + optional live search refresh).
    TextChanged,
}

/// Applies standard desktop + readline single-line editing keystrokes to `input`.
/// Returns `TextEditOutcome::Ignored` for keys outside text editing (e.g.
/// `Enter`, `Escape`, `Up`, `Down`, `PageUp`, `PageDown`, `Ctrl+C`).
pub fn apply_text_edit_key(
    input: &mut TextInputState,
    key_low: &str,
    key_char: Option<&str>,
    ctrl: bool,
    alt: bool,
    platform: bool,
    clipboard_text: Option<&str>,
) -> TextEditOutcome {
    let outcome = apply_text_edit_key_inner(
        input,
        key_low,
        key_char,
        ctrl,
        alt,
        platform,
        clipboard_text,
    );
    if outcome != TextEditOutcome::Ignored {
        input.reset_caret_blink();
    }
    outcome
}

fn apply_text_edit_key_inner(
    input: &mut TextInputState,
    key_low: &str,
    key_char: Option<&str>,
    ctrl: bool,
    alt: bool,
    platform: bool,
    clipboard_text: Option<&str>,
) -> TextEditOutcome {
    let cmd_mod = ctrl || alt || platform;
    if cmd_mod {
        match key_low {
            "v" => {
                if let Some(text) = clipboard_text
                    && input.insert_sanitized_single_line(text)
                {
                    return TextEditOutcome::TextChanged;
                }
                return TextEditOutcome::CursorMoved;
            }
            "a" if ctrl => {
                input.move_home();
                return TextEditOutcome::CursorMoved;
            }
            "e" if ctrl => {
                input.move_end();
                return TextEditOutcome::CursorMoved;
            }
            "u" if ctrl => {
                return if input.delete_to_start() {
                    TextEditOutcome::TextChanged
                } else {
                    TextEditOutcome::CursorMoved
                };
            }
            "k" if ctrl => {
                return if input.delete_to_end() {
                    TextEditOutcome::TextChanged
                } else {
                    TextEditOutcome::CursorMoved
                };
            }
            "w" if ctrl => {
                return if input.delete_prev_word() {
                    TextEditOutcome::TextChanged
                } else {
                    TextEditOutcome::CursorMoved
                };
            }
            _ => return TextEditOutcome::Ignored,
        }
    }

    match key_low {
        "left" => {
            input.move_left();
            TextEditOutcome::CursorMoved
        }
        "right" => {
            input.move_right();
            TextEditOutcome::CursorMoved
        }
        "home" => {
            input.move_home();
            TextEditOutcome::CursorMoved
        }
        "end" => {
            input.move_end();
            TextEditOutcome::CursorMoved
        }
        "backspace" => {
            if input.backspace() {
                TextEditOutcome::TextChanged
            } else {
                TextEditOutcome::CursorMoved
            }
        }
        "delete" => {
            if input.delete() {
                TextEditOutcome::TextChanged
            } else {
                TextEditOutcome::CursorMoved
            }
        }
        "enter" | "escape" | "up" | "down" | "pageup" | "pagedown" | "tab" => {
            TextEditOutcome::Ignored
        }
        _ => {
            if let Some(ch) = key_char
                && !ch.is_empty()
            {
                input.insert_str(ch);
                TextEditOutcome::TextChanged
            } else {
                TextEditOutcome::Ignored
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_readline_clipboard_navigation_and_printable_keys() {
        let mut inp = TextInputState::new("hello world");

        assert_eq!(
            apply_text_edit_key(&mut inp, "w", None, true, false, false, None),
            TextEditOutcome::TextChanged
        );
        assert_eq!(inp.text(), "hello ");

        assert_eq!(
            apply_text_edit_key(&mut inp, "v", None, false, true, false, Some("renku\nos")),
            TextEditOutcome::TextChanged
        );
        assert_eq!(inp.text(), "hello renku os");

        assert_eq!(
            apply_text_edit_key(&mut inp, "a", None, true, false, false, None),
            TextEditOutcome::CursorMoved
        );
        assert_eq!(
            apply_text_edit_key(&mut inp, "k", None, true, false, false, None),
            TextEditOutcome::TextChanged
        );
        assert_eq!(inp.text(), "");

        assert_eq!(
            apply_text_edit_key(&mut inp, "x", Some("x"), false, false, false, None),
            TextEditOutcome::TextChanged
        );
        assert_eq!(inp.text(), "x");

        assert_eq!(
            apply_text_edit_key(&mut inp, "u", None, true, false, false, None),
            TextEditOutcome::TextChanged
        );
        assert_eq!(inp.text(), "");

        // Non-editing navigation/control keys must return Ignored.
        assert_eq!(
            apply_text_edit_key(&mut inp, "enter", None, false, false, false, None),
            TextEditOutcome::Ignored
        );
        assert_eq!(
            apply_text_edit_key(&mut inp, "escape", None, false, false, false, None),
            TextEditOutcome::Ignored
        );
        assert_eq!(
            apply_text_edit_key(&mut inp, "c", None, true, false, false, None),
            TextEditOutcome::Ignored
        );

        // Typing and navigation reset the caret blink phase to solid visible.
        assert_eq!(
            apply_text_edit_key(&mut inp, "a", Some("a"), false, false, false, None),
            TextEditOutcome::TextChanged
        );
        assert!(inp.caret_visible());
        assert_eq!(
            apply_text_edit_key(&mut inp, "left", None, false, false, false, None),
            TextEditOutcome::CursorMoved
        );
        assert!(inp.caret_visible());
    }
}
