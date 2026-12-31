//! Talks to YouTube Music's servers, the way its own web page and apps do.

mod changes;

use crate::{
    answer,
    codes::{self, Codes, Shelf},
    mp4,
    parse::{self, Listing, Member, Visitor},
    parts::{self, Format, Part},
    session::{self, Cookies},
};
use aws_lc_rs::rand;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fmt,
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use ureq::{Body, RequestBuilder, http::Response};
use ytmcli_protocol::{Lyrics, Playlist, Reply, SAFARI, Session, Track};

const MUSIC: &str = "https://music.youtube.com";
const PLAYER: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
/// Limits search results to songs. This is what the page's "Songs" filter sends.
const SONGS_ONLY: &str = "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D";
/// Asks for a radio that starts with a certain song.
const RADIO: &str = "wAEB";
/// The page with the user's playlists.
const LIBRARY: &str = "FEmusic_liked_playlists";
/// How many bytes a connection keeps ready for reading and for writing. The heads
/// of messages have to fit in, and those with cookies are long.
const BUFFERS: (usize, usize) = (64 << 10, 32 << 10);
/// How many songs of earlier lists are remembered.
const KNOWN: usize = 2_000;
/// How many times a long list is continued, by about 100 songs each.
const PAGES: usize = 10;
/// How long to be content with the usual sound after the better one has failed.
const REST: Duration = Duration::from_secs(10 * 60);
/// What the name of a play is made of.
const LETTERS: &[u8; 64] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_";

/// Why there is no answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    /// The servers can't be reached.
    Offline,
    /// They answered, but with a no.
    Refused(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Offline => formatter.write_str("YouTube Music can't be reached. Check your connection."),
            Self::Refused(reason) => formatter.write_str(reason),
        }
    }
}

fn refused(reason: &str) -> Failure {
    Failure::Refused(reason.into())
}

/// A song's sound, ready to be loaded part by part.
#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    pub parts: Vec<Part>,
    /// The format of the sound, unless every part says so itself.
    pub format: Option<Format>,
    pub gain: f32,
    pub track: Track,
}

/// Where to start a queue.
#[derive(Clone, Debug, PartialEq)]
pub enum Start {
    /// With this song, followed by similar ones.
    Song(String),
    Playlist {
        id: String,
        song: Option<String>,
    },
}

pub struct YouTube {
    agent: ureq::Agent,
    session: Mutex<session::Session>,
    visitor: Mutex<Option<Visitor>>,
    /// When the visit began, in seconds since 1970.
    visited_at: AtomicU64,
    is_online: AtomicBool,
    /// What terminals should hear while the servers can be reached.
    state: Mutex<Session>,
    /// Hears about the session after every request.
    report: Box<dyn Fn(Session) + Send + Sync>,
    /// The songs of earlier lists, so that one of them can be shown at once.
    known: Mutex<HashMap<String, Track>>,
    /// YouTube's web player with its ID, once it was needed.
    player: Mutex<Option<(String, codes::Player)>>,
    shelf: Shelf,
    /// When the better sound has failed.
    failed_at: Mutex<Option<Instant>>,
}

