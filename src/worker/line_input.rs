//! One line of text as it is typed: the instance prompts, a form's text rows
//! and a password's panel all take their keys through it, so each moves its
//! cursor and deletes the same way.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_width::UnicodeWidthChar;

/// A line of text and where in it the next character goes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct LineInput {
    text: String,
    /// A byte offset into `text`, always between two characters.
    cursor: usize,
}

impl LineInput {
    /// A line holding `text`, the cursor after it.
    pub(super) fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        let cursor = text.len();
        Self { text, cursor }
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }

    /// The text, leaving the line empty.
    pub(super) fn take(&mut self) -> String {
        self.cursor = 0;
        std::mem::take(&mut self.text)
    }

    /// Take `key` if it types, deletes or moves within the line, and say
    /// whether it did. A letter held with Ctrl or Alt types nothing; Ctrl+U
    /// empties the line.
    pub(super) fn key(&mut self, key: KeyEvent) -> bool {
        let chord = key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match key.code {
            KeyCode::Char('u') if key.modifiers == KeyModifiers::CONTROL => {
                self.text.clear();
                self.cursor = 0;
            }
            KeyCode::Char(_) if chord => return false,
            KeyCode::Char(character) => {
                self.text.insert(self.cursor, character);
                self.cursor += character.len_utf8();
            }
            KeyCode::Backspace => {
                if let Some(before) = self.text[..self.cursor].chars().next_back() {
                    self.cursor -= before.len_utf8();
                    self.text.remove(self.cursor);
                }
            }
            KeyCode::Delete => {
                if self.cursor < self.text.len() {
                    self.text.remove(self.cursor);
                }
            }
            KeyCode::Left => {
                if let Some(before) = self.text[..self.cursor].chars().next_back() {
                    self.cursor -= before.len_utf8();
                }
            }
            KeyCode::Right => {
                if let Some(after) = self.text[self.cursor..].chars().next() {
                    self.cursor += after.len_utf8();
                }
            }
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            _ => return false,
        }
        true
    }

    /// The line as `room` columns show it, and the column the cursor is in: the
    /// whole text where it fits with a column left for a cursor after it,
    /// otherwise the part around the cursor, `…` at each end that is cut. A
    /// `masked` line shows a dot for each character.
    ///
    /// Columns are counted a character at a time, which is how a terminal draws
    /// Chinese, Japanese and Korean. An emoji made of several characters is
    /// drawn narrower or wider than its characters add up to, and the cursor
    /// after one is then off by that much. A name refuses one (an instance's,
    /// a password's, and a target's by `config::check_target_name`), which
    /// leaves `[branding]`'s text as the one row where it can be typed.
    pub(super) fn window(&self, room: usize, masked: bool) -> (String, usize) {
        let cells: Vec<(char, usize)> = self
            .text
            .chars()
            .map(|character| {
                if masked {
                    ('•', 1)
                } else {
                    (character, character.width().unwrap_or(0))
                }
            })
            .collect();
        let at = self.text[..self.cursor].chars().count();
        let width = |cells: &[(char, usize)]| cells.iter().map(|(_, wide)| wide).sum::<usize>();
        if width(&cells) < room {
            let shown = cells.iter().map(|(character, _)| character).collect();
            return (shown, width(&cells[..at]));
        }
        if room == 0 {
            return (String::new(), 0);
        }
        // What is before the cursor, from the first character that leaves room
        // for the one under the cursor, a cut at either end taking a column
        // for its `…`.
        let under = cells.get(at).map_or(1, |(_, wide)| *wide) + usize::from(at + 1 < cells.len());
        // Its width is kept as `start` moves, not summed again at each step: a
        // line can be an inline logo, tens of thousands of characters long.
        let mut ahead = width(&cells[..at]);
        let mut start = 0;
        while start < at && ahead + usize::from(start > 0) + under > room {
            ahead -= cells[start].1;
            start += 1;
        }
        let before = ahead + usize::from(start > 0);
        let mut shown = String::new();
        if start > 0 {
            shown.push('…');
        }
        shown.extend(cells[start..at].iter().map(|(character, _)| character));
        let column = before.min(room - 1);
        // Then what follows it, a cut end taking a column the same way.
        let mut used = before;
        let mut end = at;
        while end < cells.len() {
            let (character, wide) = cells[end];
            let more = usize::from(end + 1 < cells.len());
            if used + wide + more > room {
                break;
            }
            used += wide;
            shown.push(character);
            end += 1;
        }
        if end < cells.len() && used < room {
            shown.push('…');
        }
        (shown, column)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(line: &mut LineInput, code: KeyCode) -> bool {
        line.key(KeyEvent::from(code))
    }

    #[test]
    fn a_character_goes_in_at_the_cursor() {
        let mut line = LineInput::new("192.168.1.2");
        for _ in 0..4 {
            assert!(press(&mut line, KeyCode::Left));
        }
        press(&mut line, KeyCode::Backspace);
        press(&mut line, KeyCode::Char('0'));
        assert_eq!(line.text(), "192.160.1.2");
        press(&mut line, KeyCode::Delete);
        assert_eq!(line.text(), "192.1601.2");
        press(&mut line, KeyCode::Home);
        press(&mut line, KeyCode::Char('x'));
        press(&mut line, KeyCode::End);
        press(&mut line, KeyCode::Char('y'));
        assert_eq!(line.text(), "x192.1601.2y");
    }

    #[test]
    fn the_cursor_stops_at_each_end_and_steps_whole_characters() {
        let mut line = LineInput::new("閘道a");
        press(&mut line, KeyCode::Right);
        press(&mut line, KeyCode::Delete);
        assert_eq!(line.text(), "閘道a");
        press(&mut line, KeyCode::Left);
        press(&mut line, KeyCode::Left);
        press(&mut line, KeyCode::Backspace);
        assert_eq!(line.text(), "道a");
        press(&mut line, KeyCode::Backspace);
        press(&mut line, KeyCode::Left);
        assert_eq!(line.text(), "道a");
        assert_eq!(line.window(10, false), ("道a".to_owned(), 0));
    }

    /// Wide text puts the cursor where the terminal draws what is before it.
    #[test]
    fn the_cursor_follows_chinese_japanese_and_korean() {
        for text in [
            "閘道設定檔，測試。",
            "网关配置：办公室（一）",
            "ゲートウェイ・カナ",
            "게이트웨이 한글",
            "ｆｕｌｌ　ｗｉｄｔｈ",
        ] {
            let mut line = LineInput::new(text);
            for _ in 0..=text.chars().count() {
                let (shown, column) = line.window(80, false);
                let before = &line.text()[..line.cursor];
                assert_eq!(shown, text);
                assert_eq!(
                    column,
                    unicode_width::UnicodeWidthStr::width(before),
                    "{before:?}"
                );
                press(&mut line, KeyCode::Left);
            }
        }
    }

    /// What a target's name may hold is what this cursor counts right: each
    /// character a fixed width, and no two of them drawn as one.
    #[test]
    fn a_target_name_is_made_of_characters_the_cursor_counts() {
        let named: String = (0..=u32::from(char::MAX))
            .filter_map(char::from_u32)
            .filter(|c| crate::config::check_target_name(&c.to_string()).is_ok())
            .collect();
        for c in named.chars() {
            let expected = if c.is_ascii() { 1 } else { 2 };
            assert_eq!(UnicodeWidthChar::width(c), Some(expected), "{c:?}");
        }
        let each: usize = named.chars().filter_map(UnicodeWidthChar::width).sum();
        assert_eq!(unicode_width::UnicodeWidthStr::width(named.as_str()), each);
    }

    #[test]
    fn a_chord_types_nothing_and_ctrl_u_empties_the_line() {
        let mut line = LineInput::new("office");
        let chord = |code, modifiers| KeyEvent::new(KeyCode::Char(code), modifiers);
        assert!(!line.key(chord('a', KeyModifiers::CONTROL)));
        assert!(!line.key(chord('a', KeyModifiers::ALT)));
        assert!(!press(&mut line, KeyCode::Up));
        assert_eq!(line.text(), "office");
        assert!(line.key(chord('O', KeyModifiers::SHIFT)));
        assert_eq!(line.text(), "officeO");
        assert!(line.key(chord('u', KeyModifiers::CONTROL)));
        assert_eq!(line.text(), "");
        assert_eq!(line.window(10, false), (String::new(), 0));
    }

    #[test]
    fn a_line_that_fits_is_shown_whole() {
        let mut line = LineInput::new("閘道 a");
        assert_eq!(line.window(7, false), ("閘道 a".to_owned(), 6));
        press(&mut line, KeyCode::Home);
        press(&mut line, KeyCode::Right);
        assert_eq!(line.window(7, false), ("閘道 a".to_owned(), 2));
        assert_eq!(line.window(7, true), ("••••".to_owned(), 1));
    }

    #[test]
    fn a_long_line_keeps_its_cursor_in_view() {
        let mut line = LineInput::new("abcdefghij");
        // The end, with the last column the cursor's.
        assert_eq!(line.window(6, false), ("…ghij".to_owned(), 5));
        for _ in 0..5 {
            press(&mut line, KeyCode::Left);
        }
        // Cut at both ends, the cursor on `f`.
        assert_eq!(line.window(6, false), ("…cdef…".to_owned(), 4));
        press(&mut line, KeyCode::Home);
        assert_eq!(line.window(6, false), ("abcde…".to_owned(), 0));
        // An inline logo's length, its end found in one pass over it.
        let logo = LineInput::new("x".repeat(200_000) + "end");
        assert_eq!(logo.window(6, false), ("…xend".to_owned(), 5));
        for room in 0..12 {
            for moves in 0..11 {
                let mut line = LineInput::new("ab閘道cd網關ef");
                for _ in 0..moves {
                    press(&mut line, KeyCode::Left);
                }
                let (shown, column) = line.window(room, false);
                let wide = unicode_width::UnicodeWidthStr::width(shown.as_str());
                assert!(wide <= room, "{shown:?} in {room}");
                assert!(column < room.max(1), "{column} in {room}");
            }
        }
    }
}
