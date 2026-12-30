//! Draws with braille characters, which have eight small dots each.

use ratatui::{buffer::Buffer, style::Color};

/// The bit of each dot in a braille character, by row and column.
const BITS: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];

pub struct Dots {
    /// In dots: two per column and four per row of the terminal.
    pub width: i32,
    pub height: i32,
    cells: Vec<(u8, Color)>,
}

impl Dots {
    pub fn new(columns: u16, rows: u16) -> Self {
        let cells = vec![(0, Color::Reset); usize::from(columns) * usize::from(rows)];
        Self { width: i32::from(columns) * 2, height: i32::from(rows) * 4, cells }
    }

    /// Lights a dot. The whole character takes the colour of its last dot.
    pub fn set(&mut self, x: i32, y: i32, color: Color) {
        if (0..self.width).contains(&x) && (0..self.height).contains(&y) {
            let cell = &mut self.cells[(y / 4 * (self.width / 2) + x / 2) as usize];
            *cell = (cell.0 | BITS[(y % 4) as usize][(x % 2) as usize], color);
        }
    }

    /// Draws the characters that have any dots, on top of a picture. `colors` gives
    /// their front and their back.
    pub fn draw_over(&self, buffer: &mut Buffer, colors: impl Fn(u16, u16) -> (Color, Color)) {
        self.draw(buffer, 0, 0);
        let columns = (self.width / 2) as usize;
        for (at, _) in self.cells.iter().enumerate().filter(|(_, (bits, _))| *bits != 0) {
            let (column, row) = ((at % columns) as u16, (at / columns) as u16);
            if let Some(cell) = buffer.cell_mut((column, row)) {
                (cell.fg, cell.bg) = colors(column, row);
            }
        }
    }

    /// Draws the characters that have any dots.
    pub fn draw(&self, buffer: &mut Buffer, x: u16, y: u16) {
        let columns = (self.width / 2) as usize;
        for (at, (bits, color)) in self.cells.iter().enumerate().filter(|(_, (bits, _))| *bits != 0) {
            let place = (x + (at % columns) as u16, y + (at / columns) as u16);
            if let (Some(cell), Some(symbol)) = (buffer.cell_mut(place), char::from_u32(0x2800 + u32::from(*bits))) {
                cell.set_char(symbol).set_fg(*color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect;

    #[test]
    fn dots_become_characters() {
        let mut dots = Dots::new(2, 1);
        for (x, y) in [(0, 0), (3, 3), (-1, 0), (4, 0), (0, 4)] {
            dots.set(x, y, Color::Red);
        }
        let mut buffer = Buffer::empty(Rect::new(0, 0, 3, 1));
        dots.draw(&mut buffer, 0, 0);
        let line: String = buffer.content.iter().map(|cell| cell.symbol()).collect();
        assert_eq!(line, "⠁⢀ ");
    }
}
