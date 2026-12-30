//! What the full-screen player knows and how it reacts. Nothing here touches
//! the terminal, the engine or the internet, so all of it can be tested directly.

mod playlists;

use crate::{
    covers::{Cover, Covers},
    images::{Picture, Way},
    input::Input,
    keychain,
    language::{self, Languages, say},
    lyrics::{self, Song, Words},
    motion::{Medium, Motion},
    settings::{Settings, Updates},
    songbook::{Search, Songbook},
    theme::{Theme, Themes},
    web,
};
use playlists::{Desk, Undo, Wish};
use ratatui::{
    crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind},
    layout::{Position, Rect},
};
use std::{
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};
use ytmcli_protocol::{
    Command, EngineMessage, Player, Playlist, Queue, Reply, Response, Session, Track, Visibility, clean_text,
};

const SEEK_STEP: f64 = 10.0;
const VOLUME_STEP: i16 = 5;
const DOUBLE_CLICK: Duration = Duration::from_millis(500);
const NOTICE_TIME: Duration = Duration::from_secs(6);
/// The engine reports the position twice per second. Without news for this
/// long, the music has stalled.
const STALLED: Duration = Duration::from_secs(2);
/// Loading takes a few seconds, unless macOS waits for the user.
const SLOW_LOAD: Duration = Duration::from_secs(6);
/// How long the opening plays, and how long it takes to make room for the player.
const OPENING: Duration = Duration::from_millis(2900);
const CLOSING: Duration = Duration::from_millis(1000);
/// The same for those who are in a hurry.
const SKIPPING: Duration = Duration::from_millis(500);
/// For how long a mouse that doesn't move still points at something.
const MOUSE_REST: Duration = Duration::from_secs(15);
/// How often a theme or a language that someone is working on is read again.
const FILE_CHECK: Duration = Duration::from_millis(900);
const UPDATE_CHECK: Duration = Duration::from_secs(12 * 60 * 60);
/// How long "Later" lasts, in seconds.
const LATER: u64 = 24 * 60 * 60;
/// Nobody should hit a button of a dialog that appears while they type.
const CALM: Duration = Duration::from_secs(2);
const DIALOG_GUARD: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Search,
    Queue,
    Playlists,
    Lyrics,
}

impl Tab {
    pub const ALL: [Self; 4] = [Self::Search, Self::Queue, Self::Playlists, Self::Lyrics];

    fn step(self, by: usize) -> Self {
        let at = Self::ALL.iter().position(|tab| *tab == self).unwrap_or_default();
        Self::ALL[(at + by) % Self::ALL.len()]
    }
}

/// Everything the user can do, whether by key or by mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Toggle,
    Next,
    Previous,
    SeekBy(f64),
    SeekTo(f64),
    VolumeBy(i16),
    SetVolume(u8),
    Shuffle,
    Repeat,
    Show(Tab),
    EditSearch,
    Select(usize),
    Move(isize),
    Scroll(isize),
    Activate,
    PlayAll,
    Back,
    /// Likes the selected song or the one that is playing, or takes that back.
    Like {
        playing: bool,
    },
    /// Asks which playlist this song goes into.
    AddToPlaylist {
        playing: bool,
    },
    /// Chooses the playlist with this number.
    PutInto(usize),
    NewPlaylist,
    /// Shows what can be changed about a playlist.
    EditPlaylist,
    Rename,
    SaveName,
    ShowTo(Visibility),
    /// Takes a song out of a playlist, or a playlist out of the library.
    TakeOut,
    AskDelete,
    Delete,
    MoveSong(isize),
    /// Undoes the last [`Action::TakeOut`] of a song.
    PutBack,
    SignIn,
    /// Asks where the sign-in is kept.
    AskKeychain,
    KeepSignIn {
        in_keychain: bool,
    },
    /// Asks before signing out.
    AskSignOut,
    SignOut,
    /// Shows a page in the user's own browser.
    ShowPage(&'static str),
    Help,
    Settings,
    NextUpdates,
    /// Whether the opening plays from now on.
    Opening,
    /// Whether covers are sharp, where the terminal can do that.
    SharpCovers,
    /// Puts another machine on the deck.
    NextMachine,
    /// Whether the cover stays in front of the machine.
    Cover,
    Themes,
    KeepTheme,
    Languages,
    KeepLanguage,
    /// Shows what there is to know about a new version.
    Update,
    Install,
    Later,
    AlwaysInstall,
    Close,
    /// Stops the music and leaves.
    Quit,
    /// Leaves the music playing.
    Detach,
}

/// Something on the screen that reacts to the mouse.
#[derive(Clone, Copy, Debug)]
pub struct Target {
    pub area: Rect,
    pub kind: TargetKind,
}

#[derive(Clone, Copy, Debug)]
pub enum TargetKind {
    Button(Action),
    Row(usize),
    Progress,
    Volume,
}

/// Something in front of everything else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlay {
    Help,
    SignOut,
    /// Where the sign-in is kept, on macOS. The sign-in may follow right after.
    Keychain {
        sign_in: bool,
    },
    Settings,
    /// Takes the place of the lists. The chosen theme is already in use.
    Themes,
    /// The same for languages.
    Languages,
    Update,
    /// Where to put a song.
    AddTo,
    /// The name of a new playlist, or a new name.
    Name,
    /// What can be changed about a playlist.
    Playlist,
    Delete,
}

/// What is known about a newer version.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Update {
    #[default]
    None,
    Available(String),
    Installing {
        version: String,
        percent: u8,
    },
    /// Ready for the next start.
    Installed(String),
}

/// Work that takes too long to wait for.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    SaveSettings,
    FindLyrics(Song),
    /// Gets the cover with this address.
    FindCover(String),
    CheckForUpdate,
    Install(String),
    /// Replaces the engine by one that knows nothing, not even an account.
    StartOver,
    ShowPage(&'static str),
}

/// What came out of a [`Job`].
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Lyrics {
        song: String,
        /// Every timing that LRCLIB has for it.
        result: Result<Vec<Words>, String>,
    },
    Cover(String, Arc<Cover>),
    Newest(Result<Option<String>, String>),
    Downloaded(u8),
    Installed(Result<String, String>),
    NotSaved(String),
    /// Nothing can show this page.
    NotShown(&'static str),
}

/// A scrollable list with one selected row.
#[derive(Debug, Default)]
pub struct List<T> {
    pub items: Vec<T>,
    pub selected: usize,
    pub offset: usize,
}

impl<T> List<T> {
    fn new(items: Vec<T>) -> Self {
        Self { items, selected: 0, offset: 0 }
    }

    pub fn selection(&self) -> Option<&T> {
        self.items.get(self.selected)
    }

    fn select(&mut self, at: usize) {
        self.selected = at.min(self.items.len().saturating_sub(1));
    }

    /// Moves the visible part just enough to show the selected row.
    fn reveal(&mut self, height: usize) {
        self.offset = self.offset.min(self.selected).max((self.selected + 1).saturating_sub(height));
    }

    fn scroll(&mut self, by: isize, height: usize) {
        let last = self.items.len().saturating_sub(height);
        self.offset = self.offset.saturating_add_signed(by).min(last);
    }
}

pub struct OpenPlaylist {
    pub id: String,
    pub title: String,
    /// `None` unless it is the user's own.
    pub visibility: Option<Visibility>,
    pub tracks: List<Track>,
}

/// What an unanswered request was for.
#[derive(Debug, PartialEq)]
enum Purpose {
    Search,
    Playlists,
    OpenPlaylist(String),
    /// Shows a playlist again after a change.
    Reload(String),
    /// Finds out whose playlist it is, for a dialog about it.
    LookAt(Overlay),
    Choices,
    Change(Box<Wish>),
    Start,
    /// The words of the song with this ID.
    Lyrics(String),
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Quit,
    Detach,
    /// Continues in the version that was just installed.
    Restart,
}

pub struct Notice {
    pub text: String,
    pub is_good: bool,
    since: Instant,
}

struct Opening {
    since: Instant,
    /// When it started to go away, and how long that takes.
    leaving: Option<(Instant, Duration)>,
}

pub struct App {
    pub now: Instant,
    started: Instant,
    opening: Option<Opening>,
    /// The opening lasts at least until then.
    has_engine: bool,
    pub tab: Tab,
    pub session: Session,
    loading_since: Instant,
    is_signing_out: bool,
    /// Whether this version has just taken the place of one with a browser inside,
    /// whose sign-in it can't use.
    pub had_browser: bool,
    /// Opens the sign-in window as soon as YouTube Music has loaded.
    signs_in: bool,
    /// Whether this system has a keychain to choose.
    pub has_keychain: bool,
    pub player: Player,
    player_since: Instant,
    pub current: Option<usize>,

    pub input: Input,
    pub editing: bool,
    /// What the current results were searched for.
    pub searched: Option<String>,
    pub results: List<Track>,
    pub queue: List<Track>,
    pub playlists: Option<List<Playlist>>,
    pub open: Option<OpenPlaylist>,
    pub desk: Desk,
    undo: Option<Undo>,
    /// Entries that YouTube Music still has in another place.
    unsaved: Vec<String>,
    pub songbook: Songbook,

    pub settings: Settings,
    pub themes: Themes,
    pub theme: Rc<Theme>,
    /// The names of the files, while the user chooses one.
    pub theme_list: List<String>,
    pub languages: Languages,
    /// The code of the one that ytmcli speaks.
    language: String,
    /// All codes, while the user chooses one. The first one is empty and stands for
    /// the language of the computer.
    pub language_list: List<String>,
    files_read: Instant,
    pub covers: Covers,
    /// How this terminal shows real pictures, if it can.
    pub images: Option<Way>,
    /// Filled in while drawing.
    pub pictures: Vec<Picture>,
    /// Whether the window is large enough for the machine. Filled in while drawing.
    pub shows_machine: bool,
    pub motion: Motion,
    pub overlay: Option<Overlay>,
    overlay_since: Instant,
    /// The chosen button of the overlay.
    pub focus: usize,

    pub update: Update,
    /// Whether this copy can replace itself.
    pub can_update: bool,
    next_check: Option<Instant>,
    asks_for_update: bool,
    /// The user wants to hear the result even if there is nothing new.
    wants_newest: bool,

    pub mouse: Option<Position>,
    mouse_moved: Instant,
    /// The user has sent the cover away while the mouse points at it.
    hides_cover: bool,
    /// The cover is only there because of the mouse.
    peeks_at_cover: bool,
    last_key: Option<Instant>,
    /// Filled in while drawing.
    pub targets: Vec<Target>,
    pub list_height: usize,

    pub exit: Option<Exit>,
    /// Work on its way to other threads.
    pub jobs: Vec<Job>,
    /// Commands on their way to the engine.
    outbox: Vec<Command>,
    purposes: Vec<Purpose>,
    pending: Vec<(u64, Purpose)>,
    notice: Option<Notice>,
    last_click: Option<(usize, Instant)>,
}

impl App {
    pub fn new(now: Instant, settings: Settings, themes: Themes, languages: Languages, can_update: bool) -> Self {
        let theme = themes.find(&settings.theme);
        let language = language::code(&settings.language, &languages.ids());
        Self {
            now,
            started: now,
            opening: None,
            has_engine: false,
            tab: Tab::Search,
            session: Session::Loading,
            loading_since: now,
            is_signing_out: false,
            signs_in: false,
            has_keychain: keychain::EXISTS,
            had_browser: false,
            player: Player::default(),
            player_since: now,
            current: None,
            input: Input::default(),
            editing: true,
            searched: None,
            results: List::default(),
            queue: List::default(),
            playlists: None,
            open: None,
            desk: Desk::default(),
            undo: None,
            unsaved: Vec::new(),
            songbook: Songbook::default(),
            settings,
            themes,
            theme,
            theme_list: List::default(),
            languages,
            language,
            language_list: List::default(),
            files_read: now,
            covers: Covers::default(),
            images: None,
            pictures: Vec::new(),
            shows_machine: false,
            motion: Motion::new(now),
            overlay: None,
            overlay_since: now,
            focus: 0,
            update: Update::None,
            can_update,
            next_check: can_update.then_some(now),
            asks_for_update: false,
            wants_newest: false,
            mouse: None,
            mouse_moved: now,
            hides_cover: false,
            peeks_at_cover: false,
            last_key: None,
            targets: Vec::new(),
            list_height: 1,
            exit: None,
            jobs: Vec::new(),
            outbox: Vec::new(),
            purposes: Vec::new(),
            pending: Vec::new(),
            notice: None,
            last_click: None,
        }
    }

    // ---- Time ----

    /// Moves everything on that changes by itself.
    pub fn advance(&mut self, now: Instant) {
        self.now = now;
        self.advance_opening();
        self.motion.advance(now, self.player.playing, self.progress());
        self.songbook.follow(self.position());
        self.jobs.extend(self.covers.take_orders().into_iter().map(Job::FindCover));
        self.read_files();
        if self.next_check.is_some_and(|at| at <= now) && self.settings.updates != Updates::Off {
            self.next_check = Some(now + UPDATE_CHECK);
            if self.update == Update::None {
                self.jobs.push(Job::CheckForUpdate);
            }
        }
        // A new version has to be let in by the user.
        let is_stuck = self.session == Session::Loading && now.duration_since(self.loading_since) > SLOW_LOAD;
        if is_stuck && self.has_keychain && self.settings.keychain && self.notice().is_none() {
            self.tell(say::news::macos_asks());
        }
        if self.had_browser && self.session == Session::SignedOut && self.opening.is_none() {
            self.had_browser = false;
            self.tell(say::news::no_browser_inside());
        }
        let is_calm = !self.editing || self.last_key.is_none_or(|key| now.duration_since(key) > CALM);
        if self.asks_for_update && self.overlay.is_none() && self.opening.is_none() && is_calm {
            self.asks_for_update = false;
            self.open_overlay(Overlay::Update);
        }
    }

    /// Plays the opening, which also hides that the engine is still starting.
    pub fn open(&mut self) {
        self.opening = Some(Opening { since: self.now, leaving: None });
    }

    /// How long the opening has played in seconds, and how much of it is gone.
    pub fn opening_progress(&self) -> Option<(f64, f64)> {
        let Opening { since, leaving } = self.opening.as_ref()?;
        let gone = leaving.map_or(0.0, |(leaving, length)| {
            (self.now.duration_since(leaving).as_secs_f64() / length.as_secs_f64()).clamp(0.001, 1.0)
        });
        Some((self.now.duration_since(*since).as_secs_f64(), gone))
    }

