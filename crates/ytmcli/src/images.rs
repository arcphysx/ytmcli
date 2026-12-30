//! Shows covers as real pictures, in terminals that can do that.

use crate::covers::Cover;
use base64::{Engine, prelude::BASE64_STANDARD};
use ratatui::{
    buffer::Buffer,
    layout::{Rect, Size},
    style::{Color, Style},
};
use std::{env, fmt::Write, sync::Arc};

/// How a terminal takes pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Kitty and Ghostty: the picture is sent once, and special characters show
    /// its parts wherever they are.
    Kitty,
    /// iTerm2 and WezTerm: the picture is painted over the characters.
    Iterm,
}

/// A cover that belongs on the screen.
#[derive(Clone, Debug)]
pub struct Picture {
    pub cover: Arc<Cover>,
    pub area: Rect,
}

impl Picture {
    fn is_cover(&self, other: &Arc<Cover>) -> bool {
        Arc::ptr_eq(&self.cover, other)
    }
}

impl Way {
    pub fn find() -> Option<Self> {
        Self::of(|name| env::var(name).unwrap_or_default())
    }

    fn of(variable: impl Fn(&str) -> String) -> Option<Self> {
        let (terminal, program) = (variable("TERM"), variable("TERM_PROGRAM"));
        // These sit between a program and its terminal, and lose the pictures.
        let is_between = ["TMUX", "STY", "ZELLIJ"].iter().any(|name| !variable(name).is_empty());
        // Terminals with another name got the rest from the one that started them.
        if is_between || !terminal.starts_with("xterm") {
            return None;
        }
        match program.as_str() {
            _ if ["xterm-kitty", "xterm-ghostty"].contains(&terminal.as_str()) => Some(Self::Kitty),
            "ghostty" => Some(Self::Kitty),
            "iTerm.app" | "WezTerm" => Some(Self::Iterm),
            "" if variable("LC_TERMINAL") == "iTerm2" => Some(Self::Iterm),
            _ => None,
        }
    }
}

/// What the terminal has got so far.
pub struct Images {
    way: Option<Way>,
    /// For Kitty: the pictures that it knows, with their numbers and sizes.
    known: Vec<(u8, Picture)>,
    last_number: u8,
    /// For iTerm: what is on the screen of this size.
    painted: Vec<Picture>,
    screen: Size,
}

/// As many as can be on the screen at once, and a few more.
const KNOWN: usize = 4;

impl Images {
    pub fn new(way: Option<Way>) -> Self {
        Self { way, known: Vec::new(), last_number: 0, painted: Vec::new(), screen: Size::default() }
    }

    /// What to send before the characters: pictures that they refer to. Fills in
    /// their numbers.
    pub fn before(&mut self, pictures: &[Picture], buffer: &mut Buffer) -> String {
        let mut codes = String::new();
        if self.way != Some(Way::Kitty) {
            return codes;
        }
        for (at, picture) in pictures.iter().enumerate() {
            let size = picture.area.as_size();
            let known = self.known.iter().position(|(_, known)| known.is_cover(&picture.cover));
            let number = match known {
                Some(place) => {
                    let (number, known) = &mut self.known[place];
                    if known.area.as_size() != size {
                        let Size { width, height } = size;
                        let _ = write!(codes, "\x1b_Ga=p,U=1,q=2,i={number},p=1,c={width},r={height}\x1b\\");
                    }
                    *known = picture.clone();
                    *number
                }
                None => {
                    self.last_number = self.last_number % 254 + 1;
                    codes += &send(self.last_number, &picture.cover.png, size);
                    self.known.push((self.last_number, picture.clone()));
                    self.last_number
                }
            };
            fill_in(buffer, at, number);
        }
        while self.known.len() > KNOWN {
            let is_needed = |(_, known): &(u8, Picture)| pictures.iter().any(|picture| known.is_cover(&picture.cover));
            let Some(old) = self.known.iter().position(|known| !is_needed(known)) else { break };
            codes += &forget(self.known.remove(old).0);
        }
        codes
    }

