//! A picture of coloured light. Every character of the terminal shows two
//! pixels, one above the other, which makes them about square.

use ratatui::{
    buffer::{Buffer, Cell},
    layout::Rect,
    style::Color,
};

/// Red, green and blue from 0 to 1. More than that glares, and shows as 1.
pub type Light = [f64; 3];

#[derive(Clone)]
pub struct Pixels {
    pub width: i32,
    pub height: i32,
    lights: Vec<Light>,
}

impl Pixels {
    /// Paints every pixel of an area as large as this one.
    pub fn new(area: Rect, paint: impl Fn(i32, i32) -> Light) -> Self {
        let (width, height) = (i32::from(area.width), i32::from(area.height) * 2);
        let lights = (0..width * height).map(|at| paint(at % width, at / width)).collect();
        Self { width, height, lights }
    }

    /// Takes over what is on the screen. Text only counts as its background.
    pub fn read(buffer: &Buffer, area: Rect) -> Self {
        Self::new(area, |x, y| halves(&buffer[(area.x + x as u16, area.y + y as u16 / 2)])[y as usize % 2])
    }

    fn at(&mut self, x: i32, y: i32) -> Option<&mut Light> {
        let is_inside = (0..self.width).contains(&x) && (0..self.height).contains(&y);
        is_inside.then(|| &mut self.lights[(y * self.width + x) as usize])
    }

    /// Shines more light onto a pixel.
    pub fn add(&mut self, x: i32, y: i32, light: Light) {
        if let Some(pixel) = self.at(x, y) {
            *pixel = plus(*pixel, light);
        }
    }

    /// Covers a pixel, completely if `share` is 1.
    pub fn cover(&mut self, x: i32, y: i32, light: Light, share: f64) {
        if let Some(pixel) = self.at(x, y) {
            *pixel = plus(times(*pixel, 1.0 - share), times(light, share));
        }
    }

    /// Changes all pixels, depending on where they are.
    pub fn change(&mut self, change: impl Fn(i32, i32, Light) -> Light) {
        for (at, light) in self.lights.iter_mut().enumerate() {
            *light = change(at as i32 % self.width, at as i32 / self.width, *light);
        }
    }

    /// Moves a row of pixels sideways. What leaves on one side comes back on the other.
    pub fn shift(&mut self, y: i32, by: i32) {
        let start = (y * self.width) as usize;
        self.lights[start..start + self.width as usize].rotate_right(by.rem_euclid(self.width) as usize);
    }

    fn pair(&self, column: u16, row: u16) -> [Light; 2] {
        let upper = usize::from(row) * 2 * self.width as usize + usize::from(column);
        [self.lights[upper], self.lights[upper + self.width as usize]]
    }

    /// Draws everything, or only what is different from `before`.
    pub fn draw(&self, buffer: &mut Buffer, area: Rect, before: Option<&Self>) {
        for row in 0..area.height {
            for column in 0..area.width {
                let pair = self.pair(column, row);
                if before.is_some_and(|before| before.pair(column, row) == pair) {
                    continue;
                }
                let cell = &mut buffer[(area.x + column, area.y + row)];
                cell.reset();
                let [upper, lower] = pair.map(color);
                if upper == lower {
                    cell.set_bg(upper);
                } else {
                    cell.set_char('▀').set_fg(upper).set_bg(lower);
                }
            }
        }
    }
}

/// The upper and the lower pixel of a character.
fn halves(cell: &Cell) -> [Light; 2] {
    [light(if cell.symbol() == "▀" { cell.fg } else { cell.bg }), light(cell.bg)]
}

/// Makes a strip of the picture even, and light or dark, so that text on it is easy
/// to read. With a `share` below 1, some of the picture stays. Returns the new colour.
pub fn calm(buffer: &mut Buffer, strip: Rect, share: f64, is_light: bool) -> Light {
    let strip = strip.intersection(buffer.area);
    let sum = strip.positions().fold([0.0; 3], |sum, place| {
        let [upper, lower] = halves(&buffer[place]);
        plus(sum, between(upper, lower, 0.5))
    });
    let average = times(sum, 1.0 / f64::from(strip.area().max(1)));
    let back = if is_light { between(average, [1.0; 3], 0.75) } else { times(average, 0.6) };
    for place in strip.positions() {
        let [upper, lower] = halves(&buffer[place]).map(|pixel| color(between(pixel, back, share)));
        buffer[place].set_char('▀').set_fg(upper).set_bg(lower);
    }
    back
}

