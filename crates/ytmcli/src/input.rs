//! A one-line text field.

use ratatui::crossterm::event::KeyCode;

#[derive(Default)]
pub struct Input {
    text: Vec<char>,
    cursor: usize,
}

impl Input {
    pub fn text(&self) -> String {
        self.text.iter().collect()
    }

    /// The text before and after the cursor.
    pub fn parts(&self) -> (String, String) {
        let (before, after) = self.text.split_at(self.cursor);
        (before.iter().collect(), after.iter().collect())
    }

    pub fn insert(&mut self, text: &str) {
        for character in text.chars().filter(|c| !c.is_control()) {
            self.text.insert(self.cursor, character);
            self.cursor += 1;
        }
    }

    /// Returns false for keys that don't edit anything.
    pub fn edit(&mut self, code: KeyCode, control: bool) -> bool {
        match code {
            KeyCode::Char('u') if control => self.clear(),
            KeyCode::Char('w') if control => self.delete_word(),
            KeyCode::Char('a') if control => self.home(),
            KeyCode::Char('e') if control => self.end(),
            KeyCode::Char(character) if !control => self.insert(character.encode_utf8(&mut [0; 4])),
            KeyCode::Backspace => self.backspace(),
            KeyCode::Delete => self.delete(),
            KeyCode::Left => self.left(),
            KeyCode::Right => self.right(),
            KeyCode::Home => self.home(),
            KeyCode::End => self.end(),
            _ => return false,
        }
        true
    }

    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.text.remove(self.cursor);
        }
    }

    pub fn delete(&mut self) {
        if self.cursor < self.text.len() {
            self.text.remove(self.cursor);
        }
    }

    pub fn delete_word(&mut self) {
        while self.cursor > 0 && self.text[self.cursor - 1].is_whitespace() {
            self.backspace();
        }
        while self.cursor > 0 && !self.text[self.cursor - 1].is_whitespace() {
            self.backspace();
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.text.len());
    }

    pub fn home(&mut self) {
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.cursor = self.text.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_happens_at_the_cursor() {
        let mut input = Input::default();
        input.insert("héllo wörld");
        input.home();
        input.right();
        input.delete();
        input.insert("e");
        input.end();
        input.delete_word();
        input.insert("日本\n");
        assert_eq!(input.text(), "hello 日本");
        input.left();
        assert_eq!(input.parts(), ("hello 日".into(), "本".into()));
        input.backspace();
        assert_eq!(input.text(), "hello 本");
    }
}
