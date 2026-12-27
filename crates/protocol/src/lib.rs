//! Messages exchanged between the three parts of ytmcli.
//!
//! ```text
//! ytmcli (terminal) <-- socket --> ytmcli-engine (browser) <-- bridge --> page module (WebAssembly)
//! ```
//!
//! On the socket, every message is one line of JSON.

use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};

#[cfg(not(target_arch = "wasm32"))]
pub mod paths;

/// Raised whenever a message changes shape, so that a running engine from an
/// older build is replaced instead of misunderstood.
pub const VERSION: u32 = 2;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// YouTube video ID. Empty when the page does not show one.
    #[serde(deserialize_with = "clean")]
    pub id: String,
    #[serde(deserialize_with = "clean")]
    pub title: String,
    #[serde(deserialize_with = "clean")]
    pub artist: String,
    #[serde(deserialize_with = "clean")]
    pub album: String,
    /// Length as YouTube Music prints it, such as `3:34`.
    #[serde(deserialize_with = "clean")]
    pub length: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    #[serde(deserialize_with = "clean")]
    pub id: String,
    #[serde(deserialize_with = "clean")]
    pub title: String,
    #[serde(deserialize_with = "clean")]
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    Off,
    All,
    One,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Player {
    pub track: Option<Track>,
    pub playing: bool,
    /// Seconds.
    pub position: f64,
    /// Seconds.
    pub duration: f64,
    pub volume: u8,
    /// An advert is playing. YouTube Music ignores most controls until it ends.
    pub ad: bool,
    /// `None` when the current page layout does not show it.
    pub shuffle: Option<bool>,
    /// `None` when the current page layout does not show it.
    pub repeat: Option<Repeat>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Queue {
    pub tracks: Vec<Track>,
    pub current: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Lyrics {
    /// One entry per line. Verses are separated by empty lines.
    #[serde(deserialize_with = "clean_all")]
    pub lines: Vec<String>,
    /// Who the lyrics come from, as YouTube Music credits it.
    #[serde(deserialize_with = "clean")]
    pub source: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Session {
    /// YouTube Music is still loading.
    #[default]
    Loading,
    SignedOut,
    SignedIn {
        /// The account has YouTube Music Premium.
        premium: bool,
    },
    /// The browser window is open and waiting for the user.
    WindowOpen,
    /// Google is showing a page, such as a consent form, that only the user can answer.
    NeedsAttention,
    /// YouTube Music could not be loaded.
    Offline,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    Status,
    Queue,
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    SeekTo(f64),
    SeekBy(f64),
    SetVolume(u8),
    Shuffle,
    Repeat,
    Search(String),
    Playlists,
    OpenPlaylist(String),
    PlayPlaylist(String),
    PlayTrack {
        id: String,
        /// Keeps playing from this playlist after the track.
        playlist: Option<String>,
    },
    PlayQueueItem(usize),
    /// Asks for the lyrics of the song with this ID.
    Lyrics(String),
    /// Turns [`EngineMessage::Levels`] on or off for this connection.
    Meter(bool),
    /// Opens the browser window on Google's sign-in page.
    SignIn,
    SignOut,
    /// Opens the browser window on YouTube Music itself.
    ShowWindow,
    Quit,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Done,
    Status {
        session: Session,
        player: Player,
    },
    Queue(Queue),
    Tracks {
        #[serde(deserialize_with = "clean")]
        title: String,
        tracks: Vec<Track>,
    },
    Playlists(Vec<Playlist>),
    Lyrics(Lyrics),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    pub command: Command,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub id: u64,
    pub result: Result<Reply, String>,
}

/// What the engine sends to the terminal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineMessage {
    /// Always the first message on a new connection.
    Hello {
        version: u32,
        /// The engine's own release, such as `0.1.0`.
        app: String,
    },
    Response(Response),
    Session(Session),
    Player(Player),
    Queue(Queue),
    /// How loud each band of the music is right now, from bass to treble, 0 to 100.
    Levels(Vec<u8>),
}

/// What the page module sends to the engine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageMessage {
    Ready { signed_in: bool, premium: bool },
    Response(Response),
    Player(Player),
    Queue(Queue),
    Levels(Vec<u8>),
}

pub fn encode<T: Serialize>(message: &T) -> String {
    serde_json::to_string(message).expect("protocol messages always serialize")
}

pub fn decode<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_str(text).map_err(|error| error.to_string())
}

/// Page text ends up in a terminal, where control characters are instructions.
/// This drops them, so that a song title cannot move the cursor or worse.
pub fn clean_text(text: &str) -> String {
    let printable = text.chars().map(|c| if c.is_control() { ' ' } else { c });
    let visible: String = printable.filter(|c| !is_invisible(*c)).collect();
    visible.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Zero-width and text-direction characters, which break column alignment.
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

fn clean<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    String::deserialize(deserializer).map(|text| clean_text(&text))
}

fn clean_all<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    let texts = Vec::<String>::deserialize(deserializer)?;
    Ok(texts.iter().map(|text| clean_text(text)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_a_round_trip_on_one_line() {
        let message = EngineMessage::Response(Response {
            id: 7,
            result: Ok(Reply::Tracks {
                title: "Queue".into(),
                tracks: vec![Track { id: "abc".into(), title: "Song".into(), ..Track::default() }],
            }),
        });
        let text = encode(&message);
        assert!(!text.contains('\n'));
        assert_eq!(decode::<EngineMessage>(&text), Ok(message));
    }

    #[test]
    fn terminal_escapes_in_titles_are_removed() {
        let text =
            r#"{"id":"x","title":"\u001b[2J\u001b]0;owned\u0007Song\u202e","artist":"A\tB","album":"","length":""}"#;
        let track: Track = decode(text).unwrap();
        assert_eq!(track.title, "[2J ]0;owned Song");
        assert_eq!(track.artist, "A B");
    }

    #[test]
    fn page_headings_lose_their_line_breaks() {
        let reply = decode(r#"{"tracks":{"title":"\n  Road trip\n","tracks":[]}}"#);
        assert_eq!(reply, Ok(Reply::Tracks { title: "Road trip".into(), tracks: vec![] }));
    }

    #[test]
    fn unknown_messages_are_errors() {
        assert!(decode::<PageMessage>(r#"{"surprise":1}"#).is_err());
    }
}
