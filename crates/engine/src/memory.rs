//! Remembers the music from one start to the next.

use crate::list::List;
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, fs, io, path::PathBuf};
use ytmcli_protocol::system;

/// Where the music was.
#[derive(Serialize, Deserialize)]
pub struct Place<'a> {
    pub list: Cow<'a, List>,
    /// Seconds in the current song.
    pub position: f64,
    /// Whether that song is in the user's history.
    pub is_counted: bool,
}

/// The file for it. Only the user can read it, and it goes when they sign out.
pub struct Memory(pub PathBuf);

impl Memory {
    /// Without a file, or with one from another version, the queue starts empty.
    pub fn load(&self) -> Option<Place<'static>> {
        let place: Place = serde_json::from_slice(&fs::read(&self.0).ok()?).ok()?;
        place.list.current()?;
        Some(place)
    }

    pub fn save(&self, place: &Place) -> io::Result<()> {
        system::save(&self.0, &serde_json::to_vec(place)?)
    }
}
