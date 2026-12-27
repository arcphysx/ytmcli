//! The lyrics of the current song and where they stand.

use crate::lyrics::{Timing, Words};
use ytmcli_protocol::Lyrics;

/// Something that has to be asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Answer<T> {
    #[default]
    NotAsked,
    Waiting,
    Found(T),
    /// The reason, for the user.
    Missing(String),
}

#[derive(Debug, Default)]
pub struct Songbook {
    /// The song that everything here belongs to.
    pub song: String,
    pub lyrics: Answer<Lyrics>,
    pub timing: Answer<Timing>,
    pub words: Option<Words>,
    /// The length that the words were spread over.
    length: f64,
    /// The line being sung.
    pub current: Option<usize>,
    /// The line in the middle while someone reads on their own.
    pub reading: Option<usize>,
}

impl Songbook {
    /// Starts over for another song.
    pub fn turn_to(&mut self, song: &str) {
        if self.song != song {
            *self = Self { song: song.into(), ..Self::default() };
        }
    }

    /// Chooses between exact and estimated words, whichever there are.
    pub fn compose(&mut self, exact: bool, length: f64) {
        self.length = length;
        self.words = match (&self.timing, &self.lyrics) {
            (Answer::Found(timing), _) if exact => Some(Words::exact(timing, length)),
            (_, Answer::Found(lyrics)) if length > 0.0 => Some(Words::estimated(lyrics, length)),
            _ => None,
        };
        let last = self.words.as_ref().map_or(0, |words| words.lines.len().saturating_sub(1));
        self.reading = self.reading.map(|line| line.min(last)).filter(|_| self.words.is_some());
    }

    /// The length is only known once the song has loaded.
    pub fn fits(&self, length: f64) -> bool {
        (self.length - length).abs() < 1.0
    }

    pub fn follow(&mut self, position: f64) {
        self.current = self.words.as_ref().and_then(|words| words.line_at(position));
    }

    /// Reads on by some lines, independent of the music.
    pub fn read(&mut self, by: isize) {
        if let Some(words) = &self.words {
            let from = self.reading.or(self.current).unwrap_or_default();
            self.reading = Some(from.saturating_add_signed(by).min(words.lines.len().saturating_sub(1)));
        }
    }
}