    fn advance_opening(&mut self) {
        let now = self.now;
        if let Some(Opening { since, leaving }) = &mut self.opening {
            if leaving.is_none() && self.has_engine && now.duration_since(*since) >= OPENING {
                *leaving = Some((now, CLOSING));
            }
            if leaving.is_some_and(|(leaving, length)| now.duration_since(leaving) >= length) {
                self.opening = None;
            }
        }
    }

    /// Returns whether there was anything to skip.
    fn skip_opening(&mut self) -> bool {
        match &mut self.opening {
            Some(Opening { leaving: leaving @ None, .. }) => {
                *leaving = Some((self.now, SKIPPING));
                true
            }
            _ => false,
        }
    }

    /// Seconds since the start, for animations that never end.
    pub fn time(&self) -> f64 {
        self.now.duration_since(self.started).as_secs_f64()
    }

    /// Where the music is right now, in seconds.
    pub fn position(&self) -> f64 {
        let Player { playing, position, duration, .. } = self.player;
        let since = self.now.duration_since(self.player_since).min(STALLED).as_secs_f64();
        if playing && duration > 0.0 { (position + since).min(duration) } else { position }
    }

    /// The part of the song that has played, from 0 to 1.
    pub fn progress(&self) -> f64 {
        let length = self.player.duration;
        if length > 0.0 { (self.position() / length).clamp(0.0, 1.0) } else { 0.0 }
    }

    pub fn is_animated(&self) -> bool {
        self.player.playing
            || self.opening.is_some()
            || self.motion.is_moving()
            || self.busy().is_some()
            || self.session == Session::Loading
            || self.notice().is_some()
            || self.covers.is_waiting()
            || self.asks_for_update
            || matches!(self.update, Update::Installing { .. })
            || (self.tab == Tab::Lyrics && (self.songbook.search == Search::Waiting || self.motion.lyrics_move))
    }

    // ---- To the engine ----

    fn send(&mut self, command: Command, purpose: Purpose) {
        self.outbox.push(command);
        self.purposes.push(purpose);
    }

    /// Hands over everything waiting to be sent. `send` returns the request's ID.
    pub fn flush<E>(&mut self, mut send: impl FnMut(Command) -> Result<u64, E>) -> Result<(), E> {
        for (command, purpose) in self.outbox.drain(..).zip(self.purposes.drain(..)) {
            self.pending.push((send(command)?, purpose));
        }
        Ok(())
    }

    // ---- From the engine ----

    pub fn connected(&mut self) {
        self.has_engine = true;
        if std::mem::take(&mut self.is_signing_out) {
            self.tell(say::news::signed_out());
        }
    }

    /// The engine makes room for a new one. Everything that came from the old one goes.
    pub fn disconnected(&mut self) {
        self.has_engine = false;
        (self.session, self.loading_since) = (Session::Loading, self.now);
        (self.player, self.player_since) = (Player::default(), self.now);
        (self.queue, self.current) = (List::default(), None);
        (self.results, self.searched) = (List::default(), None);
        (self.playlists, self.open) = (None, None);
        self.clear_desk();
        self.input.clear();
        self.songbook.turn_to("");
        self.motion.load(Medium::default());
        self.motion.turn_page();
        self.outbox.clear();
        self.purposes.clear();
        self.pending.clear();
    }

