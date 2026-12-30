//! What plays while the app opens: an old television warms up and shows a tape
//! from the eighties, with a striped sun rising over a neon grid.

use super::{
    AUTHOR, Canvas, LETTER_GAP, SMALL_LETTERS,
    pixels::{self, Light, Pixels, between, color, light, plus, times},
};
use crate::{
    app::{Action, TargetKind},
    language::say,
    web,
};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
use ytmcli_protocol::Session;

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The letters of the logo, seven rows each.
const LETTERS: [[&str; 7]; 6] = [
    ["##....##", "##....##", ".##..##.", "..####..", "...##...", "...##...", "...##..."],
    ["########", "########", "...##...", "...##...", "...##...", "...##...", "...##..."],
    ["##....##", "###..###", "########", "##.##.##", "##....##", "##....##", "##....##"],
    [".######.", "########", "##......", "##......", "##......", "########", ".######."],
    ["##......", "##......", "##......", "##......", "##......", "########", "########"],
    ["##", "##", "##", "##", "##", "##", "##"],
];

/// The name, at some place and in some size.
#[derive(Clone, Copy)]
struct Logo {
    is_large: bool,
    /// The upper left corner and the size of one dot, in pixels.
    left: f64,
    top: f64,
    dot: (f64, f64),
}

impl Logo {
    /// The width of a letter in dots.
    fn letter_width(&self, letter: usize) -> usize {
        if self.is_large { LETTERS[letter][0].len() } else { SMALL_LETTERS[letter][0].width() }
    }

    fn size(&self) -> (f64, f64) {
        let dots = (0..LETTERS.len()).map(|letter| self.letter_width(letter) + usize::from(LETTER_GAP)).sum::<usize>();
        let rows = if self.is_large { 7.0 } else { 5.0 };
        ((dots - usize::from(LETTER_GAP)) as f64 * self.dot.0, rows * self.dot.1)
    }

    /// The left side and the width of every letter.
    fn letters(&self) -> [(f64, f64); LETTERS.len()] {
        let mut left = self.left;
        std::array::from_fn(|letter| {
            let place = (left, self.letter_width(letter) as f64 * self.dot.0);
            left += place.1 + f64::from(LETTER_GAP) * self.dot.0;
            place
        })
    }

    /// Whether there is a dot at a place in a letter, both from 0 to 1.
    fn has_dot(&self, letter: usize, x: f64, y: f64) -> bool {
        let column = (x * self.letter_width(letter) as f64) as usize;
        if self.is_large {
            return LETTERS[letter][(y * 7.0) as usize].as_bytes()[column] == b'#';
        }
        let row = (y * 5.0) as usize;
        match SMALL_LETTERS[letter][row / 2].chars().nth(column) {
            Some('█') => true,
            Some('▀') => row.is_multiple_of(2),
            Some('▄') => row % 2 == 1,
            _ => false,
        }
    }
}

/// Where everything is, in pixels.
struct Scene {
    width: f64,
    height: f64,
    horizon: f64,
    /// The radius of the sun.
    sun: f64,
    logo: Logo,
}

impl Scene {
    fn new(area: Rect) -> Self {
        let (width, height) = (f64::from(area.width), f64::from(area.height) * 2.0);
        let horizon = (height * 0.68).round();
        let logo = |is_large, dot| Logo { is_large, left: 0.0, top: 0.0, dot };
        let mut logo = [(2.0, 4.0), (2.0, 3.0), (1.0, 2.0), (1.0, 1.0)]
            .into_iter()
            .map(|dot| logo(true, dot))
            .find(|logo| logo.size().0 + 8.0 <= width && logo.size().1 <= height * 0.38)
            .unwrap_or(logo(false, (1.0, 1.0)));
        let size = logo.size();
        logo.left = ((width - size.0) / 2.0).floor();
        logo.top = (horizon * 0.56 - size.1 / 2.0).floor();
        Self { width, height, horizon, sun: (height * 0.4).min(width * 0.2), logo }
    }

