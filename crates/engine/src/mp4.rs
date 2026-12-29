//! Reads the format of YouTube's best AAC sound: one large MP4 file, made of
//! fragments that can be loaded one by one.

use crate::parts::{Format, Frame, Part};

/// Reads numbers, from the most significant byte to the least.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn number(&mut self, size: usize) -> Option<u64> {
        let (bytes, rest) = self.0.split_at_checked(size)?;
        self.0 = rest;
        Some(bytes.iter().fold(0, |number, byte| number << 8 | u64::from(*byte)))
    }
}

/// Everything is in boxes, which have a name. Returns where the insides of the
/// first one called `name` are, looking between `from` and `to`.
fn find(data: &[u8], name: &[u8; 4], mut from: usize, to: usize) -> Option<(usize, usize)> {
    while from < to {
        let mut head = Reader(data.get(from..to)?);
        let (short, found) = (head.number(4)?, head.0.get(..4)?);
        let (size, header) = match short {
            0 => (to - from, 8),
            1 => {
                head.number(4)?;
                (usize::try_from(head.number(8)?).ok()?, 16)
            }
            size => (usize::try_from(size).ok()?, 8),
        };
        let end = from.checked_add(size).filter(|end| *end <= to && size >= header)?;
        if found == name {
            return Some((from + header, end));
        }
        from = end;
    }
    None
}

/// Reads the index of a file. `after` is where the first fragment can start.
pub fn parts(index: &[u8], address: &str, after: u64) -> Option<Vec<Part>> {
    let (from, to) = find(index, b"sidx", 0, index.len())?;
    let mut index = Reader(&index[from..to]);
    let version = index.number(4)? >> 24;
    index.number(4)?;
    let scale = index.number(4).filter(|scale| *scale > 0)? as f64;
    let size = if version == 0 { 4 } else { 8 };
    index.number(size)?;
    let mut from = after.checked_add(index.number(size)?)?;
    let count = index.number(4)? & 0xffff;
    let (mut parts, mut time) = (Vec::new(), 0);
    for _ in 0..count {
        let (size, length) = (index.number(4)?, index.number(4)?);
        index.number(4)?;
        // An index of further indexes is allowed, but YouTube has none.
        if size == 0 || size >> 31 == 1 {
            return None;
        }
        let address = format!("{address}&range={from}-{}", from + size - 1);
        parts.push(Part { start: time as f64 / scale, length: length as f64 / scale, address });
        (from, time) = (from + size, time + length);
    }
    (!parts.is_empty()).then_some(parts)
}

/// Finds the AAC frames of a fragment. Damaged data ends it early.
pub fn frames(part: &[u8], format: Format) -> Vec<Frame> {
    let mut frames = Vec::new();
    let mut from = 0;
    while let Some((inside, end)) = find(part, b"moof", from, part.len()) {
        if read_fragment(part, format, inside, end, &mut frames).is_none() {
            break;
        }
        from = end;
    }
    frames
}

fn read_fragment(part: &[u8], format: Format, inside: usize, end: usize, frames: &mut Vec<Frame>) -> Option<()> {
    let (from, to) = find(part, b"traf", inside, end)?;
    let (head, head_end) = find(part, b"tfhd", from, to)?;
    let mut head = Reader(&part[head..head_end]);
    let flags = head.number(4)?;
    head.number(4)?;
    for (flag, size) in [(0x1, 8), (0x2, 4), (0x8, 4)] {
        if flags & flag != 0 {
            head.number(size)?;
        }
    }
    let usual_size = if flags & 0x10 != 0 { Some(head.number(4)?) } else { None };

    let (run, run_end) = find(part, b"trun", from, to)?;
    let mut run = Reader(&part[run..run_end]);
    let flags = run.number(4)?;
    let count = run.number(4)?;
    for flag in [0x1, 0x4] {
        if flags & flag != 0 {
            run.number(4)?;
        }
    }
    // The sound follows right behind.
    let (mut at, end) = find(part, b"mdat", end, part.len())?;
    for _ in 0..count {
        let mut size = usual_size;
        for flag in [0x100, 0x200, 0x400, 0x800] {
            let number = if flags & flag != 0 { Some(run.number(4)?) } else { None };
            if flag == 0x200 {
                size = number.or(size);
            }
        }
        let next = at.checked_add(usize::try_from(size?).ok()?).filter(|next| *next <= end)?;
        frames.push(Frame { format, data: at..next });
        at = next;
    }
    Some(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const FORMAT: Format = Format { rate: 44_100, channels: 2 };

    fn boxed(name: &[u8; 4], insides: &[u8]) -> Vec<u8> {
        [&(insides.len() as u32 + 8).to_be_bytes(), name.as_slice(), insides].concat()
    }

    fn numbers(numbers: &[u32]) -> Vec<u8> {
        numbers.iter().flat_map(|number| number.to_be_bytes()).collect()
    }

    /// The way YouTube makes them: every frame has a size of its own.
    fn fragment(frames: &[&[u8]]) -> Vec<u8> {
        let sizes: Vec<_> = frames.iter().map(|frame| frame.len() as u32).collect();
        let run = [numbers(&[0x201, sizes.len() as u32, 0]), numbers(&sizes)].concat();
        let track = [boxed(b"tfhd", &numbers(&[0x2_0000, 1])), boxed(b"trun", &run)].concat();
        [boxed(b"moof", &boxed(b"traf", &track)), boxed(b"mdat", &frames.concat())].concat()
    }

    #[test]
    fn the_index_says_where_everything_is() {
        let index = numbers(&[0, 1, 1000, 0, 20, 2, 500, 9_984, 0x9000_0000, 300, 4_016, 0x9000_0000]);
        let index = boxed(b"sidx", &index);
        let parts = parts(&index, "https://a/?x=1", 1000).unwrap();
        assert_eq!(parts[0], Part { start: 0.0, length: 9.984, address: "https://a/?x=1&range=1020-1519".into() });
        assert_eq!(parts[1], Part { start: 9.984, length: 4.016, address: "https://a/?x=1&range=1520-1819".into() });
        assert_eq!(parts.len(), 2);
        assert_eq!(super::parts(&index[..index.len() - 4], "", 0), None);
        assert_eq!(super::parts(b"<html>", "", 0), None);
    }

    #[test]
    fn fragments_hold_frames() {
        let part = [fragment(&[&[1, 2, 3], &[4]]), fragment(&[&[5; 700]])].concat();
        let found = frames(&part, FORMAT);
        let data: Vec<_> = found.iter().map(|frame| &part[frame.data.clone()]).collect();
        assert_eq!(data, [&[1, 2, 3][..], &[4], &[5; 700]]);
        assert!(found.iter().all(|frame| frame.format == FORMAT));
        // Cut off, or nonsense.
        assert_eq!(frames(&part[..part.len() - 1], FORMAT).len(), 2);
        for end in 0..60 {
            frames(&part[..end], FORMAT);
        }
        assert_eq!(frames(&[0xff; 64], FORMAT), []);
        assert_eq!(frames(&boxed(b"moof", b""), FORMAT), []);
    }
}
