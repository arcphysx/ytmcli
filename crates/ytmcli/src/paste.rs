//! Reads a secret that the user pastes, without showing it.

use crate::language::say;
use anyhow::{Result, bail, ensure};
use ratatui::crossterm::{
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    style::Print,
    terminal,
};
use std::io::{IsTerminal, Read, stdin, stdout};

/// Tell the terminal to hand over what someone pastes in one piece. On Windows, the
/// marks around it would arrive as if someone had typed them, the first one as Esc.
pub const ON: &str = if cfg!(windows) { "" } else { "\x1b[?2004h" };
pub const OFF: &str = if cfg!(windows) { "" } else { "\x1b[?2004l" };

/// Reads what the user pastes after this hint, or what another program sends.
pub fn pasted(hint: &str) -> Result<String> {
    let mut text = String::new();
    if !stdin().is_terminal() {
        stdin().read_to_string(&mut text)?;
        return Ok(text);
    }
    println!("{hint}\n");
    // A line of a terminal can't be long enough, so this reads key by key.
    let _raw = Raw::start()?;
    while !take(&mut text, event::read()?)? {}
    ensure!(!text.trim().is_empty(), say::errors::nothing_pasted());
    Ok(text)
}

/// Adds what was typed or pasted. Returns whether that was all.
fn take(text: &mut String, event: Event) -> Result<bool> {
    match event {
        Event::Paste(pasted) => {
            text.push_str(&pasted);
            return Ok(true);
        }
        Event::Key(key) if key.kind != KeyEventKind::Release => match key.code {
            KeyCode::Char('c' | 'd') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                bail!(say::errors::nothing_pasted())
            }
            KeyCode::Esc => bail!(say::errors::nothing_pasted()),
            // Some terminals paste by typing. Then, a copied request has several lines.
            KeyCode::Enter if text.ends_with('\\') => text.push('\n'),
            KeyCode::Enter => return Ok(true),
            KeyCode::Char(c) => text.push(c),
            KeyCode::Backspace => drop(text.pop()),
            _ => {}
        },
        _ => {}
    }
    Ok(false)
}

/// The terminal hands over every key at once, for as long as this exists.
struct Raw;

impl Raw {
    fn start() -> Result<Self> {
        terminal::enable_raw_mode()?;
        let raw = Self;
        execute!(stdout(), Print(ON))?;
        Ok(raw)
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        let _ = execute!(stdout(), Print(OFF));
        let _ = terminal::disable_raw_mode();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyEvent;

    #[test]
    fn requests_with_several_lines_are_one_paste() {
        let mut text = String::new();
        assert!(take(&mut text, Event::Paste("curl \\\n -b 'x'".into())).unwrap());
        assert_eq!(text, "curl \\\n -b 'x'");

        let mut text = String::new();
        let mut press = |code| take(&mut text, Event::Key(KeyEvent::from(code))).unwrap();
        for c in "a\\".chars() {
            assert!(!press(KeyCode::Char(c)));
        }
        assert!(!press(KeyCode::Enter));
        assert!(!press(KeyCode::Char('b')) && !press(KeyCode::Char('c')) && !press(KeyCode::Backspace));
        assert!(press(KeyCode::Enter));
        assert_eq!(text, "a\\\nb");
        let stop = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert!(take(&mut text, Event::Key(stop)).is_err());
    }
}
