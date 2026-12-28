//! The lyrics of the current song and where they stand.

use crate::lyrics::Words;

/// How far the search for the lyrics is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Search {
    #[default]
    NotAsked,
    Waiting,
    Done,
}

#[derive(Debug, Default)]
pub struct Songbook {
    /// The song that everything here belongs to.
    pub song: String,
    pub search: Search,
    /// Why LRCLIB could not be asked for the timing.
    pub problem: Option<String>,
    pub words: Option<Words>,
    /// The line being sung.
    pub current: Option<usize>,
    /// The line in the middle while someone reads on their own. Without timing, the
    /// one at the top.
    pub reading: Option<usize>,
}

impl Songbook {
    /// Starts over for another song.
    pub fn turn_to(&mut self, song: &str) {
        if self.song != song {
            *self = Self { song: song.into(), ..Self::default() };
        }
    }

    /// Forgets a search that has failed, so that there will be another one.
    pub fn retry(&mut self) {
        if self.problem.is_some() && self.search == Search::Done {
            *self = Self { song: std::mem::take(&mut self.song), ..Self::default() };
        }
    }

    pub fn follow(&mut self, position: f64) {
        self.current = self.words.as_ref().and_then(|words| words.line_at(position));
    }

    /// Whether someone looks at another line than the one being sung.
    pub fn is_reading_ahead(&self) -> bool {
        self.reading.is_some() && self.words.as_ref().is_some_and(|words| words.is_timed)
    }

    /// Reads on by some lines, independent of the music.
    pub fn read(&mut self, by: isize) {
        if let Some(words) = &self.words {
            let from = self.reading.or(self.current).unwrap_or_default();
            self.reading = Some(from.saturating_add_signed(by).min(words.lines.len().saturating_sub(1)));
        }
    }
}
