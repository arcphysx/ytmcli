//! What plays the music on the deck: a cassette, a record, a compact disc, or two
//! turntables.

use super::{
    Canvas,
    cover::{Seed, fade, reach},
    mosaic::Mosaic,
    pixels::{Light, between, light, plus, times},
};
use crate::{
    app::{Action, TargetKind},
    covers::Cover,
    language::say,
    motion::{LOADING, Medium, SWAPPING},
    settings::Machine,
    theme::{Theme, mix},
};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
};
use std::{f64::consts::TAU, sync::Arc};
use unicode_width::UnicodeWidthStr;

/// How large a machine is, in characters.
#[derive(Clone, Copy, PartialEq)]
pub struct Size {
    pub width: u16,
    pub height: u16,
}

pub const LARGE: Size = Size { width: 40, height: 9 };
pub const SMALL: Size = Size { width: 30, height: 7 };
pub const WHITE: Light = [1.0; 3];

impl Size {
    pub fn drawing(self, theme: &Theme) -> Buffer {
        let mut drawing = Buffer::empty(Rect::new(0, 0, self.width, self.height));
        drawing.set_style(drawing.area, Style::new().bg(theme.panel));
        drawing
    }
}

/// How far a record is from its place while it changes: 0 is there, 1 is gone. Also
/// says whether it is still the old one.
fn away(share: f64, had_one: bool) -> (f64, bool) {
    match had_one {
        true if share < 0.45 => (ease(share / 0.45), true),
        true => (1.0 - ease((share - 0.45) / 0.55), false),
        false => (1.0 - ease(share / 0.7), false),
    }
}

