//! The deck: the machine with the music, display, progress bar and keys.

use super::{
    AUTHOR, BARS, Canvas, clock, cut_end, fit, join,
    machines::{LARGE, SMALL},
    pad,
};
use crate::{
    app::{Action, TargetKind},
    language::say,
    motion::{BANDS, LOADING},
    settings::Machine,
    theme::mix,
};
use ratatui::{
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
};
use unicode_width::UnicodeWidthStr;
use ytmcli_protocol::Repeat;

/// The volume, step by step.
const STEPS: [&str; 10] = ["▁", "▂", "▂", "▃", "▄", "▄", "▅", "▆", "▇", "█"];

/// The volume control has a name, the steps and a number.
fn volume_width() -> u16 {
    (say::deck::volume().width() + 1 + STEPS.len() + 4) as u16
}

fn stereo(machine: Machine) -> String {
    say::deck::name(machine.name())
}

/// The name of a key on the deck. If the letter on the keyboard is not in it, that
/// stands in front.
fn with_letter(letter: char, name: &str) -> String {
    if name.contains(letter) { name.into() } else { format!("{letter} {name}") }
}

impl Canvas<'_> {
    /// Draws the deck at the top of the area and returns its height.
    pub(super) fn deck(&mut self, area: Rect) -> u16 {
        let size = match (area.width, area.height) {
            (96.., 34..) => Some(LARGE),
            (84.., 23..) => Some(SMALL),
            _ => None,
        };
        let height = size.map_or(7, |size| size.height + 5);
        let area = Rect { height, ..area };
        let brand = self.style(self.theme.muted).add_modifier(Modifier::DIM);
        let machine = self.app.settings.machine;
        // The name changes the machine, and says so.
        let name = Rect { x: area.x + 1, y: area.y, width: stereo(machine).width() as u16 + 2, height: 1 };
        let title = match size {
            Some(_) if self.is_hovered(name) => {
                Line::styled(format!(" m ► {} ", machine.next().name()), self.style(self.theme.display))
            }
            _ => Line::styled(format!(" {} ", stereo(machine)), brand),
        };
        let inner = self.panel(area, title);
        if let Some(size) = size {
            self.target(name, TargetKind::Button(Action::NextMachine));
            if !self.app.motion.medium.title.is_empty() {
                let light = if self.app.settings.shows_cover { "●" } else { "○" };
                let lamp = format!("{} {light}", say::deck::cover());
                // Above the right edge of the machine, or as close as the name allows.
                let left = size.width.saturating_sub(lamp.width() as u16 + 4);
                let x = area.x + 2 + left.max(name.width + 1).max(24);
                self.button(x, area.y, "C", &lamp, Action::Cover);
            }
        }
        let by = format!("{} ", say::deck::by());
        let width = (AUTHOR.len() + by.width()) as u16 + 2;
        let x = self.text(area.right() - width - 2, area.y, 1, " ", brand);
        let x = self.credit(x, area.y, &by, brand);
        self.text(x, area.y, 1, " ", brand);
        let inner = Rect { x: inner.x + 1, width: inner.width - 2, ..inner };
        if let Some(size) = size {
            self.machine(inner.x, inner.y, size);
            let left = size.width + 3;
            let display = Rect { x: inner.x + left, width: inner.width - left, height: size.height, ..inner };
            self.display(display, true);
            self.progress(Rect { y: inner.y + size.height, height: 1, ..inner });
            self.keys(Rect { y: inner.y + size.height + 1, height: 2, ..inner }, true);
        } else {
            self.display(inner, false);
            self.progress(Rect { y: inner.y + 3, height: 1, ..inner });
            self.keys(Rect { y: inner.y + 4, height: 1, ..inner }, false);
        }
        height
    }

    // ---- Display ----

    fn display(&mut self, area: Rect, large: bool) {
        let theme = self.theme;
        let player = self.app.player.clone();
        let (lamp, state) = match () {
            _ if player.track.is_none() => (theme.line, format!("■ {}", say::deck::stopped())),
            _ if player.playing => (theme.good, format!("► {}", say::deck::playing())),
            _ => (theme.display, format!("▌▌{}", say::deck::paused())),
        };
        let unlit = theme.line;
        let (repeat, repeat_lamp) = match player.repeat {
            Some(Repeat::All) => (say::deck::repeat_all(), theme.display),
            Some(Repeat::One) => (say::deck::repeat_one(), theme.display),
            _ => (say::deck::repeat(), unlit),
        };
        let shuffle_lamp = if player.shuffle == Some(true) { theme.display } else { unlit };
        let position = clock(self.app.position());
        let total = format!("/ {}", clock(player.duration));
        // In a small deck, the time stands in the same row.
        let room =
            if large { area.width } else { area.width.saturating_sub((position.len() + total.len()) as u16 + 3) };
        let state = Span::styled(state, Style::new().fg(lamp).bold());
        let (shuffle, repeat) = (Span::styled(say::deck::shuffle(), shuffle_lamp), Span::styled(repeat, repeat_lamp));
        let lamps = Line::from(vec![state.clone(), Span::raw("   "), shuffle, Span::raw("  "), repeat]);
        let lamps = if lamps.width() <= room.into() { lamps } else { state.into() };
        let after_lamps = self.text(area.x, area.y, room, lamps, Style::new());

        let (title, detail) = match &player.track {
            Some(track) => {
                let name = if track.title.is_empty() { say::deck::loading() } else { &track.title };
                (name.to_owned(), join(&track.artist, &track.album))
            }
            None => (say::deck::empty().into(), say::deck::empty_hint().into()),
        };
        // A new song lights up like a sign that was just switched on.
        let light = 0.2 + 0.8 * self.app.motion.share(self.app.motion.loaded, LOADING);
        let title_color = mix(theme.panel, theme.text, light);
        let is_liked = player.track.as_ref().is_some_and(|track| track.liked == Some(true));
        let mut room = area.width;
        if self.app.is_signed_in() && player.track.is_some() && area.width >= 40 {
            let buttons = [
                ("V", if is_liked { "♥" } else { "♡" }, Action::Like { playing: true }),
                ("A", "+", Action::AddToPlaylist { playing: true }),
            ];
            room -= 12;
            let mut x = area.right() - 11;
            for (key, label, action) in buttons {
                x = self.button(x, area.y + 1, key, label, action) + 1;
            }
        }
        self.text(area.x, area.y + 1, room, fit(&title, room), self.style(title_color).bold());
        let detail_color = mix(theme.panel, theme.detail, light);
        self.text(area.x, area.y + 2, area.width, fit(&detail, area.width), self.style(detail_color));

        let glow = self.style(if player.track.is_some() { theme.display } else { theme.line });
        if large {
            let bottom = area.bottom() - 1;
            let x = self.big_clock(area.x, bottom - 2, &position, glow) + 1;
            let x = self.text(x, bottom, 12, total, self.style(theme.muted)) + 3;
            let top = area.y + 4;
            if x < area.right() {
                self.spectrum(Rect { x, y: top, width: area.right() - x, height: bottom + 1 - top });
            }
        } else {
            let time = format!("{position} {total}");
            let width = time.width() as u16;
            let x = area.right().saturating_sub(width);
            self.text(x, area.y, width, time, glow);
            let room = Rect { x: after_lamps + 2, width: x.saturating_sub(after_lamps + 4), height: 1, ..area };
            if room.width >= BANDS as u16 {
                self.spectrum(Rect { width: BANDS as u16, ..room });
            }
        }
    }

    /// The level meter: one bar per band of the music, with marks that fall slowly.
    fn spectrum(&mut self, area: Rect) {
        let bands = BANDS as u16;
        let (bar, gap) = match area.width / bands {
            0 => return,
            1 => (1, 0),
            room => ((room - 1).min(3), 1),
        };
        let left = area.right() - (bands * (bar + gap) - gap);
        let steps = f64::from(area.height) * 8.0;
        for band in 0..bands {
            let color = self.theme.blend(f64::from(band) / f64::from(bands - 1));
            let level = (self.app.motion.levels[usize::from(band)] * steps).round() as u16;
            let peak = (self.app.motion.peaks[usize::from(band)].0 * steps).round() as u16;
            let x = left + band * (bar + gap);
            for row in 0..area.height {
                let below = row * 8;
                let filled = level.saturating_sub(below).min(8);
                let has_peak = area.height > 1 && peak > level && peak > below && peak <= below + 8;
                let (symbol, color) = match () {
                    _ if filled > 0 => (BARS[usize::from(filled)], color),
                    _ if has_peak && peak - below > 4 => ("▔", mix(color, self.theme.text, 0.5)),
                    _ if has_peak => ("▁", mix(color, self.theme.text, 0.5)),
                    _ if row == 0 => ("▁", self.theme.line),
                    _ => continue,
                };
                let text = symbol.repeat(bar.into());
                self.text(x, area.bottom() - 1 - row, bar, text, self.style(color));
            }
        }
    }

    /// Draws the time in tall digits and returns the column after it.
    fn big_clock(&mut self, x: u16, y: u16, time: &str, style: Style) -> u16 {
        const DIGITS: [[&str; 3]; 10] = [
            ["█▀█", "█ █", "▀▀▀"],
            ["▀█ ", " █ ", "▀▀▀"],
            ["▀▀█", "█▀▀", "▀▀▀"],
            ["▀▀█", " ▀█", "▀▀▀"],
            ["█ █", "▀▀█", "  ▀"],
            ["█▀▀", "▀▀█", "▀▀▀"],
            ["█▀▀", "█▀█", "▀▀▀"],
            ["▀▀█", "  █", "  ▀"],
            ["█▀█", "█▀█", "▀▀▀"],
            ["█▀█", "▀▀█", "▀▀▀"],
        ];
        let mut x = x;
        for character in time.chars() {
            let rows = character.to_digit(10).map_or(["▄", "▄", " "], |digit| DIGITS[digit as usize]);
            for (row, text) in rows.into_iter().enumerate() {
                self.text(x, y + row as u16, 3, text, style);
            }
            x += rows[0].width() as u16 + 1;
        }
        x
    }

    // ---- Controls ----

    fn progress(&mut self, area: Rect) {
        let theme = self.theme;
        let duration = self.app.player.duration;
        let last = f64::from(area.width.max(2) - 1);
        let lit = (f64::from(area.width) * self.app.progress()).round() as u16;
        let hovered = self.app.mouse.filter(|mouse| area.contains(*mouse) && duration > 0.0);
        // A gleam runs along the part that has played.
        let gleam = self.app.time() % 3.5 / 1.6 * (last + 12.0) - 6.0;
        for at in 0..area.width {
            let place = f64::from(at) / last;
            let shine = match self.app.player.playing {
                true => (1.0 - (f64::from(at) - gleam).abs() / 5.0).max(0.0) * 0.55,
                false => 0.0,
            };
            let color = match () {
                _ if at + 1 == lit => theme.text,
                _ if at < lit => mix(theme.blend(place), theme.text, shine),
                _ if hovered.is_some_and(|mouse| at <= mouse.x - area.x) => theme.muted,
                _ => theme.line,
            };
            self.text(area.x + at, area.y, 1, "■", self.style(color));
        }
        if let Some(mouse) = hovered {
            let time = format!(" {} ", clock((f64::from(mouse.x - area.x) / last * duration).floor()));
            let width = time.len() as u16;
            let x = mouse.x.saturating_sub(width / 2).clamp(area.x, area.right() - width);
            self.text(x, area.y, width, time, Style::new().fg(theme.ink).bg(theme.display).bold());
        }
        self.target(area, TargetKind::Progress);
    }

    /// The deck's piano keys and the volume control. The underlined letters are
    /// the keys on the keyboard.
    fn keys(&mut self, area: Rect, tall: bool) {
        let theme = self.theme;
        // Both have the same width, so that nothing moves when the music stops.
        let (play, pause) = (format!("►  {}", say::deck::play()), format!("▌▌ {}", say::deck::pause()));
        let width = play.width().max(pause.width());
        let play = pad(if self.app.player.playing { &pause } else { &play }, width);
        let (back, next) = (with_letter('B', say::deck::back()), with_letter('N', say::deck::next()));
        let (back, next) = (format!("◄◄ {back}"), format!("{next} ►►"));
        let (shuffle, repeat) = (with_letter('S', say::deck::shuffle()), with_letter('R', say::deck::repeat()));
        // The longest words that leave room for the volume.
        let keys = |has_arrows_only: bool, is_short: bool| {
            let (back, next) =
                if has_arrows_only { ("◄◄".into(), "►►".into()) } else { (back.clone(), next.clone()) };
            let (shuffle, repeat) = match is_short {
                true => (say::deck::shuffle_short().to_owned(), say::deck::repeat_short().to_owned()),
                false => (shuffle.clone(), repeat.clone()),
            };
            [
                (back, 'B', Action::Previous),
                (play.clone(), ' ', Action::Toggle),
                (next, 'N', Action::Next),
                (shuffle, 'S', Action::Shuffle),
                (repeat, 'R', Action::Repeat),
            ]
        };
        let choices = [(keys(false, false), 2), (keys(false, false), 1), (keys(true, false), 1)];
        let is_right = |(keys, padding): &([(String, char, Action); 5], u16)| {
            let width: u16 = keys.iter().map(|(label, ..)| label.width() as u16 + 2 * padding + 1).sum();
            width + volume_width() <= area.width
        };
        let (keys, padding) = choices.into_iter().find(is_right).unwrap_or_else(|| (keys(true, true), 1));
        let mut x = area.x;
        for (label, letter, action) in keys {
            let width = label.width() as u16 + 2 * padding;
            let key = Rect { x, width, ..area };
            if key.right() > area.right() {
                return;
            }
            let is_down = self.app.motion.is_pressed(action);
            let face = match (is_down, self.is_hovered(key)) {
                (true, _) => mix(theme.key, theme.display, 0.6),
                (_, true) => theme.key_hover,
                _ => theme.key,
            };
            let style = Style::new().fg(theme.ink).bg(face).bold();
            let y = if is_down && tall { area.y + 1 } else { area.y };
            self.text(x, y, width, " ".repeat(width.into()), style);
            let mut at = x + padding;
            let mut is_marked = letter == ' ';
            for character in label.chars() {
                let is_shortcut = character == letter && !is_marked;
                is_marked |= is_shortcut;
                let style = if is_shortcut { style.underlined() } else { style };
                at = self.text(at, y, 2, character.to_string(), style);
            }
            if tall && is_down {
                self.text(x, area.y, width, "▄".repeat(width.into()), self.style(face));
            } else if tall {
                self.text(x, area.y + 1, width, "▀".repeat(width.into()), self.style(theme.key_shadow));
            }
            self.target(key, TargetKind::Button(action));
            x += width + 1;
        }
        self.volume(Rect { x, width: area.right().saturating_sub(x), height: 1, ..area });
    }

    fn volume(&mut self, area: Rect) {
        let theme = self.theme;
        let volume = self.app.player.volume;
        let known = self.app.player.track.is_some();
        let number = if known { format!("{volume:>4}") } else { "  --".into() };
        let width = volume_width();
        if width > area.width {
            return;
        }
        // The number glows for a moment after a change.
        let calm = self.app.motion.share(self.app.motion.volume_changed, std::time::Duration::from_millis(700));
        let x = self.text(area.right() - width, area.y, width, say::deck::volume(), self.style(theme.muted)) + 1;
        let meter = Rect { x, width: STEPS.len() as u16, ..area };
        for (at, step) in STEPS.into_iter().enumerate() {
            let is_lit = known && usize::from(volume) > at * 10;
            let is_last = is_lit && usize::from(volume) <= at * 10 + 10;
            let glow = if is_last { 1.0 - calm } else { 0.0 };
            let color =
                if is_lit { mix(theme.blend(at as f64 / 9.0), Color::Rgb(255, 255, 255), glow) } else { theme.line };
            self.text(meter.x + at as u16, area.y, 1, step, self.style(color));
        }
        let style = self.style(mix(theme.accent, theme.text, calm));
        self.text(meter.right(), area.y, 4, cut_end(&number, 4), if calm < 1.0 { style.bold() } else { style });
        self.target(meter, TargetKind::Volume);
    }
}