    /// What to send after the characters: pictures that cover them.
    pub fn after(&mut self, pictures: &[Picture], screen: Size) -> String {
        let mut codes = String::new();
        if self.way != Some(Way::Iterm) {
            return codes;
        }
        // Another size of the window has wiped everything.
        if std::mem::replace(&mut self.screen, screen) != screen {
            self.painted.clear();
        }
        for Picture { cover, area } in pictures {
            if !self.painted.iter().any(|painted| painted.is_cover(cover) && painted.area == *area) {
                let Rect { x, y, width, height } = *area;
                let (row, column, bytes) = (y + 1, x + 1, cover.png.len());
                let data = BASE64_STANDARD.encode(&cover.png);
                let _ = write!(
                    codes,
                    "\x1b7\x1b[{row};{column}H\x1b]1337;File=inline=1;size={bytes};width={width};height={height};\
                     preserveAspectRatio=0;doNotMoveCursor=1:{data}\x07\x1b8"
                );
            }
        }
        self.painted = pictures.to_vec();
        codes
    }

    /// What to send at the end.
    pub fn leave(&mut self) -> String {
        self.known.drain(..).map(|(number, _)| forget(number)).collect()
    }
}

/// Gives a terminal like Kitty a picture, in parts that it accepts.
fn send(number: u8, png: &[u8], Size { width, height }: Size) -> String {
    const PART: usize = 4096;
    let data = BASE64_STANDARD.encode(png);
    let mut codes = String::with_capacity(data.len() + data.len() / PART * 16 + 100);
    let count = data.len().div_ceil(PART);
    for at in 0..count {
        let part = &data[at * PART..data.len().min((at + 1) * PART)];
        let more = u8::from(at + 1 < count);
        let _ = match at {
            0 => write!(codes, "\x1b_Ga=T,U=1,q=2,f=100,i={number},p=1,c={width},r={height},m={more};{part}\x1b\\"),
            _ => write!(codes, "\x1b_Gq=2,m={more};{part}\x1b\\"),
        };
    }
    codes
}

fn forget(number: u8) -> String {
    format!("\x1b_Ga=d,d=I,q=2,i={number}\x1b\\")
}

/// Kitty puts a part of a picture in the place of this character.
const PLACEHOLDER: char = '\u{10EEEE}';
/// These accents say which row and which column, and the colour says which picture.
const ACCENTS: [char; 24] = [
    '\u{0305}', '\u{030D}', '\u{030E}', '\u{0310}', '\u{0312}', '\u{033D}', '\u{033E}', '\u{033F}', '\u{0346}',
    '\u{034A}', '\u{034B}', '\u{034C}', '\u{0350}', '\u{0351}', '\u{0352}', '\u{0357}', '\u{035B}', '\u{0363}',
    '\u{0364}', '\u{0365}', '\u{0366}', '\u{0367}', '\u{0368}', '\u{0369}',
];
/// Stands for the number of a picture until that is known, together with its place
/// in the list.
const UNNAMED: Color = Color::Rgb(1, 254, 0);

/// Draws the characters for the picture with this place in the list.
pub fn placeholders(buffer: &mut Buffer, area: Rect, at: usize, background: Color) {
    let Color::Rgb(red, green, _) = UNNAMED else { return };
    let style = Style::new().fg(Color::Rgb(red, green, at as u8)).bg(background);
    for place in area.intersection(buffer.area).positions() {
        let accent = |at: u16| ACCENTS[usize::from(at).min(ACCENTS.len() - 1)];
        let symbol = String::from_iter([PLACEHOLDER, accent(place.y - area.y), accent(place.x - area.x)]);
        buffer[place].reset();
        buffer[place].set_symbol(&symbol).set_style(style);
    }
}