/// Turns one screen into another. `share` says how far each row is, from 0 to 1.
pub fn melt(from: &Buffer, to: &mut Buffer, share: impl Fn(u16) -> f64) {
    for place in from.area.intersection(to.area).positions() {
        let (old, new, share) = (&from[place], &mut to[place], share(place.y));
        let ground = light(new.bg);
        if share >= 1.0 {
            continue;
        }
        if share < 0.5 || new.symbol().trim().is_empty() {
            let [front, back] = [old.fg, old.bg].map(|old| color(between(light(old), ground, share)));
            *new = old.clone();
            new.set_fg(front).set_bg(back);
        } else {
            // The text comes out of the background once the picture is mostly gone.
            let [upper, lower] = halves(old);
            let back = between(between(upper, lower, 0.5), ground, share);
            let front = between(back, light(new.fg), share * 2.0 - 1.0);
            new.set_fg(color(front)).set_bg(color(back));
        }
    }
}

pub fn light(color: Color) -> Light {
    let Color::Rgb(red, green, blue) = color else { return [0.0; 3] };
    [red, green, blue].map(|part| f64::from(part) / 255.0)
}

pub fn color(light: Light) -> Color {
    let [red, green, blue] = light.map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
    Color::Rgb(red, green, blue)
}

pub fn times(light: Light, by: f64) -> Light {
    light.map(|part| part * by)
}

pub fn plus(one: Light, other: Light) -> Light {
    [one[0] + other[0], one[1] + other[1], one[2] + other[2]]
}

/// The light between two others: 0 is the first, 1 is the second.
pub fn between(one: Light, other: Light, share: f64) -> Light {
    plus(times(one, 1.0 - share), times(other, share))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_pixels_share_a_character() {
        let area = Rect::new(1, 0, 2, 1);
        let mut pixels = Pixels::new(area, |x, y| if (x, y) == (0, 0) { [1.0, 0.0, 0.0] } else { [0.0; 3] });
        pixels.add(5, 5, [1.0; 3]);
        let mut buffer = Buffer::empty(Rect::new(0, 0, 3, 1));
        pixels.draw(&mut buffer, area, None);
        assert_eq!((buffer[(1, 0)].symbol(), buffer[(1, 0)].fg), ("▀", Color::Rgb(255, 0, 0)));
        assert_eq!((buffer[(2, 0)].symbol(), buffer[(2, 0)].bg), (" ", Color::Rgb(0, 0, 0)));
        let before = Pixels::read(&buffer, area);
        buffer[(1, 0)].set_char('x');
        pixels.shift(0, -1);
        pixels.shift(0, 1);
        pixels.draw(&mut buffer, area, Some(&before));
        assert_eq!(buffer[(1, 0)].symbol(), "x");
        pixels.shift(0, -1);
        pixels.draw(&mut buffer, area, Some(&before));
        assert_eq!(buffer[(2, 0)].fg, Color::Rgb(255, 0, 0));
        assert_eq!(buffer[(0, 0)].fg, Color::Reset);
    }

    #[test]
    fn text_appears_in_the_second_half() {
        let area = Rect::new(0, 0, 1, 1);
        let mut picture = Buffer::empty(area);
        picture[(0, 0)].set_char('▀').set_fg(Color::Rgb(200, 0, 0)).set_bg(Color::Rgb(100, 0, 0));
        let mut text = Buffer::empty(area);
        text[(0, 0)].set_char('x').set_fg(Color::Rgb(0, 200, 0)).set_bg(Color::Rgb(0, 0, 0));
        let at = |share: f64| {
            let mut screen = text.clone();
            melt(&picture, &mut screen, |_| share);
            screen[(0, 0)].clone()
        };
        assert_eq!(at(0.0), picture[(0, 0)]);
        assert_eq!((at(0.4).symbol(), at(0.4).bg), ("▀", Color::Rgb(60, 0, 0)));
        // At first in the colour of the background, so nothing jumps.
        assert_eq!((at(0.5).symbol(), at(0.5).fg), ("x", at(0.5).bg));
        assert_eq!(at(1.0), text[(0, 0)]);
    }
}
