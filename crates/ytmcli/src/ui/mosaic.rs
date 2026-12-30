//! Draws with the quarters of characters. Every character has four of them but
//! only two colours, so it gets the two that come closest.

use super::pixels::{Light, between, color, light, plus, times};
use ratatui::buffer::Buffer;

/// The character for every set of filled quarters: upper left, upper right and
/// lower left. The lower right one always belongs to the background.
const SHAPES: [char; 8] = [' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛'];

/// A picture, measured in units: a character is one wide and two high.
pub struct Mosaic {
    /// In quarters.
    width: usize,
    height: usize,
    lights: Vec<Light>,
    /// Which quarters have to be drawn.
    is_painted: Vec<bool>,
    /// How solid the next shapes are, from 0 to 1.
    pub strength: f64,
}

impl Mosaic {
    pub fn new(columns: u16, rows: u16, ground: Light) -> Self {
        let (width, height) = (usize::from(columns) * 2, usize::from(rows) * 2);
        let count = width * height;
        Self { width, height, lights: vec![ground; count], is_painted: vec![true; count], strength: 1.0 }
    }

    /// Starts with what is already there. Only characters that change are drawn again.
    pub fn over(drawing: &Buffer) -> Self {
        let mut mosaic = Self::new(drawing.area.width, drawing.area.height, [0.0; 3]);
        mosaic.is_painted.fill(false);
        for (at, place) in mosaic.lights.iter_mut().enumerate() {
            let (column, row) = (at % mosaic.width, at / mosaic.width);
            let cell = &drawing[((column / 2) as u16, (row / 2) as u16)];
            let (front, back) = (light(cell.fg), light(cell.bg));
            let shape = SHAPES.iter().position(|shape| cell.symbol().starts_with(*shape));
            *place = match shape {
                Some(shape) if shape >> (column % 2 + row % 2 * 2) & 1 == 1 => front,
                Some(_) => back,
                None => between(back, front, ink(cell.symbol())),
            };
        }
        mosaic
    }

    /// Paints a shape into the part from `left` to `right` and from `top` to
    /// `bottom`. `light` says what is at a place, if anything. Edges become smooth.
    pub fn paint(&mut self, [left, top, right, bottom]: [f64; 4], light: impl Fn(f64, f64) -> Option<Light>) {
        const ACROSS: usize = 2;
        const DOWN: usize = 3;
        let columns = (left.max(0.0) * 2.0) as usize..((right.max(0.0) * 2.0).ceil() as usize).min(self.width);
        let rows = top.max(0.0) as usize..(bottom.max(0.0).ceil() as usize).min(self.height);
        for (row, column) in rows.flat_map(|row| columns.clone().map(move |column| (row, column))) {
            let (mut sum, mut hits) = ([0.0; 3], 0.0);
            for step in 0..ACROSS * DOWN {
                let part = |step: usize, count: usize| (step as f64 + 0.5) / count as f64;
                let x = (column as f64 + part(step % ACROSS, ACROSS)) / 2.0;
                let y = row as f64 + part(step / ACROSS, DOWN);
                if let Some(light) = light(x, y) {
                    sum = plus(sum, light);
                    hits += 1.0;
                }
            }
            if hits > 0.0 {
                let place = &mut self.lights[row * self.width + column];
                *place = between(*place, times(sum, 1.0 / hits), self.strength * hits / (ACROSS * DOWN) as f64);
                self.is_painted[row * self.width + column] = true;
            }
        }
    }

    /// The colour of a whole character.
    pub fn average(&self, column: u16, row: u16) -> Light {
        let upper = usize::from(row) * 2 * self.width + usize::from(column) * 2;
        let quarters = [upper, upper + 1, upper + self.width, upper + self.width + 1].map(|at| self.lights[at]);
        times(quarters.into_iter().fold([0.0; 3], plus), 0.25)
    }

