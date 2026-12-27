//! Decides which line of the lyrics is being sung.
//!
//! YouTube Music only gives the words, so their timing is a guess. LRCLIB, a
//! community database, knows the exact timing of many songs. It is only asked
//! when the user turns that on, because the question gives away the song.

use anyhow::{Context, Result};
use serde::Deserialize;
use std::time::Duration;
use ytmcli_protocol::{Lyrics, clean_text};

const LRCLIB: &str = "https://lrclib.net";
/// Another recording of the same song usually has another length.
const LENGTH_TOLERANCE: f64 = 3.0;
/// More than any song has. Everybody can add to LRCLIB, so nothing there may
/// slow the player down.
const LINES: usize = 1000;
const LETTERS: usize = 300;

/// What LRCLIB needs to know about a song.
#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub id: String,
    pub title: String,
    pub artist: String,
    /// Seconds.
    pub length: f64,
}

/// When a line begins, in seconds, and its words.
pub type Timing = Vec<(f64, String)>;

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub start: f64,
    pub end: f64,
    /// Empty between verses.
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    pub lines: Vec<Line>,
    pub source: String,
    pub is_exact: bool,
}

impl Words {
    /// Spreads the lines over the song: longer lines take longer, and there is
    /// some music before the first and after the last one.
    pub fn estimated(lyrics: &Lyrics, length: f64) -> Self {
        let margin = (length * 0.07).clamp(2.0, 18.0).min(length / 4.0);
        let texts: Vec<_> = lyrics.lines.iter().take(LINES).map(|text| shortened(text)).collect();
        let weigh = |text: &String| if text.is_empty() { 1.0 } else { 2.0 + text.chars().count() as f64 / 10.0 };
        let total: f64 = texts.iter().map(weigh).sum::<f64>().max(1.0);
        let mut start = margin;
        let lines = texts.into_iter().map(|text| {
            let end = start + (length - 2.0 * margin) * weigh(&text) / total;
            let line = Line { start, end, text };
            start = end;
            line
        });
        Self { lines: lines.collect(), source: lyrics.source.clone(), is_exact: false }
    }

    pub fn exact(timing: &Timing, length: f64) -> Self {
        let ends = timing.iter().skip(1).map(|(start, _)| *start).chain([length.max(0.0)]);
        let lines = timing.iter().zip(ends).map(|((start, text), end)| {
            // Without a longer line, nobody holds a note for more than this.
            let longest = 4.0 + text.chars().count() as f64 / 4.0;
            Line { start: *start, end: end.clamp(*start, start + longest), text: text.clone() }
        });
        Self { lines: lines.collect(), source: "Source: LRCLIB".into(), is_exact: true }
    }

    /// The last line that has begun.
    pub fn line_at(&self, position: f64) -> Option<usize> {
        self.lines.iter().rposition(|line| line.start <= position)
    }
}

fn shortened(text: &str) -> String {
    text.chars().take(LETTERS).collect()
}

/// Reads LRC text such as `[01:23.45] Words`. A line may have several times.
fn parse_lrc(text: &str) -> Timing {
    let mut timing = Timing::new();
    // Lines may come in any order, but the first ones are as good as others.
    for line in text.lines().take(2 * LINES) {
        let mut rest = line.trim();
        let mut starts = Vec::new();
        while timing.len() + starts.len() < LINES
            && let Some((tag, after)) = rest.strip_prefix('[').and_then(|rest| rest.split_once(']'))
        {
            let Some(start) = parse_time(tag) else { break };
            starts.push(start);
            rest = after.trim_start();
        }
        let words = clean_text(&shortened(rest));
        timing.extend(starts.into_iter().map(|start| (start, words.clone())));
    }
    timing.sort_by(|a, b| a.0.total_cmp(&b.0));
    timing
}

fn parse_time(tag: &str) -> Option<f64> {
    let (minutes, seconds) = tag.split_once(':')?;
    let (minutes, seconds): (u32, f64) = (minutes.parse().ok()?, seconds.parse().ok()?);
    (seconds.is_finite() && (0.0..60.0).contains(&seconds)).then(|| f64::from(minutes) * 60.0 + seconds)
}

/// Reads a length such as `3:55`.
pub fn parse_length(text: &str) -> Option<f64> {
    let parts: Option<Vec<u32>> = text.split(':').map(|part| part.parse().ok()).collect();
    let parts = parts.filter(|parts| (2..=3).contains(&parts.len()))?;
    Some(parts.into_iter().fold(0.0, |total, part| total * 60.0 + f64::from(part)))
}