/// From 0 to 1, with a gentle start and a gentle end.
pub fn ease(share: f64) -> f64 {
    let share = share.clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// The colour of vinyl: almost black, but part of the theme.
pub fn vinyl(theme: &Theme) -> Light {
    light(mix(if theme.is_light() { theme.text } else { theme.background }, Color::Rgb(0, 0, 0), 0.55))
}

impl Canvas<'_> {
    /// Draws the chosen machine, or the cover in front of it.
    pub(super) fn machine(&mut self, x: u16, y: u16, size: Size) {
        let place = Rect { x, y, width: size.width, height: size.height };
        // The covers come early, so that nobody has to wait for them.
        let medium = self.app.motion.medium.clone();
        let cover = self.cover_of(&medium);
        if self.app.motion.share(self.app.motion.loaded, LOADING) >= 1.0
            && let Some(next) = self.app.up_next()
        {
            self.cover_of(&next);
        }
        let is_shown = self.app.wants_cover(place);
        self.app.motion.show_cover(is_shown);
        if !medium.title.is_empty() {
            self.app.motion.turn_face(cover);
        }

        // One machine closes like a curtain, and the next one opens.
        let swapped = self.app.motion.share(self.app.motion.swapped, SWAPPING);
        let chosen = self.app.settings.machine;
        let (mut drawing, seed) = match if swapped < 0.5 { chosen.previous() } else { chosen } {
            // Its whole shell becomes the cover.
            Machine::Cassette => (self.cassette_deck(size), None),
            Machine::Record => self.record_player(size),
            Machine::Disc => self.disc_player(size),
            Machine::Decks => self.dj_board(size),
        };
        if swapped < 1.0 {
            const SOFTNESS: f64 = 0.6;
            let half = f64::from(size.width) / 2.0;
            let open = ease((swapped * 2.0 - 1.0).abs()) * (1.0 + SOFTNESS);
            for at in drawing.area.positions() {
                let edge = (f64::from(at.x) + 0.5 - half).abs() / half;
                fade(&mut drawing[at], self.theme.panel, 1.0 - (open - edge) / SOFTNESS);
            }
        }
        self.cover(&mut drawing, size, seed, place);

        for from in drawing.area.positions() {
            if let Some(cell) = self.buffer.cell_mut((x + from.x, y + from.y)) {
                *cell = drawing[from].clone();
            }
        }
        self.app.shows_machine = true;
        self.target(place, TargetKind::Button(Action::Cover));
    }

    pub(super) fn cover_of(&mut self, medium: &Medium) -> Option<Arc<Cover>> {
        self.app.covers.get(&medium.cover)
    }

    // ---- Records ----

    fn record_player(&mut self, size: Size) -> (Buffer, Option<Seed>) {
        const LABEL: f64 = 0.42;
        let mut drawing = size.drawing(self.theme);
        let mut mosaic = Mosaic::new(size.width, size.height, light(self.theme.panel));
        // In units, of which a character is one wide and two high.
        let middle = f64::from(size.height);
        let radius = middle - 0.3;
        // Together with its arm, the record is in the middle.
        let center = (f64::from(size.width) / 2.0 - radius * 0.27, middle);
        self.platter(&mut mosaic, center, radius * 0.93);

        let motion = &self.app.motion;
        let (medium, old, turn, arm) = (motion.medium.clone(), motion.old_medium.clone(), motion.disc, motion.arm);
        let (away, is_old) = away(motion.share(motion.loaded, LOADING), !old.title.is_empty());
        if is_old || !medium.title.is_empty() {
            let old = if is_old { Some(self.cover_of(&old)) } else { None };
            let x = center.0 - (center.0 + radius) * away;
            self.record(&mut mosaic, (x, center.1), radius, turn, (LABEL, old));
        }
        self.tone_arm(&mut mosaic, (center.0 + radius * 1.46, middle * 0.26), center, radius, arm);
        mosaic.draw(&mut drawing);
        (drawing, Some(Seed { center, radius: radius * LABEL, turn: turn - self.app.motion.spare_turns }))
    }

    /// The mat that a record lies on.
    fn platter(&self, mosaic: &mut Mosaic, (x, y): (f64, f64), radius: f64) {
        let [panel, line] = [self.theme.panel, self.theme.line].map(light);
        mosaic.paint([x - radius, y - radius, x + radius, y + radius], |at_x, at_y| {
            let away = (at_x - x).hypot(at_y - y);
            let is_edge = away > radius - 0.7 || away < 0.6;
            let is_ring = (away / radius * 4.0).fract() < 0.3;
            (away < radius).then(|| {
                between(
                    panel,
                    line,
                    if is_edge {
                        0.9
                    } else if is_ring {
                        0.5
                    } else {
                        0.3
                    },
                )
            })
        });
    }

    /// A record whose label shows a cover, or that of the current song. The label takes
    /// this share of it.
    fn record(
        &self,
        mosaic: &mut Mosaic,
        (x, y): (f64, f64),
        radius: f64,
        turn: f64,
        (label, other): (f64, Option<Option<Arc<Cover>>>),
    ) {
        let theme = self.theme;
        let (vinyl, hole) = (vinyl(theme), light(theme.panel));
        let (sin, cos) = (turn * TAU).sin_cos();
        let label = label * radius;
        // No record is perfectly flat, so its shine trembles while it turns.
        let tremble = 0.012 * sin;
        mosaic.paint([x - radius, y - radius, x + radius, y + radius], |at_x, at_y| {
            let (dx, dy) = (at_x - x, at_y - y);
            let away = dx.hypot(dy);
            if away > radius {
                return None;
            }
            if away < 0.45 {
                return Some(hole);
            }
            if away < label {
                let (across, down) = ((dx * cos + dy * sin) / label, (dy * cos - dx * sin) / label);
                let place = ((across + 1.0) / 2.0, (down + 1.0) / 2.0);
                return Some(match &other {
                    Some(cover) => self.look(cover.as_deref(), place, reach(label)),
                    None => self.face(place, reach(label)),
                });
            }
            let groove = 0.5 + 0.5 * (away * TAU / 1.9).cos();
            let angle = dy.atan2(dx) / TAU + tremble;
            let shine = (2.0 * TAU * (angle - 0.13)).cos().max(0.0).powi(10);
            let rim = f64::from(u8::from(away > radius - 0.5)) * 0.08;
            Some(plus(vinyl, times(WHITE, 0.06 + 0.06 * groove + 0.28 * shine * (0.6 + 0.4 * groove) + rim)))
        });
    }

    /// The arm turns around its pivot. Its needle follows the groove towards the label.
    fn tone_arm(&self, mosaic: &mut Mosaic, pivot: (f64, f64), center: (f64, f64), radius: f64, arm: f64) {
        let theme = self.theme;
        let (dx, dy) = (center.0 - pivot.0, center.1 - pivot.1);
        let distance = dx.hypot(dy);
        let length = distance * 0.84;
        // The angle between the arm and the middle of the record for a needle that far out.
        let angle = |away: f64| {
            ((distance.powi(2) + length.powi(2) - away.powi(2)) / (2.0 * distance * length)).clamp(-1.0, 1.0).acos()
        };
        let (rest, start, end) = (angle(radius * 1.32), angle(radius * 0.92), angle(radius * 0.46));
        let turned =
            if arm < 0.4 { rest + (start - rest) * arm / 0.4 } else { start + (end - start) * (arm - 0.4) / 0.6 };
        let direction = dy.atan2(dx) - turned;
        let (sin, cos) = direction.sin_cos();
        let (metal, dark, head) = (light(theme.key), light(theme.key_shadow), light(theme.accent));
        let reach = length + 2.0;
        mosaic.paint([pivot.0 - reach, 0.0, pivot.0 + reach, pivot.1 + reach], |x, y| {
            let (dx, dy) = (x - pivot.0, y - pivot.1);
            let (along, aside) = (dx * cos + dy * sin, (dy * cos - dx * sin).abs());
            match dx.hypot(dy) {
                away if away < 0.7 => Some(metal),
                away if away < 1.5 => Some(dark),
                _ if along > length - 2.0 && along < length + 0.3 && aside < 0.75 => Some(head),
                _ if along > 0.0 && along < length && aside < 0.4 => Some(metal),
                _ => None,
            }
        });
    }

    // ---- Compact discs ----

    fn disc_player(&mut self, size: Size) -> (Buffer, Option<Seed>) {
        let mut drawing = size.drawing(self.theme);
        let mut mosaic = Mosaic::new(size.width, size.height, light(self.theme.panel));
        let center = (f64::from(size.width) / 2.0, f64::from(size.height));
        let radius = center.1 - 0.3;
        self.platter(&mut mosaic, center, radius * 0.93);
        let motion = &self.app.motion;
        let had_one = !motion.old_medium.title.is_empty();
        let (away, is_old) = away(motion.share(motion.loaded, LOADING), had_one);
        if is_old || !motion.medium.title.is_empty() {
            self.disc(&mut mosaic, (center.0 - (center.0 + radius) * away, center.1), radius, motion.disc);
        }
        mosaic.draw(&mut drawing);
        (drawing, Some(Seed { center, ..Seed::default() }))
    }

    /// The shiny side of a disc, with a rainbow in the colours of the theme.
    fn disc(&self, mosaic: &mut Mosaic, (x, y): (f64, f64), radius: f64, turn: f64) {
        let theme = self.theme;
        let (silver, panel) = ([0.74, 0.76, 0.82], light(theme.panel));
        mosaic.paint([x - radius, y - radius, x + radius, y + radius], |at_x, at_y| {
            let (dx, dy) = (at_x - x, at_y - y);
            let away = dx.hypot(dy) / radius;
            let angle = dy.atan2(dx) / TAU;
            let shine = (2.0 * TAU * (angle - 0.13)).cos().max(0.0).powi(8);
            match away {
                1.0.. => None,
                ..0.14 => Some(panel),
                // Clear plastic around the hole.
                ..0.32 => Some(between(panel, silver, if away > 0.27 { 0.75 } else { 0.35 })),
                _ => {
                    let place = (angle * 2.0 - turn * 0.5 + away * 0.25).rem_euclid(1.0);
                    let color = light(theme.blend(1.0 - (place * 2.0 - 1.0).abs()));
                    let strength = 0.3 + 0.4 * (0.5 + 0.5 * (TAU * (angle * 2.0 - turn * 0.5)).cos());
                    let edge = if away > 0.95 { 0.8 } else { 1.0 };
                    Some(times(between(between(silver, color, strength), WHITE, 0.7 * shine), edge))
                }
            }
        });
    }

    // ---- Two turntables ----

    fn dj_board(&mut self, size: Size) -> (Buffer, Option<Seed>) {
        // How large a record is on its turntable, and the label on the record.
        const RECORD: f64 = 0.86;
        const LABEL: f64 = 0.72;
        let theme = self.theme;
        let (middle, wide) = if size == LARGE { (10, 14) } else { (8, 10) };
        let mut mosaic = Mosaic::new(size.width, size.height, light(theme.panel));
        let radius = f64::from(wide) / 2.0 - 0.2;

        let motion = &self.app.motion;
        let share = motion.share(motion.loaded, LOADING);
        let (medium, old, turn) = (motion.medium.clone(), motion.old_medium.clone(), motion.disc);
        let is_empty = medium.title.is_empty();
        // They take turns, so the first song plays on the left one.
        let is_right = motion.changes.is_multiple_of(2) && !is_empty;
        // The old song leaves once the new one has taken over.
        let is_leaving = share < 0.5 && !old.title.is_empty();
        let other = if is_leaving { Some(old) } else { self.app.up_next() };
        // It fades away, and the next one appears.
        let strength = ease((share * 2.0 - 1.0).abs());
        let mut labels = Vec::new();
        let mut seed = Seed::default();
        for side in [false, true] {
            let is_on = side == is_right && !is_empty;
            let shown = if is_on { Some(&medium) } else { other.as_ref() };
            let turn = if is_on { turn } else { 0.0 };
            let x = if side { f64::from(size.width) - radius - 0.2 } else { radius + 0.2 };
            self.turntable(&mut mosaic, (x, radius + 0.2), radius, turn, is_on);
            if let Some(shown) = shown {
                let other = if is_on { None } else { Some(self.cover_of(shown)) };
                let center = (x, radius + 0.2);
                mosaic.strength = if is_on { 1.0 } else { strength };
                self.record(&mut mosaic, center, radius * RECORD, turn, (LABEL, other));
                mosaic.strength = 1.0;
                if is_on {
                    let turn = turn - self.app.motion.spare_turns;
                    seed = Seed { center, radius: radius * RECORD * LABEL, turn };
                }
            }
            let state = match (is_on, shown.is_some()) {
                (true, _) if self.app.player.playing => say::deck::on_air(),
                (true, _) => say::deck::on_pause(),
                (_, false) => say::deck::no_record(),
                _ if is_leaving => say::deck::leaving(),
                _ => say::deck::coming(),
            };
            let left = if side { size.width - wide } else { 0 } + (wide - 4).saturating_sub(state.width() as u16) / 2;
            labels.push((left, if side { " B " } else { " A " }, state, is_on));
        }
        let mut drawing = size.drawing(theme);
        mosaic.draw(&mut drawing);
        let bottom = size.height - 1;
        for (left, name, state, is_on) in labels {
            let (front, back) = if is_on { (theme.background, theme.accent) } else { (theme.text, theme.line) };
            drawing.set_string(left, bottom, name, Style::new().fg(front).bg(back).bold());
            drawing.set_string(left + 4, bottom, state, self.style(if is_on { theme.display } else { theme.muted }));
        }

        let mixer = Rect { x: (size.width - middle) / 2, y: 0, width: middle, height: bottom };
        self.lights(&mut drawing, mixer);
        // The fader moves to the side that plays.
        let way = ease(share);
        let position = if is_empty {
            0.5
        } else if is_right {
            way
        } else {
            1.0 - way
        };
        let knob = mixer.x + (f64::from(mixer.width - 2) * position).round() as u16;
        drawing.set_string(mixer.x, bottom, "─".repeat(mixer.width.into()), self.style(theme.line));
        drawing.set_string(knob, bottom, "▐▌", self.style(theme.key));
        (drawing, Some(seed))
    }

    /// A platter with dots on its edge, which show how it turns.
    fn turntable(&self, mosaic: &mut Mosaic, (x, y): (f64, f64), radius: f64, turn: f64, is_on: bool) {
        const DOTS: f64 = 14.0;
        let theme = self.theme;
        let [panel, line, dot] = [theme.panel, theme.line, if is_on { theme.detail } else { theme.muted }].map(light);
        mosaic.paint([x - radius, y - radius, x + radius, y + radius], |at_x, at_y| {
            let (dx, dy) = (at_x - x, at_y - y);
            let away = dx.hypot(dy);
            let is_dot = away > radius * 0.86 && ((dy.atan2(dx) / TAU - turn) * DOTS).rem_euclid(1.0) < 0.5;
            (away < radius).then(|| if is_dot { dot } else { between(panel, line, 0.6) })
        });
    }

    /// The lights of the mixer: one row for each part of the sound, the bass at the bottom.
    fn lights(&self, drawing: &mut Buffer, area: Rect) {
        let theme = self.theme;
        let levels = &self.app.motion.levels;
        let part = levels.len().div_ceil(area.height.max(1).into());
        for (row, levels) in (0..area.height).zip(levels.chunks(part)) {
            let level = levels.iter().fold(0.0, |most: f64, level| most.max(*level));
            for at in 0..area.width {
                let share = f64::from(at) / f64::from(area.width);
                let color = match share {
                    _ if level <= share + 0.02 => theme.line,
                    ..0.6 => theme.good,
                    ..0.85 => theme.display,
                    _ => theme.warning,
                };
                drawing.set_string(area.x + at, area.bottom() - 1 - row, "■", self.style(color));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_leaves_before_the_next_one_comes() {
        assert_eq!([0.0, 0.45, 1.0].map(|share| away(share, true)), [(0.0, true), (1.0, false), (0.0, false)]);
        assert!(away(0.2, true).0 < away(0.3, true).0 && away(0.6, true).0 > away(0.8, true).0);
        // The first one finds an empty place.
        assert_eq!([0.0, 0.7, 1.0].map(|share| away(share, false)), [(1.0, false), (0.0, false), (0.0, false)]);
    }
}