impl YouTube {
    pub fn new(session: session::Session, shelf: Shelf, report: impl Fn(Session) + Send + Sync + 'static) -> Self {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let agent = ureq::Agent::config_builder()
            .https_only(true)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(20)))
            .user_agent(SAFARI)
            .input_buffer_size(BUFFERS.0)
            .output_buffer_size(BUFFERS.1)
            .build();
        Self {
            agent: agent.into(),
            session: Mutex::new(session),
            visitor: Mutex::new(None),
            visited_at: AtomicU64::new(0),
            is_online: AtomicBool::new(false),
            state: Mutex::new(Session::Loading),
            report: Box::new(report),
            known: Mutex::default(),
            player: Mutex::default(),
            shelf,
            failed_at: Mutex::default(),
        }
    }

    pub fn is_online(&self) -> bool {
        self.is_online.load(Ordering::Relaxed)
    }

    /// Checks the connection, and starts a visit unless one has begun.
    pub fn connect(&self) -> Result<(), Failure> {
        if self.is_online() { self.visitor().map(drop) } else { self.visit(&mut lock(&self.visitor)).map(drop) }
    }

    // ---- Requests ----

    fn tell(&self) {
        (self.report)(if self.is_online() { *lock(&self.state) } else { Session::Offline });
    }

    /// Turns the outcome of a request into this module's own words.
    fn outcome<T>(&self, result: Result<T, ureq::Error>) -> Result<T, Failure> {
        let result = result.map_err(|error| match error {
            ureq::Error::StatusCode(code) => Failure::Refused(format!("YouTube Music refused this (error {code})")),
            ureq::Error::Json(_) => refused("YouTube Music gave an answer that ytmcli does not understand"),
            ureq::Error::TooManyRedirects => refused("YouTube Music wants to show another page first"),
            _ => Failure::Offline,
        });
        self.is_online.store(!matches!(result, Err(Failure::Offline)), Ordering::Relaxed);
        self.tell();
        result
    }

    fn get(&self, address: &str) -> Result<Vec<u8>, Failure> {
        self.outcome(self.agent.get(address).call().and_then(|mut answer| answer.body_mut().read_to_vec()))
    }

    fn get_text(&self, address: &str) -> Result<String, Failure> {
        self.get(address).map(|text| String::from_utf8_lossy(&text).into_owned())
    }

    // ---- Who is asking ----

    fn visit(&self, visitor: &mut Option<Visitor>) -> Result<Visitor, Failure> {
        let cookies = lock(&self.session).cookies().cloned();
        let new = match cookies {
            Some(cookies) => {
                let (new, renewed) = self.visit_as(&cookies)?;
                self.renew(&renewed);
                new
            }
            None => {
                let answer = self.get_text(&format!("{MUSIC}/sw.js_data"))?;
                parse::visitor(&answer).ok_or_else(|| refused("YouTube Music did not let ytmcli in"))?
            }
        };
        self.settle(visitor, new.clone());
        Ok(new)
    }

    /// Looks at the page with someone's cookies. Returns those that are new, too.
    fn visit_as(&self, cookies: &Cookies) -> Result<(Visitor, Vec<String>), Failure> {
        let request = self.agent.get(format!("{MUSIC}/")).header("Cookie", cookies.header());
        // Nobody else gets to see the cookies.
        let request = request.config().max_redirects(0).build();
        let (page, renewed) = self.outcome(request.call().and_then(|mut answer| {
            let renewed = set_cookies(&answer);
            Ok((answer.body_mut().read_to_string()?, renewed))
        }))?;
        let visitor = parse::home(&page).ok_or_else(|| refused("YouTube Music did not let ytmcli in"))?;
        Ok((visitor, renewed))
    }

    fn settle(&self, visitor: &mut Option<Visitor>, new: Visitor) {
        *lock(&self.state) = match &new.member {
            Some(member) => Session::SignedIn { premium: member.is_premium },
            None => Session::SignedOut,
        };
        *visitor = Some(new);
        self.visited_at.store(session::now(), Ordering::Relaxed);
        self.tell();
    }

    fn renew(&self, set_cookies: &[String]) {
        lock(&self.session).update(set_cookies.iter().map(String::as_str));
    }

    /// Uses these cookies from now on, if someone is signed in with them.
    pub fn sign_in(&self, cookies: Cookies) -> Result<(), Failure> {
        let mut visitor = lock(&self.visitor);
        let (new, renewed) = self.visit_as(&cookies)?;
        if new.member.is_none() {
            return Err(refused("Google does not know this sign-in, or has ended it. Sign in again"));
        }
        lock(&self.session).replace(cookies);
        self.renew(&renewed);
        *lock(&self.failed_at) = None;
        self.settle(&mut visitor, new);
        Ok(())
    }

    fn visitor(&self) -> Result<Visitor, Failure> {
        let mut visitor = lock(&self.visitor);
        match &*visitor {
            Some(visitor) => Ok(visitor.clone()),
            None => self.visit(&mut visitor),
        }
    }

    /// Adds the proof that this comes from the user.
    fn sign<B>(&self, request: RequestBuilder<B>, member: &Member) -> RequestBuilder<B> {
        let mut session = lock(&self.session);
        let Some(cookies) = session.cookies() else { return request };
        let mut request = request
            .header("Cookie", cookies.header())
            .header("Authorization", cookies.authorization(MUSIC, &member.user, session::now()))
            .header("X-Origin", MUSIC)
            .header("X-Goog-AuthUser", &member.account);
        if !member.channel.is_empty() {
            request = request.header("X-Goog-PageId", &member.channel);
        }
        request.config().max_redirects(0).build()
    }

    /// Asks the servers that the web page uses.
    fn ask(&self, what: &str, question: Value) -> Result<Value, Failure> {
        self.ask_once(what, question.clone()).or_else(|failure| {
            if failure == Failure::Offline {
                return Err(failure);
            }
            // The visit may have expired.
            *lock(&self.visitor) = None;
            self.ask_once(what, question)
        })
    }

    fn ask_once(&self, what: &str, mut question: Value) -> Result<Value, Failure> {
        let visitor = self.visitor()?;
        let client = json!({
            "clientName": "WEB_REMIX", "clientVersion": visitor.version, "hl": "en", "visitorData": visitor.id,
        });
        question["context"] = json!({ "client": client });
        let mut request = self.agent.post(format!("{MUSIC}/youtubei/v1/{what}?prettyPrint=false"));
        request = request.header("Origin", MUSIC).header("X-Goog-Visitor-Id", &visitor.id);
        if let Some(member) = &visitor.member {
            request = self.sign(request, member);
        }
        let (answer, renewed) = self.outcome(request.send_json(question).and_then(|mut answer| {
            let renewed = set_cookies(&answer);
            Ok((answer::read(answer.body_mut(), what)?, renewed))
        }))?;
        if visitor.member.is_some() {
            self.renew(&renewed);
        }
        Ok(answer)
    }

    // ---- What there is to ask ----

    fn remember(&self, songs: &mut [Track]) {
        let mut known = lock(&self.known);
        if known.len() > KNOWN {
            known.clear();
        }
        for song in songs {
            // Not every list says what the user likes.
            let before = known.get(&song.id).and_then(|song| song.liked);
            song.liked = song.liked.or(before);
            known.insert(song.id.clone(), song.clone());
        }
    }

    pub fn search(&self, words: &str) -> Result<Vec<Track>, Failure> {
        let mut songs = parse::search(&self.ask("search", json!({ "query": words, "params": SONGS_ONLY }))?);
        if songs.is_empty() {
            return Err(refused("no songs found"));
        }
        self.remember(&mut songs);
        Ok(songs)
    }

    pub fn playlist(&self, id: &str) -> Result<Reply, Failure> {
        let answer = self.ask("browse", json!({ "browseId": format!("VL{id}") }))?;
        let mut shelf = parse::playlist(&answer).ok_or_else(|| refused("YouTube Music showed nothing here"))?;
        for _ in 0..PAGES {
            let Some(more) = shelf.more.take() else { break };
            let answer = self.ask("browse", json!({ "continuation": more }))?;
            let (songs, more) = parse::more_playlist(&answer, shelf.visibility.is_some());
            shelf.songs.extend(songs);
            shelf.more = more;
        }
        self.remember(&mut shelf.songs);
        Ok(Reply::Playlist { title: shelf.title, visibility: shelf.visibility, tracks: shelf.songs })
    }

    /// The user's own playlists, and those that they have saved.
    pub fn playlists(&self) -> Result<Vec<Playlist>, Failure> {
        if self.visitor()?.member.is_none() {
            return Err(refused("sign in to see your playlists"));
        }
        let (mut playlists, mut more) = parse::playlists(&self.ask("browse", json!({ "browseId": LIBRARY }))?);
        for _ in 0..PAGES {
            let Some(next) = more else { break };
            let rest = parse::playlists(&self.ask("browse", json!({ "continuation": next }))?);
            playlists.extend(rest.0);
            more = rest.1;
        }
        Ok(playlists)
    }

    pub fn lyrics(&self, id: &str) -> Result<Lyrics, Failure> {
        let none = || refused("YouTube Music has no lyrics for this song");
        let song = self.ask("next", json!({ "videoId": id }))?;
        let page = parse::lyrics_page(&song).ok_or_else(none)?;
        parse::lyrics(&self.ask("browse", json!({ "browseId": page }))?).ok_or_else(none)
    }

    // ---- Sound ----

    /// Asks for a song like the app for Apple's headset does: that one gets all
    /// songs in short parts. The account has nothing to do with it.
    fn usual_stream(&self, id: &str, visitor: &Visitor) -> Result<Stream, Failure> {
        let client = json!({
            "clientName": "VISIONOS", "clientVersion": "1.02", "deviceMake": "Apple",
            "deviceModel": "RealityDevice17,1", "osName": "visionOS", "osVersion": "26.5.23O471",
            "hl": "en", "visitorData": visitor.id,
        });
        let question = json!({
            "context": { "client": client }, "videoId": id, "contentCheckOk": true, "racyCheckOk": true,
        });
        let request = self.agent.post(PLAYER).header("X-YouTube-Client-Name", "101");
        let request = request.header("X-YouTube-Client-Version", "1.02").header("X-Goog-Visitor-Id", &visitor.id);
        let answer = request.send_json(question).and_then(|mut answer| answer::read(answer.body_mut(), "player"));
        let answer = self.outcome(answer)?;
        let playable = parse::playable(&answer).map_err(Failure::Refused)?;
        let unknown = || refused("YouTube Music offers this song in no format that ytmcli can play");
        let formats = self.get_text(parse::manifest(&answer).ok_or_else(unknown)?)?;
        let list = self.get_text(parts::sound_list(&formats).ok_or_else(unknown)?)?;
        let parts = parts::parts(&list).ok_or_else(unknown)?;
        Ok(Stream { parts, format: None, gain: playable.gain, track: playable.track })
    }

    /// Asks for a song like the web page does, which gets the better sound that
    /// Premium accounts pay for. `path` is where YouTube's web player is.
    fn better_stream(&self, id: &str, path: &str) -> Result<(Stream, parse::Sound), Failure> {
        let mut player = lock(&self.player);
        let player = self.web_player(&mut player, path)?;
        let answer = self.ask("player", watch(id, player.stamp))?;
        let playable = parse::playable(&answer).map_err(Failure::Refused)?;
        let mut sound = parse::sound(&answer).ok_or_else(|| refused("there is no AAC sound"))?;
        let codes = player.solve(&sound.codes).map_err(|error| refused(&format!("{error:#}")))?;
        self.shelf.keep(player_id(path), player);
        sound.address = sound.address(&codes);
        sound.codes = Codes::default();
        let index = self.get(&format!("{}&range={}-{}", sound.address, sound.index.0, sound.index.1))?;
        let parts = mp4::parts(&index, &sound.address, sound.index.1 + 1).ok_or_else(|| refused("its index is odd"))?;
        Ok((Stream { parts, format: Some(sound.format), gain: playable.gain, track: playable.track }, sound))
    }

    fn web_player<'a>(
        &self,
        player: &'a mut Option<(String, codes::Player)>,
        path: &str,
    ) -> Result<&'a mut codes::Player, Failure> {
        let id = player_id(path);
        if player.as_ref().is_none_or(|(old, player)| old != id || player.is_lost()) {
            let new = match self.shelf.load(id) {
                Some(player) => player,
                None if path.starts_with("/s/player/") => {
                    let code = self.get_text(&format!("{MUSIC}{path}"))?;
                    codes::Player::new(&code).ok_or_else(|| refused("YouTube's web player is odd"))?
                }
                None => return Err(refused("YouTube's web player is missing")),
            };
            *player = Some((id.into(), new));
        }
        player.as_mut().map(|(_, player)| player).ok_or(Failure::Offline)
    }

    fn premium_stream(&self, id: &str, member: &Member) -> Result<Stream, Failure> {
        let (stream, sound) = self.better_stream(id, &member.player)?;
        // Without Premium, the servers refuse everything after the first minute.
        self.get(&format!("{}&range={}-{}", sound.address, sound.size - 1, sound.size - 1))?;
        eprintln!("{id}: {} kbit/s", sound.bitrate / 1000);
        Ok(stream)
    }

    /// Reports a play like the web page does. Without an account, nobody hears of it.
    fn count(&self, id: &str) -> Result<(), Failure> {
        let visitor = self.visitor()?;
        let Some(member) = &visitor.member else { return Ok(()) };
        // Nobody will play this answer, so any player of these days will do.
        let answer = self.ask("player", watch(id, session::now() / (24 * 60 * 60)))?;
        let address = parse::history(&answer).ok_or_else(|| refused("YouTube Music does not say how"))?;
        let mut play = [0; 16];
        rand::fill(&mut play).map_err(|_| refused("there are no random numbers"))?;
        let play: String = play.iter().map(|byte| char::from(LETTERS[usize::from(byte % 64)])).collect();
        let request = self.agent.get(format!("{address}&ver=2&c=WEB_REMIX&cpn={play}"));
        let request = self.sign(request.header("X-Goog-Visitor-Id", &visitor.id), member);
        self.outcome(request.call()).map(drop)
    }
}

