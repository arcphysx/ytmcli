//! The cassette. The cover of the album is printed on its shell, which folds into
//! the whole square when someone wants to see that.

use super::{
    Canvas,
    dots::Dots,
    machines::{LARGE, Size, WHITE, ease, vinyl},
    mosaic::Mosaic,
    pixels::{Light, between, color, light},
    scroll,
};
use crate::{language::say, theme::mix};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};
use std::{
    f64::consts::{PI, TAU},
    time::Duration,
};
use unicode_width::UnicodeWidthStr;

/// A cassette is quicker to change than a record.
const INSERTING: Duration = Duration::from_millis(850);
/// Until when details stay on the shell while it folds.
const FOLDED: f64 = 0.65;

/// The measures of a cassette, in units: a character is one wide and two high.
struct Plan {
    /// Half of its width and height.
    half: (f64, f64),
    /// Half of the width and height of the window, and where its middle is.
    window: (f64, f64),
    middle: f64,
    /// How far each reel is from the middle.
    reels: f64,
    /// The radius of a wheel, and of all the tape around it.
    wheel: f64,
    tape: f64,
}

impl Plan {
    fn new(size: Size) -> Self {
        let height = f64::from(size.height);
        match size {
            LARGE => Self { half: (18.0, height), window: (10.5, 3.0), middle: 9.0, reels: 6.5, wheel: 2.6, tape: 6.6 },
            _ => Self { half: (14.0, height), window: (8.5, 3.0), middle: 9.0, reels: 5.0, wheel: 2.6, tape: 5.0 },
        }
    }
}

/// One cassette in the machine.
struct Tape<'a> {
    title: &'a str,
    /// What is printed on it: the colour of a place on the cover.
    print: &'a dyn Fn((f64, f64), (f64, f64)) -> Light,
    /// Where its middle is.
    middle: f64,
    /// How far it has folded into the square cover, from 0 to 1.
    folded: f64,
    /// How much it lights up.
    flash: f64,
}

impl Tape<'_> {
    /// How much of the label, the window and the rest is still there.
    fn details(&self) -> f64 {
        1.0 - ease(self.folded / FOLDED)
    }

    /// The same for letters and wheels. Some terminals make faint ones brighter again,
    /// so these are gone before the rest.
    fn ink(&self) -> f64 {
        (self.details() * 2.0 - 1.0).max(0.0)
    }

    /// Half of its width now.
    fn half(&self, plan: &Plan) -> f64 {
        plan.half.0 + (plan.half.1 - plan.half.0) * ease(self.folded)
    }
}

/// Whether a place is in a rectangle with round corners around the origin.
fn is_in_box((x, y): (f64, f64), (width, height): (f64, f64), corner: f64) -> bool {
    let (x, y) = (x.abs(), y.abs());
    x <= width && y <= height && (x - width + corner).max(0.0).hypot((y - height + corner).max(0.0)) <= corner
}

