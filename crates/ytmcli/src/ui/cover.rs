//! The cover of the album. It stays out of the way of the machine, and grows out
//! of it when someone wants to see it.

use super::{
    Canvas,
    machines::{Size, ease},
    mosaic::Mosaic,
    pixels::{Light, between, light},
};
use crate::{
    app::Overlay,
    covers::Cover,
    images::{self, Picture, Way},
    motion::FADING,
    theme::mix,
};
use ratatui::{
    buffer::{Buffer, Cell, CellDiffOption},
    layout::Rect,
    style::Color,
};
use std::f64::consts::TAU;

/// The round part of a machine that the cover grows out of, in units: a character
/// is one wide and two high.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seed {
    pub center: (f64, f64),
    pub radius: f64,
    /// How far it has turned, without whole turns.
    pub turn: f64,
}

/// A square with round corners somewhere on the machine.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    center: (f64, f64),
    /// Half of its width.
    half: f64,
    turn: f64,
    /// 1 is a circle, 0 has sharp corners.
    roundness: f64,
}

impl Shape {
    /// On the way from the seed to the whole cover in the middle.
    fn between(seed: Seed, size: Size, share: f64) -> Self {
        let way = |from: f64, to: f64| from + (to - from) * share;
        let half = f64::from(size.height);
        Self {
            center: (way(seed.center.0, f64::from(size.width) / 2.0), way(seed.center.1, half)),
            half: way(seed.radius, half),
            turn: way(seed.turn, 0.0),
            roundness: 1.0 - share,
        }
    }

    /// Where a place is on the cover, from 0 to 1 in both directions.
    fn find(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let (sin, cos) = (self.turn * TAU).sin_cos();
        let (dx, dy) = (x - self.center.0, y - self.center.1);
        let (across, down) = ((dx * cos + dy * sin) / self.half, (dy * cos - dx * sin) / self.half);
        let beyond = |at: f64| (at.abs() - (1.0 - self.roundness)).max(0.0);
        let is_inside = across.abs().max(down.abs()) <= 1.0 && beyond(across).hypot(beyond(down)) <= self.roundness;
        is_inside.then_some(((across + 1.0) / 2.0, (down + 1.0) / 2.0))
    }
}

/// How much of a cover one step of the drawing sees, in both directions, if this is
/// half of its width.
pub fn reach(half: f64) -> (f64, f64) {
    (0.125 / half, 1.0 / 6.0 / half)
}

/// Lets everything in a character fade away.
pub fn fade(cell: &mut Cell, ground: Color, share: f64) {
    let is_block = cell.symbol().chars().all(|character| ('\u{2500}'..='\u{259f}').contains(&character));
    // Some terminals make faint letters readable again, so these are gone before the rest.
    let ink = if is_block { share } else { share * 2.0 };
    if ink >= 1.0 {
        cell.set_symbol(" ");
    }
    (cell.fg, cell.bg) = (mix(cell.fg, if is_block { ground } else { cell.bg }, ink), mix(cell.bg, ground, share));
}

impl Canvas<'_> {
    /// Puts the cover in front of a drawing, as far as it has come. Without a seed, the
    /// drawing already shows it.
    pub(super) fn cover(&mut self, drawing: &mut Buffer, size: Size, seed: Option<Seed>, place: Rect) {
        let motion = &self.app.motion;
        let come = motion.cover_share();
        if come == 0.0 {
            return;
        }
        let ground = self.theme.panel;
        if let Some(seed) = seed {
            for cell in &mut drawing.content {
                fade(cell, ground, ease(come / 0.8));
            }
            let shape = Shape::between(seed, size, ease(come));
            let reach = reach(shape.half);
            let mut mosaic = Mosaic::over(drawing);
            // It may stand on a corner while it turns.
            let (half, (x, y)) = (shape.half * 1.5, shape.center);
            mosaic.paint([x - half, y - half, x + half, y + half], |x, y| Some(self.face(shape.find(x, y)?, reach)));
            mosaic.draw(drawing);
        }
        // Whatever comes in front of the deck also has to darken or hide it.
        let is_free = come == 1.0
            && motion.share(motion.faced, FADING) == 1.0
            && self.app.opening_progress().is_none()
            && matches!(self.app.overlay, None | Some(Overlay::Themes));
        let area = Rect { x: size.width / 2 - size.height, y: 0, width: size.height * 2, height: size.height };
        let way = self.app.images.filter(|_| is_free && !self.app.settings.coarse_covers);
        let picture = match motion.face.clone().zip(way) {
            Some((cover, Way::Kitty)) => {
                images::placeholders(drawing, area, self.app.pictures.len(), ground);
                Picture { cover, area: Rect { x: 0, y: 0, ..area } }
            }
            Some((cover, Way::Iterm)) => {
                // The picture is painted over these characters.
                for at in area.positions() {
                    drawing[at].set_diff_option(CellDiffOption::Skip);
                }
                Picture { cover, area: Rect { x: place.x + area.x, y: place.y + area.y, ..area } }
            }
            None => return,
        };
        self.app.pictures.push(picture);
    }

    /// The colour of a place on the cover of the current song, which may still be
    /// turning into that from another one.
    pub(super) fn face(&self, place: (f64, f64), reach: (f64, f64)) -> Light {
        let motion = &self.app.motion;
        let new = self.look(motion.face.as_deref(), place, reach);
        match motion.share(motion.faced, FADING) {
            1.0 => new,
            share => between(self.look(motion.old_face.as_deref(), place, reach), new, ease(share)),
        }
    }

    /// The colour of a place on a cover. An unknown one shows rings in the colours
    /// of the theme.
    pub(super) fn look(&self, cover: Option<&Cover>, (x, y): (f64, f64), reach: (f64, f64)) -> Light {
        let theme = self.theme;
        if let Some(cover) = cover {
            return cover.average(x - reach.0, y - reach.1, x + reach.0, y + reach.1);
        }
        let away = (x - 0.5).hypot(y - 1.02) / 0.86 * 5.0;
        light(match away as usize {
            ring @ 1..=4 if away.fract() > 0.16 => theme.gradient[4 - ring],
            0 => theme.ink,
            _ => theme.key,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::machines::LARGE;

    #[test]
    fn a_label_grows_into_the_cover() {
        let seed = Seed { center: (10.0, 9.0), radius: 3.0, turn: 0.25 };
        // It begins as the label: round, small and turned.
        let label = Shape::between(seed, LARGE, 0.0);
        assert_eq!(label.find(10.0, 9.0), Some((0.5, 0.5)));
        assert_eq!((label.find(12.9, 11.9), label.find(13.1, 9.0)), (None, None));
        let (across, down) = label.find(12.0, 9.0).unwrap();
        assert!((across - 0.5).abs() < 1e-9 && down < 0.2);
        // It ends as an upright square in the middle, as high as the machine.
        let cover = Shape::between(seed, LARGE, 1.0);
        assert_eq!((cover.find(11.0, 0.0), cover.find(29.0, 18.0)), (Some((0.0, 0.0)), Some((1.0, 1.0))));
        assert_eq!((cover.find(10.9, 9.0), cover.find(20.0, 18.1)), (None, None));
    }
}