fn fill_in(buffer: &mut Buffer, at: usize, number: u8) {
    let Color::Rgb(red, green, _) = UNNAMED else { return };
    for cell in &mut buffer.content {
        if cell.fg == Color::Rgb(red, green, at as u8) && cell.symbol().starts_with(PLACEHOLDER) {
            cell.set_fg(Color::Indexed(number));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::covers::tests::quarters;

    fn way(variables: &[(&str, &str)]) -> Option<Way> {
        let find = |name: &str| variables.iter().find(|(known, _)| *known == name).map(|(_, value)| *value);
        Way::of(|name| find(name).unwrap_or_default().into())
    }

    #[test]
    fn terminals_are_told_apart() {
        assert_eq!(way(&[("TERM", "xterm-kitty")]), Some(Way::Kitty));
        assert_eq!(way(&[("TERM", "xterm-256color"), ("TERM_PROGRAM", "ghostty")]), Some(Way::Kitty));
        assert_eq!(way(&[("TERM", "xterm-256color"), ("TERM_PROGRAM", "iTerm.app")]), Some(Way::Iterm));
        assert_eq!(way(&[("TERM", "xterm-256color"), ("LC_TERMINAL", "iTerm2")]), Some(Way::Iterm));
        assert_eq!(way(&[("TERM", "xterm-256color"), ("TERM_PROGRAM", "Apple_Terminal")]), None);
        assert_eq!(way(&[("TERM", "alacritty"), ("TERM_PROGRAM", "ghostty")]), None);
        assert_eq!(way(&[("TERM", "xterm-kitty"), ("TMUX", "/tmp/x")]), None);
        assert_eq!(way(&[]), None);
    }

    #[test]
    fn a_picture_is_sent_once() {
        let mut images = Images::new(Some(Way::Kitty));
        let area = Rect::new(0, 0, 4, 2);
        let picture = Picture { cover: quarters().into(), area };
        let mut buffer = Buffer::empty(area);
        placeholders(&mut buffer, area, 0, Color::Black);
        let codes = images.before(std::slice::from_ref(&picture), &mut buffer);
        assert!(codes.starts_with("\x1b_Ga=T,U=1,q=2,f=100,i=1,p=1,c=4,r=2,m=0;iVBOR") && codes.ends_with("\x1b\\"));
        assert_eq!((buffer[(3, 1)].symbol(), buffer[(3, 1)].fg), ("\u{10EEEE}\u{030D}\u{0310}", Color::Indexed(1)));
        assert_eq!(images.before(std::slice::from_ref(&picture), &mut buffer), "");
        let larger = Picture { area: Rect::new(0, 0, 8, 4), ..picture };
        assert_eq!(images.before(&[larger], &mut buffer), "\x1b_Ga=p,U=1,q=2,i=1,p=1,c=8,r=4\x1b\\");
        assert_eq!(images.after(&[], area.as_size()), "");
        assert_eq!(images.leave(), "\x1b_Ga=d,d=I,q=2,i=1\x1b\\");
    }

    #[test]
    fn long_pictures_come_in_parts() {
        let codes = send(7, &[1; 7000], Size::new(1, 1));
        let parts: Vec<_> = codes.split_terminator("\x1b\\").collect();
        assert_eq!(parts.len(), 3);
        assert!(parts[0].contains("m=1;") && parts[1].starts_with("\x1b_Gq=2,m=1;") && parts[2].contains("m=0;"));
        assert_eq!(parts[1].len(), "\x1b_Gq=2,m=1;".len() + 4096);
    }

    #[test]
    fn old_pictures_are_forgotten() {
        let mut images = Images::new(Some(Way::Kitty));
        let area = Rect::new(0, 0, 1, 1);
        let mut buffer = Buffer::empty(area);
        let mut codes = String::new();
        for _ in 0..KNOWN + 1 {
            codes = images.before(&[Picture { cover: quarters().into(), area }], &mut buffer);
        }
        assert!(codes.ends_with("\x1b_Ga=d,d=I,q=2,i=1\x1b\\"));
        assert_eq!(images.known.len(), KNOWN);
    }

    #[test]
    fn painted_pictures_come_back_after_a_change() {
        let mut images = Images::new(Some(Way::Iterm));
        let picture = Picture { cover: quarters().into(), area: Rect::new(2, 1, 4, 2) };
        let mut after = |pictures: &[Picture], width| images.after(pictures, Size::new(width, 30));
        let codes = after(std::slice::from_ref(&picture), 100);
        assert!(codes.starts_with("\x1b7\x1b[2;3H\x1b]1337;File=inline=1;size="));
        assert_eq!(after(std::slice::from_ref(&picture), 100), "");
        assert!(!after(std::slice::from_ref(&picture), 101).is_empty());
        assert_eq!(after(&[], 101), "");
        assert!(!after(&[picture], 101).is_empty());
    }
}