/// What the web page asks before it plays a song. `stamp` says how old its player is.
fn watch(id: &str, stamp: u64) -> Value {
    let player = json!({ "html5Preference": "HTML5_PREF_WANTS", "signatureTimestamp": stamp });
    let context = json!({ "contentPlaybackContext": player });
    json!({ "videoId": id, "contentCheckOk": true, "racyCheckOk": true, "playbackContext": context })
}

/// The part of the web player's address that changes with every version.
fn player_id(path: &str) -> &str {
    path.split('/').nth(3).unwrap_or_default()
}

fn set_cookies(answer: &Response<Body>) -> Vec<String> {
    answer.headers().get_all("set-cookie").iter().filter_map(|cookie| Some(cookie.to_str().ok()?.into())).collect()
}

/// What the player needs from YouTube Music. Tests have their own.
pub trait Library: Send + Sync {
    /// What is known about a song from an earlier list.
    fn known(&self, id: &str) -> Option<Track>;
    fn queue(&self, start: &Start) -> Result<Listing, Failure>;
    /// The next songs of a queue.
    fn more(&self, more: &str) -> Result<Listing, Failure>;
    fn stream(&self, id: &str) -> Result<Stream, Failure>;
    /// Puts a song that was played into the user's history.
    fn played(&self, id: &str);
    fn part(&self, address: &str) -> Result<Vec<u8>, Failure>;
}

