//! Album covers: gets them from Google's servers and keeps the last few.

use crate::{
    ui::pixels::{Light, plus, times},
    web,
};
use anyhow::{Context, Result, bail, ensure};
use std::{sync::Arc, time::Duration};
use ureq::http::Uri;
use zune_jpeg::{
    JpegDecoder,
    zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions},
};

/// The width and height that the server is asked for, which is enough for a
/// sharp picture on the deck.
const SIDE: usize = 320;
/// Pictures made of characters need no more than this.
const COARSE: usize = 80;
/// Nobody has covers larger than this.
const LARGEST: usize = 4000;
const MOST_BYTES: u64 = 4 << 20;
/// The one that plays, the one before, the next one, and a spare.
const KEPT: usize = 4;
/// Where YouTube Music keeps its pictures. No other server hears from this program.
const HOSTS: [&str; 3] = [".googleusercontent.com", ".ggpht.com", ".ytimg.com"];

/// A square picture.
#[derive(Debug, PartialEq)]
pub struct Cover {
    /// Made by this program, so terminals never see the bytes of a stranger.
    pub png: Vec<u8>,
    /// For every place, the sum of all colours above it and to its left, which
    /// makes the average of any part quick to find.
    sums: Vec<[u32; 3]>,
}

impl Cover {
    fn read(jpeg: &[u8]) -> Result<Self> {
        let options = DecoderOptions::default()
            .jpeg_set_out_colorspace(ColorSpace::RGB)
            .set_max_width(LARGEST)
            .set_max_height(LARGEST);
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
        let pixels = decoder.decode().context("the cover is no JPEG")?;
        let (width, height) = decoder.dimensions().context("the cover has no size")?;
        ensure!(width.min(height) > 0 && pixels.len() == width * height * 3, "the cover is damaged");
        Self::new(&pixels, width, height)
    }

    /// Takes the middle of the picture.
    pub fn new(pixels: &[u8], width: usize, height: usize) -> Result<Self> {
        let side = width.min(height);
        let (left, top) = ((width - side) / 2, (height - side) / 2);
        let square: Vec<u8> = (top..top + side)
            .flat_map(|row| &pixels[(row * width + left) * 3..(row * width + left + side) * 3])
            .copied()
            .collect();
        let fine = side.min(SIDE);
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, fine as u32, fine as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Balanced);
        encoder.write_header()?.write_image_data(&resize(&square, side, fine))?;

        let coarse = resize(&square, side, COARSE);
        let mut sums = vec![[0; 3]; (COARSE + 1) * (COARSE + 1)];
        for (row, column) in (0..COARSE).flat_map(|row| (0..COARSE).map(move |column| (row, column))) {
            let at = |row: usize, column: usize| row * (COARSE + 1) + column;
            let (above, left, both) = (sums[at(row, column + 1)], sums[at(row + 1, column)], sums[at(row, column)]);
            sums[at(row + 1, column + 1)] = std::array::from_fn(|part| {
                above[part] + left[part] - both[part] + u32::from(coarse[(row * COARSE + column) * 3 + part])
            });
        }
        Ok(Self { png, sums })
    }

    /// The average of a part. The whole cover goes from 0 to 1 in both directions.
    pub fn average(&self, left: f64, top: f64, right: f64, bottom: f64) -> Light {
        let place = |share: f64| (share.clamp(0.0, 1.0) * COARSE as f64).round() as usize;
        let range = |from: f64, to: f64| {
            let from = place(from).min(COARSE - 1);
            (from, place(to).max(from + 1))
        };
        let ((left, right), (top, bottom)) = (range(left, right), range(top, bottom));
        let sum = |row: usize, column: usize| self.sums[row * (COARSE + 1) + column].map(f64::from);
        let inside =
            plus(plus(sum(bottom, right), sum(top, left)), times(plus(sum(top, right), sum(bottom, left)), -1.0));
        times(inside, 1.0 / (255 * (right - left) * (bottom - top)) as f64)
    }
}

/// Every new pixel is the average of the old ones in its place.
fn resize(pixels: &[u8], from: usize, to: usize) -> Vec<u8> {
    if from == to {
        return pixels.to_vec();
    }
    let range = |at: usize| (at * from / to, ((at + 1) * from / to).max(at * from / to + 1));
    let mut resized = Vec::with_capacity(to * to * 3);
    for (row, column) in (0..to).flat_map(|row| (0..to).map(move |column| (row, column))) {
        let ((top, bottom), (left, right)) = (range(row), range(column));
        let mut sum = [0; 3];
        for pixel in (top..bottom).flat_map(|y| pixels[(y * from + left) * 3..(y * from + right) * 3].chunks(3)) {
            for (sum, part) in sum.iter_mut().zip(pixel) {
                *sum += u32::from(*part);
            }
        }
        let count = ((bottom - top) * (right - left)) as u32;
        resized.extend(sum.map(|sum| (sum / count) as u8));
    }
    resized
}

/// The same picture in the size that is needed here, if its server is known.
fn sized(address: &str) -> Option<String> {
    let page: Uri = address.parse().ok()?;
    let host = page.host()?;
    let is_known = page.scheme_str() == Some("https")
        && page.authority()?.as_str() == host
        && HOSTS.iter().any(|known| host.ends_with(known));
    if !is_known {
        return None;
    }
    // Pictures of videos only come in fixed sizes.
    if host.ends_with(".ytimg.com") {
        return Some(address.into());
    }
    let (picture, _) = address.rsplit_once('=')?;
    Some(format!("{picture}=w{SIDE}-h{SIDE}-l90-rj"))
}

