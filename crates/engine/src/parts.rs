//! Reads the format that YouTube sends its sound in: a list of short parts, each
//! a row of AAC frames.

use crate::mp4;
use std::ops::Range;

/// The group with the best sound for free accounts, 128 kbit/s.
const GROUP: &str = "234";
/// How many moments of sound every AAC frame holds.
pub const FRAME: usize = 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// Where it belongs in the song, in seconds.
    pub start: f64,
    pub length: f64,
    pub address: String,
}

/// Finds the address of the parts list in the list of formats. Some videos also
/// have dubbed versions, but only the original is the default.
pub fn sound_list(formats: &str) -> Option<&str> {
    let is_good = |line: &&str| line.contains(&format!("GROUP-ID=\"{GROUP}\"")) && line.contains("DEFAULT=YES");
    let line = formats.lines().filter(|line| line.starts_with("#EXT-X-MEDIA:")).find(is_good)?;
    let (_, address) = line.split_once("URI=\"")?;
    address.split_once('"').map(|(address, _)| address)
}

/// Reads the parts list. `None` if it is not a complete song, but live.
pub fn parts(list: &str) -> Option<Vec<Part>> {
    let mut parts = Vec::new();
    let (mut start, mut length) = (0.0, 0.0);
    for line in list.lines() {
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            length = rest.split(',').next()?.parse().ok()?;
        } else if line.starts_with("https://") {
            parts.push(Part { start, length, address: line.into() });
            start += length;
        }
    }
    let is_whole = list.lines().any(|line| line == "#EXT-X-ENDLIST");
    (is_whole && !parts.is_empty()).then_some(parts)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub rate: u32,
    pub channels: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub format: Format,
    /// Where its data is.
    pub data: Range<usize>,
}

/// Finds the AAC frames of a part. Damaged data ends it early. `format` is what
/// the parts of an MP4 file leave out.
pub fn frames(part: &[u8], format: Option<Format>) -> Vec<Frame> {
    if let Some(format) = format {
        return mp4::frames(part, format);
    }
    let mut frames = Vec::new();
    let mut at = 0;
    while let Some(rest) = part.get(at..) {
        if let Some(size) = tag_size(rest) {
            at += size;
        } else if let Some((format, header, size)) = frame_header(rest) {
            frames.push(Frame { format, data: at + header..at + size });
            at += size;
        } else {
            break;
        }
    }
    frames
}

/// The size of an ID3 tag, which every part starts with.
fn tag_size(data: &[u8]) -> Option<usize> {
    let header = data.get(..10)?;
    let size = header[6..].iter().fold(0, |size, byte| size << 7 | usize::from(byte & 0x7f));
    header.starts_with(b"ID3").then_some(10 + size)
}

/// Reads an ADTS header. Returns the format and the sizes of header and frame.
fn frame_header(data: &[u8]) -> Option<(Format, usize, usize)> {
    const RATES: [u32; 13] =
        [96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000, 7_350];
    let bytes = data.get(..7)?;
    let is_frame = bytes[0] == 0xff && bytes[1] & 0xf6 == 0xf0;
    let has_checksum = bytes[1] & 1 == 0;
    let rate = *RATES.get(usize::from(bytes[2] >> 2 & 0xf))?;
    let channels = (bytes[2] & 1) << 2 | bytes[3] >> 6;
    let size = usize::from(bytes[3] & 3) << 11 | usize::from(bytes[4]) << 3 | usize::from(bytes[5] >> 5);
    let header = if has_checksum { 9 } else { 7 };
    // More than one block in a frame is allowed, but nobody does it.
    let is_simple = bytes[6] & 3 == 0 && (1..=2).contains(&channels);
    (is_frame && is_simple && size > header && size <= data.len()).then_some((Format { rate, channels }, header, size))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A frame with this much data, at 44,100 Hz in stereo.
    pub fn frame(data: &[u8]) -> Vec<u8> {
        let size = data.len() + 7;
        let mut frame =
            vec![0xff, 0xf1, 0x50, 0x80 | (size >> 11) as u8, (size >> 3) as u8, (size << 5) as u8 | 0x1f, 0xfc];
        frame.extend(data);
        frame
    }

    #[test]
    fn the_original_is_chosen_among_dubbed_versions() {
        let formats = "#EXTM3U\n\
            #EXT-X-MEDIA:URI=\"https://a/1\",TYPE=AUDIO,GROUP-ID=\"233\",NAME=\"Default\",DEFAULT=YES\n\
            #EXT-X-MEDIA:URI=\"https://a/2\",TYPE=AUDIO,GROUP-ID=\"234\",LANGUAGE=\"de\",DEFAULT=NO\n\
            #EXT-X-MEDIA:URI=\"https://a/3\",TYPE=AUDIO,GROUP-ID=\"234\",LANGUAGE=\"en\",DEFAULT=YES\n";
        assert_eq!(sound_list(formats), Some("https://a/3"));
        assert_eq!(sound_list("#EXTM3U"), None);
    }

    #[test]
    fn parts_know_their_time() {
        let list = "#EXTM3U\n#EXTINF:5.12,\nhttps://a/1\n#EXTINF:5.04,\nhttps://a/2\n#EXTINF:1.5,\nhttps://a/3\n";
        assert_eq!(parts(list), None);
        let parts = parts(&format!("{list}#EXT-X-ENDLIST\n")).unwrap();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[1], Part { start: 5.12, length: 5.04, address: "https://a/2".into() });
        assert!((parts[2].start - 10.16).abs() < 1e-9);
        assert_eq!(super::parts("<html>\n#EXT-X-ENDLIST"), None);
    }

    #[test]
    fn frames_are_found_behind_the_tag() {
        let mut part = b"ID3\x04\0\0\0\0\0\x03abc".to_vec();
        part.extend(frame(&[1, 2, 3]));
        part.extend(frame(&[4; 2000]));
        let found = frames(&part, None);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].format, Format { rate: 44_100, channels: 2 });
        assert_eq!(part[found[0].data.clone()], [1, 2, 3]);
        assert_eq!(found[1].data.len(), 2000);
        // Cut off in the middle, or not sound at all.
        assert_eq!(frames(&part[..part.len() - 1], None).len(), 1);
        assert_eq!(frames(b"<html>", None), []);
        assert_eq!(frames(b"", None), []);
    }
}