    /// The first row of characters below the logo, and the one of the horizon.
    fn rows(&self) -> (u16, u16) {
        (((self.logo.top + self.logo.size().1 + 1.0) / 2.0) as u16, (self.horizon / 2.0) as u16)
    }
}

/// How far something between two moments has come. It slows down towards the end.
fn progress(time: f64, from: f64, to: f64) -> f64 {
    1.0 - (1.0 - ((time - from) / (to - from)).clamp(0.0, 1.0)).powi(3)
}

/// From 0 to 1, with a gentle start and a gentle end.
fn ease(share: f64) -> f64 {
    let share = share.clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// An unrelated number from 0 to 1 for every pair of numbers.
fn noise(x: i32, y: i32) -> f64 {
    let mixed = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca6b);
    let mixed = (mixed ^ (mixed >> 15)).wrapping_mul(0xc2b2_ae35);
    f64::from((mixed ^ (mixed >> 13)) & 0xffff) / 65535.0
}

impl Canvas<'_> {
    /// `gone` is how much of the opening has made room for the player, from 0
    /// to 1. The player has to be on the screen already once it has begun.
    pub(super) fn opening(&mut self, area: Rect, time: f64, gone: f64) {
        let scene = Scene::new(area);
        let mut picture = self.landscape(area, &scene, time, gone);
        self.tape_noise(&mut picture, time);
        self.tube(&mut picture, time);
        let mut screen = Buffer::empty(area);
        picture.draw(&mut screen, area, None);
        let credit = self.titles(&mut screen, area, &scene, time, 1.0 - gone * 4.0);
        if let Some(credit) = credit.filter(|_| gone == 0.0) {
            self.target(credit, TargetKind::Button(Action::ShowPage(web::PROJECT)));
        }

        // The player shows through at the horizon first.
        let (_, horizon) = scene.rows();
        let furthest = f64::from(horizon.max(area.height - horizon));
        pixels::melt(&screen, self.buffer, |row| {
            let away = f64::from((row - area.y).abs_diff(horizon)) / furthest;
            if gone == 0.0 { 0.0 } else { ease((gone / 0.95 - away * 0.4) / 0.6) }
        });
        self.flying_logo(area, &scene.logo, time, gone);
    }

    fn landscape(&self, area: Rect, scene: &Scene, time: f64, gone: f64) -> Pixels {
        let theme = self.theme;
        let [top, bottom] = theme.sky.map(light);
        let (accent, grid, floor) = (
            light(theme.accent),
            light(theme.grid),
            times(light(theme.sky[0]), if theme.is_light() { 0.9 } else { 0.55 }),
        );
        let [yellow, orange, pink, _] = theme.gradient.map(light);
        let Scene { width, height, horizon, sun, .. } = *scene;
        let middle = (width - 1.0) / 2.0;
        // The sun comes up from behind the horizon, and sets when the player comes.
        let rise = progress(time, 0.25, 1.7) - 0.7 * gone * gone;
        let sun_y = horizon + sun * 1.05 - rise * sun * 1.75;
        let roll = time * 1.6;

        Pixels::new(area, |column, row| {
            let (x, y) = (f64::from(column), f64::from(row));
            if y < horizon {
                let up = (horizon - y) / horizon;
                let mut pixel = between(bottom, top, up.sqrt());
                pixel = plus(pixel, times(accent, 0.42 * rise * (-up * 7.0).exp()));
                let star = noise(column, row);
                if star > 0.988 && up > 0.2 {
                    let twinkle = 0.35 + 0.3 * (time * 5.0 + star * 9000.0).sin();
                    pixel = plus(pixel, [twinkle * up; 3]);
                }
                let away = ((x - middle).powi(2) + (y - sun_y).powi(2)).sqrt();
                pixel = plus(pixel, times(accent, 0.3 * (-(away - sun).max(0.0) / (sun * 0.35)).exp()));
                let cover = (sun - away + 0.5).clamp(0.0, 1.0);
                if cover > 0.0 {
                    let depth = (y - (sun_y - sun)) / (sun * 2.0);
                    let glow = if depth < 0.45 {
                        between(yellow, orange, depth / 0.45)
                    } else {
                        between(orange, pink, (depth - 0.45) / 0.4)
                    };
                    // The gaps grow towards the bottom and sink slowly.
                    let place = ((depth - 0.42) * 9.0 - time * 0.35).rem_euclid(1.0);
                    let gap = ((depth - 0.42) * 1.05).clamp(0.0, 0.75);
                    if place >= gap || depth < 0.42 {
                        pixel = between(pixel, glow, cover);
                    }
                }
                return pixel;
            }
            // Rows further down are nearer, so they cover less ground.
            let near = (y - horizon + 0.5) / (height - horizon);
            let ground = |y: f64| 1.0 / ((y - horizon + 0.5) / (height - horizon)).max(0.02);
            let mut pixel =
                plus(floor, times(accent, 0.22 * rise * (-((x - middle) / (sun * 0.8)).powi(2)).exp() * (1.0 - near)));
            let across = |x: f64| ((x - middle) / (width * 0.055 * (0.25 + near * 2.2))).floor();
            let is_beam = across(x) != across(x + 1.0);
            let is_line = (ground(y) * 1.7 + roll).floor() != (ground(y + 1.0) * 1.7 + roll).floor();
            if is_beam || is_line {
                pixel = plus(pixel, times(grid, 0.25 + 0.65 * near));
            }
            if y < horizon + 1.0 {
                pixel = plus(pixel, times(grid, 0.9));
            }
            pixel
        })
    }

    /// The name in chrome. Its colours arrive separately and find each other.
    /// At the end it flies to the start page and turns into the small one there.
    fn flying_logo(&mut self, area: Rect, start: &Logo, time: f64, gone: f64) {
        let arrival = progress(time, 0.6, 1.35);
        let (end, flight, strength) = match self.landing {
            Some((x, y)) => {
                let (left, top) = (f64::from(x - area.x), f64::from(y - area.y) * 2.0);
                let flight = ease(gone / 0.92);
                (Logo { is_large: false, left, top, dot: (1.0, 1.0) }, flight, arrival.max(flight))
            }
            None => (*start, 0.0, arrival * (1.0 - ease(gone * 2.0))),
        };
        if strength == 0.0 {
            return;
        }
        let theme = self.theme;
        let on_the_way = |from: f64, to: f64| from + (to - from) * flight;
        let (left, top) = (on_the_way(start.left, end.left), on_the_way(start.top, end.top));
        let (width, height) = (on_the_way(start.size().0, end.size().0), on_the_way(start.size().1, end.size().1));
        let letters: Vec<(f64, f64)> = start
            .letters()
            .iter()
            .zip(end.letters())
            .map(|(from, to)| (on_the_way(from.0, to.0), on_the_way(from.1, to.1)))
            .collect();
        // How much of a pixel is covered: a mixture of both shapes, with soft edges.
        let ink = |x: i32, y: i32| {
            const STEPS: i32 = 3;
            let mut sum = 0.0;
            for step in 0..STEPS * STEPS {
                let part = |step: i32| (f64::from(step) + 0.5) / f64::from(STEPS);
                let (x, y) = (f64::from(x) + part(step % STEPS), (f64::from(y) + part(step / STEPS) - top) / height);
                let letter = letters.iter().position(|(left, width)| (*left..left + width).contains(&x));
                if let Some(letter) = letter.filter(|_| (0.0..1.0).contains(&y)) {
                    let x = (x - letters[letter].0) / letters[letter].1;
                    let dot = |logo: &Logo| f64::from(u8::from(logo.has_dot(letter, x, y)));
                    sum += on_the_way(dot(start), dot(&end));
                }
            }
            sum / f64::from(STEPS * STEPS)
        };

        let before = Pixels::read(self.buffer, area);
        let mut picture = before.clone();
        let missing = 1.0 - arrival.max(flight);
        let apart = (missing * 16.0).round() as i32;
        let (dark, white) = (light(theme.sky[0]), light(theme.key_hover));
        let shine = progress(time, 1.55, 2.5) * (width + height + 30.0) - 15.0;
        // A shadow keeps the letters apart from the sun. It leaves out the titles at the top.
        let shadow = 0.92 * strength * (1.0 - flight).powi(3);
        for y in (top as i32 - 6)..(top + height) as i32 + 7 {
            // Torn like a tape that is still finding its speed.
            let tear = ((noise(y / 3, (time * 18.0) as i32) - 0.5) * missing * 26.0).round() as i32;
            let down = (f64::from(y) + 0.5 - top) / height;
            let is_dim_line = y % 2 == 1;
            for x in (left as i32 - 6)..(left + width) as i32 + 7 {
                let along = (f64::from(x) + 0.5 - left) / width;
                let outside = |place: f64, size: f64| ((place - 0.5).abs() - 0.5).max(0.0) * size;
                let away = outside(along, width).hypot(outside(down, height));
                let share = shadow * (1.0 - ease(away / 5.0));
                if share > 0.02 && y >= 4 {
                    picture.cover(x + tear, y, dark, share);
                }
                let ink = ink(x, y);
                if ink < 0.02 {
                    continue;
                }
                let base = light(theme.blend(along));
                let chrome = match down {
                    ..0.45 => between(white, base, down.max(0.0) / 0.45 * 0.75),
                    ..0.56 => times(base, 0.72),
                    _ => between(base, white, (down - 0.56) * 0.7),
                };
                let gleam = (1.0 - (along * width + (1.0 - down) * height - shine).abs() / 5.0).max(0.0);
                let chrome = times(plus(chrome, [gleam * 0.6; 3]), if is_dim_line { 0.93 } else { 1.0 });
                let small = light(self.logo_color(((f64::from(x) - left) / width).max(0.0), (down * 2.5).floor()));
                picture.cover(x + tear, y, between(chrome, small, flight), ink * strength);
                if apart > 0 {
                    let glow = |color: Color| times(light(color), 0.75 * ink * missing.sqrt() * strength.sqrt());
                    picture.add(x + tear - apart, y, glow(theme.accent));
                    picture.add(x + tear + apart, y, glow(theme.detail));
                }
            }
        }
        picture.draw(self.buffer, area, Some(&before));
    }

    /// A worn tape: a band of snow that runs down the picture at the start.
    fn tape_noise(&self, picture: &mut Pixels, time: f64) {
        let strength = (1.0 - time / 1.3).max(0.0);
        if strength == 0.0 {
            return;
        }
        let step = (time * 24.0) as i32;
        let band = (time * 1.3).fract() * f64::from(picture.height + 12) - 6.0;
        for y in 0..picture.height {
            let near = 1.0 - (f64::from(y) - band).abs() / 5.0;
            if near > 0.0 {
                picture.shift(y, ((noise(y, step) - 0.35) * 14.0 * near * strength) as i32);
                for x in 0..picture.width {
                    let speck = noise(x / 2 + step * 31, y);
                    if speck > 0.72 {
                        picture.add(x, y, [(speck - 0.5) * near * strength; 3]);
                    }
                }
            }
        }
    }

    /// The picture tube: a bright line that opens, and faint lines over everything.
    fn tube(&self, picture: &mut Pixels, time: f64) {
        let (width, height) = (f64::from(picture.width), f64::from(picture.height));
        let wide = progress(time, 0.0, 0.16) * width / 2.0;
        let open = ((time - 0.14) / 0.32).clamp(0.0, 1.0).powi(2) * height / 2.0 + 0.5;
        let flash = (1.0 - (time - 0.1) / 0.55).clamp(0.0, 1.0);
        picture.change(|x, y, pixel| {
            let (x, y) = ((f64::from(x) + 0.5 - width / 2.0).abs(), (f64::from(y) + 0.5 - height / 2.0).abs());
            if y > open || x > wide {
                return [0.0; 3];
            }
            let is_dim_line = (y + height / 2.0) as i32 % 2 == 1;
            let pixel = times(pixel, if is_dim_line { 0.93 } else { 1.0 });
            plus(pixel, times([0.85, 0.95, 1.0], flash * flash + if y > open - 1.0 { flash } else { 0.0 }))
        });
    }

    /// Everything that is written in ordinary letters. `strength` goes from 0 to 1.
    /// Returns where the author is named.
    fn titles(&self, screen: &mut Buffer, area: Rect, scene: &Scene, time: f64, strength: f64) -> Option<Rect> {
        if strength <= 0.0 {
            return None;
        }
        let theme = self.theme;
        let mut write = |x: u16, y: u16, text: &str, color: Color| {
            write(screen, (x, y), text, (light(color), theme.is_light()), strength)
        };
        let (below_logo, horizon) = scene.rows();
        let blink = time % 0.9 < 0.6;
        let from_right = |text: &str| (area.right() - 3).saturating_sub(text.width() as u16);
        let centered = |text: &str| area.x + area.width.saturating_sub(text.width() as u16) / 2;
        if time > 0.5 {
            let play = format!("{} {}", say::opening::play(), if blink { "►" } else { " " });
            write(area.x + 3, area.y + 1, &play, theme.text);
            let counter = format!("SP 0:00:{:02}", (time * 2.0) as u32);
            write(from_right(&counter), area.y + 1, &counter, theme.text);
        }
        // Typed letter by letter, with room between the letters if there is enough.
        let tagline = say::opening::tagline();
        let spaced: String = tagline.chars().flat_map(|letter| [letter, ' ']).collect();
        let tagline = if spaced.width() + 8 <= usize::from(area.width) { spaced.trim_end() } else { tagline };
        let typed = (progress(time, 1.25, 2.0) * tagline.chars().count() as f64).round() as usize;
        let row = (horizon + 2).max(below_logo + 1).min(area.height.saturating_sub(3));
        let shown: String = tagline.chars().take(typed).collect();
        write(centered(tagline), area.y + row, &shown, theme.text);
        let credit = (time > 1.7 && row + 2 < area.height - 1).then(|| {
            let (name, version) = (format!("{} {AUTHOR}", say::deck::by()), format!("  ·  v{VERSION}"));
            let (x, y, width) = (centered(&format!("{name}{version}")), area.y + row + 2, name.width() as u16);
            let place = Rect { x, y, width, height: 1 };
            write(x + width, y, &version, theme.detail);
            write(x, y, &name, if self.is_hovered(place) { theme.display } else { theme.detail });
            place
        });
        if time > 0.9 {
            let (lamp, state) = match self.app.session {
                Session::Loading => (if blink { theme.display } else { theme.line }, say::header::loading()),
                Session::Offline => (theme.warning, say::header::offline()),
                _ => (theme.good, say::opening::ready()),
            };
            let bottom = area.bottom() - 2;
            write(area.x + 3, bottom, "●", lamp);
            write(area.x + 5, bottom, state, theme.text);
            write(from_right(say::opening::skip()), bottom, say::opening::skip(), theme.muted);
        }
        if let Some(credit) = credit {
            let name = Rect { x: credit.right() - AUTHOR.len() as u16, width: AUTHOR.len() as u16, ..credit };
            screen.set_style(name, Style::new().underlined());
        }
        credit
    }
}

/// Writes text onto the picture, on a calm strip.
fn write(screen: &mut Buffer, (x, y): (u16, u16), text: &str, (color_of_text, is_dark): (Light, bool), strength: f64) {
    if text.is_empty() {
        return;
    }
    let back = pixels::calm(screen, Rect { x: x - 1, y, width: text.width() as u16 + 2, height: 1 }, strength, is_dark);
    let front = color(between(back, color_of_text, strength));
    let mut x = x;
    for letter in text.chars() {
        let width = letter.width().unwrap_or_default() as u16;
        if letter != ' ' && x + width <= screen.area.right() {
            // A wide letter also covers the next cell.
            for covered in x + 1..x + width {
                screen[(covered, y)].set_char(' ');
            }
            screen[(x, y)].set_char(letter).set_style(Style::new().fg(front).bold());
        }
        x += width;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_have_even_rows() {
        for letter in LETTERS {
            assert!(letter.iter().all(|row| row.len() == letter[0].len()));
        }
    }
}