pub fn fetch(address: &str) -> Result<Cover> {
    let Some(address) = sized(address) else { bail!("an unknown server has this cover") };
    let request = web::agent(Duration::from_secs(20), &address).get(&address);
    let mut answer = request.config().max_redirects(0).build().call().context("the cover can't be loaded")?;
    Cover::read(&answer.body_mut().with_config().limit(MOST_BYTES).read_to_vec()?)
}

/// The covers of the songs around the current one.
#[derive(Default)]
pub struct Covers {
    /// The newest is the last. `None` stands for one that is on its way or does not exist.
    kept: Vec<(String, Option<Arc<Cover>>)>,
    /// What someone has asked for since the last time.
    wanted: Vec<String>,
}

impl Covers {
    /// Returns a cover, or orders it if this is the first time.
    pub fn get(&mut self, address: &str) -> Option<Arc<Cover>> {
        if address.is_empty() {
            return None;
        }
        // Whatever is in use stays.
        match self.kept.iter().position(|(known, _)| known == address) {
            Some(at) => {
                let used = self.kept.remove(at);
                self.kept.push(used);
            }
            None => {
                self.wanted.push(address.into());
                self.kept.push((address.into(), None));
                if self.kept.len() > KEPT {
                    self.kept.remove(0);
                }
            }
        }
        self.kept.last()?.1.clone()
    }

    pub fn is_waiting(&self) -> bool {
        !self.wanted.is_empty()
    }

    pub fn take_orders(&mut self) -> Vec<String> {
        std::mem::take(&mut self.wanted)
    }

    pub fn arrived(&mut self, address: &str, cover: Arc<Cover>) {
        if let Some((_, place)) = self.kept.iter_mut().find(|(known, _)| known == address) {
            *place = Some(cover);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A cover with four colours: red and green above, blue and white below.
    pub fn quarters() -> Cover {
        let colors = |x: usize, y: usize| [[[255, 0, 0], [0, 255, 0]], [[0, 0, 255], [255; 3]]][y / 40][x / 40];
        let pixels: Vec<u8> = (0..80 * 80).flat_map(|at| colors(at % 80, at / 80)).collect();
        Cover::new(&pixels, 80, 80).unwrap()
    }

    #[test]
    fn covers_know_the_average_of_every_part() {
        let cover = quarters();
        assert_eq!(cover.average(0.0, 0.0, 0.5, 0.5), [1.0, 0.0, 0.0]);
        assert_eq!(cover.average(0.5, 0.0, 1.0, 1.0), [0.5, 1.0, 0.5]);
        // Nothing outside breaks anything.
        assert_eq!(cover.average(1.0, 1.0, 1.0, 1.0), [1.0; 3]);
        assert_eq!(cover.average(-3.0, 7.0, -2.0, 8.0), [0.0, 0.0, 1.0]);
        assert!(cover.png.starts_with(b"\x89PNG"));
    }

    #[test]
    fn wide_pictures_lose_their_sides() {
        // Black, white and black, each a third.
        let pixels: Vec<u8> =
            (0..900 * 300).flat_map(|at| [if (300..600).contains(&(at % 900)) { 255 } else { 0 }; 3]).collect();
        let cover = Cover::new(&pixels, 900, 300).unwrap();
        assert_eq!(cover.average(0.0, 0.0, 1.0, 1.0), [1.0; 3]);
    }

    #[test]
    fn only_known_servers_are_asked() {
        let small = "https://lh3.googleusercontent.com/abc=w60-h60-l90-rj";
        assert_eq!(sized(small).as_deref(), Some("https://lh3.googleusercontent.com/abc=w320-h320-l90-rj"));
        let video = "https://i.ytimg.com/vi/abc/sddefault.jpg?sqp=x";
        assert_eq!(sized(video).as_deref(), Some(video));
        for other in [
            "http://lh3.googleusercontent.com/abc=w60",
            "https://googleusercontent.com.example.org/abc=w60",
            "https://example.org/lh3.googleusercontent.com=w60",
            "https://user@i.ytimg.com/x.jpg",
            "https://i.ytimg.com:8080/x.jpg",
            "https://evilytimg.com/x.jpg",
            "file:///etc/hosts",
            "",
        ] {
            assert_eq!(sized(other), None, "{other}");
        }
    }

    #[test]
    fn damaged_covers_are_refused() {
        for bytes in [&b""[..], b"\xff\xd8\xff", b"\x89PNG\r\n\x1a\n", &[0; 5000]] {
            assert!(Cover::read(bytes).is_err());
        }
    }

    #[test]
    fn the_last_few_are_kept() {
        let mut covers = Covers::default();
        assert!(covers.get("").is_none() && !covers.is_waiting());
        assert!(covers.get("a").is_none() && covers.get("a").is_none());
        assert_eq!(covers.take_orders(), ["a"]);
        covers.arrived("a", quarters().into());
        for other in ["b", "c", "d"] {
            covers.get(other);
        }
        assert!(covers.get("a").is_some());
        covers.get("e");
        covers.arrived("b", quarters().into());
        assert!(covers.get("a").is_some() && covers.get("b").is_none());
        assert_eq!(covers.take_orders(), ["b", "c", "d", "e", "b"]);
    }
}

/// Asks the real server: `cargo test -p ytmcli -- --ignored`. The name says to people
/// what does not work at the moment.
#[cfg(test)]
mod live_tests {
    use super::*;

    #[test]
    #[ignore = "needs the internet"]
    fn covers_of_videos() {
        let cover = fetch("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg").unwrap();
        assert!(cover.png.len() > 10_000);
        // The black bars above and below the picture are at most part of it.
        assert!(cover.average(0.0, 0.3, 1.0, 0.7).iter().sum::<f64>() > 0.1);
    }
}
