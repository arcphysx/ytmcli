//! Colours. Drawing code only uses the roles below, so a new theme is just a
//! new entry in [`THEMES`].

use ratatui::{buffer::Buffer, style::Color};

pub struct Theme {
    #[expect(dead_code, reason = "a theme picker comes later")]
    pub name: &'static str,
    pub background: Color,
    pub panel: Color,
    /// Borders and unlit lamps.
    pub line: Color,
    pub text: Color,
    pub muted: Color,
    /// Headings, the text cursor and the selected tab.
    pub accent: Color,
    /// Artists and other secondary details worth noticing.
    pub detail: Color,
    /// The clock and everything else that glows on the deck.
    pub display: Color,
    /// Lit when something works: playing, signed in.
    pub good: Color,
    pub warning: Color,
    pub selection: Color,
    pub hover: Color,
    /// The deck's keys and the cassette's paper label.
    pub key: Color,
    pub key_hover: Color,
    pub key_shadow: Color,
    pub ink: Color,
    /// From left to right along the progress bar and the cassette's stripe.
    pub gradient: [Color; 4],
    /// The Premium badge.
    pub gold: [Color; 2],
    /// Behind the lyrics, from top to horizon.
    pub sky: [Color; 2],
    /// The floor in front of the lyrics.
    pub grid: Color,
}

pub const THEMES: &[Theme] = &[Theme {
    name: "Sunset Drive",
    background: rgb(0x1a1033),
    panel: rgb(0x22143f),
    line: rgb(0x5f4594),
    text: rgb(0xfbeed4),
    muted: rgb(0xa594cb),
    accent: rgb(0xff5cab),
    detail: rgb(0x4fdfe8),
    display: rgb(0xffb84a),
    good: rgb(0x7df0a0),
    warning: rgb(0xff8570),
    selection: rgb(0x4d2780),
    hover: rgb(0x331d5e),
    key: rgb(0xeadcbc),
    key_hover: rgb(0xfff6df),
    key_shadow: rgb(0x94805f),
    ink: rgb(0x2b1a4d),
    gradient: [rgb(0xffd166), rgb(0xff8a4c), rgb(0xff4fa3), rgb(0x8a5cff)],
    gold: [rgb(0xffe9a3), rgb(0xf0a830)],
    sky: [rgb(0x160c2e), rgb(0x3d1a5c)],
    grid: rgb(0xd24bd6),
}];

const fn rgb(hex: u32) -> Color {
    Color::Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

impl Theme {
    /// The gradient's colour at a position from 0 to 1.
    pub fn blend(&self, position: f64) -> Color {
        let place = position.clamp(0.0, 1.0) * (self.gradient.len() - 1) as f64;
        let at = (place as usize).min(self.gradient.len() - 2);
        mix(self.gradient[at], self.gradient[at + 1], place - at as f64)
    }
}

/// The colour between two others: 0 is the first, 1 is the second.
pub fn mix(from: Color, to: Color, share: f64) -> Color {
    let (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) = (from, to) else { return from };
    let share = share.clamp(0.0, 1.0);
    let mix = |from: u8, to: u8| (f64::from(from) + (f64::from(to) - f64::from(from)) * share).round() as u8;
    Color::Rgb(mix(r1, r2), mix(g1, g2), mix(b1, b2))
}

/// Whether the terminal announces 24-bit colour.
pub fn has_true_color() -> bool {
    std::env::var("COLORTERM").is_ok_and(|value| value.contains("truecolor") || value.contains("24bit"))
}

/// Replaces 24-bit colours by their closest match among the 256 standard ones.
pub fn reduce_colors(buffer: &mut Buffer) {
    for cell in &mut buffer.content {
        cell.fg = reduce(cell.fg);
        cell.bg = reduce(cell.bg);
    }
}

fn reduce(color: Color) -> Color {
    let Color::Rgb(r, g, b) = color else { return color };
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let level = |value: u8| (0..6).min_by_key(|at| LEVELS[*at].abs_diff(value)).unwrap_or_default();
    let distance = |to: [u8; 3]| [r, g, b].iter().zip(to).map(|(a, b)| u32::from(a.abs_diff(b)).pow(2)).sum::<u32>();
    let cube = [level(r), level(g), level(b)];
    let average = (u32::from(r) + u32::from(g) + u32::from(b)) / 3;
    let gray = (average.saturating_sub(3) / 10).min(23) as u8;
    if distance([8 + gray * 10; 3]) < distance(cube.map(|at| LEVELS[at])) {
        Color::Indexed(232 + gray)
    } else {
        Color::Indexed((16 + 36 * cube[0] + 6 * cube[1] + cube[2]) as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gradient_ends_where_it_should() {
        let theme = &THEMES[0];
        assert_eq!(theme.blend(0.0), theme.gradient[0]);
        assert_eq!(theme.blend(1.0), theme.gradient[3]);
        assert_eq!(theme.blend(7.0), theme.gradient[3]);
    }

    #[test]
    fn standard_colors_are_the_closest_ones() {
        assert_eq!(reduce(Color::Rgb(255, 0, 0)), Color::Indexed(196));
        assert_eq!(reduce(Color::Rgb(9, 8, 8)), Color::Indexed(232));
        assert_eq!(reduce(Color::Rgb(255, 255, 255)), Color::Indexed(231));
        assert_eq!(reduce(Color::Reset), Color::Reset);
    }
}
