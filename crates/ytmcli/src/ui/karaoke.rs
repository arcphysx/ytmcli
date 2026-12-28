//! The stage: lyrics in front of a neon night.

use super::{BARS, Canvas, cut_end, dots::Dots};
use crate::{
    app::{Action, TargetKind},
    lyrics::Words,
    motion::BANDS,
    songbook::Search,
    theme::mix,
};
use ratatui::{
    layout::Rect,
    style::{Color, Modifier, Style},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
use ytmcli_protocol::Track;

/// The ball at three heights within one row.
const BALL: [&str; 3] = ["⣤", "⠶", "⠛"];
/// How early the dots count down to the next line, in seconds.
const COUNT_IN: f64 = 3.0;
/// Shorter breaks between lines go without notes.
const BREAK: f64 = 4.0;

/// A line of the lyrics, or a part of one that is too long for the stage.
struct Row {
    line: usize,
    text: String,
    /// The columns of its line that come before it, and those of the whole line.
    before: usize,
    total: usize,
}

impl Canvas<'_> {
    /// `area` is everything inside the panel's border.
    pub(super) fn stage(&mut self, area: Rect) {
        self.app.list_height = usize::from(area.height).max(1);
        if area.height == 0 {
            return;
        }
        let (floor, city) = match area.height {
            20.. => (5, 5),
            13..20 => (3, 2),
            9..13 => (2, 1),
            _ => (0, 0),
        };
        self.sky(area, area.height - floor);
        self.skyline(Rect { y: area.bottom() - floor - city, height: city, ..area });
        self.floor(Rect { y: area.bottom() - floor, height: floor, ..area });
        let text = Rect { height: area.height - floor - city, ..area };
        self.credits(area);
        match self.app.songbook.words.take() {
            Some(words) => {
                if words.is_timed {
                    self.lines(text, &words)
                } else {
                    self.page(text, &words)
                }
                self.app.songbook.words = Some(words);
            }
            None => self.no_words(text),
        }
    }

    // ---- Scenery ----

    fn sky(&mut self, area: Rect, horizon: u16) {
        let [top, bottom] = self.theme.sky;
        for row in 0..area.height {
            let place = f64::from(row) / f64::from(horizon.max(2) - 1);
            // The floor is darker than the sky above the horizon.
            let color = if row < horizon { mix(top, bottom, place * place) } else { top };
            self.fill(Rect { y: area.y + row, height: 1, ..area }, color);
        }
        // Stars keep their places and twinkle on their own.
        for star in 0..u32::from(area.width) * u32::from(horizon) / 55 {
            let random = scatter(star);
            let x = area.x + (random % u32::from(area.width)) as u16;
            let y = area.y + (scatter(random) % (u32::from(horizon) * 2 / 3).max(1)) as u16;
            let light = (self.app.time() * 1.3 + f64::from(star) * 1.7).sin() * 0.25 + 0.35;
            let color = mix(self.theme.sky[0], self.theme.text, light);
            self.text(x, y, 1, if star % 3 == 0 { "·" } else { "." }, self.style(color));
        }
    }

    /// The music's level meter as houses on the horizon.
    fn skyline(&mut self, area: Rect) {
        let half = area.width / 2;
        let steps = f64::from(area.height) * 8.0;
        for column in 0..area.width {
            // Bass in the middle, treble at both sides.
            let place = f64::from(half.abs_diff(column)) / f64::from(half.max(1));
            let band = ((place * BANDS as f64) as usize).min(BANDS - 1);
            let level = (self.app.motion.levels[band] * steps).round() as u16;
            let color = mix(self.theme.sky[1], self.theme.blend(0.25 + place * 0.75), 0.5);
            for row in 0..area.height {
                let filled = level.saturating_sub(row * 8).min(8);
                if filled > 0 {
                    let (x, y) = (area.x + column, area.bottom() - 1 - row);
                    self.text(x, y, 1, BARS[usize::from(filled)], self.style(color));
                }
            }
        }
    }

    /// A grid that runs towards the audience.
    fn floor(&mut self, area: Rect) {
        if area.height == 0 {
            return;
        }
        let mut dots = Dots::new(area.width, area.height);
        let (width, height) = (f64::from(dots.width), f64::from(dots.height));
        let color = |y: i32| mix(self.theme.sky[1], self.theme.grid, 0.35 + 0.65 * f64::from(y) / height);
        for beam in -24..=24 {
            for y in 0..dots.height {
                let spread = 5.0 + 22.0 * f64::from(y) / height;
                dots.set((width / 2.0 + f64::from(beam) * spread) as i32, y, color(y));
            }
        }
        let phase = self.app.motion.reels[1] * 3.0 % 1.0;
        for step in 0..5 {
            let depth = (f64::from(step) + phase) / 5.0;
            let y = (depth * depth * height) as i32;
            for x in 0..dots.width {
                dots.set(x, y, color(y));
            }
        }
        for x in 0..dots.width {
            dots.set(x, 0, self.theme.grid);
        }
        dots.draw(self.buffer, area.x, area.y);
    }

    /// Where the words come from, on the panel's border.
    fn credits(&mut self, area: Rect) {
        if let Some(words) = &self.app.songbook.words {
            let source = cut_end(&format!(" {} ", words.source), area.width.saturating_sub(2));
            self.text(area.x + 1, area.bottom(), area.width, source, self.style(self.theme.muted));
        }
    }

    // ---- Words ----

    fn no_words(&mut self, area: Rect) {
        let songbook = &self.app.songbook;
        let (text, more) = match (&self.app.player.track, &songbook.search) {
            (None, _) => ("Play a song to sing along.".into(), ""),
            _ if self.app.player.ad => ("The lyrics start after the advert.".into(), ""),
            (_, Search::NotAsked) => ("Waiting for the song…".into(), ""),
            (_, Search::Waiting) => (format!("{} Looking for the lyrics…", self.spinner()), ""),
            (_, Search::Done) => match &songbook.problem {
                Some(reason) => (format!("{reason}."), "Press 4 to try again."),
                None => ("There are no lyrics for this song.".into(), "Neither LRCLIB nor YouTube Music has any."),
            },
        };
        let y = area.y + area.height / 2;
        self.clear_sky(area, y, text.width());
        self.centered(area, y, &text, self.style(self.theme.text));
        if y + 1 < area.bottom() {
            self.clear_sky(area, y + 1, more.width());
            self.centered(area, y + 1, more, self.style(self.theme.muted));
        }
    }

    /// Removes the stars behind a centred text and right beside it.
    fn clear_sky(&mut self, area: Rect, y: u16, width: usize) {
        if width > 0 {
            let width = (width as u16 + 4).min(area.width);
            let x = area.x + (area.width - width) / 2;
            self.text(x, y, width, " ".repeat(usize::from(width)), Style::new());
        }
    }

    /// Lyrics without timing: a page to read, which only the user moves.
    fn page(&mut self, area: Rect, words: &Words) {
        let width = usize::from(area.width.saturating_sub(4)).max(10);
        let notice = match &self.app.songbook.problem {
            None => "Timing is not available for this song, so the lyrics won't follow the music.".to_owned(),
            Some(reason) => format!("{reason}, so the lyrics won't follow the music. Press 4 to try again."),
        };
        // The notice stays while the words move below it.
        let mut y = area.y;
        let hint = "Scroll with ↑ ↓ or the mouse.".to_owned();
        let notice = wrap(&notice, width).into_iter().map(|row| (row, self.theme.warning));
        for (row, color) in notice.chain([(hint, self.theme.muted)]) {
            if y < area.bottom() {
                self.clear_sky(area, y, row.trim_end().width());
                self.centered(area, y, row.trim_end(), self.style(color));
                y += 1;
            }
        }
        let area = Rect { y: y + 1, height: area.bottom().saturating_sub(y + 1), ..area };

        let mut rows = Vec::new();
        // The row in which each line begins.
        let mut starts = Vec::new();
        for line in &words.lines {
            starts.push(rows.len());
            rows.extend(wrap(&line.text, width));
        }
        // Nobody scrolls beyond the end.
        let last = rows.len().saturating_sub(area.height.into());
        let last = starts.iter().position(|start| *start >= last).unwrap_or_default();
        let songbook = &mut self.app.songbook;
        songbook.reading = songbook.reading.map(|line| line.min(last));
        let first = starts.get(songbook.reading.unwrap_or_default()).copied().unwrap_or_default();
        let first = self.app.motion.scroll_lyrics(first as f64).round() as usize;
        for (row, y) in rows.iter().skip(first).zip(area.y..area.bottom()) {
            let light = 0.2 + 0.8 * self.app.motion.arrival(usize::from(y - area.y));
            let color = mix(self.buffer[(area.x, y)].bg, self.theme.text, light);
            self.clear_sky(area, y, row.trim_end().width());
            self.centered(area, y, row.trim_end(), self.style(color));
        }
    }

    fn lines(&mut self, area: Rect, words: &Words) {
        let position = self.app.position();
        let current = self.app.songbook.current;
        let middle = self.app.songbook.reading.or(current).unwrap_or_default();
        let gap = usize::from(area.height >= 7);
        let mut rows = Vec::new();
        let (mut place, mut centre) = (0, 0.0);
        for (line, words) in words.lines.iter().enumerate() {
            let parts = wrap(&words.text, usize::from(area.width.saturating_sub(12)).max(10));
            if line == middle {
                centre = place as f64 + (parts.len() - 1) as f64 / 2.0;
            }
            let total = parts.iter().map(|part| part.width()).sum();
            let mut before = 0;
            for text in parts {
                let width = text.width();
                rows.push((place, Row { line, text, before, total }));
                before += width;
                place += 1;
            }
            place += gap;
        }
        let shown = self.app.motion.scroll_lyrics(centre);
        let top = f64::from(area.y) + f64::from(area.height) / 2.0 - shown;
        for (place, row) in &rows {
            let y = (top + *place as f64).floor();
            if y < f64::from(area.y) || y >= f64::from(area.bottom()) {
                continue;
            }
            let y = y as u16;
            let light = 0.2 + 0.8 * self.app.motion.arrival(usize::from(y - area.y));
            let has_room_above = gap > 0 && y > area.y && row.before == 0;
            self.row(Rect { y, height: 1, ..area }, row, words, position, light, has_room_above);
        }
    }

    fn row(&mut self, area: Rect, row: &Row, words: &Words, position: f64, light: f64, has_room_above: bool) {
        let theme = self.theme;
        let line = &words.lines[row.line];
        let current = self.app.songbook.current;
        let middle = self.app.songbook.reading.or(current).unwrap_or_default();
        let width = row.text.width() as u16;
        let x = area.x + area.width.saturating_sub(width) / 2;
        let place = Rect { x, width, ..area };
        let back = self.buffer[(area.x, area.y)].bg;
        let faded = |color: Color, share: f64| mix(back, color, share * light);

        if row.text.is_empty() {
            // Notes dance through longer breaks.
            if current == Some(row.line) && line.end - line.start > BREAK {
                for note in 0..3_u16 {
                    let is_up = (self.app.time() * 2.5 + f64::from(note)) % 3.0 < 1.0;
                    let style = self.style(faded(if is_up { theme.display } else { theme.muted }, 0.9));
                    self.text(area.x + area.width / 2 - 2 + note * 2, area.y, 1, "♪", style);
                }
            }
            return;
        }

        self.clear_sky(area, area.y, row.text.width());
        if self.app.songbook.reading == Some(row.line) && row.before == 0 {
            let mark = self.style(theme.accent).bold();
            self.text(x.saturating_sub(3), area.y, 1, "▸", mark);
            self.text(x + width + 2, area.y, 1, "◂", mark);
        }
        let is_current = current == Some(row.line);
        let distance = row.line.abs_diff(middle);
        let nearness = [1.0, 0.72, 0.55, 0.42].get(distance).copied().unwrap_or(0.32);
        if !is_current {
            let is_sung = current.is_some_and(|current| row.line < current);
            let style = self.style(faded(if is_sung { theme.muted } else { theme.text }, nearness));
            let style = if self.is_hovered(place) { style.fg(theme.detail).underlined() } else { style };
            self.text(x, area.y, area.width, row.text.as_str(), style);
        } else {
            // The colour moves through the line while it is sung.
            let share = ((position - line.start) / (line.end - line.start).max(0.1)).clamp(0.0, 1.0);
            let sung = share * row.total as f64 - row.before as f64;
            let mut column = 0.0;
            for character in row.text.chars() {
                let size = character.width().unwrap_or_default() as f64;
                let lit = ((sung - column) / size.max(1.0)).clamp(0.0, 1.0);
                let color = mix(theme.text, theme.blend(column / f64::from(width)), lit);
                let style = self.style(faded(color, 1.0)).bold();
                self.text(x + column as u16, area.y, 2, character.to_string(), style);
                column += size;
            }
            if has_room_above && (0.0..f64::from(width)).contains(&sung) && share < 1.0 {
                self.ball(place, &row.text, sung);
            }
        }
        self.target(place, TargetKind::Button(Action::SeekTo(line.start)));
        // Dots count down to a line that follows a break.
        let has_break = row.line == 0 || line.start - words.lines[row.line - 1].end > 1.0 || {
            words.lines[row.line - 1].text.is_empty()
        };
        let wait = line.start - position;
        if has_room_above && has_break && wait > 0.0 && wait <= COUNT_IN {
            let dots = "● ".repeat(wait.ceil() as usize);
            self.text(x, area.y - 1, 6, dots, self.style(theme.accent).add_modifier(Modifier::BOLD));
        }
    }

    /// Jumps from word to word above the line.
    fn ball(&mut self, line: Rect, text: &str, sung: f64) {
        let (mut start, mut column) = (0.0, 0.0);
        let mut end = f64::from(line.width);
        for character in text.chars() {
            column += character.width().unwrap_or_default() as f64;
            if character == ' ' {
                if column > sung {
                    end = column;
                    break;
                }
                start = column;
            }
        }
        let share = ((sung - start) / (end - start).max(1.0)).clamp(0.0, 1.0);
        let height = 4.0 * share * (1.0 - share);
        let ball = BALL[(height * 2.99) as usize];
        self.text(line.x + sung as u16, line.y - 1, 1, ball, self.style(self.theme.accent).bold());
    }
}