    pub fn draw(&self, buffer: &mut Buffer) {
        for (row, column) in (0..self.height / 2).flat_map(|row| (0..self.width / 2).map(move |column| (row, column))) {
            let Some(cell) = buffer.cell_mut((column as u16, row as u16)) else { continue };
            let upper = row * 2 * self.width + column * 2;
            if ![upper, upper + 1, upper + self.width, upper + self.width + 1].iter().any(|at| self.is_painted[*at]) {
                continue;
            }
            let [one, two] = [upper, upper + self.width].map(|at| [self.lights[at], self.lights[at + 1]]);
            let (shape, front, back) = closest([one[0], one[1], two[0], two[1]]);
            cell.reset();
            cell.set_char(SHAPES[shape]).set_bg(color(back));
            if shape > 0 {
                cell.set_fg(color(front));
            }
        }
    }
}

/// How much of its place a character fills, from 0 to 1.
fn ink(symbol: &str) -> f64 {
    match symbol.chars().next().map_or(0, u32::from) {
        // Braille characters have one bit for each of their eight dots.
        dots @ 0x2800..0x2900 => f64::from((dots - 0x2800).count_ones()) / 16.0,
        _ => 0.12,
    }
}

/// The best shape for four quarters, with the colours of its front and its back.
fn closest(quarters: [Light; 4]) -> (usize, Light, Light) {
    let average = |shape: usize, is_front: bool| {
        let own = (0..4).filter(|at| (shape >> at & 1 == 1) == is_front);
        let (sum, count) = own.fold(([0.0; 3], 0.0), |(sum, count), at| (plus(sum, quarters[at]), count + 1.0));
        times(sum, 1.0 / f64::max(count, 1.0))
    };
    let candidates = (0..SHAPES.len()).map(|shape| {
        let (front, back) = (average(shape, true), average(shape, false));
        let miss = |at: usize| {
            let shown = if shape >> at & 1 == 1 { front } else { back };
            (0..3).map(|part| (shown[part] - quarters[at][part]).powi(2)).sum::<f64>()
        };
        ((0..4).map(miss).sum::<f64>(), (shape, front, back))
    });
    // Tiny gains are not worth another shape, which would only flicker.
    let best = candidates.reduce(|best, next| if next.0 + 1e-4 < best.0 { next } else { best });
    best.map_or((0, quarters[0], quarters[0]), |(_, found)| found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{layout::Rect, style::Color};

    const RED: Light = [1.0, 0.0, 0.0];
    const BLUE: Light = [0.0, 0.0, 1.0];

    #[test]
    fn four_quarters_get_two_colors() {
        assert_eq!(closest([RED, BLUE, BLUE, BLUE]), (1, RED, BLUE));
        assert_eq!(closest([RED, RED, RED, BLUE]), (7, RED, BLUE));
        assert_eq!(closest([RED, BLUE, RED, BLUE]), (5, RED, BLUE));
        // The lower right quarter is never in front.
        assert_eq!(closest([BLUE, BLUE, BLUE, RED]), (7, BLUE, RED));
        assert_eq!(closest([RED; 4]), (0, [0.0; 3], RED));
    }

    #[test]
    fn shapes_have_smooth_edges() {
        let mut mosaic = Mosaic::new(2, 1, BLUE);
        mosaic.paint([-3.0, -3.0, 0.75, 9.0], |x, _| (x < 0.75).then_some(RED));
        let mut buffer = Buffer::empty(Rect::new(0, 0, 2, 1));
        mosaic.draw(&mut buffer);
        assert_eq!((buffer[(0, 0)].symbol(), buffer[(0, 0)].fg), ("▌", Color::Rgb(255, 0, 0)));
        assert_eq!(buffer[(0, 0)].bg, Color::Rgb(128, 0, 128));
        assert_eq!((buffer[(1, 0)].symbol(), buffer[(1, 0)].bg), (" ", Color::Rgb(0, 0, 255)));

        // Over this, only the second character changes, and keeps its other half.
        let mut mosaic = Mosaic::over(&buffer);
        mosaic.paint([1.5, 0.0, 2.0, 2.0], |x, _| (x > 1.5).then_some(RED));
        let first = buffer[(0, 0)].clone();
        mosaic.draw(&mut buffer);
        assert_eq!(buffer[(0, 0)], first);
        let cell = &buffer[(1, 0)];
        assert_eq!((cell.symbol(), cell.fg, cell.bg), ("▌", Color::Rgb(0, 0, 255), Color::Rgb(255, 0, 0)));
    }
}
