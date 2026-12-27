//! What the full-screen player knows and how it reacts. Nothing here touches
//! the terminal or the engine, so all of it can be tested directly.

use crate::input::Input;
use ratatui::{
    crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind},
    layout::{Position, Rect},
};
use std::time::{Duration, Instant};
use ytmcli_protocol::{Command, EngineMessage, Player, Playlist, Queue, Reply, Response, Session, Track, clean_text};

const SEEK_STEP: f64 = 10.0;
const VOLUME_STEP: i16 = 5;
const DOUBLE_CLICK: Duration = Duration::from_millis(500);
const NOTICE_TIME: Duration = Duration::from_secs(6);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Search,
    Queue,
    Playlists,
}

impl Tab {
    pub const ALL: [Self; 3] = [Self::Search, Self::Queue, Self::Playlists];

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
    SignIn,
    OpenWindow,
    Help,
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
    pub tracks: List<Track>,
}

/// What an unanswered request was for.
#[derive(Debug, PartialEq)]
enum Purpose {
    Search,
    Playlists,
    OpenPlaylist(String),
    Start,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Quit,
    Detach,
}

pub struct App {
    pub now: Instant,
    /// Advances the animations.
    pub frame: usize,
    pub tab: Tab,
    pub session: Session,
    pub player: Player,
    pub current: Option<usize>,

    pub input: Input,
    pub editing: bool,
    /// What the current results were searched for.
    pub searched: Option<String>,
    pub results: List<Track>,
    pub queue: List<Track>,
    pub playlists: Option<List<Playlist>>,
    pub open: Option<OpenPlaylist>,

    pub help: bool,
    pub mouse: Option<Position>,
    /// Filled in while drawing.
    pub targets: Vec<Target>,
    pub list_height: usize,

    pub exit: Option<Exit>,
    /// Commands on their way to the engine.
    outbox: Vec<Command>,
    purposes: Vec<Purpose>,
    pending: Vec<(u64, Purpose)>,
    notice: Option<(String, Instant)>,
    last_click: Option<(usize, Instant)>,
}

impl App {
    pub fn new(now: Instant) -> Self {
        Self {
            now,
            frame: 0,
            tab: Tab::Search,
            session: Session::Loading,
            player: Player::default(),
            current: None,
            input: Input::default(),
            editing: true,
            searched: None,
            results: List::default(),
            queue: List::default(),
            playlists: None,
            open: None,
            help: false,
            mouse: None,
            targets: Vec::new(),
            list_height: 1,
            exit: None,
            outbox: Vec::new(),
            purposes: Vec::new(),
            pending: Vec::new(),
            notice: None,
            last_click: None,
        }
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

    pub fn engine_message(&mut self, message: EngineMessage) {
        match message {
            EngineMessage::Hello { .. } => {}
            EngineMessage::Session(session) => {
                if session != self.session && matches!(session, Session::SignedIn | Session::SignedOut) {
                    self.playlists = None;
                    self.open = None;
                }
                self.session = session;
                self.load_playlists();
            }
            EngineMessage::Player(player) => self.player = player,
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
            EngineMessage::Response(Response { id, result }) => {
                let Some(at) = self.pending.iter().position(|(pending, _)| *pending == id) else { return };
                let (_, purpose) = self.pending.remove(at);
                // A newer request of the same kind makes this answer obsolete.
                if purpose != Purpose::Other && self.pending.iter().any(|(_, newer)| newer.is_same_kind(&purpose)) {
                    return;
                }
                match result {
                    Ok(reply) => self.answer(purpose, reply),
                    Err(reason) => self.notify(clean_text(&reason)),
                }
            }
        }
    }

    fn answer(&mut self, purpose: Purpose, reply: Reply) {
        match (purpose, reply) {
            (Purpose::Search, Reply::Tracks { title, tracks }) => {
                self.results = List::new(tracks);
                self.searched = Some(title);
            }
            (Purpose::Playlists, Reply::Playlists(playlists)) => self.playlists = Some(List::new(playlists)),
            (Purpose::OpenPlaylist(id), Reply::Tracks { title, tracks }) => {
                self.open = Some(OpenPlaylist { id, title, tracks: List::new(tracks) });
            }
            _ => {}
        }
    }

    /// Playlists take a moment to load, so this waits until someone looks.
    fn load_playlists(&mut self) {
        let wanted = self.tab == Tab::Playlists && self.playlists.is_none() && self.session == Session::SignedIn;
        if wanted && !self.is_pending(&Purpose::Playlists) {
            self.send(Command::Playlists, Purpose::Playlists);
        }
    }

    fn is_pending(&self, purpose: &Purpose) -> bool {
        let waiting = self.pending.iter().map(|(_, purpose)| purpose).chain(&self.purposes);
        waiting.into_iter().any(|other| other.is_same_kind(purpose))
    }

    /// What the user is waiting for.
    pub fn busy(&self) -> Option<&'static str> {
        let named = |purpose: &Purpose| match purpose {
            Purpose::Search => Some("Searching"),
            Purpose::Playlists => Some("Loading your playlists"),
            Purpose::OpenPlaylist(_) => Some("Opening the playlist"),
            Purpose::Start => Some("Starting the music"),
            Purpose::Other => None,
        };
        self.pending.iter().rev().find_map(|(_, purpose)| named(purpose))
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice
            .as_ref()
            .filter(|(_, since)| self.now.duration_since(*since) < NOTICE_TIME)
            .map(|(text, _)| text.as_str())
    }