/// Turns neighbouring numbers into unrelated ones.
fn scatter(number: u32) -> u32 {
    let mixed = (number ^ 0x9e37_79b9).wrapping_mul(0x85eb_ca6b);
    let mixed = (mixed ^ (mixed >> 13)).wrapping_mul(0xc2b2_ae35);
    mixed ^ (mixed >> 16)
}

/// Splits a text into parts that fit, at spaces where possible.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut rows = Vec::new();
    let (mut row, mut used) = (String::new(), 0);
    for word in text.split_inclusive(' ') {
        if used + word.trim_end().width() > width && !row.is_empty() {
            rows.push(std::mem::take(&mut row));
            used = 0;
        }
        for character in word.chars() {
            let size = character.width().unwrap_or_default();
            // The space after a word may stick out, because nobody sees it.
            if used + size > width && character != ' ' {
                rows.push(std::mem::take(&mut row));
                used = 0;
            }
            row.push(character);
            used += size;
        }
    }
    rows.push(row);
    rows
}

/// The song that the lyrics screen shows, for its title.
pub(super) fn heading(track: Option<&Track>) -> String {
    match track {
        Some(track) if !track.title.is_empty() => format!(" SING ALONG · {} ", track.title),
        _ => " SING ALONG ".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_break_between_words() {
        assert_eq!(wrap("one two three", 8), ["one two ", "three"]);
        assert_eq!(wrap("short", 8), ["short"]);
        assert_eq!(wrap("", 8), [""]);
        assert_eq!(wrap("a abcdefghijk b", 5), ["a ", "abcde", "fghij", "k b"]);
        assert_eq!(wrap("歌詞が長い", 4), ["歌詞", "が長", "い"]);
    }
}
