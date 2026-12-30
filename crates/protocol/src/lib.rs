//! Messages between ytmcli in a terminal and its engine, which plays the music.
//!
//! They go through a socket. Every message is one line of JSON.

use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};

pub mod paths;
pub mod system;

/// Raised whenever a message changes shape, so that a running engine from an
/// older build is replaced instead of misunderstood.
pub const VERSION: u32 = 5;

/// What the engine calls itself on the internet, and its sign-in window as well:
/// Google would distrust a session that changes its browser.
pub const SAFARI: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) \
                          Version/26.0 Safari/605.1.15";

/// Google's sign-in page, which goes on to YouTube Music afterwards.
pub const SIGN_IN: &str = "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26next%3Dhttps%253A%252F%252Fmusic.youtube.com%252F";

/// How the sign-in window ends when the system blocks the sandbox around web pages.
pub const NO_SANDBOX: i32 = 126;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// YouTube video ID.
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
    /// The address of its picture.
    #[serde(default, deserialize_with = "clean", skip_serializing_if = "String::is_empty")]
    pub cover: String,
    /// Whether the user likes it. `None` until YouTube Music has said so.
    #[serde(default)]
    pub liked: Option<bool>,
    /// Which entry of the user's own playlist this is. Empty in every other list.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub entry: String,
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

/// Where a song can go.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub playlist: Playlist,
    /// Whether the song is in there already.
    pub has_song: bool,
}

/// Who can see a playlist.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    #[default]
    Private,
    /// Everyone who has its link.
    Unlisted,
    Public,
}

/// What the user can change in their account.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Like {
        song: String,
        on: bool,
    },
    Add {
        playlist: String,
        song: String,
    },
    Remove {
        playlist: String,
        song: String,
        entry: String,
    },
    /// Undoes [`Change::Remove`]. Without `before`, the song goes to the end.
    PutBack {
        playlist: String,
        song: String,
        /// The entry that follows.
        before: Option<String>,
    },
    Move {
        playlist: String,
        entry: String,
        /// The entry that follows. Without one, it goes to the end.
        before: Option<String>,
    },
    /// Makes a playlist that only the user can see.
    Create {
        title: String,
        song: Option<String>,
    },
    Rename {
        playlist: String,
        title: String,
    },
    ShowTo {
        playlist: String,
        visibility: Visibility,
    },
    Delete {
        playlist: String,
    },
    /// Takes someone else's playlist out of the user's library.
    Leave {
        playlist: String,
    },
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
    /// `None` until a song has been chosen.
    pub shuffle: Option<bool>,
    /// `None` until a song has been chosen.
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
    /// The engine is still connecting to YouTube Music.
    #[default]
    Loading,
    SignedOut,
    SignedIn {
        /// The account has YouTube Music Premium.
        premium: bool,
    },
    /// The sign-in window is open and waiting for the user.
    WindowOpen,
    /// YouTube Music can't be reached.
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
    /// Asks which playlists the song with this ID can go into.
    Choices(String),
    Change(Change),
    /// Turns [`EngineMessage::Levels`] on or off for this connection.
    Meter(bool),
    /// Opens Google's sign-in page, in a browser that is on this computer.
    SignIn {
        /// Without a browser for that, this is what happens anyway.
        in_own_window: bool,
    },
    /// Signs in with the cookies of a browser where the user already is.
    SignInWith(String),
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
    Playlist {
        #[serde(deserialize_with = "clean")]
        title: String,
        /// `None` unless the playlist is the user's own.
        visibility: Option<Visibility>,
        tracks: Vec<Track>,
    },
    Choices(Vec<Choice>),
    /// The ID of a new playlist, or of a new entry in one.
    Created(String),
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

pub fn encode<T: Serialize>(message: &T) -> String {
    serde_json::to_string(message).expect("protocol messages always serialize")
}

pub fn decode<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_str(text).map_err(|error| error.to_string())
}

/// Text from the internet ends up in a terminal, where control characters are instructions.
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
    fn headings_lose_their_line_breaks() {
        let reply = decode(r#"{"tracks":{"title":"\n  Road trip\n","tracks":[]}}"#);
        assert_eq!(reply, Ok(Reply::Tracks { title: "Road trip".into(), tracks: vec![] }));
    }

    #[test]
    fn unknown_messages_are_errors() {
        assert!(decode::<EngineMessage>(r#"{"surprise":1}"#).is_err());
    }
}