impl Library for YouTube {
    fn known(&self, id: &str) -> Option<Track> {
        lock(&self.known).get(id).cloned()
    }

    fn queue(&self, start: &Start) -> Result<Listing, Failure> {
        let mut question = match start {
            Start::Song(id) => json!({ "videoId": id, "playlistId": format!("RDAMVM{id}"), "params": RADIO }),
            Start::Playlist { id, song: None } => json!({ "playlistId": id }),
            Start::Playlist { id, song: Some(song) } => json!({ "playlistId": id, "videoId": song }),
        };
        question["isAudioOnly"] = true.into();
        let nothing = || refused("YouTube Music did not start this. It may need Premium or a sign-in.");
        let mut listing = parse::listing(&self.ask("next", question)?).ok_or_else(nothing)?;
        self.remember(&mut listing.songs);
        Ok(listing)
    }

    fn more(&self, more: &str) -> Result<Listing, Failure> {
        // An answer without songs is the end of the queue.
        let mut listing = parse::listing(&self.ask("next", json!({ "continuation": more }))?).unwrap_or_default();
        self.remember(&mut listing.songs);
        Ok(listing)
    }

    fn stream(&self, id: &str) -> Result<Stream, Failure> {
        let visitor = self.visitor()?;
        let is_resting = lock(&self.failed_at).is_some_and(|failed_at| failed_at.elapsed() < REST);
        if let Some(member) = visitor.member.as_ref().filter(|member| member.is_premium && !is_resting) {
            match self.premium_stream(id, member) {
                Err(Failure::Refused(reason)) => {
                    let stream = self.usual_stream(id, &visitor)?;
                    eprintln!("{id}: no Premium sound, because {reason}");
                    *lock(&self.failed_at) = Some(Instant::now());
                    return Ok(stream);
                }
                result => return result,
            }
        }
        self.usual_stream(id, &visitor)
    }

