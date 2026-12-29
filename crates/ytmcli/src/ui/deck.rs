//! The deck: cassette, display, progress bar and keys.

use super::{AUTHOR, BARS, Canvas, clock, cut_end, dots::Dots, fit, join, scroll};
use crate::{
    app::{Action, TargetKind},
    motion::{BANDS, LOADING},
    theme::mix,
};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
};
use std::f64::consts::TAU;
use unicode_width::UnicodeWidthStr;
use ytmcli_protocol::Repeat;

/// How large the cassette is drawn.
#[derive(Clone, Copy)]
struct Size {
    width: u16,
    /// The rows that the reels take.
    reels: u16,
}

const LARGE: Size = Size { width: 40, reels: 5 };
const SMALL: Size = Size { width: 30, reels: 3 };

impl Size {
    fn height(self) -> u16 {
        self.reels + 4
    }
}

impl Canvas<'_> {
    /// Draws the deck at the top of the area and returns its height.
    pub(super) fn deck(&mut self, area: Rect) -> u16 {
        let size = match (area.width, area.height) {
            (96.., 34..) => Some(LARGE),
            (84.., 23..) => Some(SMALL),
            _ => None,
        };
        let height = size.map_or(7, |size| size.height() + 5);
        let area = Rect { height, ..area };
        let brand = self.style(self.theme.muted).add_modifier(Modifier::DIM);
        let inner = self.panel(area, Line::styled(" STEREO CASSETTE DECK ", brand));
        let width = AUTHOR.len() as u16 + 5;
        let x = self.text(area.right() - width - 2, area.y, 1, " ", brand);
        let x = self.credit(x, area.y, "by ", brand);
        self.text(x, area.y, 1, " ", brand);
        let inner = Rect { x: inner.x + 1, width: inner.width - 2, ..inner };
        if let Some(size) = size {
            self.bay(inner.x, inner.y, size);
            let left = size.width + 3;
            let display = Rect { x: inner.x + left, width: inner.width - left, height: size.height(), ..inner };
            self.display(display, true);
            self.progress(Rect { y: inner.y + size.height(), height: 1, ..inner });
            self.keys(Rect { y: inner.y + size.height() + 1, height: 2, ..inner }, true);
        } else {
            self.display(inner, false);
            self.progress(Rect { y: inner.y + 3, height: 1, ..inner });
            self.keys(Rect { y: inner.y + 4, height: 1, ..inner }, false);
        }
        height
    }

    // ---- Cassette ----

    /// The place for the cassette. A new one pushes the old one out.
    fn bay(&mut self, x: u16, y: u16, size: Size) {
        let motion = &self.app.motion;
        let share = motion.share(motion.loaded, LOADING);
        // Fast at first, then it settles.
        let place = 1.0 - (1.0 - share).powi(3);
        let shift = ((f64::from(size.width) + 2.0) * (1.0 - place)).round() as i32;
        let (label, old_label) = (motion.label.clone(), motion.old_label.clone());
        if shift > 0 {
            let old = self.cassette(old_label.as_deref().unwrap_or_default(), size, false);
            self.slide_in(&old, x, y, shift - i32::from(size.width) - 2);
        }
        // It flashes when it clicks into place.
        let clicks = share < 1.0 && place > 0.985;
        let new = self.cassette(&label, size, clicks);
        self.slide_in(&new, x, y, shift);
    }

    /// Copies the part of a drawing that is inside the bay.
    fn slide_in(&mut self, drawing: &Buffer, x: u16, y: u16, shift: i32) {
        let area = drawing.area;
        for (row, column) in (0..area.height).flat_map(|row| (0..area.width).map(move |column| (row, column))) {
            let to = i32::from(column) + shift;
            if (0..i32::from(area.width)).contains(&to)
                && let Some(cell) = self.buffer.cell_mut((x + to as u16, y + row))
            {
                *cell = drawing[(column, row)].clone();
            }
        }
    }

    fn cassette(&self, title: &str, size: Size, flash: bool) -> Buffer {
        let theme = self.theme;
        let width = size.width;
        let mut drawing = Buffer::empty(Rect::new(0, 0, width, size.height()));
        drawing.set_style(drawing.area, Style::new().bg(theme.panel));
        let mut write = |x: u16, y: u16, text: &str, style: Style| {
            drawing.set_stringn(x, y, text, usize::from(width - x), style);
        };
        let wall = usize::from(width) - 2;
        if title.is_empty() {
            let edge = self.style(theme.line);
            write(0, 0, &format!("╭{}╮", "╌".repeat(wall)), edge);
            for row in 1..size.height() - 1 {
                write(0, row, &format!("╎{}╎", " ".repeat(wall)), edge);
            }
            write(0, size.height() - 1, &format!("╰{}╯", "╌".repeat(wall)), edge);
            let hint = format!("{:^wall$}", "INSERT MUSIC");
            write(1, size.height() / 2, &hint, self.style(theme.muted));
            return drawing;
        }

        let shell = self.style(if flash { theme.text } else { theme.muted });
        let paper = Style::new().fg(theme.ink).bg(theme.key);
        write(0, 0, &format!("╭{}╮", "─".repeat(wall)), shell);
        for row in 1..size.height() - 1 {
            write(0, row, &format!("│{}│", " ".repeat(wall)), shell);
        }
        let foot = "▔".repeat(wall - 10);
        write(0, size.height() - 1, &format!("╰────╱{foot}╲────╯"), shell);
        let label = scroll(title, width - 8, if self.app.player.playing { self.app.time() } else { 0.0 });
        write(2, 1, &format!(" A {label} "), paper.bold());
        for at in 0..width - 4 {
            write(2 + at, 2, "▄", paper.fg(theme.blend(f64::from(at) / f64::from(width - 5))));
        }
        self.draw_reels(&mut drawing, size);
        drawing
    }

    /// The two reels, the tape between them, and how it winds from one to the other.
    fn draw_reels(&self, drawing: &mut Buffer, size: Size) {
        let theme = self.theme;
        let (columns, rows) = (size.width - 4, size.reels);
        // Characters have one colour, so tape and reels are drawn one after the other.
        let (mut tape, mut metal) = (Dots::new(columns, rows), Dots::new(columns, rows));
        let radius = f64::from(rows) * 2.0;
        let hub = radius * 0.34;
        let middle = radius - 0.5;
        let (left, right) = (middle + 2.0, f64::from(tape.width) - radius - 2.5);
        let progress = self.app.progress();
        let turns = self.app.motion.reels;

        // The tape runs along the bottom and carries a pattern with it.
        let shift = (turns[1] * 24.0) as i32;
        for x in left as i32..=right as i32 {
            let is_lit = (x - shift).rem_euclid(8) < 5;
            tape.set(x, tape.height - 1, if is_lit { theme.muted } else { theme.line });
        }
        for (center, turn, fullness) in [(left, turns[0], 1.0 - progress), (right, turns[1], progress)] {
            // The same length of tape takes less room the further out it is.
            let full = radius - 1.5;
            let edge = (hub * hub + (full * full - hub * hub) * fullness).sqrt();
            // Small reels have no room for dots between the spokes, so a tint has to do.
            let tint = rows < LARGE.reels;
            for (column, row) in (0..rows).flat_map(|row| (0..columns).map(move |column| (column, row))) {
                let (dx, dy) = (f64::from(column) * 2.0 + 0.5 - center, f64::from(row) * 4.0 + 1.5 - middle);
                if tint
                    && dx.hypot(dy) < edge
                    && let Some(cell) = drawing.cell_mut((2 + column, 3 + row))
                {
                    cell.set_bg(mix(theme.panel, theme.line, 0.55));
                }
            }
            let (width, height) = (tape.width, tape.height);
            for (x, y) in (0..height).flat_map(|y| (0..width).map(move |x| (x, y))) {
                let (dx, dy) = (f64::from(x) - center, f64::from(y) - middle);
                let distance = dx.hypot(dy);
                if distance > radius {
                    continue;
                }
                let angle = (dy.atan2(dx) / TAU - turn).rem_euclid(1.0 / 3.0) * 3.0;
                let from_spoke = angle.min(1.0 - angle) * TAU / 3.0 * distance;
                let is_rim = distance > radius - 1.0;
                let is_hub = (hub * 0.45..hub).contains(&distance);
                if is_rim || is_hub || (from_spoke < 0.8 && distance > hub) {
                    metal.set(x, y, theme.text);
                } else if !tint && distance > hub && distance < edge {
                    tape.set(x, y, theme.line);
                }
            }
        }
        tape.draw(drawing, 2, 3);
        metal.draw(drawing, 2, 3);
        let print = Style::new().fg(theme.muted).add_modifier(Modifier::DIM);
        for (row, text) in ["STEREO", "TYPE II"].into_iter().enumerate() {
            let x = (size.width - text.len() as u16) / 2;
            drawing.set_string(x, 2 + rows / 2 + row as u16, text, print);
        }
    }

    // ---- Display ----

    fn display(&mut self, area: Rect, large: bool) {
        let theme = self.theme;
        let player = self.app.player.clone();
        let (lamp, state) = match () {
            _ if player.track.is_none() => (theme.line, "■ STOPPED"),
            _ if player.playing => (theme.good, "► PLAYING"),
            _ => (theme.display, "▌▌PAUSED"),
        };
        let unlit = theme.line;
        let (repeat, repeat_lamp) = match player.repeat {
            Some(Repeat::All) => ("REPEAT ALL", theme.display),
            Some(Repeat::One) => ("REPEAT ONE", theme.display),
            _ => ("REPEAT", unlit),
        };
        let shuffle_lamp = if player.shuffle == Some(true) { theme.display } else { unlit };
        let mut lamps = vec![Span::styled(state, Style::new().fg(lamp).bold()), Span::raw("   ")];
        lamps.extend([Span::styled("SHUFFLE", shuffle_lamp), Span::raw("  "), Span::styled(repeat, repeat_lamp)]);
        let after_lamps = self.text(area.x, area.y, area.width, Line::from(lamps), Style::new());

        let (title, detail) = match &player.track {
            Some(track) => {
                let name = if track.title.is_empty() { "Loading…" } else { &track.title };
                (name.to_owned(), join(&track.artist, &track.album))
            }
            None => ("No tape inserted".into(), "Press / and search for a song".into()),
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

        let total = format!("/ {}", clock(player.duration));
        let glow = self.style(if player.track.is_some() { theme.display } else { theme.line });
        let position = clock(self.app.position());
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
        let is_named = area.width >= 78;
        let is_short = area.width < 58;
        let play = if self.app.player.playing { "▌▌ PAUSE" } else { "►  PLAY " };
        let keys = [
            (if is_named { "◄◄ BACK" } else { "◄◄" }, 'B', Action::Previous),
            (play, ' ', Action::Toggle),
            (if is_named { "NEXT ►►" } else { "►►" }, 'N', Action::Next),
            (if is_short { "SHUF" } else { "SHUFFLE" }, 'S', Action::Shuffle),
            (if is_short { "REP" } else { "REPEAT" }, 'R', Action::Repeat),
        ];
        let padding = if is_named { 2 } else { 1 };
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
            for character in label.chars() {
                let is_shortcut = character == letter && letter != ' ';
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
        self.volume(Rect { x, width: area.right() - x, height: 1, ..area });
    }

    fn volume(&mut self, area: Rect) {
        const STEPS: [&str; 10] = ["▁", "▂", "▂", "▃", "▄", "▄", "▅", "▆", "▇", "█"];
        let theme = self.theme;
        let volume = self.app.player.volume;
        let known = self.app.player.track.is_some();
        let number = if known { format!("{volume:>4}") } else { "  --".into() };
        let width = 4 + STEPS.len() as u16 + 4;
        if width > area.width {
            return;
        }
        // The number glows for a moment after a change.
        let calm = self.app.motion.share(self.app.motion.volume_changed, std::time::Duration::from_millis(700));
        let x = self.text(area.right() - width, area.y, 4, "VOL ", self.style(theme.muted));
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