    fn notify(&mut self, text: impl Into<String>) {
        self.notice = Some((text.into(), self.now));
    }

    pub fn is_animated(&self) -> bool {
        self.player.playing || self.busy().is_some() || self.session == Session::Loading || self.notice().is_some()
    }

    // ---- From the user ----

    pub fn terminal_event(&mut self, event: Event) {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => self.key(key),
            Event::Mouse(mouse) => self.mouse(mouse),
            Event::Paste(text) if self.editing => self.input.insert(&clean_text(&text)),
            _ => {}
        }
    }

    fn key(&mut self, mut key: KeyEvent) {
        // This is what Enter turns into when it is typed while ytmcli still starts.
        if key.modifiers == KeyModifiers::CONTROL && key.code == KeyCode::Char('j') {
            key = KeyCode::Enter.into();
        }
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        if control && key.code == KeyCode::Char('c') {
            return self.act(Action::Quit);
        }
        if self.help {
            self.help = false;
            return;
        }
        if self.editing && self.edit(key.code, control) {
            return;
        }
        if control || key.modifiers.contains(KeyModifiers::ALT) {
            return;
        }
        let page = self.list_height.max(2) as isize - 1;
        self.act(match key.code {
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
            KeyCode::Char('1') => Action::Show(Tab::Search),
            KeyCode::Char('2') => Action::Show(Tab::Queue),
            KeyCode::Char('3') => Action::Show(Tab::Playlists),
            KeyCode::Tab => Action::Show(self.tab.step(1)),
            KeyCode::BackTab => Action::Show(self.tab.step(2)),
            KeyCode::Up | KeyCode::Char('k') => Action::Move(-1),
            KeyCode::Down | KeyCode::Char('j') => Action::Move(1),
            KeyCode::PageUp => Action::Move(-page),
            KeyCode::PageDown => Action::Move(page),
            KeyCode::Home | KeyCode::Char('g') => Action::Move(isize::MIN),
            KeyCode::End | KeyCode::Char('G') => Action::Move(isize::MAX),
            KeyCode::Enter => Action::Activate,
            KeyCode::Char('p') => Action::PlayAll,
            KeyCode::Esc | KeyCode::Backspace => Action::Back,
            KeyCode::Char('i') => Action::SignIn,
            KeyCode::Char('w') => Action::OpenWindow,
            KeyCode::Char('?') => Action::Help,
            KeyCode::Char('q') => Action::Quit,
            KeyCode::Char('d') => Action::Detach,
            _ => return,
        });
    }

    /// Handles a key for the search field. Returns false for keys that keep
    /// their usual meaning while typing.
    fn edit(&mut self, code: KeyCode, control: bool) -> bool {
        match code {
            KeyCode::Char('u') if control => self.input.clear(),
            KeyCode::Char('w') if control => self.input.delete_word(),
            KeyCode::Char('a') if control => self.input.home(),
            KeyCode::Char('e') if control => self.input.end(),
            KeyCode::Char(character) if !control => self.input.insert(character.encode_utf8(&mut [0; 4])),
            KeyCode::Backspace => self.input.backspace(),
            KeyCode::Delete => self.input.delete(),
            KeyCode::Left => self.input.left(),
            KeyCode::Right => self.input.right(),
            KeyCode::Home => self.input.home(),
            KeyCode::End => self.input.end(),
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
        self.mouse = Some(at);
        let target = self.targets.iter().rev().find(|target| target.area.contains(at)).copied();
        let share = |area: Rect| f64::from(at.x - area.x) / f64::from(area.width.max(2) - 1);
        match (mouse.kind, target.map(|target| (target.kind, target.area))) {
            (MouseEventKind::ScrollUp, Some((TargetKind::Volume, _))) => self.act(Action::VolumeBy(VOLUME_STEP)),
            (MouseEventKind::ScrollDown, Some((TargetKind::Volume, _))) => self.act(Action::VolumeBy(-VOLUME_STEP)),
            (MouseEventKind::ScrollUp, _) => self.act(Action::Scroll(-3)),
            (MouseEventKind::ScrollDown, _) => self.act(Action::Scroll(3)),
            (MouseEventKind::Down(MouseButton::Left), _) if self.help => self.help = false,
            (MouseEventKind::Down(MouseButton::Left), Some((kind, area))) => match kind {
                TargetKind::Button(action) => self.act(action),
                TargetKind::Progress => self.act(Action::SeekTo((share(area) * self.player.duration).floor())),
                TargetKind::Volume => self.act(Action::SetVolume((share(area) * 100.0).round() as u8)),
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
        match action {
            Action::Toggle if self.player.track.is_none() => self.play_something(),
            Action::Toggle => simple(self, Command::Toggle),
            Action::Next => simple(self, Command::Next),
            Action::Previous => simple(self, Command::Previous),
            Action::SeekBy(seconds) if self.player.track.is_some() => {
                self.player.position = (self.player.position + seconds).clamp(0.0, self.player.duration);
                simple(self, Command::SeekBy(seconds));
            }
            Action::SeekTo(seconds) if self.player.track.is_some() => simple(self, Command::SeekTo(seconds)),
            Action::SeekBy(_) | Action::SeekTo(_) => {}
            Action::VolumeBy(by) => {
                let volume = (i16::from(self.player.volume) + by).clamp(0, 100) as u8;
                self.act(Action::SetVolume(volume));
            }
            Action::SetVolume(volume) => {
                if self.player.track.is_some() {
                    // Shown at once, so that quick key presses add up.
                    self.player.volume = volume;
                    simple(self, Command::SetVolume(volume));
                } else {
                    self.notify("Play something first, then set the volume.");
                }
            }
            Action::Shuffle => simple(self, Command::Shuffle),
            Action::Repeat => simple(self, Command::Repeat),
            Action::Show(tab) => {
                self.tab = tab;
                self.editing =
                    tab == Tab::Search && self.results.items.is_empty() && !self.is_pending(&Purpose::Search);
                self.load_playlists();
            }
            Action::EditSearch => {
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
            Action::Back if self.tab == Tab::Playlists => self.open = None,
            Action::Back => {}
            Action::SignIn if self.session == Session::SignedIn => {
                self.notify("You are signed in. `ytmcli logout` signs out.")
            }
            Action::SignIn => simple(self, Command::SignIn),
            Action::OpenWindow => simple(self, Command::ShowWindow),
            Action::Help => self.help = !self.help,
            Action::Quit => self.exit = Some(Exit::Quit),
            Action::Detach => self.exit = Some(Exit::Detach),
        }
    }

    /// The play key without a song: takes the selected one.
    fn play_something(&mut self) {
        let has_song = match self.tab {
            Tab::Search => !self.results.items.is_empty(),
            Tab::Queue => !self.queue.items.is_empty(),
            Tab::Playlists => self.open.is_some() || self.playlists.as_ref().is_some_and(|list| !list.items.is_empty()),
        };
        match (has_song, self.tab == Tab::Playlists && self.open.is_none()) {
            (true, true) => self.play_all(),
            (true, false) => self.activate(),
            _ => self.notify("Nothing to play yet. Press / to search."),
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
        };
        if let Some(command) = command {
            self.send(command, Purpose::Start);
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
        match (self.tab, &mut self.open, &mut self.playlists) {
            (Tab::Search, ..) => act(&mut self.results),
            (Tab::Queue, ..) => act(&mut self.queue),
            (Tab::Playlists, Some(open), _) => act(&mut open.tracks),
            (Tab::Playlists, None, Some(playlists)) => act(playlists),
            (Tab::Playlists, None, None) => {}
        }
    }
}

impl Purpose {
    fn is_same_kind(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

/// Lets the three lists, which hold different things, move alike.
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{theme::THEMES, ui};
    use ratatui::{Terminal, backend::TestBackend};

    fn track(id: &str, title: &str) -> Track {
        Track {
            id: id.into(),
            title: title.into(),
            artist: "Artist".into(),
            album: String::new(),
            length: "3:00".into(),
        }
    }

    fn songs(count: usize) -> Vec<Track> {
        (0..count).map(|at| track(&format!("id{at}"), &format!("Song {at}"))).collect()
    }

    fn playing() -> Player {
        Player { track: Some(track("id0", "Song 0")), playing: true, duration: 180.0, volume: 50, ..Player::default() }
    }

    /// An app together with the engine and terminal it believes to have.
    struct Stage {
        app: App,
        terminal: Terminal<TestBackend>,
        last_id: u64,
    }

    impl Stage {
        fn new(width: u16, height: u16) -> Self {
            let mut app = App::new(Instant::now());
            app.engine_message(EngineMessage::Session(Session::SignedOut));
            Self { app, terminal: Terminal::new(TestBackend::new(width, height)).unwrap(), last_id: 0 }
        }

        fn sent(&mut self) -> Vec<Command> {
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

        fn answer(&mut self, id: u64, result: Result<Reply, String>) {
            self.app.engine_message(EngineMessage::Response(Response { id, result }));
        }

        fn press(&mut self, code: KeyCode) -> Vec<Command> {
            self.app.terminal_event(Event::Key(code.into()));
            self.sent()
        }

        fn typed(&mut self, text: &str) -> Vec<Command> {
            text.chars().flat_map(|character| self.press(KeyCode::Char(character))).collect()
        }

        fn screen(&mut self) -> String {
            self.terminal.draw(|frame| ui::draw(frame, &mut self.app, &THEMES[0])).unwrap();
            self.terminal.backend().to_string()
        }

        /// Clicks the first place where the screen shows this text.
        fn click(&mut self, text: &str) -> Vec<Command> {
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

        fn with_results(count: usize) -> Self {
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
        assert_eq!(stage.click("►► "), [Command::Next]);
        assert_eq!(stage.click("◄◄"), [Command::Previous]);
        assert_eq!(stage.click("SIGN IN"), [Command::SignIn]);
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
        stage.app.engine_message(EngineMessage::Session(Session::SignedIn));
        assert_eq!(stage.sent(), [Command::Playlists]);
        let playlist = Playlist { id: "PL1".into(), title: "Road trip".into(), detail: String::new() };
        stage.answer(1, Ok(Reply::Playlists(vec![playlist])));
        assert_eq!(stage.typed("p"), [Command::PlayPlaylist("PL1".into())]);
        assert_eq!(stage.press(KeyCode::Enter), [Command::OpenPlaylist("PL1".into())]);
        stage.answer(3, Ok(Reply::Tracks { title: "Road trip".into(), tracks: songs(2) }));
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

    #[test]
    fn every_window_size_can_be_drawn() {
        for (width, height) in [(1, 1), (39, 11), (40, 12), (41, 13), (60, 16), (83, 24), (84, 24), (84, 23), (200, 60)]
        {
            for session in [Session::Loading, Session::SignedOut, Session::NeedsAttention, Session::WindowOpen] {
                let mut stage = Stage::new(width, height);
                stage.app.engine_message(EngineMessage::Session(session));
                let long = "とても長い曲名 ".repeat(20);
                stage.app.engine_message(EngineMessage::Player(Player { track: Some(track("a", &long)), ..playing() }));
                stage.app.input.insert(&long);
                stage.screen();
                stage.app.results.items = vec![track("a", &long); 80];
                stage.app.searched = Some(long);
                for tab in Tab::ALL {
                    stage.app.act(Action::Show(tab));
                    stage.app.help = !stage.app.help;
                    stage.screen();
                }
            }
        }
    }
}