    fn played(&self, id: &str) {
        if let Err(failure) = self.count(id) {
            eprintln!("{id}: not in the history, because {failure}");
        }
    }

    fn part(&self, address: &str) -> Result<Vec<u8>, Failure> {
        self.get(address)
    }
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Asks the real servers, without an account: `cargo test -p ytmcli-engine -- --ignored`.
/// When these fail, YouTube has changed something. GitHub runs them every day, and
/// their names tell people what does not work at the moment.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::{parts::frames, session::Session, vault::Vault};
    use std::path::PathBuf;
    use ytmcli_protocol::{Change, Visibility};

    const SONG: &str = "AqMUhN5KdPQ";
    /// One of YouTube Music's own, with more songs than fit on a page.
    const PLAYLIST: &str = "RDCLAK5uy_nZiG9ehz_MQoWQxY5yElsLHCcG0tv9PRg";

    /// Someone who has never been here, and leaves nothing behind.
    struct Guest(YouTube, PathBuf);

    impl Guest {
        fn new(name: &str) -> Self {
            let home = std::env::temp_dir().join(format!("ytmcli-{name}-{}", std::process::id()));
            let session = Session::new(Vault::new(home.join("session"), None));
            Self(YouTube::new(session, Shelf(home.clone()), |_| {}), home)
        }