    pub fn engine_message(&mut self, message: EngineMessage) {
        match message {
            EngineMessage::Hello { .. } => {}
            EngineMessage::Session(session) => self.session_changed(session),
            EngineMessage::Player(player) => {
                self.player = player;
                self.player_since = self.now;
                self.motion.load(self.player.track.as_ref().map(medium).unwrap_or_default());
                self.load_lyrics();
            }
            EngineMessage::Queue(Queue { tracks, current }) => {
                let follow = self.tab != Tab::Queue || self.queue.items.is_empty();
                self.queue.items = tracks;
                self.current = current;
                let target = if follow { current.unwrap_or_default() } else { self.queue.selected };
                self.queue.select(target);
                if follow {
                    self.queue.reveal(self.list_height);
                }
                self.queue.scroll(0, self.list_height);
            }
            EngineMessage::Levels(levels) => {
                self.motion.hear(&levels);
                if self.player.playing {
                    self.songbook.hear(self.position(), &levels);
                }
            }
            EngineMessage::Response(Response { id, result }) => {
                let Some(at) = self.pending.iter().position(|(pending, _)| *pending == id) else { return };
                let (_, purpose) = self.pending.remove(at);
                // A newer request of the same kind makes this answer obsolete.
                if purpose.is_question() && self.pending.iter().any(|(_, newer)| newer.is_same_kind(&purpose)) {
                    return;
                }
                match (result, purpose) {
                    (Ok(reply), purpose) => self.answer(purpose, reply),
                    (Err(_), Purpose::Lyrics(song)) => self.show_lyrics(&song, Vec::new()),
                    (Err(reason), purpose) => {
                        self.warn(language::from_engine(&reason));
                        match purpose {
                            Purpose::Change(wish) => self.did_not_come_true(&wish),
                            Purpose::Choices if self.overlay == Some(Overlay::AddTo) => self.overlay = None,
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    fn session_changed(&mut self, session: Session) {
        let before = std::mem::replace(&mut self.session, session);
        if session != before {
            self.loading_since = self.now;
        }
        if session != before && matches!(session, Session::SignedIn { .. } | Session::SignedOut) {
            self.playlists = None;
            self.open = None;
            self.clear_desk();
            if self.overlay == Some(Overlay::SignOut) {
                self.overlay = None;
            }
        }
        match (before, session) {
            (Session::WindowOpen, Session::SignedOut) => {
                self.warn(say::news::nobody_signed_in());
            }
            (Session::SignedOut, Session::WindowOpen) => {
                self.tell(say::news::window_open());
            }
            _ => {}
        }
        if session == Session::SignedOut && std::mem::take(&mut self.signs_in) {
            self.send(Command::SignIn { in_own_window: false }, Purpose::Other);
        }
        self.load_playlists();
    }

    fn answer(&mut self, purpose: Purpose, reply: Reply) {
        match (purpose, reply) {
            (Purpose::Search, Reply::Tracks { title, tracks }) => {
                self.results = List::new(tracks);
                self.searched = Some(title);
            }
            (Purpose::Playlists, Reply::Playlists(playlists)) => self.playlists = Some(List::new(playlists)),
            (Purpose::OpenPlaylist(id), Reply::Playlist { title, visibility, tracks }) => {
                self.open = Some(OpenPlaylist { id, title, visibility, tracks: List::new(tracks) });
            }
            (Purpose::Reload(id), Reply::Playlist { title, visibility, tracks }) => {
                if let Some(open) = self.open.as_mut().filter(|open| open.id == id) {
                    (open.title, open.visibility, open.tracks.items) = (title, visibility, tracks);
                    open.tracks.step(0, self.list_height);
                }
                return;
            }
            (Purpose::LookAt(overlay), Reply::Playlist { visibility, .. }) => {
                return self.looked_at(overlay, visibility);
            }
            (Purpose::Choices, Reply::Choices(choices)) => return self.choices_came(choices),
            (Purpose::Change(wish), reply) => return self.came_true(*wish, reply),
            (Purpose::Lyrics(song), Reply::Lyrics(lyrics)) => {
                return self.show_lyrics(&song, vec![Words::plain(&lyrics)]);
            }
            _ => return,
        }
        self.motion.turn_page();
    }

    /// Playlists take a moment to load, so this waits until someone looks.
    fn load_playlists(&mut self) {
        let wanted = self.tab == Tab::Playlists && self.playlists.is_none() && self.is_signed_in();
        if wanted && !self.is_pending(&Purpose::Playlists) {
            self.send(Command::Playlists, Purpose::Playlists);
        }
    }

    /// Nobody hears about the songs that play until someone wants to sing.
    fn load_lyrics(&mut self) {
        let Some(track) = self.player.track.clone().filter(|track| !track.id.is_empty()) else {
            return self.songbook.turn_to("");
        };
        self.songbook.turn_to(&track.id);
        if self.tab != Tab::Lyrics {
            return;
        }
        let length = match self.player.duration {
            0.0 => lyrics::parse_length(&track.length).unwrap_or_default(),
            length => length,
        };
        if self.songbook.search == Search::NotAsked && length > 0.0 {
            self.songbook.search = Search::Waiting;
            let Track { id, title, artist, .. } = track;
            self.jobs.push(Job::FindLyrics(Song { id, title, artist, length }));
        }
    }

    fn show_lyrics(&mut self, song: &str, versions: Vec<Words>) {
        if song == self.songbook.song {
            self.songbook.open(versions);
            self.motion.turn_page();
        }
    }

    fn is_pending(&self, purpose: &Purpose) -> bool {
        let waiting = self.pending.iter().map(|(_, purpose)| purpose).chain(&self.purposes);
        waiting.into_iter().any(|other| other.is_same_kind(purpose))
    }

    /// What the user is waiting for.
    pub fn busy(&self) -> Option<&'static str> {
        let named = |purpose: &Purpose| match purpose {
            Purpose::Search => Some(say::busy::searching()),
            Purpose::Playlists => Some(say::busy::playlists()),
            Purpose::OpenPlaylist(_) | Purpose::LookAt(_) => Some(say::busy::opening()),
            Purpose::Change(wish) => wish.label(),
            Purpose::Start => Some(say::busy::starting()),
            Purpose::Lyrics(_) | Purpose::Reload(_) | Purpose::Choices | Purpose::Other => None,
        };
        self.pending.iter().rev().find_map(|(_, purpose)| named(purpose))
    }

    pub fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref().filter(|notice| self.now.duration_since(notice.since) < NOTICE_TIME)
    }

    /// For how many seconds the notice has been there.
    pub fn notice_time(&self) -> f64 {
        self.notice.as_ref().map_or(0.0, |notice| self.now.duration_since(notice.since).as_secs_f64())
    }

    fn warn(&mut self, text: impl Into<String>) {
        self.notice = Some(Notice { text: text.into(), is_good: false, since: self.now });
    }

    fn tell(&mut self, text: impl Into<String>) {
        self.notice = Some(Notice { text: text.into(), is_good: true, since: self.now });
    }

    // ---- From other threads ----

    pub fn news(&mut self, news: News) {
        match news {
            News::Lyrics { song, .. } if song != self.songbook.song => {}
            News::Lyrics { song, result: Ok(versions) } if !versions.is_empty() => self.show_lyrics(&song, versions),
            News::Lyrics { song, result } => {
                self.songbook.problem = result.err().map(|reason| clean_text(&reason));
                self.send(Command::Lyrics(song.clone()), Purpose::Lyrics(song));
            }
            News::Cover(address, cover) => self.covers.arrived(&address, cover),
            News::Newest(result) => self.newest(result),
            News::Downloaded(share) => {
                if let Update::Installing { percent, .. } = &mut self.update {
                    *percent = share;
                }
            }
            News::Installed(Ok(version)) => {
                self.update = Update::Installed(version.clone());
                if self.overlay == Some(Overlay::Update) {
                    self.exit = Some(Exit::Restart);
                } else {
                    self.tell(say::news::installed(version));
                }
            }
            News::Installed(Err(reason)) => {
                if let Update::Installing { version, .. } = &self.update {
                    self.update = Update::Available(version.clone());
                }
                if self.overlay == Some(Overlay::Update) {
                    self.overlay = None;
                }
                self.warn(say::news::update_failed(clean_text(&reason)));
            }
            News::NotSaved(reason) => {
                // Without the choice on the disk, a new engine would not know it.
                if !self.is_signing_out && self.jobs.contains(&Job::StartOver) {
                    self.jobs.retain(|job| *job != Job::StartOver);
                    self.settings.keychain = !self.settings.keychain;
                    self.signs_in = false;
                }
                self.warn(say::news::not_saved(reason));
            }
            News::NotShown(address) => self.warn(say::news::no_browser(address)),
        }
    }

    fn newest(&mut self, result: Result<Option<String>, String>) {
        let was_asked = std::mem::take(&mut self.wants_newest);
        match result {
            Ok(Some(version)) if self.update == Update::None => {
                self.update = Update::Available(version);
                let is_time = SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .is_ok_and(|now| now.as_secs() >= self.settings.ask_again_at);
                match self.settings.updates {
                    Updates::Automatic if !was_asked => self.install(),
                    _ => self.asks_for_update = was_asked || is_time,
                }
            }
            Ok(None) if was_asked => self.tell(say::news::newest()),
            Err(reason) if was_asked => self.warn(clean_text(&reason)),
            // Not worth disturbing anyone.
            _ => {}
        }
    }

    fn install(&mut self) {
        if let Update::Available(version) = &self.update {
            let version = version.clone();
            self.jobs.push(Job::Install(version.clone()));
            self.update = Update::Installing { version, percent: 0 };
        }
    }

    // ---- From the user ----

    pub fn terminal_event(&mut self, event: Event) {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => self.key(key),
            Event::Mouse(mouse) => self.mouse(mouse),
            Event::Paste(text) if self.overlay == Some(Overlay::Name) => self.desk.name.insert(&clean_text(&text)),
            Event::Paste(text) if self.editing => self.input.insert(&clean_text(&text)),
            _ => {}
        }
    }

    fn key(&mut self, mut key: KeyEvent) {
        self.last_key = Some(self.now);
        // This is what Enter turns into when it is typed while ytmcli still starts.
        if key.modifiers == KeyModifiers::CONTROL && key.code == KeyCode::Char('j') {
            key = KeyCode::Enter.into();
        }
        // Windows reports the characters behind the AltGr key, such as @, in this way.
        let alt_gr = KeyModifiers::CONTROL | KeyModifiers::ALT;
        if cfg!(windows) && key.modifiers.contains(alt_gr) && matches!(key.code, KeyCode::Char(_)) {
            key.modifiers -= alt_gr;
        }
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        if control && key.code == KeyCode::Char('c') {
            return self.act(Action::Quit);
        }
        // Whoever types right away means it. Other keys only skip.
        if self.skip_opening() && matches!(key.code, KeyCode::Enter | KeyCode::Esc | KeyCode::Char(' ')) {
            return;
        }
        // Function keys work everywhere, even while typing.
        match key.code {
            KeyCode::F(7) => return self.act(Action::Previous),
            KeyCode::F(8) => return self.act(Action::Toggle),
            KeyCode::F(9) => return self.act(Action::Next),
            _ => {}
        }
        let is_typing = self.overlay.map_or(self.editing, |overlay| overlay == Overlay::Name);
        if !is_typing && let KeyCode::Char(letter) = key.code {
            key.code = KeyCode::Char(latin(letter));
        }
        if let Some(overlay) = self.overlay {
            return self.overlay_key(overlay, key.code, control);
        }
        if self.editing && self.edit(key.code, control) {
            return;
        }
        if control || key.modifiers.contains(KeyModifiers::ALT) {
            return;
        }
        let is_shifted = key.modifiers.contains(KeyModifiers::SHIFT);
        self.act(match key.code {
            KeyCode::Up if is_shifted => Action::MoveSong(-1),
            KeyCode::Down if is_shifted => Action::MoveSong(1),
            KeyCode::Char('K') => Action::MoveSong(-1),
            KeyCode::Char('J') => Action::MoveSong(1),
            KeyCode::Char('v') => Action::Like { playing: false },
            KeyCode::Char('V') => Action::Like { playing: true },
            KeyCode::Char('a') => Action::AddToPlaylist { playing: false },
            KeyCode::Char('A') => Action::AddToPlaylist { playing: true },
            KeyCode::Char('c') => Action::NewPlaylist,
            KeyCode::Char('e') => Action::EditPlaylist,
            KeyCode::Char('x') | KeyCode::Delete => Action::TakeOut,
            KeyCode::Char('z') => Action::PutBack,
            KeyCode::Char(' ') => Action::Toggle,
            KeyCode::Char('n') => Action::Next,
            KeyCode::Char('b') => Action::Previous,
            KeyCode::Left | KeyCode::Char('h') => Action::SeekBy(-SEEK_STEP),
            KeyCode::Right | KeyCode::Char('l') => Action::SeekBy(SEEK_STEP),
            KeyCode::Char('+' | '=') => Action::VolumeBy(VOLUME_STEP),
            KeyCode::Char('-' | '_') => Action::VolumeBy(-VOLUME_STEP),
            KeyCode::Char('s') => Action::Shuffle,
            KeyCode::Char('r') => Action::Repeat,
            KeyCode::Char('/') => Action::EditSearch,
            KeyCode::Char('1') | KeyCode::F(1) => Action::Show(Tab::Search),
            KeyCode::Char('2') | KeyCode::F(2) => Action::Show(Tab::Queue),
            KeyCode::Char('3') | KeyCode::F(3) => Action::Show(Tab::Playlists),
            KeyCode::Char('4') | KeyCode::F(4) => Action::Show(Tab::Lyrics),
            KeyCode::Tab => Action::Show(self.tab.step(1)),
            KeyCode::BackTab => Action::Show(self.tab.step(Tab::ALL.len() - 1)),
            KeyCode::Enter => Action::Activate,
            KeyCode::Char('p') => Action::PlayAll,
            KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('f') => Action::Back,
            KeyCode::Char('i') => Action::SignIn,
            KeyCode::Char('o') => Action::AskSignOut,
            KeyCode::Char('w') => Action::ShowPage(web::MUSIC),
            KeyCode::Char('u') => Action::Update,
            KeyCode::Char('m') => Action::NextMachine,
            KeyCode::Char('C') => Action::Cover,
            KeyCode::Char('t') => Action::Themes,
            KeyCode::Char('L') => Action::Languages,
            KeyCode::Char(',') => Action::Settings,
            KeyCode::Char('?') => Action::Help,
            KeyCode::Char('q') => Action::Quit,
            KeyCode::Char('d') => Action::Detach,
            code => match self.step_of(code) {
                Some(by) => Action::Move(by),
                None => return,
            },
        });
    }

    /// The buttons of an overlay, in the order that the arrow keys visit them.
    pub fn choices(&self, overlay: Overlay) -> Vec<Action> {
        let choices: &[Action] = match (overlay, &self.update) {
            (Overlay::Help, _) => &[],
            (Overlay::SignOut, _) => &[Action::SignOut, Action::Close],
            (Overlay::Keychain { .. }, _) => {
                &[Action::KeepSignIn { in_keychain: false }, Action::KeepSignIn { in_keychain: true }, Action::Close]
            }
            (Overlay::Settings, _) => {
                let mut rows = vec![Action::NextMachine, Action::Themes, Action::Languages];
                rows.extend(self.images.map(|_| Action::SharpCovers));
                rows.extend([Action::NextUpdates, Action::Opening]);
                rows.extend(self.has_keychain.then_some(Action::AskKeychain));
                return rows;
            }
            (Overlay::Themes | Overlay::Languages, _) => &[],
            (Overlay::Update, Update::Installing { .. }) => &[Action::Close],
            (Overlay::Update, _) => &[Action::Install, Action::Later, Action::AlwaysInstall],
            (Overlay::AddTo, _) => &[Action::NewPlaylist, Action::Close],
            (Overlay::Name, _) => &[Action::SaveName, Action::Close],
            (Overlay::Playlist, _) => &[
                Action::ShowTo(Visibility::Private),
                Action::ShowTo(Visibility::Unlisted),
                Action::ShowTo(Visibility::Public),
                Action::Rename,
                Action::AskDelete,
                Action::Close,
            ],
            (Overlay::Delete, _) => &[Action::Delete, Action::Close],
        };
        choices.to_vec()
    }

    fn open_overlay(&mut self, overlay: Overlay) {
        self.overlay = Some(overlay);
        self.overlay_since = self.now;
        self.focus = 0;
    }

    fn overlay_key(&mut self, overlay: Overlay, code: KeyCode, control: bool) {
        // A name can have every letter in it.
        if overlay == Overlay::Name && self.desk.name.edit(code, control) {
            return;
        }
        if overlay == Overlay::Update && self.now.duration_since(self.overlay_since) < DIALOG_GUARD {
            return;
        }
        let choices = self.choices(overlay);
        let step = |by: usize| (self.focus + by) % choices.len().max(1);
        match (overlay, code) {
            (Overlay::Help, _) => self.act(Action::Close),
            (Overlay::AddTo, KeyCode::Enter)
                if self.desk.choices.as_ref().is_some_and(|list| list.items.is_empty()) =>
            {
                self.act(Action::NewPlaylist);
            }
            (Overlay::AddTo, KeyCode::Enter) => {
                self.act(Action::PutInto(self.desk.choices.as_ref().map_or(0, |list| list.selected)));
            }
            (Overlay::AddTo, KeyCode::Char('c')) => self.act(Action::NewPlaylist),
            (Overlay::AddTo, _) if let Some(by) = self.step_of(code) => self.act(Action::Move(by)),
            (Overlay::Themes | Overlay::Languages, _) if let Some(by) = self.step_of(code) => {
                self.act(Action::Move(by));
            }
            (Overlay::Themes, KeyCode::Enter) => self.act(Action::KeepTheme),
            (Overlay::Languages, KeyCode::Enter) => self.act(Action::KeepLanguage),
            (Overlay::Themes | Overlay::Languages, KeyCode::Char('m')) => self.act(Action::NextMachine),
            (Overlay::Themes | Overlay::Languages, KeyCode::Char('C')) => self.act(Action::Cover),
            (Overlay::Themes | Overlay::Languages, KeyCode::Char(' ')) => self.act(Action::Toggle),
            (Overlay::Themes, KeyCode::Char('t')) => self.act(Action::Close),
            (Overlay::Languages, KeyCode::Char('l' | 'L')) => self.act(Action::Close),
            (Overlay::Playlist, KeyCode::Char('1')) => self.act(Action::ShowTo(Visibility::Private)),
            (Overlay::Playlist, KeyCode::Char('2')) => self.act(Action::ShowTo(Visibility::Unlisted)),
            (Overlay::Playlist, KeyCode::Char('3')) => self.act(Action::ShowTo(Visibility::Public)),
            (Overlay::Playlist, KeyCode::Char('n')) => self.act(Action::Rename),
            (Overlay::Playlist, KeyCode::Char('x')) => self.act(Action::AskDelete),
            (Overlay::Delete, KeyCode::Char('y')) => self.act(Action::Delete),
            (_, KeyCode::Right | KeyCode::Down | KeyCode::Tab) => self.focus = step(1),
            (_, KeyCode::Left | KeyCode::Up | KeyCode::BackTab) => self.focus = step(choices.len().max(1) - 1),
            // Space usually plays, so it must not confirm anything important.
            (_, KeyCode::Enter) | (Overlay::Settings, KeyCode::Char(' ')) => {
                if let Some(action) = choices.get(self.focus) {
                    self.act(*action);
                }
            }
            (Overlay::SignOut, KeyCode::Char('y')) => self.act(Action::SignOut),
            (Overlay::Settings, KeyCode::Char('u')) => self.act(Action::NextUpdates),
            (Overlay::Settings, KeyCode::Char('o')) => self.act(Action::Opening),
            (Overlay::Settings, KeyCode::Char('m')) => self.act(Action::NextMachine),
            (Overlay::Settings, KeyCode::Char('t')) => self.act(Action::Themes),
            (Overlay::Settings, KeyCode::Char('l')) => self.act(Action::Languages),
            (Overlay::Settings, KeyCode::Char('c')) if self.images.is_some() => self.act(Action::SharpCovers),
            (Overlay::Settings, KeyCode::Char('k')) if self.has_keychain => self.act(Action::AskKeychain),
            (Overlay::Keychain { .. }, KeyCode::Char('1')) => self.act(Action::KeepSignIn { in_keychain: false }),
            (Overlay::Keychain { .. }, KeyCode::Char('2')) => self.act(Action::KeepSignIn { in_keychain: true }),
            (Overlay::Update, KeyCode::Char('u')) => self.act(Action::Install),
            (Overlay::Update, KeyCode::Char('l') | KeyCode::Esc) if choices.contains(&Action::Later) => {
                self.act(Action::Later);
            }
            (Overlay::Update, KeyCode::Char('a')) => self.act(Action::AlwaysInstall),
            (_, KeyCode::Esc | KeyCode::Char('n' | 'q' | ',')) => self.act(Action::Close),
            _ => {}
        }
    }

    /// How far a key moves in a list.
    fn step_of(&self, code: KeyCode) -> Option<isize> {
        let page = self.list_height.max(2) as isize - 1;
        Some(match code {
            KeyCode::Up | KeyCode::Char('k') => -1,
            KeyCode::Down | KeyCode::Char('j') => 1,
            KeyCode::PageUp => -page,
            KeyCode::PageDown => page,
            KeyCode::Home | KeyCode::Char('g') => isize::MIN,
            KeyCode::End | KeyCode::Char('G') => isize::MAX,
            _ => return None,
        })
    }

    /// Handles a key for the search field. Returns false for keys that keep
    /// their usual meaning while typing.
    fn edit(&mut self, code: KeyCode, control: bool) -> bool {
        match code {
            _ if self.input.edit(code, control) => {}
            KeyCode::Enter => self.search(),
            KeyCode::Esc => self.editing = false,
            KeyCode::Up | KeyCode::Down => {
                self.editing = false;
                return code == KeyCode::Up;
            }
            _ => return false,
        }
        true
    }

    fn search(&mut self) {
        let query = clean_text(&self.input.text());
        if !query.is_empty() {
            self.editing = false;
            self.send(Command::Search(query), Purpose::Search);
        }
    }

    fn mouse(&mut self, mouse: MouseEvent) {
        let at = Position::new(mouse.column, mouse.row);
        (self.mouse, self.mouse_moved) = (Some(at), self.now);
        let target = self.targets.iter().rev().find(|target| target.area.contains(at)).copied();
        if matches!(mouse.kind, MouseEventKind::Down(_)) && target.is_none() && self.skip_opening() {
            return;
        }
        let share = |area: Rect| f64::from(at.x - area.x) / f64::from(area.width.max(2) - 1);
        match (mouse.kind, target.map(|target| (target.kind, target.area))) {
            (MouseEventKind::ScrollUp, Some((TargetKind::Volume, _))) => self.act(Action::VolumeBy(VOLUME_STEP)),
            (MouseEventKind::ScrollDown, Some((TargetKind::Volume, _))) => self.act(Action::VolumeBy(-VOLUME_STEP)),
            (MouseEventKind::ScrollUp, _) => self.act(Action::Scroll(-3)),
            (MouseEventKind::ScrollDown, _) => self.act(Action::Scroll(3)),
            (MouseEventKind::Down(MouseButton::Left), None) if self.overlay == Some(Overlay::Help) => {
                self.act(Action::Close);
            }
            (MouseEventKind::Down(MouseButton::Left), Some((kind, area))) => match kind {
                TargetKind::Button(action) => self.act(action),
                TargetKind::Progress => self.act(Action::SeekTo((share(area) * self.player.duration).floor())),
                TargetKind::Volume => self.act(Action::SetVolume((share(area) * 100.0).round() as u8)),
                TargetKind::Row(row) if self.overlay == Some(Overlay::AddTo) => self.act(Action::PutInto(row)),
                TargetKind::Row(row) if self.overlay == Some(Overlay::Themes) => {
                    // A second click keeps it.
                    let again = self.theme_list.selected == row;
                    self.act(if again { Action::KeepTheme } else { Action::Select(row) });
                }
                TargetKind::Row(row) if self.overlay == Some(Overlay::Languages) => {
                    let again = self.language_list.selected == row;
                    self.act(if again { Action::KeepLanguage } else { Action::Select(row) });
                }
                TargetKind::Row(row) => {
                    let again = self
                        .last_click
                        .take()
                        .is_some_and(|(last, since)| last == row && self.now.duration_since(since) < DOUBLE_CLICK);
                    self.act(Action::Select(row));
                    if again {
                        self.act(Action::Activate);
                    } else {
                        self.last_click = Some((row, self.now));
                    }
                }
            },
            (MouseEventKind::Drag(MouseButton::Left), Some((TargetKind::Volume, area))) => {
                let volume = (share(area) * 100.0).round() as u8;
                if volume != self.player.volume {
                    self.act(Action::SetVolume(volume));
                }
            }
            _ => {}
        }
    }

    pub fn act(&mut self, action: Action) {
        let simple = |app: &mut Self, command| app.send(command, Purpose::Other);
        self.motion.press(action);
        match action {
            Action::Toggle if self.player.track.is_none() => self.play_something(),
            Action::Toggle => simple(self, Command::Toggle),
            Action::Next | Action::Previous => {
                let (command, direction) =
                    if action == Action::Next { (Command::Next, 1.0) } else { (Command::Previous, -1.0) };
                if self.player.track.is_some() {
                    self.motion.wind(direction);
                }
                simple(self, command);
            }
            Action::SeekBy(seconds) if self.player.track.is_some() => {
                self.jump_to(self.position() + seconds);
                simple(self, Command::SeekBy(seconds));
            }
            Action::SeekTo(seconds) if self.player.track.is_some() => {
                self.jump_to(seconds);
                simple(self, Command::SeekTo(seconds));
            }
            Action::SeekBy(_) | Action::SeekTo(_) => {}
            Action::VolumeBy(by) => {
                let volume = (i16::from(self.player.volume) + by).clamp(0, 100) as u8;
                self.act(Action::SetVolume(volume));
            }
            Action::SetVolume(volume) => {
                if self.player.track.is_some() {
                    // Shown at once, so that quick key presses add up.
                    self.player.volume = volume;
                    self.motion.volume_changed = Some(self.now);
                    simple(self, Command::SetVolume(volume));
                } else {
                    self.warn(say::news::no_volume());
                }
            }
            Action::Shuffle => simple(self, Command::Shuffle),
            Action::Repeat => simple(self, Command::Repeat),
            Action::Show(tab) => {
                self.stop_choosing();
                if tab != self.tab {
                    self.motion.turn_page();
                }
                self.tab = tab;
                self.editing =
                    tab == Tab::Search && self.results.items.is_empty() && !self.is_pending(&Purpose::Search);
                self.load_playlists();
                // Coming back is a way to try again.
                self.songbook.retry();
                self.load_lyrics();
            }
            Action::EditSearch => {
                self.stop_choosing();
                self.tab = Tab::Search;
                self.editing = true;
                self.input.end();
            }
            Action::Select(row) => {
                self.editing = false;
                let height = self.list_height;
                self.with_list(|list| list.jump(row, height));
            }
            Action::Move(by) => {
                let height = self.list_height;
                self.with_list(|list| list.step(by, height));
            }
            Action::Scroll(by) => {
                let height = self.list_height;
                self.with_list(|list| list.roll(by, height));
            }
            Action::Activate => self.activate(),
            Action::PlayAll => self.play_all(),
            Action::Back => match self.tab {
                Tab::Playlists => self.open = None,
                Tab::Lyrics => self.songbook.reading = None,
                Tab::Search | Tab::Queue => {}
            },
            Action::Like { .. }
            | Action::AddToPlaylist { .. }
            | Action::PutInto(_)
            | Action::NewPlaylist
            | Action::EditPlaylist
            | Action::Rename
            | Action::SaveName
            | Action::ShowTo(_)
            | Action::TakeOut
            | Action::AskDelete
            | Action::Delete
            | Action::MoveSong(_)
            | Action::PutBack => self.change_playlists(action),
            Action::SignIn if self.is_signed_in() => {
                self.tell(say::news::already_signed_in());
            }
            Action::SignIn if self.has_keychain && self.session == Session::SignedOut => self.ask_keychain(true),
            Action::SignIn => simple(self, Command::SignIn { in_own_window: false }),
            Action::AskKeychain => self.ask_keychain(self.is_signed_in()),
            Action::KeepSignIn { in_keychain } => {
                let sign_in = self.overlay.take() == Some(Overlay::Keychain { sign_in: true });
                if in_keychain != self.settings.keychain {
                    self.settings.keychain = in_keychain;
                    self.signs_in = sign_in;
                    self.jobs.extend([Job::SaveSettings, Job::StartOver]);
                    self.tell(say::news::new_place());
                } else if sign_in && self.session == Session::SignedOut {
                    simple(self, Command::SignIn { in_own_window: false });
                }
            }
            Action::AskSignOut if self.session == Session::SignedOut => {
                self.tell(say::news::not_signed_in());
            }
            // In every other state there may be an account to forget, even offline.
            Action::AskSignOut => self.open_overlay(Overlay::SignOut),
            Action::SignOut => {
                self.overlay = None;
                self.is_signing_out = true;
                self.signs_in = false;
                self.jobs.push(Job::StartOver);
                self.tell(say::news::signing_out());
            }
            Action::ShowPage(address) => {
                self.jobs.push(Job::ShowPage(address));
                self.tell(say::news::opening(address));
            }
            Action::Help => self.open_overlay(Overlay::Help),
            Action::Settings => self.open_overlay(Overlay::Settings),
            Action::NextUpdates => {
                self.settings.updates = self.settings.updates.next();
                self.jobs.push(Job::SaveSettings);
            }
            Action::Opening => {
                self.settings.skip_opening = !self.settings.skip_opening;
                self.jobs.push(Job::SaveSettings);
            }
            Action::SharpCovers => {
                self.settings.coarse_covers = !self.settings.coarse_covers;
                self.jobs.push(Job::SaveSettings);
            }
            Action::NextMachine => {
                self.settings.machine = self.settings.machine.next();
                // Whoever wants another machine wants to see it.
                (self.settings.shows_cover, self.hides_cover) = (false, true);
                if self.motion.cover_share() < 1.0 {
                    self.motion.swap();
                }
                self.jobs.push(Job::SaveSettings);
                if !self.shows_machine {
                    self.tell(say::news::player_too_large(self.settings.machine.name()));
                }
            }
            Action::Cover if self.motion.medium.title.is_empty() => {
                self.tell(say::news::no_cover());
            }
            Action::Cover => {
                self.settings.shows_cover = !self.settings.shows_cover;
                self.hides_cover = !self.settings.shows_cover;
                self.jobs.push(Job::SaveSettings);
                if !self.shows_machine {
                    self.tell(say::news::cover_too_large());
                }
            }
            Action::Themes => self.show_themes(),
            Action::KeepTheme => {
                if let Some(theme) = self.theme_list.selection() {
                    self.settings.theme = theme.clone();
                    self.jobs.push(Job::SaveSettings);
                    self.tell(say::news::theme_kept(&self.theme.name));
                }
                self.overlay = None;
            }
            Action::Languages => self.show_languages(),
            Action::KeepLanguage => {
                if let Some(language) = self.language_list.selection() {
                    self.settings.language = language.clone();
                    self.jobs.push(Job::SaveSettings);
                    self.tell(say::news::language_kept(&self.languages.find(&self.language).name));
                }
                self.overlay = None;
            }
            Action::Update => self.show_update(),
            Action::Install => {
                self.install();
                self.focus = 0;
            }
            Action::Later => {
                self.overlay = None;
                let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs();
                self.settings.ask_again_at = now + LATER;
                self.jobs.push(Job::SaveSettings);
                self.tell(say::news::later());
            }
            Action::AlwaysInstall => {
                self.settings.updates = match self.settings.updates {
                    Updates::Automatic => Updates::Ask,
                    _ => Updates::Automatic,
                };
                self.jobs.push(Job::SaveSettings);
            }
            Action::Close => {
                self.stop_choosing();
                self.overlay = None;
            }
            Action::Quit => self.exit = Some(Exit::Quit),
            Action::Detach => self.exit = Some(Exit::Detach),
        }
    }

    // ---- Themes and languages ----

    /// Whether a list of themes or languages is in the place of the other lists.
    pub fn is_choosing(&self) -> bool {
        matches!(self.overlay, Some(Overlay::Themes | Overlay::Languages))
    }

    fn show_themes(&mut self) {
        self.stop_choosing();
        self.reload_themes();
        self.open_overlay(Overlay::Themes);
        self.editing = false;
        if let Some((file, problem)) = self.themes.first_problem() {
            let text = say::news::no_theme(file, problem);
            self.warn(clean_text(&text));
        }
    }

    fn show_languages(&mut self) {
        self.stop_choosing();
        self.reload_languages();
        self.open_overlay(Overlay::Languages);
        self.editing = false;
        if let Some((file, problem)) = self.languages.first_problem() {
            let text = say::news::no_language(file, problem);
            self.warn(clean_text(&text));
        }
    }

    /// Goes back to the theme or the language from before.
    fn stop_choosing(&mut self) {
        match self.overlay {
            Some(Overlay::Themes) => self.theme = self.themes.find(&self.settings.theme),
            Some(Overlay::Languages) => self.speak(&self.settings.language.clone()),
            _ => return,
        }
        self.overlay = None;
    }

    /// Uses the theme that is selected in the list.
    fn try_theme(&mut self) {
        if let Some(id) = self.theme_list.selection() {
            self.theme = self.themes.find(id);
        }
    }

    fn try_language(&mut self) {
        if let Some(id) = self.language_list.selection().cloned() {
            self.speak(&id);
        }
    }

    fn speak(&mut self, chosen: &str) {
        self.language = language::code(chosen, &self.languages.ids());
        language::speak(&self.languages.find(&self.language));
    }

    fn reload_themes(&mut self) {
        self.themes.reload();
        let selected = match self.overlay {
            Some(Overlay::Themes) => self.theme_list.selection().cloned().unwrap_or_default(),
            _ => self.settings.theme.clone(),
        };
        self.theme_list.items = self.themes.ids();
        self.theme_list.jump(self.themes.position(&selected), self.list_height);
        // With a mistake in its file, a theme stays as it was.
        if self.themes.has(&selected) {
            self.theme = self.themes.find(&selected);
        }
    }

    fn reload_languages(&mut self) {
        self.languages.reload();
        let selected = match self.overlay {
            Some(Overlay::Languages) => self.language_list.selection().cloned().unwrap_or_default(),
            _ => self.settings.language.clone(),
        };
        self.language_list.items = [String::new()].into_iter().chain(self.languages.ids()).collect();
        let place = self.language_list.items.iter().position(|id| *id == selected);
        self.language_list.jump(place.unwrap_or_default(), self.list_height);
        if place.is_some() {
            self.speak(&selected);
        }
    }

    /// Whether the cover belongs in front of the machine, which is at this place.
    pub fn wants_cover(&mut self, place: Rect) -> bool {
        let is_free = self.opening.is_none() && (self.overlay.is_none() || self.is_choosing());
        let is_over = is_free && self.mouse.is_some_and(|mouse| place.contains(mouse));
        self.hides_cover &= is_over;
        // Nobody says when the mouse has left the window.
        let is_there = is_over && self.now.duration_since(self.mouse_moved) < MOUSE_REST;
        self.peeks_at_cover = is_there && !self.hides_cover && !self.settings.shows_cover;
        !self.motion.medium.title.is_empty() && (self.settings.shows_cover || self.peeks_at_cover)
    }

    /// Whether something may change soon without anyone doing anything here.
    pub fn is_watchful(&self) -> bool {
        self.peeks_at_cover || self.watches_themes() || self.watches_languages()
    }

    /// Whether someone may be working on a theme of their own right now.
    fn watches_themes(&self) -> bool {
        self.overlay == Some(Overlay::Themes) || self.themes.is_own(&self.settings.theme)
    }

    fn watches_languages(&self) -> bool {
        self.overlay == Some(Overlay::Languages) || self.languages.is_own(&self.language)
    }

    /// Shows at once what someone has changed in their theme or language.
    fn read_files(&mut self) {
        if self.now.duration_since(self.files_read) < FILE_CHECK {
            return;
        }
        self.files_read = self.now;
        let mut problem = None;
        if self.watches_themes() && self.themes.is_outdated() {
            self.reload_themes();
            problem = self.themes.first_problem();
        }
        if self.watches_languages() && self.languages.is_outdated() {
            self.reload_languages();
            problem = self.languages.first_problem();
        }
        if let Some((file, problem)) = problem {
            self.warn(clean_text(&format!("{file}: {problem}")));
        }
    }

    /// What plays after the current song.
    pub fn up_next(&self) -> Option<Medium> {
        self.queue.items.get(self.current? + 1).map(medium)
    }

    fn ask_keychain(&mut self, sign_in: bool) {
        self.open_overlay(Overlay::Keychain { sign_in });
        self.focus = usize::from(self.settings.keychain);
    }

    /// Shown at once instead of when the engine has done it.
    fn jump_to(&mut self, position: f64) {
        self.motion.wind(position - self.position());
        self.player.position = position.clamp(0.0, self.player.duration);
        self.player_since = self.now;
        self.songbook.reading = None;
    }

    fn show_update(&mut self) {
        match &self.update {
            Update::Installed(_) => self.exit = Some(Exit::Restart),
            Update::Available(_) | Update::Installing { .. } => self.open_overlay(Overlay::Update),
            Update::None if !self.can_update => {
                self.tell(say::news::built_from_source());
            }
            Update::None => {
                self.wants_newest = true;
                self.jobs.push(Job::CheckForUpdate);
                self.tell(say::news::looking_for_update());
            }
        }
    }

    /// The play key without a song: takes the selected one.
    fn play_something(&mut self) {
        let has_song = match self.tab {
            Tab::Search => !self.results.items.is_empty(),
            Tab::Queue => !self.queue.items.is_empty(),
            Tab::Playlists => self.open.is_some() || self.playlists.as_ref().is_some_and(|list| !list.items.is_empty()),
            Tab::Lyrics => false,
        };
        match (has_song, self.tab == Tab::Playlists && self.open.is_none()) {
            (true, true) => self.play_all(),
            (true, false) => self.activate(),
            _ => self.warn(say::news::nothing_to_play()),
        }
    }

    fn activate(&mut self) {
        let command = match (self.tab, &self.open) {
            (Tab::Search, _) => {
                self.results.selection().map(|track| Command::PlayTrack { id: track.id.clone(), playlist: None })
            }
            (Tab::Queue, _) if self.queue.items.is_empty() => None,
            (Tab::Queue, _) => Some(Command::PlayQueueItem(self.queue.selected)),
            (Tab::Playlists, Some(open)) => open
                .tracks
                .selection()
                .map(|track| Command::PlayTrack { id: track.id.clone(), playlist: Some(open.id.clone()) }),
            (Tab::Playlists, None) => {
                let chosen = self.playlists.as_ref().and_then(List::selection).map(|playlist| playlist.id.clone());
                if let Some(id) = chosen {
                    self.send(Command::OpenPlaylist(id.clone()), Purpose::OpenPlaylist(id));
                }
                return;
            }
            (Tab::Lyrics, _) => return self.sing_from_here(),
        };
        if let Some(command) = command {
            self.send(command, Purpose::Start);
        }
    }

    /// Jumps to the line that the user is reading.
    fn sing_from_here(&mut self) {
        if let Songbook { words: Some(words), reading: Some(line), .. } = &self.songbook
            && words.is_timed
        {
            self.act(Action::SeekTo(words.lines[*line].start));
        }
    }

    fn play_all(&mut self) {
        if self.tab != Tab::Playlists {
            return;
        }
        let selected = || self.playlists.as_ref().and_then(List::selection).map(|playlist| playlist.id.clone());
        if let Some(id) = self.open.as_ref().map(|open| open.id.clone()).or_else(selected) {
            self.send(Command::PlayPlaylist(id), Purpose::Start);
        }
    }

    fn with_list(&mut self, act: impl FnOnce(&mut dyn Movable)) {
        if self.overlay == Some(Overlay::AddTo) {
            return self.desk.choices.as_mut().map_or((), |choices| act(choices));
        }
        if self.overlay == Some(Overlay::Themes) {
            act(&mut self.theme_list);
            return self.try_theme();
        }
        if self.overlay == Some(Overlay::Languages) {
            act(&mut self.language_list);
            return self.try_language();
        }
        match (self.tab, &mut self.open, &mut self.playlists) {
            (Tab::Search, ..) => act(&mut self.results),
            (Tab::Queue, ..) => act(&mut self.queue),
            (Tab::Playlists, Some(open), _) => act(&mut open.tracks),
            (Tab::Playlists, None, Some(playlists)) => act(playlists),
            (Tab::Playlists, None, None) => {}
            (Tab::Lyrics, ..) => act(&mut self.songbook),
        }
    }
}

/// What the machine on the deck needs to know about a song.
fn medium(track: &Track) -> Medium {
    let title = if track.title.is_empty() { say::deck::loading() } else { &track.title };
    Medium { title: title.into(), cover: track.cover.clone() }
}

/// The letter in the same place on a Latin keyboard, because every key here is named
/// after one. Whoever writes Russian does not have to switch for them.
fn latin(letter: char) -> char {
    const RUSSIAN: &str = "йцукенгшщзфывапролдячсмитьб";
    const LATIN: &str = "qwertyuiopasdfghjklzxcvbnm,";
    let small = letter.to_lowercase().next().unwrap_or(letter);
    match RUSSIAN.chars().position(|known| known == small).and_then(|at| LATIN.chars().nth(at)) {
        Some(latin) if small == letter => latin,
        Some(latin) => latin.to_ascii_uppercase(),
        None => letter,
    }
}

impl Purpose {
    /// Whether only the newest answer of this kind counts.
    fn is_question(&self) -> bool {
        !matches!(self, Self::Change(_) | Self::Other)
    }

    fn is_same_kind(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

/// Lets everything that scrolls, whatever it holds, move alike.
trait Movable {
    fn jump(&mut self, to: usize, height: usize);
    fn step(&mut self, by: isize, height: usize);
    fn roll(&mut self, by: isize, height: usize);
}

impl<T> Movable for List<T> {
    fn jump(&mut self, to: usize, height: usize) {
        self.select(to);
        self.reveal(height);
    }

    fn step(&mut self, by: isize, height: usize) {
        self.jump(self.selected.saturating_add_signed(by), height);
    }

    fn roll(&mut self, by: isize, height: usize) {
        self.scroll(by, height);
    }
}

impl Movable for Songbook {
    fn jump(&mut self, to: usize, _: usize) {
        self.reading = Some(to);
    }

    fn step(&mut self, by: isize, _: usize) {
        self.read(by);
    }

    fn roll(&mut self, by: isize, _: usize) {
        self.read(by.signum());
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{covers::tests::quarters, lyrics::Line, motion::LOADING, settings::Machine, ui};
    use ratatui::{Terminal, backend::TestBackend, style::Color};
    use ytmcli_protocol::Lyrics;

    pub fn track(id: &str, title: &str) -> Track {
        Track { id: id.into(), title: title.into(), artist: "Artist".into(), length: "3:00".into(), ..Track::default() }
    }

    pub fn songs(count: usize) -> Vec<Track> {
        (0..count).map(|at| track(&format!("id{at}"), &format!("Song {at}"))).collect()
    }

    pub fn playing() -> Player {
        Player { track: Some(track("id0", "Song 0")), playing: true, duration: 180.0, volume: 50, ..Player::default() }
    }

    /// Lyrics with a new line every ten seconds.
    fn words(lines: &[&str]) -> Words {
        let starts = (1..).map(|at| f64::from(at) * 10.0);
        let lines = starts.zip(lines).map(|(start, text)| Line { start, end: start + 5.0, text: text.to_string() });
        Words { lines: lines.collect(), is_timed: true, source: "Source: LRCLIB".into(), length_off: 0.0 }
    }

    fn song(id: &str, title: &str) -> Song {
        Song { id: id.into(), title: title.into(), artist: "Artist".into(), length: 180.0 }
    }

    /// An app together with the engine and terminal it believes to have.
    pub struct Stage {
        pub app: App,
        terminal: Terminal<TestBackend>,
        pub last_id: u64,
    }

    impl Stage {
        pub fn new(width: u16, height: u16) -> Self {
            let mut app =
                App::new(Instant::now(), Settings::default(), Themes::built_in(), Languages::built_in(), false);
            app.has_keychain = false;
            app.engine_message(EngineMessage::Session(Session::SignedOut));
            Self { app, terminal: Terminal::new(TestBackend::new(width, height)).unwrap(), last_id: 0 }
        }

        pub fn sent(&mut self) -> Vec<Command> {
            let mut sent = Vec::new();
            self.app
                .flush(|command| {
                    sent.push(command);
                    self.last_id += 1;
                    Ok::<_, ()>(self.last_id)
                })
                .unwrap();
            sent
        }

        pub fn answer(&mut self, id: u64, result: Result<Reply, String>) {
            self.app.engine_message(EngineMessage::Response(Response { id, result }));
        }

        pub fn press(&mut self, code: KeyCode) -> Vec<Command> {
            self.app.terminal_event(Event::Key(code.into()));
            self.sent()
        }

        pub fn typed(&mut self, text: &str) -> Vec<Command> {
            text.chars().flat_map(|character| self.press(KeyCode::Char(character))).collect()
        }

        pub fn screen(&mut self) -> String {
            self.terminal.draw(|frame| ui::draw(frame, &mut self.app)).unwrap();
            self.terminal.backend().to_string()
        }

        /// The same without what earlier screens have left behind wide letters.
        fn fresh_screen(&mut self) -> String {
            self.terminal.clear().unwrap();
            self.screen()
        }

        /// Clicks the first place where the screen shows this text.
        pub fn click(&mut self, text: &str) -> Vec<Command> {
            self.screen();
            let buffer = self.terminal.backend().buffer().clone();
            let rows = buffer.content.chunks(buffer.area.width.into());
            let lines: Vec<String> = rows.map(|row| row.iter().map(|cell| cell.symbol()).collect()).collect();
            let (row, line) = lines.iter().enumerate().find(|(_, line)| line.contains(text)).expect(text);
            let column = line[..line.find(text).unwrap()].chars().count();
            self.click_at(column as u16, row as u16)
        }

        fn click_at(&mut self, column: u16, row: u16) -> Vec<Command> {
            let kind = MouseEventKind::Down(MouseButton::Left);
            self.app.terminal_event(Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }));
            self.sent()
        }

        /// Lets time pass, as the event loop does.
        fn wait(&mut self, time: Duration) {
            self.app.advance(self.app.now + time);
        }

        pub fn sign_in(&mut self, premium: bool) {
            self.app.engine_message(EngineMessage::Session(Session::SignedIn { premium }));
        }

        pub fn with_results(count: usize) -> Self {
            let mut stage = Self::new(100, 30);
            stage.typed("x");
            stage.press(KeyCode::Enter);
            stage.answer(1, Ok(Reply::Tracks { title: "x".into(), tracks: songs(count) }));
            stage.screen();
            stage
        }
    }

    #[test]
    fn typing_searches_instead_of_controlling_the_music() {
        let mut stage = Stage::new(100, 30);
        assert_eq!(stage.typed("queen q"), []);
        assert_eq!(stage.press(KeyCode::Enter), [Command::Search("queen q".into())]);
        assert!(stage.screen().contains("Searching"));
        stage.answer(1, Ok(Reply::Tracks { title: "queen q".into(), tracks: songs(3) }));
        assert!(stage.screen().contains("Song 2"));
        stage.press(KeyCode::Down);
        assert_eq!(stage.press(KeyCode::Enter), [Command::PlayTrack { id: "id1".into(), playlist: None }]);
        stage.typed("q");
        assert_eq!(stage.app.exit, Some(Exit::Quit));
    }

    #[test]
    fn enter_works_even_when_typed_during_the_start() {
        let mut stage = Stage::new(100, 30);
        stage.typed("abba");
        stage.app.terminal_event(Event::Key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL)));
        assert_eq!(stage.sent(), [Command::Search("abba".into())]);
    }

    #[cfg(windows)]
    #[test]
    fn characters_behind_alt_gr_can_be_typed() {
        let mut stage = Stage::new(100, 30);
        let alt_gr = KeyModifiers::CONTROL | KeyModifiers::ALT;
        stage.app.terminal_event(Event::Key(KeyEvent::new(KeyCode::Char('@'), alt_gr)));
        assert_eq!(stage.press(KeyCode::Enter), [Command::Search("@".into())]);
    }

    #[test]
    fn only_the_newest_search_counts() {
        let mut stage = Stage::new(100, 30);
        stage.typed("a");
        stage.press(KeyCode::Enter);
        stage.typed("/b");
        assert_eq!(stage.press(KeyCode::Enter), [Command::Search("ab".into())]);
        stage.answer(1, Ok(Reply::Tracks { title: "a".into(), tracks: songs(1) }));
        assert_eq!(stage.app.searched, None);
        stage.answer(2, Ok(Reply::Tracks { title: "ab".into(), tracks: songs(2) }));
        assert_eq!(stage.app.results.items.len(), 2);
    }

    #[test]
    fn keys_control_the_music() {
        let mut stage = Stage::with_results(1);
        stage.app.engine_message(EngineMessage::Player(playing()));
        assert_eq!(
            stage.typed(" nbhlsr++-"),
            [
                Command::Toggle,
                Command::Next,
                Command::Previous,
                Command::SeekBy(-10.0),
                Command::SeekBy(10.0),
                Command::Shuffle,
                Command::Repeat,
                Command::SetVolume(55),
                Command::SetVolume(60),
                Command::SetVolume(55),
            ]
        );
    }

    #[test]
    fn everything_on_the_deck_can_be_clicked() {
        let mut stage = Stage::with_results(5);
        stage.app.engine_message(EngineMessage::Player(playing()));
        assert_eq!(stage.click("PAUSE"), [Command::Toggle]);
        assert_eq!(stage.click("NEXT ►►"), [Command::Next]);
        assert_eq!(stage.click("◄◄ BACK"), [Command::Previous]);
        assert_eq!(stage.click("SIGN IN"), [Command::SignIn { in_own_window: false }]);
        assert_eq!(stage.click("2 QUEUE"), []);
        assert_eq!(stage.app.tab, Tab::Queue);
        // The progress bar runs from the first to the last column of the deck.
        let bar = stage.app.targets.iter().find(|target| matches!(target.kind, TargetKind::Progress)).unwrap().area;
        assert_eq!(stage.click_at(bar.x, bar.y), [Command::SeekTo(0.0)]);
        assert_eq!(stage.click_at(bar.right() - 1, bar.y), [Command::SeekTo(180.0)]);
    }

    #[test]
    fn one_click_selects_and_two_play() {
        let mut stage = Stage::with_results(5);
        assert_eq!(stage.click("Song 3"), []);
        assert_eq!(stage.app.results.selected, 3);
        assert_eq!(stage.click("Song 3"), [Command::PlayTrack { id: "id3".into(), playlist: None }]);
        // Two slow clicks are not a double click.
        assert_eq!(stage.click("Song 2"), []);
        stage.app.now += DOUBLE_CLICK;
        assert_eq!(stage.click("Song 2"), []);
    }

    #[test]
    fn long_lists_scroll() {
        let mut stage = Stage::with_results(100);
        assert!(!stage.screen().contains("Song 99"));
        stage.press(KeyCode::End);
        assert!(stage.screen().contains("Song 99"));
        stage.press(KeyCode::Home);
        assert!(stage.screen().contains("Song 0 "));
        stage.app.act(Action::Scroll(3));
        assert!(!stage.screen().contains("Song 0 "));
        assert_eq!(stage.app.results.selected, 0);
    }

    #[test]
    fn playlists_load_when_someone_looks() {
        let mut stage = Stage::new(100, 30);
        stage.press(KeyCode::Esc);
        assert_eq!(stage.typed("3"), []);
        assert!(stage.screen().contains("Sign in with Google"));
        stage.app.engine_message(EngineMessage::Session(Session::SignedIn { premium: false }));
        assert_eq!(stage.sent(), [Command::Playlists]);
        let playlist = Playlist { id: "PL1".into(), title: "Road trip".into(), detail: String::new() };
        stage.answer(1, Ok(Reply::Playlists(vec![playlist])));
        assert_eq!(stage.typed("p"), [Command::PlayPlaylist("PL1".into())]);
        assert_eq!(stage.press(KeyCode::Enter), [Command::OpenPlaylist("PL1".into())]);
        stage.answer(3, Ok(Reply::Playlist { title: "Road trip".into(), visibility: None, tracks: songs(2) }));
        assert!(stage.screen().contains("Song 1"));
        assert_eq!(
            stage.press(KeyCode::Enter),
            [Command::PlayTrack { id: "id0".into(), playlist: Some("PL1".into()) }]
        );
        stage.press(KeyCode::Esc);
        assert!(stage.screen().contains("YOUR PLAYLISTS"));
        // Another account has other playlists.
        stage.app.engine_message(EngineMessage::Session(Session::SignedOut));
        assert!(stage.app.playlists.is_none());
    }

    #[test]
    fn the_queue_follows_the_music_unless_someone_is_browsing_it() {
        let mut stage = Stage::with_results(1);
        let queue = |current| EngineMessage::Queue(Queue { tracks: songs(50), current: Some(current) });
        stage.app.engine_message(queue(20));
        assert_eq!(stage.app.queue.selected, 20);
        stage.typed("2j");
        stage.app.engine_message(queue(30));
        assert_eq!(stage.app.queue.selected, 21);
        assert_eq!(stage.press(KeyCode::Enter), [Command::PlayQueueItem(21)]);
    }

    #[test]
    fn errors_are_shown_for_a_while() {
        let mut stage = Stage::with_results(1);
        stage.typed("n");
        stage.answer(2, Err("nothing is playing\u{1b}[2J".into()));
        assert!(stage.screen().contains("nothing is playing"));
        stage.app.now += NOTICE_TIME;
        assert!(!stage.screen().contains("nothing is playing"));
    }

    /// A stage with a song that has a cover, which is there already.
    fn with_cover(width: u16, height: u16) -> Stage {
        let mut stage = Stage::new(width, height);
        let mut tracks = songs(3);
        tracks[0].cover = "a".into();
        tracks[1].cover = "b".into();
        let player = Player { track: Some(tracks[0].clone()), ..playing() };
        stage.app.engine_message(EngineMessage::Queue(Queue { tracks, current: Some(0) }));
        stage.app.engine_message(EngineMessage::Player(player));
        stage.app.editing = false;
        stage.wait(LOADING);
        stage.screen();
        stage.wait(Duration::ZERO);
        stage.app.news(News::Cover("a".into(), quarters().into()));
        stage
    }

    #[test]
    fn a_click_on_its_name_changes_the_player() {
        let mut stage = Stage::with_results(1);
        stage.click("STEREO CASSETTE DECK");
        assert_eq!(stage.app.settings.machine, Machine::Record);
        // The mouse still points at it.
        assert!(stage.screen().contains("m ► CD PLAYER"));
        stage.app.mouse = None;
        for name in ["CD PLAYER", "DJ BOARD", "CASSETTE DECK"] {
            stage.typed("m");
            assert!(stage.screen().contains(&format!("STEREO {name}")), "{name}");
        }
        assert_eq!(stage.app.jobs, vec![Job::SaveSettings; 4]);
        assert!(stage.app.notice().is_none());

        let mut small = Stage::new(60, 16);
        small.app.editing = false;
        small.screen();
        small.typed("m");
        assert!(small.screen().contains("A larger window shows it: RECORD PLAYER"));
    }

    /// Longer than the cover needs to come or to go.
    const TURN: Duration = Duration::from_millis(600);

    fn point_at(stage: &mut Stage, column: u16, row: u16) {
        let modifiers = KeyModifiers::NONE;
        stage.app.terminal_event(Event::Mouse(MouseEvent { kind: MouseEventKind::Moved, column, row, modifiers }));
        stage.screen();
    }

    #[test]
    fn the_cover_only_comes_when_someone_wants_it() {
        let mut stage = with_cover(100, 30);
        let share = |stage: &mut Stage| {
            stage.screen();
            stage.wait(TURN);
            stage.screen();
            stage.app.motion.cover_share()
        };
        assert_eq!(share(&mut stage), 0.0);
        point_at(&mut stage, 10, 5);
        assert_eq!(share(&mut stage), 1.0);
        point_at(&mut stage, 60, 5);
        assert_eq!(share(&mut stage), 0.0);
        // Nobody hears about a mouse that has left the window.
        point_at(&mut stage, 10, 5);
        assert!(share(&mut stage) == 1.0 && stage.app.is_watchful());
        stage.wait(MOUSE_REST);
        assert_eq!(share(&mut stage), 0.0);
        assert!(!stage.app.is_watchful() && stage.app.jobs.iter().all(|job| *job != Job::SaveSettings));

        // The button keeps it there, and another click sends it away.
        stage.click("COVER ○");
        assert!(share(&mut stage) == 1.0 && stage.app.settings.shows_cover);
        stage.click("COVER ●");
        assert!(share(&mut stage) == 0.0 && !stage.app.settings.shows_cover);
        stage.typed("C");
        assert_eq!(share(&mut stage), 1.0);
        // So does a click on the picture, although the mouse is still there.
        point_at(&mut stage, 10, 5);
        stage.app.act(Action::Cover);
        assert_eq!(share(&mut stage), 0.0);
        point_at(&mut stage, 60, 5);
        point_at(&mut stage, 10, 5);
        assert_eq!(share(&mut stage), 1.0);
        // Another machine shows itself first.
        stage.typed("m");
        assert_eq!(share(&mut stage), 0.0);

        let mut empty = Stage::with_results(1);
        assert!(!empty.screen().contains("COVER"));
        empty.typed("C");
        assert!(empty.screen().contains("no cover without a song") && !empty.app.settings.shows_cover);
        let mut small = with_cover(60, 16);
        small.typed("C");
        assert!(small.screen().contains("The cover needs a larger window"));
    }

    #[test]
    fn nothing_jumps_while_the_cover_comes_and_goes() {
        const FRAME: Duration = Duration::from_millis(16);
        for machine in Machine::ALL {
            let mut stage = with_cover(100, 40);
            stage.app.settings.machine = machine;
            let mut shares = Vec::new();
            // The mouse leaves again before the cover is there.
            for (column, frames) in [(20, 12), (70, 5), (20, 40), (70, 40)] {
                point_at(&mut stage, column, 6);
                for _ in 0..frames {
                    stage.wait(FRAME);
                    stage.screen();
                    shares.push(stage.app.motion.cover_share());
                }
                assert!(frames < 40 || !stage.app.motion.is_gliding());
            }
            let largest = shares.windows(2).map(|pair| (pair[0] - pair[1]).abs()).fold(0.0, f64::max);
            assert!(largest < 0.05, "{machine:?}: {largest}");
            assert!((shares.last(), shares[56]) == (Some(&0.0), 1.0), "{machine:?}");
        }
    }

    #[test]
    fn no_letters_stay_behind_the_cover() {
        for (width, height) in [(84, 24), (100, 40)] {
            for machine in Machine::ALL {
                let mut stage = with_cover(width, height);
                stage.app.settings.machine = machine;
                let place = Rect { x: 2, y: 2, width: if height == 40 { 40 } else { 30 }, height: 7 };
                let has_letters = |stage: &mut Stage| {
                    stage.screen();
                    let buffer = stage.terminal.backend().buffer();
                    let is_block = |character: char| character == ' ' || ('\u{2580}'..='\u{259f}').contains(&character);
                    place.positions().any(|at| !buffer[at].symbol().chars().all(is_block))
                };
                assert_eq!(has_letters(&mut stage), [Machine::Cassette, Machine::Decks].contains(&machine));
                point_at(&mut stage, 20, 6);
                stage.wait(TURN);
                // Terminals with a minimum contrast would show them again.
                assert!(!has_letters(&mut stage), "{machine:?}");
            }
        }
    }

    /// The cassette shows the cover without being asked.
    #[test]
    fn the_cover_is_printed_on_the_cassette() {
        let mut stage = with_cover(100, 40);
        stage.screen();
        stage.wait(TURN);
        stage.screen();
        let buffer = stage.terminal.backend().buffer();
        // Left and right of the window, in its upper and its lower half.
        let colors = [(6, 5), (36, 5), (6, 8), (36, 8)].map(|place| buffer[place].bg);
        let expected = [(255, 0, 0), (0, 255, 0), (0, 0, 255), (255, 255, 255)];
        assert_eq!(colors, expected.map(|(red, green, blue)| Color::Rgb(red, green, blue)));
    }

    #[test]
    fn the_cover_only_turns_where_something_turns() {
        // Halfway, its four colours are where they belong: red, green, blue and white.
        for machine in [Machine::Cassette, Machine::Disc] {
            let mut stage = with_cover(100, 40);
            stage.app.settings.machine = machine;
            stage.screen();
            stage.wait(TURN);
            stage.app.motion.disc = 7.3;
            point_at(&mut stage, 20, 6);
            stage.wait(Duration::from_millis(300));
            stage.screen();
            let buffer = stage.terminal.backend().buffer();
            let colors = [(20, 5), (24, 5), (20, 8), (24, 8)].map(|place| buffer[place].bg);
            let expected = [(255, 0, 0), (0, 255, 0), (0, 0, 255), (255, 255, 255)];
            assert_eq!(colors, expected.map(|(red, green, blue)| Color::Rgb(red, green, blue)), "{machine:?}");
        }
    }

    #[test]
    fn covers_are_only_fetched_where_they_can_be_seen() {
        let orders = |stage: &Stage| {
            let is_order = |job: &&Job| matches!(job, Job::FindCover(_));
            stage.app.jobs.iter().filter(is_order).cloned().collect::<Vec<_>>()
        };
        assert_eq!(orders(&with_cover(70, 30)), []);
        // The next one comes early, so that it is there when its song begins.
        assert_eq!(orders(&with_cover(100, 30)), ["a", "b"].map(|cover| Job::FindCover(cover.into())));
    }

    #[test]
    fn sharp_covers_step_back_behind_dialogs() {
        let mut stage = with_cover(100, 30);
        stage.typed("C");
        for (way, place) in [(None, None), (Some(Way::Iterm), Some((10, 2))), (Some(Way::Kitty), Some((0, 0)))] {
            stage.app.images = way;
            stage.screen();
            stage.wait(TURN);
            let screen = stage.screen();
            let area = stage.app.pictures.first().map(|picture| picture.area);
            assert_eq!(area, place.map(|(x, y)| Rect::new(x, y, 14, 7)), "{way:?}");
            assert_eq!(screen.contains('\u{10EEEE}'), way == Some(Way::Kitty));
            stage.typed(",");
            assert!(!stage.screen().contains('\u{10EEEE}') && stage.app.pictures.is_empty());
            stage.press(KeyCode::Esc);
        }
        // Those who like the blocks better can have them.
        stage.typed(",c");
        stage.press(KeyCode::Esc);
        stage.screen();
        assert!(stage.app.settings.coarse_covers && stage.app.pictures.is_empty());
    }

    #[test]
    fn themes_can_be_tried_before_one_is_kept() {
        let mut stage = Stage::with_results(3);
        let theme = |stage: &Stage| stage.app.theme.name.clone();
        let names: Vec<_> = stage.app.themes.entries.iter().map(|entry| entry.item.name.clone()).collect();
        stage.typed("t");
        assert!(stage.screen().contains("by Arcphysx") && stage.screen().contains("keep this theme"));
        stage.typed("jj");
        assert_eq!(theme(&stage), names[2]);
        stage.press(KeyCode::Esc);
        assert_eq!((theme(&stage), stage.app.settings.theme.as_str()), (names[0].clone(), ""));

        stage.typed("t");
        stage.click(&names[3]);
        assert_eq!(theme(&stage), names[3]);
        assert!(stage.app.jobs.is_empty());
        stage.click(&names[3]);
        assert_eq!((stage.app.overlay, stage.app.jobs.clone()), (None, vec![Job::SaveSettings]));
        assert_eq!(stage.app.themes.find(&stage.app.settings.theme).name, names[3]);

        // Another tab closes the list and brings the kept one back.
        stage.typed(",t");
        assert_eq!(theme(&stage), names[3]);
        stage.typed("g");
        assert_eq!(theme(&stage), names[0]);
        stage.click("QUEUE");
        assert_eq!((stage.app.overlay, stage.app.tab, theme(&stage)), (None, Tab::Queue, names[3].clone()));
    }

    #[test]
    fn the_sign_in_says_what_to_do() {
        let mut stage = Stage::new(100, 30);
        stage.app.engine_message(EngineMessage::Session(Session::WindowOpen));
        assert!(stage.screen().contains("Sign in inside the new window. It closes by itself"));
        stage.app.engine_message(EngineMessage::Session(Session::SignedOut));
        assert!(stage.screen().contains("Nobody has signed in. Press i to try again"));
        stage.app.engine_message(EngineMessage::Session(Session::WindowOpen));
        stage.sign_in(false);
        assert!(!stage.screen().contains("Nobody has signed in"));
    }

    #[test]
    fn every_window_size_can_be_drawn() {
        let sizes = [(1, 1), (39, 11), (40, 12), (41, 13), (60, 16), (83, 24), (84, 24), (84, 23), (96, 35), (200, 60)];
        let machines = Machine::ALL.into_iter().cycle();
        for ((width, height), machine) in sizes.into_iter().zip(machines) {
            for session in
                [Session::Loading, Session::SignedOut, Session::SignedIn { premium: true }, Session::WindowOpen]
            {
                let mut stage = Stage::new(width, height);
                stage.app.engine_message(EngineMessage::Session(session));
                stage.app.settings.machine = machine;
                let long = "とても長い曲名 ".repeat(20);
                stage.app.engine_message(EngineMessage::Player(Player { track: Some(track("a", &long)), ..playing() }));
                stage.app.input.insert(&long);
                stage.screen();
                stage.app.results.items = vec![track("a", &long); 80];
                stage.app.searched = Some(long);
                let lyrics = words(&["a", "", &"très long ".repeat(40)]);
                stage.app.update = Update::Available("9.9.9".into());
                for (tab, is_timed) in Tab::ALL.into_iter().map(|tab| (tab, true)).chain([(Tab::Lyrics, false)]) {
                    stage.app.show_lyrics("a", vec![Words { is_timed, ..lyrics.clone() }]);
                    stage.app.act(Action::Show(tab));
                    for overlay in [
                        None,
                        Some(Overlay::Help),
                        Some(Overlay::SignOut),
                        Some(Overlay::Settings),
                        Some(Overlay::Themes),
                        Some(Overlay::Update),
                    ] {
                        stage.app.overlay = overlay;
                        stage.wait(Duration::from_millis(200));
                        stage.screen();
                    }
                    stage.app.overlay = None;
                }
            }
        }
    }

    #[test]
    fn every_player_can_be_drawn_at_any_moment() {
        for (width, height) in [(84, 24), (100, 40)] {
            for machine in Machine::ALL {
                for (way, is_covered) in
                    [(None, false), (None, true), (Some(Way::Kitty), true), (Some(Way::Iterm), true)]
                {
                    let mut stage = with_cover(width, height);
                    (stage.app.settings.machine, stage.app.images) = (machine, way);
                    stage.app.settings.shows_cover = is_covered;
                    for number in [1, 2] {
                        let track = stage.app.queue.items[number].clone();
                        let player = Player { track: Some(track), position: 179.0, ..playing() };
                        stage.app.engine_message(EngineMessage::Player(player));
                        for _ in 0..30 {
                            stage.app.engine_message(EngineMessage::Levels(vec![100; 16]));
                            stage.wait(Duration::from_millis(50));
                            stage.screen();
                            let is_inside =
                                |picture: &Picture| picture.area.right() <= width && picture.area.bottom() <= height;
                            assert!(stage.app.pictures.iter().all(is_inside));
                        }
                    }
                    stage.app.disconnected();
                    stage.wait(Duration::from_millis(50));
                    stage.screen();
                }
            }
        }
    }

    #[test]
    fn signing_out_asks_first() {
        let mut stage = Stage::with_results(1);
        assert_eq!(stage.typed("o"), []);
        assert!(stage.app.overlay.is_none() && stage.screen().contains("You are not signed in"));
        stage.sign_in(false);
        stage.wait(NOTICE_TIME);
        assert!(!stage.screen().contains("PREMIUM"));
        assert_eq!(stage.click("o SIGN OUT"), []);
        assert!(stage.screen().contains("Sign out of your Google account?"));
        assert_eq!(stage.press(KeyCode::Esc), []);
        assert!(stage.app.overlay.is_none());
        stage.typed("o");
        // Nothing behind the question reacts.
        assert_eq!(stage.typed("sr "), []);
        stage.app.engine_message(EngineMessage::Player(playing()));
        assert_eq!(stage.press(KeyCode::Enter), []);
        assert_eq!(std::mem::take(&mut stage.app.jobs), [Job::StartOver]);
        assert!(stage.screen().contains("Signing out…"));

        // Nothing of the account stays on the screen.
        stage.app.disconnected();
        stage.wait(Duration::from_secs(2));
        let screen = stage.screen();
        assert!(stage.app.player.track.is_none() && !screen.contains("Song 0") && screen.contains("TUNING IN"));
        stage.app.connected();
        assert!(stage.screen().contains("You are signed out."));
    }

    #[test]
    fn signing_out_works_in_every_state() {
        for session in [Session::Offline, Session::Loading, Session::WindowOpen] {
            let mut stage = Stage::with_results(1);
            stage.app.engine_message(EngineMessage::Session(session));
            stage.typed("oy");
            assert_eq!(stage.app.jobs, [Job::StartOver]);
        }
    }

    #[test]
    fn the_credit_leads_to_the_project() {
        let mut stage = Stage::new(100, 32);
        for place in ["by Arcphysx ─", "made by Arcphysx"] {
            assert_eq!(stage.click(place), []);
            assert_eq!(std::mem::take(&mut stage.app.jobs), [Job::ShowPage(web::PROJECT)], "{place}");
        }
        assert!(stage.screen().contains("Opening https://github.com/arcphysx/ytmcli in"));
        stage.app.news(News::NotShown(web::PROJECT));
        assert!(stage.screen().contains("The address is https://github.com/arcphysx/ytmcli"));
        stage.app.act(Action::Help);
        stage.click("made by Arcphysx · Not");
        assert_eq!((stage.app.overlay, &stage.app.jobs[..]), (Some(Overlay::Help), &[Job::ShowPage(web::PROJECT)][..]));
    }

    /// A folder of its own for each test, with this language in it.
    fn with_language(stage: &mut Stage, name: &str, text: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("ytm-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("xx.toml"), text).unwrap();
        stage.app.languages = Languages::load_from(folder.clone());
        folder
    }

    #[test]
    fn languages_can_be_tried_before_one_is_kept() {
        let mut stage = Stage::with_results(3);
        let text = "name = \"Mirror\"\nenglish = \"Mirrored\"\n[tabs]\nsearch = \"HCRAES\"\n";
        let folder = with_language(&mut stage, "try", text);
        stage.typed("L");
        let screen = stage.screen();
        assert!(screen.contains("Automatic") && screen.contains("Mirrored") && screen.contains("1 SEARCH"));
        // Behind the automatic one and English.
        stage.typed("jj");
        assert!(stage.screen().contains("1 HCRAES") && stage.screen().contains("2 QUEUE"));
        stage.press(KeyCode::Esc);
        assert!(stage.screen().contains("1 SEARCH") && stage.app.settings.language.is_empty());

        // The settings show it, and the way back is easy to find in any language.
        stage.typed(",l");
        stage.click("Mirror ");
        stage.press(KeyCode::Enter);
        assert_eq!((stage.app.overlay, stage.app.settings.language.as_str()), (None, "xx"));
        assert_eq!(stage.app.jobs, [Job::SaveSettings]);
        assert!(stage.screen().contains("ytmcli speaks Mirror now."));
        stage.typed(",");
        assert!(stage.screen().contains("‹ MIRROR ›"));
        stage.press(KeyCode::Esc);

        // Whoever works on a language sees every change, but no mistake ruins the screen.
        let write = |stage: &mut Stage, text: &str| {
            std::fs::write(folder.join("xx.toml"), text).unwrap();
            let later = SystemTime::now() + Duration::from_secs(5);
            std::fs::File::options().write(true).open(folder.join("xx.toml")).unwrap().set_modified(later).unwrap();
            stage.wait(FILE_CHECK);
        };
        write(&mut stage, "name = ");
        assert!(stage.screen().contains("xx.toml: line 1") && stage.screen().contains("1 HCRAES"));
        write(&mut stage, &text.replace("HCRAES", "FIND"));
        assert!(stage.screen().contains("1 FIND"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Every screen and dialog, by name, with a song that plays and an open playlist.
    fn screens(stage: &mut Stage) -> Vec<(&'static str, String)> {
        let mut shown = Vec::new();
        let app = &mut stage.app;
        app.engine_message(EngineMessage::Session(Session::SignedOut));
        shown.push(("start", stage.fresh_screen()));
        stage.sign_in(true);
        stage.app.engine_message(EngineMessage::Player(playing()));
        stage.app.engine_message(EngineMessage::Queue(Queue { tracks: songs(3), current: Some(0) }));
        stage.app.results = List::new(songs(3));
        stage.app.editing = false;
        shown.push(("search", stage.fresh_screen()));
        for (name, tab) in [("queue", Tab::Queue), ("lyrics", Tab::Lyrics), ("playlists", Tab::Playlists)] {
            stage.app.act(Action::Show(tab));
            shown.push((name, stage.fresh_screen()));
        }
        let playlist = |title: &str| Playlist { id: "PL1".into(), title: title.into(), detail: "3 songs".into() };
        stage.app.playlists = Some(List::new(vec![playlist("Road trip"), playlist("Focus")]));
        shown.push(("library", stage.fresh_screen()));
        let (title, tracks) = ("Road trip".into(), List::new(songs(3)));
        let visibility = Some(Visibility::Private);
        stage.app.open = Some(OpenPlaylist { id: "PL1".into(), title, visibility, tracks });
        shown.push(("playlist", stage.fresh_screen()));
        stage.app.desk =
            Desk { song: Some(track("id0", "Song 0")), playlist: playlist("Road trip"), visibility, ..Desk::default() };
        stage.app.has_keychain = true;
        stage.app.can_update = true;
        stage.app.images = Some(Way::Kitty);
        stage.app.update = Update::Available("9.9.9".into());
        for (name, overlay) in [
            ("help", Overlay::Help),
            ("sign out", Overlay::SignOut),
            ("keychain", Overlay::Keychain { sign_in: true }),
            ("add to", Overlay::AddTo),
            ("change", Overlay::Playlist),
            ("delete", Overlay::Delete),
            ("name", Overlay::Name),
            ("update", Overlay::Update),
        ] {
            stage.app.open_overlay(overlay);
            shown.push((name, stage.fresh_screen()));
        }
        stage.app.desk.visibility = None;
        stage.app.open_overlay(Overlay::Delete);
        shown.push(("leave", stage.fresh_screen()));
        stage.app.open_overlay(Overlay::Settings);
        for row in 0..stage.app.choices(Overlay::Settings).len() {
            stage.app.focus = row;
            shown.push(("settings", stage.fresh_screen()));
        }
        stage.app.overlay = None;
        stage.app.act(Action::Themes);
        shown.push(("themes", stage.fresh_screen()));
        stage.app.act(Action::Languages);
        shown.push(("languages", stage.fresh_screen()));
        stage.app.overlay = None;
        shown
    }

    /// Long words may leave something out in a small window, but not in a usual one.
    #[test]
    fn every_language_fits_on_the_screen() {
        const WHOLE: [(&str, &[&str]); 14] = [
            ("start", &["tabs.", "header.guest", "header.sign_in", "deck.insert", "deck.empty", "lists.welcome"]),
            ("search", &["deck.playing", "deck.cover", "deck.shuffle", "deck.repeat", "deck.volume", "footer.add"]),
            ("library", &["lists.your_playlists", "footer.open", "footer.play_all", "footer.new", "footer.delete"]),
            ("playlist", &["footer.take_out", "footer.move_song", "footer.back"]),
            ("help", &["help."]),
            ("sign out", &["sign_out.", "header.sign_out", "dialogs.cancel"]),
            ("keychain", &["keychain.title", "keychain.question", "keychain.recommended", "keychain.enter_opens"]),
            ("add to", &["playlists.add_title", "playlists.looking", "lists.new_playlist", "dialogs.cancel"]),
            (
                "change",
                &["playlists.change_title", "playlists.link", "playlists.now", "playlists.rename", "dialogs.close"],
            ),
            ("delete", &["playlists.delete", "playlists.delete_about", "dialogs.cancel"]),
            ("leave", &["playlists.leave", "playlists.leave_about"]),
            ("update", &["update.now", "update.later", "update.always"]),
            (
                "settings",
                &["settings.theme", "settings.language", "settings.updates", "settings.sign_in", "settings.keys"],
            ),
            ("languages", &["lists.languages", "lists.automatic", "footer.keep_language", "footer.cancel"]),
        ];
        let mut cut = Vec::new();
        for entry in &Languages::built_in().entries {
            for (width, height) in [(1, 1), (40, 12), (60, 16), (80, 24), (120, 40), (100, 34)] {
                let mut stage = Stage::new(width, height);
                stage.app.settings.language.clone_from(&entry.id);
                stage.app.speak(&entry.id);
                let screens = screens(&mut stage);
                if width < 100 {
                    continue;
                }
                for (name, texts) in WHOLE {
                    let (_, screen) = screens.iter().find(|(known, _)| *known == name).expect(name);
                    let texts = texts.iter().flat_map(|part| language::tests::named(part));
                    // The pieces around a value, because that can be anything.
                    let lacks = |text: &&str| !text.split(['{', '}']).step_by(2).all(|part| screen.contains(part));
                    cut.extend(texts.filter(lacks).map(|text| format!("{} {width} {name}: {text}\n", entry.id)));
                }
            }
        }
        assert!(cut.is_empty(), "\n{}", cut.concat());
    }

    #[test]
    fn keys_work_on_a_russian_keyboard_too() {
        let mut stage = Stage::with_results(3);
        stage.app.engine_message(EngineMessage::Player(playing()));
        assert_eq!(stage.typed("ты"), [Command::Next, Command::Shuffle]);
        stage.typed("Д");
        assert_eq!(stage.app.overlay, Some(Overlay::Languages));
        stage.press(KeyCode::Esc);
        // What is typed stays as it is.
        stage.typed("/");
        stage.app.input.clear();
        stage.typed("тыД");
        assert_eq!(stage.app.input.text(), "тыД");
    }

    #[test]
    fn premium_gets_a_badge() {
        let mut stage = Stage::with_results(1);
        stage.sign_in(true);
        assert!(stage.screen().contains("★ PREMIUM"));
    }

    #[test]
    fn music_keys_work_even_while_typing() {
        let mut stage = Stage::new(100, 30);
        stage.app.engine_message(EngineMessage::Player(playing()));
        stage.typed("abc");
        assert_eq!(stage.press(KeyCode::F(8)), [Command::Toggle]);
        assert_eq!(stage.press(KeyCode::F(9)), [Command::Next]);
        assert_eq!(stage.press(KeyCode::F(7)), [Command::Previous]);
        stage.press(KeyCode::F(2));
        assert_eq!((stage.app.tab, stage.app.input.text().as_str()), (Tab::Queue, "abc"));
    }

    #[test]
    fn lyrics_load_when_someone_looks_and_follow_the_song() {
        let mut stage = Stage::with_results(1);
        stage.app.engine_message(EngineMessage::Player(playing()));
        stage.screen();
        assert_eq!(stage.app.jobs, [], "nobody hears about the song yet");
        stage.typed("4");
        assert_eq!(std::mem::take(&mut stage.app.jobs), [Job::FindLyrics(song("id0", "Song 0"))]);
        assert!(stage.screen().contains("Looking for the lyrics"));
        let lyrics = words(&["First line", "Second line", "Third line"]);
        stage.app.news(News::Lyrics { song: "id0".into(), result: Ok(vec![lyrics]) });
        stage.app.engine_message(EngineMessage::Player(Player { position: 21.0, ..playing() }));
        stage.wait(Duration::from_secs(1));
        assert_eq!(stage.app.songbook.current, Some(1));
        let screen = stage.screen();
        assert!(screen.contains("Second line") && screen.contains("Source: LRCLIB"));
        // The music moves on between two reports of the engine.
        assert!((stage.app.position() - 22.0).abs() < 0.01);
        // A click on a line sings from there, and so does enter while reading.
        assert_eq!(stage.click("First line"), [Command::SeekTo(10.0)]);
        stage.press(KeyCode::Down);
        assert_eq!(stage.press(KeyCode::Enter), [Command::SeekTo(30.0)]);
        assert_eq!(stage.app.songbook.reading, None);
        // Late news about another song changes nothing.
        stage.app.news(News::Lyrics { song: "old".into(), result: Ok(Vec::new()) });
        assert!(stage.app.songbook.words.is_some());
    }

    #[test]
    fn lyrics_without_timing_say_so_and_stand_still() {
        let mut stage = Stage::with_results(1);
        stage.app.engine_message(EngineMessage::Player(playing()));
        stage.typed("4");
        stage.app.news(News::Lyrics { song: "id0".into(), result: Ok(Vec::new()) });
        assert_eq!(stage.sent(), [Command::Lyrics("id0".into())]);
        assert!(stage.screen().contains("Looking for the lyrics"));
        let lines = (0..60).map(|at| format!("Line {at}.")).collect();
        stage.answer(2, Ok(Reply::Lyrics(Lyrics { lines, source: "Source: Someone".into() })));
        stage.app.engine_message(EngineMessage::Player(Player { position: 90.0, ..playing() }));
        stage.wait(Duration::from_secs(1));
        let screen = stage.screen();
        for text in ["Timing is not available for this song", "Line 0.", "Line 1.", "Source: Someone"] {
            assert!(screen.contains(text), "{text}\n{screen}");
        }
        // There is no place in the song to jump to.
        assert_eq!((stage.click("Line 1."), stage.press(KeyCode::Enter)), (vec![], vec![]));
        stage.press(KeyCode::Down);
        assert_eq!(stage.press(KeyCode::Enter), []);
        stage.wait(Duration::from_secs(1));
        let screen = stage.screen();
        assert!(!screen.contains("Line 0.") && screen.contains("Line 1.") && !screen.contains("sing from here"));
        assert!(screen.contains("Timing is not available for this song"));
        // Scrolling comes to its end even while nothing plays.
        stage.app.engine_message(EngineMessage::Player(Player { playing: false, ..playing() }));
        let calm_down = |stage: &mut Stage| {
            for _ in 0..5 {
                stage.wait(Duration::from_secs(1));
                stage.screen();
            }
            assert!(!stage.app.is_animated());
        };
        calm_down(&mut stage);
        stage.press(KeyCode::Down);
        stage.wait(Duration::from_millis(20));
        stage.screen();
        assert!(stage.app.is_animated());
        calm_down(&mut stage);
        // The last page stays full, and the way back starts at once.
        for _ in 0..80 {
            stage.press(KeyCode::Down);
        }
        stage.screen();
        calm_down(&mut stage);
        let last = stage.app.songbook.reading.unwrap();
        assert!(last < 59 && stage.screen().contains("Line 59.") && stage.screen().contains(&format!("Line {last}.")));
        stage.press(KeyCode::Up);
        stage.wait(Duration::from_secs(1));
        assert!(!stage.screen().contains("Line 59."));
    }

    #[test]
    fn songs_without_lyrics() {
        let mut stage = Stage::with_results(1);
        stage.app.engine_message(EngineMessage::Player(playing()));
        stage.typed("4");
        stage.app.news(News::Lyrics { song: "id0".into(), result: Ok(Vec::new()) });
        stage.sent();
        stage.answer(2, Err("YouTube Music has no lyrics for this song".into()));
        assert!(stage.screen().contains("There are no lyrics for this song"));
        stage.app.jobs.clear();
        stage.typed("4");
        assert_eq!(stage.app.jobs, [], "the answer would be the same");
        // Another song is another chance.
        stage.app.engine_message(EngineMessage::Player(Player { track: Some(track("id1", "Song 1")), ..playing() }));
        stage.wait(Duration::from_millis(50));
        let search = [Job::FindLyrics(song("id1", "Song 1"))];
        assert_eq!(std::mem::take(&mut stage.app.jobs), search);
        // Without LRCLIB, there may still be something to read, and a way to try again.
        stage.app.news(News::Lyrics { song: "id1".into(), result: Err("LRCLIB can't be reached".into()) });
        assert_eq!(stage.sent(), [Command::Lyrics("id1".into())]);
        stage.answer(3, Ok(Reply::Lyrics(Lyrics { lines: vec!["Hello".into()], source: String::new() })));
        let screen = stage.screen();
        assert!(screen.contains("LRCLIB can't be reached") && screen.contains("Hello"));
        stage.typed("4");
        assert_eq!(std::mem::take(&mut stage.app.jobs), search);
        stage.app.news(News::Lyrics { song: "id1".into(), result: Err("LRCLIB can't be reached".into()) });
        stage.sent();
        stage.answer(4, Err("offline".into()));
        assert!(stage.screen().contains("LRCLIB can't be reached."));
    }

    /// An app that was installed and has just heard about a new version.
    fn with_update(updates: Updates) -> Stage {
        let mut stage = Stage::with_results(1);
        stage.app.settings.updates = updates;
        stage.app.can_update = true;
        stage.app.next_check = Some(stage.app.now);
        stage.wait(Duration::from_millis(50));
        if updates != Updates::Off {
            assert_eq!(stage.app.jobs, [Job::CheckForUpdate]);
            stage.app.jobs.clear();
            stage.app.news(News::Newest(Ok(Some("9.9.9".into()))));
        }
        stage.wait(Duration::from_millis(50));
        stage
    }

    #[test]
    fn a_new_version_asks_and_installs_itself() {
        let mut stage = with_update(Updates::Ask);
        assert!(stage.screen().contains("Version 9.9.9 is here!"));
        // A key that was meant for something else.
        stage.typed("u");
        assert_eq!(stage.app.jobs, []);
        stage.wait(DIALOG_GUARD);
        assert_eq!(stage.click("u UPDATE NOW"), []);
        assert_eq!(stage.app.jobs, [Job::Install("9.9.9".into())]);
        // Asking twice changes nothing.
        stage.typed("u");
        assert_eq!(stage.app.jobs.len(), 1);
        stage.app.news(News::Downloaded(42));
        assert!(stage.screen().contains("42%"));
        stage.app.news(News::Installed(Ok("9.9.9".into())));
        assert_eq!(stage.app.exit, Some(Exit::Restart));
    }

    #[test]
    fn later_means_later() {
        let mut stage = with_update(Updates::Ask);
        stage.wait(DIALOG_GUARD);
        stage.click("l LATER");
        assert!(stage.app.overlay.is_none() && stage.app.settings.ask_again_at > 0);
        assert_eq!(stage.app.jobs, [Job::SaveSettings]);
        stage.wait(NOTICE_TIME);
        assert!(stage.screen().contains("u UPDATE"));
        // The next start stays quiet, but the button is there.
        let settings = stage.app.settings.clone();
        stage.app = App::new(Instant::now(), settings, Themes::built_in(), Languages::built_in(), true);
        stage.app.news(News::Newest(Ok(Some("9.9.9".into()))));
        stage.wait(Duration::from_secs(5));
        assert!(stage.app.overlay.is_none() && stage.screen().contains("u UPDATE"));
    }

    #[test]
    fn the_question_waits_until_nobody_types() {
        let mut stage = Stage::new(100, 30);
        stage.typed("abb");
        stage.app.news(News::Newest(Ok(Some("9.9.9".into()))));
        stage.wait(Duration::from_millis(500));
        assert!(stage.app.overlay.is_none());
        stage.wait(CALM);
        assert_eq!(stage.app.overlay, Some(Overlay::Update));
    }

    #[test]
    fn automatic_updates_do_not_disturb() {
        let mut stage = with_update(Updates::Automatic);
        assert_eq!(stage.app.jobs, [Job::Install("9.9.9".into())]);
        assert!(stage.app.overlay.is_none());
        stage.app.news(News::Installed(Ok("9.9.9".into())));
        assert_eq!(stage.app.exit, None);
        assert!(stage.screen().contains("Version 9.9.9 is installed"));
        stage.typed("u");
        assert_eq!(stage.app.exit, Some(Exit::Restart));
        let stage = with_update(Updates::Off);
        assert_eq!((&stage.app.jobs[..], &stage.app.update), (&[][..], &Update::None));
    }

    #[test]
    fn a_failed_update_can_be_tried_again() {
        let mut stage = with_update(Updates::Ask);
        stage.wait(DIALOG_GUARD);
        stage.press(KeyCode::Enter);
        stage.app.news(News::Installed(Err("the download is damaged".into())));
        assert!(stage.screen().contains("The update failed: the download is damaged"));
        assert_eq!(stage.app.update, Update::Available("9.9.9".into()));
    }

    #[test]
    fn on_macos_signing_in_asks_where_that_is_kept() {
        let mut stage = Stage::new(100, 30);
        stage.app.has_keychain = true;
        stage.app.editing = false;
        assert_eq!(stage.typed("i"), []);
        let screen = stage.screen();
        assert!(screen.contains("▸ 1 Private folder") && screen.contains("RECOMMENDED"), "{screen}");
        assert_eq!(stage.press(KeyCode::Enter), [Command::SignIn { in_own_window: false }]);
        assert!(stage.app.overlay.is_none() && stage.app.exit.is_none() && stage.app.jobs.is_empty());

        // The other place needs another engine, which then signs in.
        stage.typed("i");
        stage.press(KeyCode::Down);
        assert!(stage.screen().contains("This stops the music and opens the sign-in window."));
        assert_eq!(stage.press(KeyCode::Enter), []);
        assert_eq!(stage.app.jobs, [Job::SaveSettings, Job::StartOver]);
        assert!(stage.app.settings.keychain);

        // If the choice can't be saved, everything stays as it was.
        stage.app.jobs.remove(0);
        stage.app.news(News::NotSaved("disk full".into()));
        assert!(stage.app.jobs.is_empty() && !stage.app.settings.keychain && !stage.app.signs_in);
    }

    #[test]
    fn the_keychain_can_be_chosen_later() {
        let mut stage = Stage::new(100, 30);
        stage.app.has_keychain = true;
        stage.app.settings.keychain = true;
        stage.app.editing = false;
        stage.typed(",");
        assert!(stage.screen().contains("‹ MACOS KEYCHAIN ›"));
        stage.typed("k");
        assert!(stage.screen().contains("▸ 2 macOS keychain"));
        stage.press(KeyCode::Enter);
        assert!(stage.app.overlay.is_none() && stage.app.exit.is_none() && stage.app.jobs.is_empty());

        stage.sign_in(false);
        stage.typed(",k");
        assert_eq!(stage.click("Private folder"), []);
        assert!(!stage.app.settings.keychain);
        assert_eq!(stage.app.jobs, [Job::SaveSettings, Job::StartOver]);
    }

    #[test]
    fn a_fresh_engine_signs_in_once() {
        let mut stage = Stage::new(100, 30);
        let session = |stage: &mut Stage, session| stage.app.engine_message(EngineMessage::Session(session));
        stage.app.has_keychain = true;
        stage.app.act(Action::SignIn);
        stage.app.act(Action::KeepSignIn { in_keychain: true });
        // What was meant for the old engine is not for the new one.
        stage.app.act(Action::Shuffle);
        stage.app.disconnected();
        stage.app.connected();
        session(&mut stage, Session::Loading);
        assert_eq!(stage.sent(), []);
        session(&mut stage, Session::SignedOut);
        assert_eq!(stage.sent(), [Command::SignIn { in_own_window: false }]);
        session(&mut stage, Session::WindowOpen);
        session(&mut stage, Session::SignedOut);
        assert_eq!(stage.sent(), []);
    }

    #[test]
    fn whoever_comes_from_an_old_version_learns_why_they_are_a_guest() {
        const HINT: &str = "Press i to sign in once more.";
        let mut stage = Stage::new(100, 30);
        stage.app.had_browser = true;
        stage.app.engine_message(EngineMessage::Session(Session::Loading));
        stage.wait(Duration::from_secs(1));
        assert!(!stage.screen().contains(HINT));
        stage.app.engine_message(EngineMessage::Session(Session::SignedOut));
        stage.wait(Duration::from_secs(1));
        assert!(stage.screen().contains(HINT));
        stage.wait(NOTICE_TIME);
        assert!(!stage.screen().contains(HINT));
    }

    #[test]
    fn a_hint_explains_why_macos_asks_for_a_password() {
        let mut stage = Stage::new(100, 30);
        (stage.app.has_keychain, stage.app.settings.keychain) = (true, true);
        stage.app.engine_message(EngineMessage::Session(Session::Loading));
        stage.wait(Duration::from_secs(3));
        assert!(stage.app.notice().is_none());
        stage.wait(Duration::from_secs(4));
        assert!(stage.screen().contains("Choose Always Allow"));
    }

    #[test]
    fn settings_change_by_key_and_by_mouse() {
        let mut stage = Stage::with_results(1);
        stage.app.can_update = true;
        stage.typed(",u");
        assert_eq!(stage.app.settings.updates, Updates::Automatic);
        stage.click("Opening animation");
        assert!(stage.app.settings.skip_opening);
        assert_eq!(stage.app.jobs, [Job::SaveSettings, Job::SaveSettings]);
        stage.press(KeyCode::Esc);
        assert!(stage.app.overlay.is_none());
    }

    fn with_opening(width: u16, height: u16) -> Stage {
        let mut stage = Stage::new(width, height);
        stage.app.open();
        stage
    }

    #[test]
    fn the_opening_ends_once_the_engine_is_there() {
        let mut stage = with_opening(100, 30);
        stage.wait(OPENING * 3);
        assert!(!stage.screen().contains("CASSETTE"));
        stage.app.has_engine = true;
        stage.wait(Duration::ZERO);
        stage.wait(CLOSING / 2);
        assert!(stage.app.opening_progress().is_some_and(|(_, gone)| gone == 0.5));
        stage.wait(CLOSING);
        assert!(stage.app.opening_progress().is_none() && stage.screen().contains("CASSETTE"));
    }

    #[test]
    fn any_key_skips_the_opening_and_letters_are_typed() {
        for (key, typed) in [(KeyCode::Char('q'), "q"), (KeyCode::Char(' '), ""), (KeyCode::Enter, "")] {
            let mut stage = with_opening(100, 30);
            stage.wait(Duration::from_millis(300));
            assert!(stage.press(key).is_empty());
            assert!(stage.app.exit.is_none());
            assert_eq!(stage.app.input.text(), typed);
            stage.wait(SKIPPING);
            assert!(stage.app.opening_progress().is_none());
        }
        let mut stage = with_opening(100, 30);
        stage.wait(Duration::from_secs(2));
        // The credit is a link. Everywhere else, a click skips.
        stage.click("Arcphysx");
        assert!(
            stage.app.jobs == [Job::ShowPage(web::PROJECT)]
                && stage.app.opening_progress().is_some_and(|(_, gone)| gone == 0.0)
        );
        assert!(stage.click_at(20, 9).is_empty());
        stage.wait(SKIPPING);
        assert!(stage.app.opening_progress().is_none());
    }

    /// The last picture of the opening is the start page, so nothing jumps.
    #[test]
    fn the_opening_turns_into_the_start_page() {
        let mut stage = with_opening(100, 32);
        stage.app.has_engine = true;
        stage.wait(OPENING);
        stage.wait(CLOSING - Duration::from_micros(1));
        assert!(stage.app.opening_progress().is_some());
        stage.screen();
        let last = stage.terminal.backend().buffer().clone();
        stage.wait(Duration::from_micros(1));
        assert!(stage.app.opening_progress().is_none());
        stage.screen();
        // The same picture can be made of different characters.
        let look = |cell: &ratatui::buffer::Cell| match cell.symbol() {
            "▀" => (String::new(), cell.fg, cell.bg),
            "▄" => (String::new(), cell.bg, cell.fg),
            "█" => (String::new(), cell.fg, cell.fg),
            " " => (String::new(), cell.bg, cell.bg),
            other => (other.to_owned(), cell.fg, cell.bg),
        };
        for (before, after) in last.content.iter().zip(&stage.terminal.backend().buffer().content) {
            assert_eq!(look(before), look(after));
        }
    }

    #[test]
    fn the_opening_can_be_drawn_in_every_window() {
        for (width, height) in [(1, 1), (40, 12), (41, 13), (60, 16), (61, 40), (84, 24), (200, 60), (250, 12)] {
            let mut stage = with_opening(width, height);
            stage.app.has_engine = true;
            for _ in 0..50 {
                stage.wait(Duration::from_millis(100));
                stage.screen();
            }
            assert!(stage.app.opening_progress().is_none());
        }
    }

    #[test]
    fn the_opening_can_be_turned_off() {
        let mut stage = Stage::new(100, 30);
        stage.press(KeyCode::Esc);
        stage.typed(",o");
        assert!(stage.app.settings.skip_opening);
        assert_eq!(stage.app.jobs, [Job::SaveSettings]);
    }
}
