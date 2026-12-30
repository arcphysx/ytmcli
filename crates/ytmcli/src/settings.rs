//! What the user chose, kept between sessions.

use crate::language::say;
use serde::{Deserialize, Serialize};
use std::{fs, io};
use ytmcli_protocol::paths;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// What plays the music on the deck.
    pub machine: Machine,
    /// Whether the cover of the album stays in front of it.
    pub shows_cover: bool,
    /// The file name of the theme. Empty for the usual one.
    pub theme: String,
    /// The code of the language. Empty for the one of the computer.
    pub language: String,
    /// Draws covers with characters, even if the terminal can show real pictures.
    pub coarse_covers: bool,
    pub updates: Updates,
    /// Protects the saved sign-in with a key in the macOS keychain, so that a copy
    /// of the files is worth nothing. macOS then asks for the user's password
    /// whenever a new version wants that key.
    pub keychain: bool,
    /// Starts without the animation.
    pub skip_opening: bool,
    /// Seconds since 1970 until which the update question stays away.
    pub ask_again_at: u64,
}

/// Where the sign-in can be kept on macOS, without the keychain and with it: the name
/// of the place, and what there is to know about it.
pub fn places() -> [(&'static str, &'static str); 2] {
    [
        (say::keychain::folder(), say::keychain::folder_about()),
        (say::keychain::keychain(), say::keychain::keychain_about()),
    ]
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Machine {
    #[default]
    Cassette,
    Record,
    Disc,
    /// Two turntables and a mixer.
    Decks,
}

impl Machine {
    pub const ALL: [Self; 4] = [Self::Cassette, Self::Record, Self::Disc, Self::Decks];

    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }

    pub fn previous(self) -> Self {
        Self::ALL[(self as usize + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Cassette => say::deck::cassette(),
            Self::Record => say::deck::record(),
            Self::Disc => say::deck::disc(),
            Self::Decks => say::deck::decks(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Updates {
    /// Says so when there is a new version.
    #[default]
    Ask,
    /// Installs new versions in the background.
    Automatic,
    /// Never looks for one.
    Off,
}

impl Updates {
    pub fn next(self) -> Self {
        match self {
            Self::Ask => Self::Automatic,
            Self::Automatic => Self::Off,
            Self::Off => Self::Ask,
        }
    }
}

impl Settings {
    /// Settings that are missing or damaged become the defaults.
    pub fn load() -> Self {
        let text = paths::settings().and_then(fs::read_to_string).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self) -> io::Result<()> {
        paths::create_home()?;
        let path = paths::settings()?;
        // Written aside first, so that a crash can't leave half a file.
        let draft = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&draft, serde_json::to_string_pretty(self)?)?;
        fs::rename(draft, path)
    }
}