        /// Pretends to be signed in, which is enough to see where the web player is.
        fn member(&self) -> Member {
            let page = self.0.get_text(&format!("{MUSIC}/")).unwrap();
            let page = page.replace("\"LOGGED_IN\":false", "\"LOGGED_IN\":true");
            parse::home(&page).unwrap().member.unwrap()
        }
    }

    impl Drop for Guest {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.1);
        }
    }

    /// Loads a part and checks that it holds as much sound as it should.
    fn check(youtube: &YouTube, stream: &Stream, at: usize) {
        let part = &stream.parts[at];
        let frames = frames(&youtube.part(&part.address).unwrap(), stream.format);
        let length: f64 = frames.iter().map(|frame| parts::FRAME as f64 / f64::from(frame.format.rate)).sum();
        assert!((length - part.length).abs() < 0.05, "{length} instead of {}", part.length);
    }

    #[test]
    #[ignore = "needs the internet"]
    fn searching() {
        let Guest(youtube, _) = &Guest::new("search");
        let songs = youtube.search("daft punk get lucky").unwrap();
        let song = songs.iter().find(|song| song.title.starts_with("Get Lucky")).unwrap();
        assert!(song.artist.contains("Daft Punk") && !song.id.is_empty() && !song.length.is_empty(), "{song:?}");
    }

    #[test]
    #[ignore = "needs the internet"]
    fn similar_songs() {
        let Guest(youtube, _) = &Guest::new("queue");
        let queue = youtube.queue(&Start::Song(SONG.into())).unwrap();
        assert!(queue.songs.len() > 10 && queue.songs[0].id == SONG);
        let more = youtube.more(&queue.more.unwrap()).unwrap();
        assert!(!more.songs.is_empty());
    }

    #[test]
    #[ignore = "needs the internet"]
    fn lyrics_without_timing() {
        let Guest(youtube, _) = &Guest::new("lyrics");
        let song = &youtube.search("daft punk get lucky").unwrap()[0];
        let lyrics = youtube.lyrics(&song.id).unwrap();
        assert!(lyrics.lines.len() > 10, "{lyrics:?}");
    }

    #[test]
    #[ignore = "needs the internet"]
    fn opening_playlists() {
        let Guest(youtube, _) = &Guest::new("playlist");
        let Reply::Playlist { title, visibility, tracks } = youtube.playlist(PLAYLIST).unwrap() else { panic!() };
        assert!(!title.is_empty() && visibility.is_none());
        assert!(tracks.len() > 100, "only {} songs", tracks.len());
        assert!(tracks.iter().all(|song| !song.id.is_empty() && song.entry.is_empty()));
    }

    /// Nobody can change anything without an account. The servers say so if they
    /// understand what ytmcli wants, and something else if not.
    #[test]
    #[ignore = "needs the internet"]
    fn changing_playlists_and_likes() {
        let guest = Guest::new("changes");
        let (youtube, member) = (&guest.0, guest.member());
        let visitor = Visitor { member: Some(member), ..youtube.visitor().unwrap() };
        let (playlist, song, entry) = (|| "PL".to_owned(), || SONG.to_owned(), || "0123456789ABCDEF".to_owned());
        let changes = [
            Change::Like { song: song(), on: true },
            Change::Like { song: song(), on: false },
            Change::Add { playlist: playlist(), song: song() },
            Change::Remove { playlist: playlist(), song: song(), entry: entry() },
            Change::PutBack { playlist: playlist(), song: song(), before: None },
            Change::Move { playlist: playlist(), entry: entry(), before: None },
            Change::Create { title: "Test".into(), song: Some(song()) },
            Change::Rename { playlist: playlist(), title: "Test".into() },
            Change::ShowTo { playlist: playlist(), visibility: Visibility::Unlisted },
            Change::Delete { playlist: playlist() },
        ];
        let is_clear = |answer: &Failure| matches!(answer, Failure::Refused(reason) if reason.contains("error 401"));
        for change in changes {
            *lock(&youtube.visitor) = Some(visitor.clone());
            let answer = youtube.change(&change).unwrap_err();
            assert!(is_clear(&answer), "{change:?}: {answer}");
        }
        let answer = youtube.ask_once("playlist/get_add_to_playlist", json!({ "videoIds": [SONG] })).unwrap_err();
        assert!(is_clear(&answer), "where a song can go: {answer}");
    }

    /// YouTube takes data centers for robots when they ask for a song. So GitHub leaves
    /// these out, and they only mean something on a computer at home.
    mod at_home {
        use super::*;

        #[test]
        #[ignore = "needs the internet"]
        fn playing_songs() {
            let Guest(youtube, _) = &Guest::new("songs");
            let stream = youtube.stream(SONG).unwrap();
            assert_eq!((stream.format, stream.track.title.as_str()), (None, "Love Again"));
            check(youtube, &stream, 0);
            check(youtube, &stream, stream.parts.len() - 1);
        }

        #[test]
        #[ignore = "needs the internet"]
        fn the_better_sound_of_premium() {
            let guest = Guest::new("codes");
            let (youtube, member) = (&guest.0, guest.member());
            for _ in 0..2 {
                let started = Instant::now();
                let (stream, sound) = youtube.better_stream(SONG, &member.player).unwrap();
                println!("{:.1} s for {} kbit/s", started.elapsed().as_secs_f64(), sound.bitrate / 1000);
                check(youtube, &stream, 0);
                check(youtube, &stream, 2);
            }
            // This is where the servers stop without Premium.
            assert!(youtube.premium_stream(SONG, &member).is_err());
        }

        #[test]
        #[ignore = "needs the internet"]
        fn the_history() {
            let Guest(youtube, _) = &Guest::new("history");
            let answer = youtube.ask("player", watch(SONG, session::now() / (24 * 60 * 60))).unwrap();
            parse::playable(&answer).unwrap();
            assert!(parse::history(&answer).is_some());
        }
    }
}