/// Databases rarely list guests the way YouTube Music does, so the search goes
/// without them.
fn search_terms(song: &Song) -> (String, String) {
    let lower = song.title.to_ascii_lowercase();
    let guests =
        ["(feat", "[feat", "(ft.", "[ft.", "(with ", "[with "].iter().filter_map(|mark| lower.find(mark)).min();
    let title = song.title[..guests.unwrap_or(song.title.len())].trim();
    let title = if title.is_empty() { &song.title } else { title };
    let artist = song.artist.split([',', '&']).next().unwrap_or_default().trim();
    (title.into(), artist.into())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Candidate {
    duration: Option<f64>,
    synced_lyrics: Option<String>,
}

fn best(candidates: Vec<Candidate>, length: f64) -> Option<Timing> {
    let distance = |candidate: &Candidate| (candidate.duration.unwrap_or(f64::MAX) - length).abs();
    let mut candidates: Vec<_> = candidates
        .into_iter()
        .filter(|candidate| candidate.synced_lyrics.is_some() && distance(candidate) <= LENGTH_TOLERANCE)
        .collect();
    candidates.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
    candidates
        .into_iter()
        .filter_map(|candidate| candidate.synced_lyrics)
        .map(|text| parse_lrc(&text))
        .find(|timing| timing.len() > 1)
}

/// Asks LRCLIB. `None` means that it does not know the song.
pub fn find_timing(song: &Song) -> Result<Option<Timing>> {
    let server = crate::web::server("YTMCLI_LRCLIB", LRCLIB);
    let (title, artist) = search_terms(song);
    let mut answer = crate::web::agent(Duration::from_secs(15), &server)
        .get(format!("{server}/api/search"))
        .query("track_name", title)
        .query("artist_name", artist)
        .call()
        .context("LRCLIB can't be reached")?;
    let text = answer.body_mut().with_config().limit(8 << 20).read_to_string()?;
    let candidates: Vec<Candidate> = serde_json::from_str(&text).context("LRCLIB sent something unknown")?;
    Ok(best(candidates, song.length))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrc_files() {
        let timing =
            parse_lrc("[ar:Someone]\n[00:12.50] One\n[01:02.00][00:20.00] Twice\n[00:30.00]\nno time\n[00:99.00] odd");
        let expected = [(12.5, "One"), (20.0, "Twice"), (30.0, ""), (62.0, "Twice")];
        assert_eq!(timing, expected.map(|(start, text)| (start, text.to_owned())));
    }

    #[test]
    fn huge_lyrics_are_cut_short() {
        let word = "la".repeat(1 << 19);
        let tags = "[00:01.00]".repeat(1 << 16);
        for text in [format!("{tags}{word}"), format!("[00:01.00]{word}\n").repeat(3), "[00:01.00]a\n".repeat(1 << 16)]
        {
            let timing = parse_lrc(&text);
            assert!((3..=LINES).contains(&timing.len()) && timing.iter().all(|(_, text)| text.len() <= LETTERS));
        }
        let lyrics = Lyrics { lines: vec![word; 3000], source: String::new() };
        let words = Words::estimated(&lyrics, 200.0);
        assert!(words.lines.len() == LINES && words.lines[0].text.len() == LETTERS);
        assert!(words.lines[LINES - 1].end < 200.0);
    }

    #[test]
    fn guests_do_not_disturb_the_search() {
        let song = |title: &str, artist: &str| {
            search_terms(&Song { id: String::new(), title: title.into(), artist: artist.into(), length: 0.0 })
        };
        assert_eq!(song("Lucky (feat. Someone)", "One, Two & Three"), ("Lucky".into(), "One".into()));
        assert_eq!(song("(With You) Always", "Solo"), ("(With You) Always".into(), "Solo".into()));
        assert_eq!(song("İ (feat. X)", "A"), ("İ".into(), "A".into()));
    }

    #[test]
    fn only_a_recording_of_the_same_length_fits() {
        let candidate =
            |duration, text: Option<&str>| Candidate { duration: Some(duration), synced_lyrics: text.map(Into::into) };
        let lines = "[00:01.00] a\n[00:02.00] b";
        assert_eq!(best(vec![candidate(180.0, None), candidate(200.0, Some(lines))], 180.0), None);
        let near = "[00:01.00] near\n[00:02.00] b";
        let found = best(vec![candidate(182.5, Some(lines)), candidate(180.4, Some(near))], 180.0).unwrap();
        assert_eq!(found[0].1, "near");
    }

    #[test]
    fn estimates_fill_the_song_in_order() {
        let lyrics = Lyrics {
            lines: ["short", "", "a much longer line of words"].map(Into::into).into(),
            source: String::new(),
        };
        let words = Words::estimated(&lyrics, 200.0);
        assert!(words.lines.is_sorted_by(|a, b| a.end <= b.start + 1e-9));
        assert!(words.lines[2].end - words.lines[2].start > words.lines[0].end - words.lines[0].start);
        assert_eq!((words.line_at(1.0), words.line_at(199.0)), (None, Some(2)));
        assert!(words.lines[0].start > 5.0 && words.lines[2].end < 195.0);
    }

    #[test]
    fn exact_lines_end_before_a_long_break() {
        let words = Words::exact(&vec![(10.0, "Hello".into()), (60.0, "Again".into())], 70.0);
        assert!(words.lines[0].end < 20.0);
        assert_eq!(words.line_at(59.0), Some(0));
        assert_eq!(parse_length("3:55"), Some(235.0));
        assert_eq!(parse_length("live"), None);
    }
}