impl Canvas<'_> {
    /// The place for the cassette. A new one pushes the old one out.
    pub(super) fn cassette_deck(&mut self, size: Size) -> Buffer {
        let motion = &self.app.motion;
        let share = motion.share(motion.loaded, INSERTING);
        let folded = motion.cover_share();
        // Fast at first, then it settles.
        let arrival = 1.0 - (1.0 - share).powi(3);
        // It lights up when it clicks into place.
        let flash = (((share - 0.7) / 0.3).max(0.0) * PI).sin();
        let (medium, old) = (motion.medium.clone(), motion.old_medium.clone());
        let mut drawing = size.drawing(self.theme);
        let plan = Plan::new(size);
        let middle = f64::from(size.width) / 2.0;
        // The cover in front stands still, whatever happens behind it.
        let away = (1.0 - arrival) * (1.0 - ease(folded)) * (f64::from(size.width) + 2.0);
        if medium.title.is_empty() {
            self.empty_bay(&mut drawing, &plan, away);
        }
        let old_cover = self.cover_of(&old);
        let canvas = &*self;
        let old_print = |place, reach| canvas.look(old_cover.as_deref(), place, reach);
        let print = |place, reach| canvas.face(place, reach);
        let gone = away - f64::from(size.width) - 2.0;
        let tapes = [
            Tape { title: &old.title, print: &old_print, middle: middle + gone, folded: 0.0, flash: 0.0 },
            Tape { title: &medium.title, print: &print, middle: middle + away, folded, flash },
        ];
        let tapes: Vec<_> = tapes.iter().filter(|tape| !tape.title.is_empty()).collect();
        let mut mosaic = Mosaic::over(&drawing);
        for tape in &tapes {
            canvas.shell(&mut mosaic, &plan, tape);
        }
        mosaic.draw(&mut drawing);
        for tape in &tapes {
            canvas.wheels(&mut drawing, &mosaic, &plan, tape);
            canvas.title(&mut drawing, &plan, tape);
        }
        drawing
    }

    /// Everything about a cassette that is made of quarters.
    fn shell(&self, mosaic: &mut Mosaic, plan: &Plan, tape: &Tape) {
        const CORNER: f64 = 1.6;
        let theme = self.theme;
        let (dark, paper) = (vinyl(theme), light(theme.key));
        let plastic = between(between(dark, light(theme.muted), 0.62), WHITE, tape.flash * 0.7);
        let height = plan.half.1;
        let half = tape.half(plan);
        // All details move together with the edges.
        let narrow = half / plan.half.0;
        let (details, middle) = (tape.details(), tape.middle);
        let reach = super::cover::reach(half);
        // The picture keeps its proportions, so a wide shell only shows its middle.
        let print = |dx: f64, dy: f64| (tape.print)((0.5 + dx / half / 2.0, 0.5 + dy / half / 2.0), reach);
        let corner = CORNER * (1.0 - ease(tape.folded));
        // The plastic around the picture gives way to it.
        let inner = (half - details, height - details);
        mosaic.paint([middle - half, 0.0, middle + half, height * 2.0], |x, y| {
            let place = (x - middle, y - height);
            let is_print = is_in_box(place, inner, corner * 0.5);
            is_in_box(place, (half, height), corner).then(|| if is_print { print(place.0, place.1) } else { plastic })
        });
        if details == 0.0 {
            return;
        }

        mosaic.strength = details;
        let label = (plan.half.0 - 1.0) * narrow;
        mosaic.paint([middle - label, 1.0, middle + label, 5.0], |x, y| {
            let across = (x - middle) / label;
            (across.abs() <= 1.0).then(|| if y < 4.0 { paper } else { light(theme.blend((across + 1.0) / 2.0)) })
        });
        // The part where the machine takes hold of the tape.
        let (foot, top) = (plan.half.0 * 0.55 * narrow, height * 2.0 - 2.6);
        mosaic.paint([middle - half, top, middle + half, height * 2.0], |x, y| {
            ((x - middle).abs() < foot + (y - top) * 0.7).then_some(plastic)
        });
        // Behind the window, the tape winds from the left wheel to the right one.
        let window = (plan.window.0 * narrow, plan.window.1);
        let progress = self.app.progress();
        let edges = [1.0 - progress, progress].map(|fullness| {
            // The same length of tape takes less room the further out it is.
            let empty = plan.wheel + 0.4;
            (empty * empty + (plan.tape * plan.tape - empty * empty) * fullness).sqrt()
        });
        let glass = between(dark, plastic, 0.42);
        let around = [middle - window.0, plan.middle - window.1, middle + window.0, plan.middle + window.1];
        mosaic.paint(around, |x, y| {
            let (dx, dy) = (x - middle, y - plan.middle);
            let from_reel = |side: f64| (dx - side * plan.reels * narrow).hypot(dy);
            let is_tape = from_reel(-1.0) < edges[0] || from_reel(1.0) < edges[1];
            is_in_box((dx, dy), window, 2.0).then_some(if is_tape { dark } else { glass })
        });
        mosaic.strength = 1.0;
    }

    /// The wheels, which are too fine for quarters.
    fn wheels(&self, drawing: &mut Buffer, mosaic: &Mosaic, plan: &Plan, tape: &Tape) {
        const SPOKES: f64 = 3.0;
        if tape.ink() == 0.0 {
            return;
        }
        let narrow = tape.half(plan) / plan.half.0;
        let mut dots = Dots::new(drawing.area.width, drawing.area.height);
        for (side, turn) in [(-1.0, self.app.motion.reels[0]), (1.0, self.app.motion.reels[1])] {
            // Two dots for each unit.
            let center = ((tape.middle + side * plan.reels * narrow) * 2.0 - 0.5, plan.middle * 2.0 - 0.5);
            let radius = plan.wheel * 2.0;
            let reach = radius.ceil() as i32 + 1;
            let (left, top) = (center.0 as i32 - reach, center.1 as i32 - reach);
            for (x, y) in (0..=reach * 2).flat_map(|y| (0..=reach * 2).map(move |x| (left + x, top + y))) {
                let (dx, dy) = (f64::from(x) - center.0, f64::from(y) - center.1);
                let distance = dx.hypot(dy);
                let angle = (dy.atan2(dx) / TAU - turn).rem_euclid(1.0 / SPOKES) * SPOKES;
                let from_spoke = angle.min(1.0 - angle) * TAU / SPOKES * distance;
                let is_rim = distance <= radius && distance > radius - 1.0;
                if is_rim || (distance < radius && from_spoke < 0.75) || distance < radius * 0.3 {
                    dots.set(x, y, color(WHITE));
                }
            }
        }
        dots.draw_over(drawing, |column, row| {
            let ground = mosaic.average(column, row);
            (color(between(ground, [0.93; 3], tape.ink())), color(ground))
        });
    }

    fn title(&self, drawing: &mut Buffer, plan: &Plan, tape: &Tape) {
        if tape.ink() == 0.0 {
            return;
        }
        let theme = self.theme;
        let half = (plan.half.0 - 1.0) * tape.half(plan) / plan.half.0;
        let width = (half * 2.0) as u16;
        let time = if self.app.player.playing { self.app.time() } else { 0.0 };
        let text = format!(" A  {}", scroll(tape.title, width.saturating_sub(6), time));
        let style = Style::new().fg(mix(theme.key, theme.ink, tape.ink())).add_modifier(Modifier::BOLD);
        let mut x = (tape.middle - half).round() as i32;
        for part in text.split_inclusive(|_| true) {
            if x >= 0 && x < i32::from(drawing.area.width) {
                drawing.set_string(x as u16, 1, part, style);
            }
            x += part.width() as i32;
        }
    }

    /// An empty place that waits for a cassette.
    fn empty_bay(&self, drawing: &mut Buffer, plan: &Plan, away: f64) {
        let hint_text = say::deck::insert();
        let Rect { width, height, .. } = drawing.area;
        let ground = self.theme.panel;
        let [edge, hint] =
            [self.theme.line, self.theme.muted].map(|ink| self.style(mix(ink, ground, away / f64::from(width))));
        let left = width / 2 - plan.half.0 as u16;
        let wall = plan.half.0 as usize * 2 - 2;
        drawing.set_string(left, 0, format!("╭{}╮", "╌".repeat(wall)), edge);
        for row in 1..height - 1 {
            drawing.set_string(left, row, format!("╎{}╎", " ".repeat(wall)), edge);
        }
        drawing.set_string(left, height - 1, format!("╰{}╯", "╌".repeat(wall)), edge);
        drawing.set_string(width.saturating_sub(hint_text.width() as u16) / 2, height / 2, hint_text, hint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::machines::SMALL;

    #[test]
    fn boxes_have_round_corners() {
        let inside = |x, y| is_in_box((x, y), (4.0, 2.0), 1.0);
        assert_eq!([inside(0.0, 0.0), inside(-4.0, 0.0), inside(3.6, -1.6)], [true; 3]);
        assert_eq!([inside(4.0, 2.0), inside(4.1, 0.0), inside(0.0, -2.1)], [false; 3]);
        assert!(is_in_box((4.0, 2.0), (4.0, 2.0), 0.0));
    }

    #[test]
    fn the_tape_always_fits() {
        for size in [LARGE, SMALL] {
            let plan = Plan::new(size);
            // One full reel beside an empty one, and both inside of the shell.
            assert!(plan.tape + plan.wheel + 0.4 < plan.reels * 2.0);
            assert!(plan.reels + plan.wheel < plan.window.0 && plan.wheel < plan.window.1);
            assert!(plan.window.0 < plan.half.0 - 1.0 && plan.middle + plan.window.1 < plan.half.1 * 2.0 - 1.0);
            // The window begins and ends between characters, because the dots of the
            // wheels can only have one ground.
            assert!([plan.middle - plan.window.1, plan.middle + plan.window.1].iter().all(|edge| edge % 2.0 == 0.0));
        }
    }
}
