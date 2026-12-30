//! Finds the lyrics of a song and decides which line is being sung.
//!
//! They come from LRCLIB, a community database that knows when each line is sung.
//! It is only asked once the user opens the lyrics, because the question gives
//! away the song. For songs that it doesn't know, there are the words that YouTube
//! Music has. Those have no timing, and guessing it works badly.

use crate::language::say;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::time::Duration;
use ytmcli_protocol::{Lyrics, clean_text};

const LRCLIB: &str = "https://lrclib.net";
/// Another recording of the same song usually has another length.
const LENGTH_TOLERANCE: f64 = 3.0;
/// As many as LRCLIB sends today.
const VERSIONS: usize = 20;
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
type Timing = Vec<(f64, String)>;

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
    /// Whether the lines have times. Without them, all of those are zero.
    pub is_timed: bool,
    /// Whom to thank for them.
    pub source: String,
    /// How much longer or shorter the recording is that the times are for, in seconds.
    pub length_off: f64,
}

impl Words {
    fn timed(timing: Timing, length: f64, length_off: f64) -> Self {
        let ends: Vec<_> = timing.iter().skip(1).map(|(start, _)| *start).chain([length]).collect();
        let lines = timing.into_iter().zip(ends).map(|((start, text), end)| {
            // Nobody sings longer than this at one line. The rest is a break.
            let longest = if text.is_empty() { f64::MAX } else { 4.0 + text.chars().count() as f64 / 4.0 };
            Line { start, end: end.clamp(start, start + longest), text }
        });
        Self { lines: lines.collect(), is_timed: true, source: say::lyrics::source("LRCLIB"), length_off }
    }

    /// Only to read, because nobody knows when the lines are sung.
    pub fn plain(lyrics: &Lyrics) -> Self {
        let lines = lyrics.lines.iter().take(LINES).map(|text| Line { start: 0.0, end: 0.0, text: shortened(text) });
        let source = lyrics.source.strip_prefix("Source: ").unwrap_or(&lyrics.source);
        let source = say::lyrics::source(if source.is_empty() { "YouTube Music" } else { source });
        Self { lines: lines.collect(), is_timed: false, source, length_off: 0.0 }
    }

    /// The last line that has begun.
    pub fn line_at(&self, position: f64) -> Option<usize> {
        self.lines.iter().rposition(|line| self.is_timed && line.start <= position)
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

/// All that fit, and first the one whose recording has the most similar length.
fn fitting(candidates: Vec<Candidate>, length: f64) -> Vec<Words> {
    let distance = |candidate: &Candidate| (candidate.duration.unwrap_or(f64::MAX) - length).abs();
    let mut candidates: Vec<_> = candidates
        .into_iter()
        .filter(|candidate| candidate.synced_lyrics.is_some() && distance(candidate) <= LENGTH_TOLERANCE)
        .collect();
    candidates.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
    candidates
        .into_iter()
        .filter_map(|candidate| {
            let timing = parse_lrc(candidate.synced_lyrics.as_deref()?);
            (timing.len() > 1).then(|| Words::timed(timing, length, distance(&candidate)))
        })
        .take(VERSIONS)
        .collect()
}

/// Asks LRCLIB. It may know several timings for the song, or none.
pub fn find(song: &Song) -> Result<Vec<Words>> {
    let server = crate::web::server("YTMCLI_LRCLIB", LRCLIB);
    let (title, artist) = search_terms(song);
    let mut answer = crate::web::agent(Duration::from_secs(15), &server)
        .get(format!("{server}/api/search"))
        .query("track_name", title)
        .query("artist_name", artist)
        .call()
        .context(say::errors::lrclib_offline())?;
    let text = answer.body_mut().with_config().limit(8 << 20).read_to_string()?;
    let candidates: Vec<Candidate> = serde_json::from_str(&text).context(say::errors::lrclib_odd())?;
    Ok(fitting(candidates, song.length))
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
        assert!(fitting(vec![candidate(180.0, None), candidate(200.0, Some(lines))], 180.0).is_empty());
        let near = "[00:01.00] near\n[00:02.00] b";
        let found = fitting(vec![candidate(182.5, Some(lines)), candidate(180.4, Some(near))], 180.0);
        assert_eq!((found.len(), found[0].lines[0].text.as_str(), found[1].length_off), (2, "near", 2.5));
    }

    #[test]
    fn words_without_timing_never_have_a_current_line() {
        let lyrics = Lyrics { lines: vec!["One".into(), "x".repeat(2 * LETTERS)], source: String::new() };
        let words = Words::plain(&lyrics);
        assert_eq!((words.line_at(100.0), words.source.as_str()), (None, "Source: YouTube Music"));
        assert_eq!(words.lines[1].text.len(), LETTERS);
    }

    #[test]
    fn lines_end_before_a_long_break() {
        let words = Words::timed(vec![(10.0, "Hello".into()), (60.0, "Again".into())], 62.0, 0.0);
        assert!(words.lines[0].end < 20.0);
        assert_eq!(words.lines[1].end, 62.0);
        assert_eq!((words.line_at(9.0), words.line_at(59.0)), (None, Some(0)));
        // A break lasts until the next line.
        let words = Words::timed(vec![(10.0, String::new()), (60.0, "Again".into())], 62.0, 0.0);
        assert_eq!((words.lines[0].start, words.lines[0].end), (10.0, 60.0));
        assert_eq!(parse_length("3:55"), Some(235.0));
        assert_eq!(parse_length("live"), None);
    }
}

/// Asks the real server: `cargo test -p ytmcli -- --ignored`. The name says to people
/// what does not work at the moment.
#[cfg(test)]
mod live_tests {
    use super::*;

    #[test]
    #[ignore = "needs the internet"]
    fn lyrics_with_timing() {
        let (title, artist) = ("Get Lucky (feat. Pharrell Williams)".into(), "Daft Punk".into());
        let versions = find(&Song { id: String::new(), title, artist, length: 369.0 }).unwrap();
        assert!(versions.iter().any(|words| words.is_timed && words.lines.len() > 10), "{}", versions.len());
    }
}
