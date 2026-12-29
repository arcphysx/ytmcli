//! How the user changes their playlists and likes in the full-screen player.

use super::{Action, App, List, Movable, Overlay, Purpose, Tab};
use crate::input::Input;
use ytmcli_protocol::{Change, Choice, Command, Playlist, Reply, Session, Track, Visibility, clean_text};

/// The playlist with everything that the user likes.
const LIKED: &str = "LM";
/// YouTube Music makes these itself.
const FIXED: [&str; 2] = [LIKED, "SE"];

/// What the dialogs about playlists are working on.
#[derive(Default)]
pub struct Desk {
    /// The song that goes into a playlist.
    pub song: Option<Track>,
    /// Where it can go, once that is known.
    pub choices: Option<List<Choice>>,
    /// The playlist that changes. Without an ID, it is a new one.
    pub playlist: Playlist,
    /// `None` if the playlist belongs to someone else.
    pub visibility: Option<Visibility>,
    pub name: Input,
}

/// A change on its way to YouTube Music.
#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    change: Change,
    /// What to say once it has come true.
    news: String,
    arrival: Option<Arrival>,
    undo: Option<Undo>,
}

/// A song that shows up in a playlist.
#[derive(Clone, Debug, PartialEq)]
struct Arrival {
    playlist: String,
    song: Track,
    at: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Undo {
    change: Change,
    arrival: Arrival,
}

impl Wish {
    pub fn label(&self) -> Option<&'static str> {
        (!matches!(self.change, Change::Like { .. } | Change::Move { .. })).then_some("Saving")
    }
}

impl App {
    pub fn is_signed_in(&self) -> bool {
        matches!(self.session, Session::SignedIn { .. })
    }

    /// Nothing here works without an account.
    fn needs_account(&mut self) -> bool {
        if !self.is_signed_in() {
            self.warn("Playlists and likes need an account. Press i to sign in.");
        }
        !self.is_signed_in()
    }

    fn wish(&mut self, change: Change, news: impl Into<String>) {
        self.wish_for(Wish { change, news: news.into(), arrival: None, undo: None });
    }

    fn wish_for(&mut self, wish: Wish) {
        self.send(Command::Change(wish.change.clone()), Purpose::Change(wish.into()));
    }

    /// The selected song, or else the one that is playing.
    fn song_at_hand(&self, playing: bool) -> Option<Track> {
        let selected = match (self.tab, &self.open) {
            (Tab::Search, _) => self.results.selection(),
            (Tab::Queue, _) => self.queue.selection(),
            (Tab::Playlists, Some(open)) => open.tracks.selection(),
            _ => None,
        };
        let song = selected.filter(|_| !playing).or(self.player.track.as_ref());
        song.filter(|song| !song.id.is_empty()).cloned()
    }

    pub(super) fn change_playlists(&mut self, action: Action) {
        if self.needs_account() {
            return;
        }
        match action {
            Action::Like { playing } => self.like(playing),
            Action::AddToPlaylist { playing } => self.ask_where(playing),
            Action::PutInto(at) => self.put_into(at),
            Action::NewPlaylist => {
                let song = self.desk.song.take().filter(|_| self.overlay == Some(Overlay::AddTo));
                self.desk = Desk { song, ..Desk::default() };
                self.open_overlay(Overlay::Name);
            }
            Action::EditPlaylist => self.look_at(Overlay::Playlist),
            Action::Rename => {
                self.desk.name = Input::default();
                self.desk.name.insert(&self.desk.playlist.title);
                self.open_overlay(Overlay::Name);
            }
            Action::SaveName => self.save_name(),
            Action::ShowTo(visibility) => self.show_to(visibility),
            Action::TakeOut if self.tab == Tab::Playlists && self.open.is_some() => self.take_out(),
            Action::TakeOut => self.look_at(Overlay::Delete),
            Action::AskDelete => self.ask_delete(),
            Action::Delete => self.delete(),
            Action::MoveSong(by) => self.move_song(by),
            Action::PutBack => match self.undo.take() {
                Some(Undo { change, arrival }) => {
                    let news = format!("\"{}\" is back.", arrival.song.title);
                    self.wish_for(Wish { change, news, arrival: Some(arrival), undo: None });
                }
                None => self.warn("There is nothing to put back."),
            },
            _ => {}
        }
    }

    // ---- Songs ----

    fn like(&mut self, playing: bool) {
        let Some(song) = self.song_at_hand(playing) else { return self.warn("Choose a song first.") };
        let on = song.liked != Some(true);
        let news = if on { "is in your Liked Music now." } else { "is no longer in your Liked Music." };
        let news = format!("\"{}\" {news}", song.title);
        let change = Change::Like { song: song.id.clone(), on };
        let arrival = on.then(|| Arrival { playlist: LIKED.into(), song, at: 0 });
        self.wish_for(Wish { change, news, arrival, undo: None });
    }

    fn ask_where(&mut self, playing: bool) {
        let Some(song) = self.song_at_hand(playing) else { return self.warn("Choose a song first.") };
        self.send(Command::Choices(song.id.clone()), Purpose::Choices);
        self.desk = Desk { song: Some(song), ..Desk::default() };
        self.editing = false;
        self.open_overlay(Overlay::AddTo);
    }

    fn put_into(&mut self, at: usize) {
        let Some(choice) = self.desk.choices.as_ref().and_then(|choices| choices.items.get(at)) else { return };
        let (Choice { playlist, has_song }, Some(song)) = (choice.clone(), self.desk.song.clone()) else { return };
        self.overlay = None;
        if has_song {
            return self.warn(format!("\"{}\" is already in {}.", song.title, playlist.title));
        }
        let news = format!("\"{}\" is in {} now.", song.title, playlist.title);
        let change = Change::Add { playlist: playlist.id.clone(), song: song.id.clone() };
        let arrival = Some(Arrival { playlist: playlist.id, song, at: usize::MAX });
        self.wish_for(Wish { change, news, arrival, undo: None });
    }

    /// Takes the selected song out of the open playlist. It goes at once, and
    /// comes back if YouTube Music disagrees.
    fn take_out(&mut self) {
        let height = self.list_height;
        let Some(open) = &mut self.open else { return };
        let Some(song) = open.tracks.selection().cloned() else { return };
        let (playlist, id) = (open.id.clone(), song.id.clone());
        let news = format!("\"{}\" is out of {}. Press z to put it back.", song.title, open.title);
        let (change, undo) = match () {
            _ if playlist == LIKED => {
                (Change::Like { song: id.clone(), on: false }, Change::Like { song: id, on: true })
            }
            _ if song.entry.is_empty() => return self.warn("This playlist belongs to someone else."),
            _ => {
                let before = open.tracks.items.get(open.tracks.selected + 1).map(|next| next.entry.clone());
                let undo = Change::PutBack { playlist: playlist.clone(), song: id.clone(), before };
                (Change::Remove { playlist: playlist.clone(), song: id, entry: song.entry.clone() }, undo)
            }
        };
        open.tracks.items.remove(open.tracks.selected);
        open.tracks.step(0, height);
        let undo = Undo { change: undo, arrival: Arrival { playlist, song, at: open.tracks.selected } };
        self.wish_for(Wish { change, news, arrival: None, undo: Some(undo) });
    }

    fn move_song(&mut self, by: isize) {
        let height = self.list_height;
        let Some(open) = self.open.as_mut().filter(|_| self.tab == Tab::Playlists) else {
            return self.warn("Open one of your playlists first, then move its songs.");
        };
        let Some(song) = open.tracks.selection() else { return };
        if song.entry.is_empty() || open.visibility.is_none() {
            return self.warn("The songs of this playlist can't be moved.");
        }
        let (entry, from) = (song.entry.clone(), open.tracks.selected);
        let to = from.checked_add_signed(by).filter(|to| *to < open.tracks.items.len());
        let Some(to) = to else { return };
        open.tracks.items.swap(from, to);
        open.tracks.jump(to, height);
        if !self.unsaved.contains(&entry) {
            self.unsaved.push(entry);
        }
        self.save_moves();
    }

    /// Whoever holds the key down moves faster than the internet. So this waits
    /// for one move to end, and then only tells YouTube Music about the result.
    fn save_moves(&mut self) {
        let is_moving =
            |purpose: &Purpose| matches!(purpose, Purpose::Change(wish) if matches!(wish.change, Change::Move { .. }));
        if self.pending.iter().map(|(_, purpose)| purpose).chain(&self.purposes).any(is_moving) {
            return;
        }
        let Some(open) = &self.open else { return self.unsaved.clear() };
        // The last one first, because the song after it is already in its place.
        let unsaved = |song: &Track| self.unsaved.contains(&song.entry);
        let Some(at) = open.tracks.items.iter().rposition(unsaved) else { return self.unsaved.clear() };
        let entry = open.tracks.items[at].entry.clone();
        let before = open.tracks.items.get(at + 1).map(|next| next.entry.clone());
        let playlist = open.id.clone();
        self.unsaved.retain(|other| *other != entry);
        self.wish(Change::Move { playlist, entry, before }, "");
    }

    // ---- Playlists ----

    /// Opens a dialog about the playlist on the screen. For one that is only
    /// selected, YouTube Music has to say first whose it is.
    fn look_at(&mut self, overlay: Overlay) {
        if self.tab != Tab::Playlists {
            return self.warn("Choose one of your playlists first. Press 3 to see them.");
        }
        self.desk = Desk::default();
        if let Some(open) = &self.open {
            self.desk.playlist = Playlist { id: open.id.clone(), title: open.title.clone(), ..Playlist::default() };
            self.desk.visibility = open.visibility;
            return self.show_playlist_dialog(overlay);
        }
        let Some(playlist) = self.playlists.as_ref().and_then(List::selection).cloned() else { return };
        self.send(Command::OpenPlaylist(playlist.id.clone()), Purpose::LookAt(overlay));
        self.desk.playlist = playlist;
    }

    fn show_playlist_dialog(&mut self, overlay: Overlay) {
        let Desk { playlist, visibility, .. } = &self.desk;
        if FIXED.contains(&playlist.id.as_str()) {
            return self.warn("YouTube Music keeps this playlist itself. You can only change its songs.");
        }
        if visibility.is_none() && overlay == Overlay::Playlist {
            return self.warn(format!("{} belongs to someone else, so you can't change it.", playlist.title));
        }
        let now = visibility.unwrap_or_default() as usize;
        match overlay {
            Overlay::Delete => self.ask_delete(),
            _ => self.open_overlay(overlay),
        }
        if overlay == Overlay::Playlist {
            self.focus = now;
        }
    }

    fn ask_delete(&mut self) {
        self.open_overlay(Overlay::Delete);
        // Enter alone must not delete anything.
        self.focus = 1;
    }

    fn delete(&mut self) {
        self.overlay = None;
        let Desk { playlist: Playlist { id, title, .. }, visibility, .. } = &self.desk;
        let (playlist, title) = (id.clone(), title.clone());
        match visibility {
            Some(_) => self.wish(Change::Delete { playlist }, format!("{title} is deleted.")),
            None => self.wish(Change::Leave { playlist }, format!("{title} is out of your library.")),
        }
    }

    fn save_name(&mut self) {
        let title = clean_text(&self.desk.name.text());
        let Desk { playlist, song, .. } = &self.desk;
        let (id, song) = (playlist.id.clone(), song.clone());
        if title.is_empty() {
            return;
        }
        self.overlay = None;
        if !id.is_empty() {
            return self
                .wish(Change::Rename { playlist: id, title: title.clone() }, format!("It is called {title} now."));
        }
        let news = match &song {
            Some(song) => format!("\"{}\" is the first song of {title}.", song.title),
            None => format!("{title} is ready for its first song."),
        };
        self.wish(Change::Create { title, song: song.map(|song| song.id) }, news);
    }

    fn show_to(&mut self, visibility: Visibility) {
        self.overlay = None;
        if self.desk.visibility == Some(visibility) {
            return;
        }
        let Playlist { id, title, .. } = &self.desk.playlist;
        let news = match visibility {
            Visibility::Private => format!("Only you can see {title} now."),
            Visibility::Unlisted => format!("Everyone who has the link can see {title} now."),
            Visibility::Public => format!("Everyone can see {title} now."),
        };
        self.wish(Change::ShowTo { playlist: id.clone(), visibility }, news);
    }

    // ---- From the engine ----

    pub(super) fn choices_came(&mut self, choices: Vec<Choice>) {
        self.desk.choices = Some(List::new(choices));
    }

    pub(super) fn looked_at(&mut self, overlay: Overlay, visibility: Option<Visibility>) {
        self.desk.visibility = visibility;
        // The user may be doing something else by now.
        if self.overlay.is_none() && self.tab == Tab::Playlists {
            self.show_playlist_dialog(overlay);
        }
    }

    /// A change was made. Shows it without asking YouTube Music again, unless
    /// only YouTube Music knows the result.
    pub(super) fn came_true(&mut self, wish: Wish, reply: Reply) {
        if !wish.news.is_empty() {
            self.tell(wish.news);
        }
        if wish.undo.is_some() {
            self.undo = wish.undo;
        }
        if let Some(arrival) = wish.arrival {
            self.arrive(arrival, &wish.change, &reply);
        }
        match wish.change {
            Change::Like { song, on } => {
                let lists = [Some(&mut self.results), self.open.as_mut().map(|open| &mut open.tracks)];
                for track in
                    lists.into_iter().flatten().flat_map(|list| &mut list.items).filter(|track| track.id == song)
                {
                    track.liked = Some(on);
                }
            }
            Change::Add { .. } | Change::PutBack { .. } | Change::Remove { .. } => {}
            Change::Move { .. } => self.save_moves(),
            Change::Create { title, song } => {
                if let (Reply::Created(id), Some(list)) = (reply, &mut self.playlists) {
                    let detail = if song.is_some() { "1 song" } else { "No songs yet" }.into();
                    list.items.insert(0, Playlist { id, title, detail });
                    list.jump(0, self.list_height);
                }
            }
            Change::Rename { playlist, title } => {
                let known = self.playlists.iter_mut().flat_map(|list| &mut list.items);
                known.filter(|known| known.id == playlist).for_each(|known| known.title = title.clone());
                if let Some(open) = self.open.as_mut().filter(|open| open.id == playlist) {
                    open.title = title;
                }
            }
            Change::ShowTo { playlist, visibility } => {
                if let Some(open) = self.open.as_mut().filter(|open| open.id == playlist) {
                    open.visibility = Some(visibility);
                }
            }
            Change::Delete { playlist } | Change::Leave { playlist } => {
                self.open = self.open.take().filter(|open| open.id != playlist);
                if let Some(list) = &mut self.playlists {
                    list.items.retain(|known| known.id != playlist);
                    list.step(0, self.list_height);
                }
            }
        }
    }

    /// Shows a new song if its playlist is open.
    fn arrive(&mut self, Arrival { playlist, mut song, at }: Arrival, change: &Change, reply: &Reply) {
        let height = self.list_height;
        let Some(open) = self.open.as_mut().filter(|open| open.id == playlist) else { return };
        let songs = &mut open.tracks.items;
        song.entry = match reply {
            Reply::Created(entry) => entry.clone(),
            _ if playlist != LIKED => return self.reload(&playlist),
            _ if songs.iter().any(|known| known.id == song.id) => return,
            _ => String::new(),
        };
        let at = match change {
            Change::PutBack { before: Some(next), .. } => {
                songs.iter().position(|song| song.entry == *next).unwrap_or(at)
            }
            _ => at,
        };
        let at = at.min(songs.len());
        songs.insert(at, song);
        open.tracks.jump(at, height);
    }

    pub(super) fn did_not_come_true(&mut self, wish: &Wish) {
        // The screen is already ahead of YouTube Music.
        match &wish.change {
            Change::Remove { playlist, .. } | Change::Move { playlist, .. } => self.reload(playlist),
            Change::Like { on: false, .. } => self.reload(LIKED),
            _ => {}
        }
    }

    /// Loads the open playlist again if it is this one.
    fn reload(&mut self, playlist: &str) {
        self.unsaved.clear();
        if self.open.as_ref().is_some_and(|open| open.id == playlist) {
            self.send(Command::OpenPlaylist(playlist.into()), Purpose::Reload(playlist.into()));
        }
    }

    /// Everything here belonged to an account that is gone.
    pub(super) fn clear_desk(&mut self) {
        (self.desk, self.undo) = (Desk::default(), None);
        self.unsaved.clear();
        if matches!(self.overlay, Some(Overlay::AddTo | Overlay::Name | Overlay::Playlist | Overlay::Delete)) {
            self.overlay = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{Stage, playing, songs, track};
    use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use ytmcli_protocol::{EngineMessage, Player, Response};

    impl Stage {
        /// Answers the last request.
        fn reply(&mut self, result: Result<Reply, &str>) -> Vec<Command> {
            let id = self.last_id;
            let result = result.map_err(Into::into);
            self.app.engine_message(EngineMessage::Response(Response { id, result }));
            self.sent()
        }

        /// The titles in the open playlist.
        fn titles(&self) -> Vec<&str> {
            self.app.open.as_ref().unwrap().tracks.items.iter().map(|song| song.title.as_str()).collect()
        }
    }

    fn list(id: &str, title: &str) -> Playlist {
        Playlist { id: id.into(), title: title.into(), detail: "3 songs".into() }
    }

    fn entries(count: usize) -> Vec<Track> {
        let entry = |(at, song)| Track { entry: format!("e{at}"), ..song };
        songs(count).into_iter().enumerate().map(entry).collect()
    }

    /// Shows the playlists of someone who has signed in.
    fn library() -> Stage {
        let mut stage = Stage::new(100, 34);
        stage.press(KeyCode::Esc);
        stage.sign_in(true);
        assert_eq!(stage.typed("3"), [Command::Playlists]);
        stage.reply(Ok(Reply::Playlists(vec![
            list("LM", "Liked Music"),
            list("PL1", "Road trip"),
            list("PL2", "Focus"),
        ])));
        stage.screen();
        stage
    }

    /// Opens "Road trip" with these songs.
    fn opened(visibility: Option<Visibility>, tracks: Vec<Track>) -> Stage {
        let mut stage = library();
        stage.typed("j");
        assert_eq!(stage.press(KeyCode::Enter), [Command::OpenPlaylist("PL1".into())]);
        stage.reply(Ok(Reply::Playlist { title: "Road trip".into(), visibility, tracks }));
        stage.screen();
        stage
    }

    fn change(change: Change) -> [Command; 1] {
        [Command::Change(change)]
    }

    #[test]
    fn a_song_goes_into_a_playlist() {
        let mut stage = Stage::with_results(3);
        assert_eq!(stage.typed("a"), []);
        assert!(stage.screen().contains("Press i to sign in"));
        stage.sign_in(false);
        assert_eq!(stage.typed("ja"), [Command::Choices("id1".into())]);
        assert!(stage.screen().contains("Looking for your playlists"));
        let choice = |playlist, has_song| Choice { playlist, has_song };
        let choices = vec![choice(list("PL1", "Road trip"), true), choice(list("PL2", "Focus"), false)];
        stage.reply(Ok(Reply::Choices(choices.clone())));
        let screen = stage.screen();
        assert!(screen.contains("Song 1") && screen.contains("✓ in there") && screen.contains("Focus"));
        // Where the song already is, nothing happens.
        assert_eq!(stage.press(KeyCode::Enter), []);
        assert!(stage.screen().contains("already in Road trip"));

        stage.typed("a");
        stage.reply(Ok(Reply::Choices(choices)));
        assert_eq!(stage.click("Focus"), change(Change::Add { playlist: "PL2".into(), song: "id1".into() }));
        assert!(stage.app.overlay.is_none());
        stage.reply(Ok(Reply::Created("e9".into())));
        assert!(stage.screen().contains("\"Song 1\" is in Focus now."));
        // The dialog does not wait for playlists that never come.
        stage.typed("a");
        stage.reply(Err("no connection"));
        assert!(stage.app.overlay.is_none() && stage.screen().contains("no connection"));
    }

    #[test]
    fn a_new_playlist_starts_with_the_song() {
        let mut stage = library();
        stage.app.engine_message(EngineMessage::Player(playing()));
        assert_eq!(stage.typed("A"), [Command::Choices("id0".into())]);
        stage.reply(Ok(Reply::Choices(vec![])));
        assert!(stage.screen().contains("You have no playlists yet"));
        stage.press(KeyCode::Enter);
        assert!(stage.screen().contains("\"Song 0\" will be its first song."));
        // Every letter belongs to the name, and without one nothing happens.
        assert_eq!(stage.press(KeyCode::Enter), []);
        stage.typed("quiet n");
        stage.app.terminal_event(Event::Paste("ight\u{1b}s".into()));
        let created = Change::Create { title: "quiet night s".into(), song: Some("id0".into()) };
        assert_eq!(stage.press(KeyCode::Enter), change(created));
        stage.reply(Ok(Reply::Created("PL9".into())));
        assert_eq!(stage.app.playlists.as_ref().unwrap().items[0].id, "PL9");
        let screen = stage.screen();
        assert!(screen.contains("quiet night s") && screen.contains("is the first song of"));

        // A plain new one has no song.
        stage.typed("cx");
        assert_eq!(stage.click("CREATE"), change(Change::Create { title: "x".into(), song: None }));
    }

    #[test]
    fn songs_leave_a_playlist_and_come_back() {
        let mut stage = opened(Some(Visibility::Private), entries(3));
        stage.typed("j");
        let removed = Change::Remove { playlist: "PL1".into(), song: "id1".into(), entry: "e1".into() };
        assert_eq!(stage.typed("x"), change(removed));
        assert_eq!(stage.titles(), ["Song 0", "Song 2"]);
        stage.reply(Ok(Reply::Done));
        assert!(stage.screen().contains("Press z to put it back"));
        let back = Change::PutBack { playlist: "PL1".into(), song: "id1".into(), before: Some("e2".into()) };
        assert_eq!(stage.typed("z"), change(back));
        stage.reply(Ok(Reply::Created("new".into())));
        assert_eq!(stage.titles(), ["Song 0", "Song 1", "Song 2"]);
        assert_eq!(stage.app.open.as_ref().unwrap().tracks.selection().unwrap().entry, "new");
        assert_eq!(stage.typed("z"), []);
        // What YouTube Music refuses shows up again.
        stage.typed("x");
        assert_eq!(stage.reply(Err("not today")), [Command::OpenPlaylist("PL1".into())]);
        stage.reply(Ok(Reply::Playlist {
            title: "Road trip".into(),
            visibility: Some(Visibility::Private),
            tracks: entries(3),
        }));
        assert_eq!(stage.titles().len(), 3);
        assert!(stage.screen().contains("not today"));
    }

    #[test]
    fn liked_songs_are_unliked_instead() {
        let mut stage = library();
        stage.press(KeyCode::Enter);
        stage.reply(Ok(Reply::Playlist { title: "Liked Music".into(), visibility: None, tracks: songs(2) }));
        assert_eq!(stage.typed("x"), change(Change::Like { song: "id0".into(), on: false }));
        stage.reply(Ok(Reply::Done));
        assert_eq!(stage.titles(), ["Song 1"]);
        assert_eq!(stage.typed("z"), change(Change::Like { song: "id0".into(), on: true }));
        stage.reply(Ok(Reply::Done));
        assert_eq!(stage.titles(), ["Song 0", "Song 1"]);
        // Nobody can rename or delete it.
        assert_eq!(stage.typed("e"), []);
        assert!(stage.app.overlay.is_none());
        assert!(stage.screen().contains("keeps this playlist itself"));
    }

    #[test]
    fn a_held_key_moves_a_song_with_few_requests() {
        let mut stage = opened(Some(Visibility::Private), entries(5));
        let moved = |entry: &str, before: Option<&str>| {
            change(Change::Move { playlist: "PL1".into(), entry: entry.into(), before: before.map(Into::into) })
        };
        assert_eq!(stage.typed("JJJ"), moved("e0", Some("e2")));
        assert_eq!(stage.titles(), ["Song 1", "Song 2", "Song 3", "Song 0", "Song 4"]);
        assert_eq!(stage.reply(Ok(Reply::Done)), moved("e0", Some("e4")));
        let shifted = KeyEvent::new(KeyCode::Down, KeyModifiers::SHIFT);
        stage.app.terminal_event(Event::Key(shifted));
        assert_eq!(stage.reply(Ok(Reply::Done)), moved("e0", None));
        assert_eq!(stage.reply(Ok(Reply::Done)), []);
        // At the end there is nowhere to go.
        assert_eq!(stage.typed("J"), []);
        assert_eq!(stage.typed("K"), moved("e0", Some("e4")));

        let mut stage = opened(None, songs(3));
        assert_eq!(stage.typed("J"), []);
        assert!(stage.screen().contains("can't be moved"));
        assert_eq!(stage.typed("x"), []);
        assert!(stage.screen().contains("belongs to someone else"));
    }

    #[test]
    fn playlists_get_other_names_and_viewers() {
        let mut stage = library();
        stage.typed("j");
        // It has to be the user's own.
        assert_eq!(stage.typed("e"), [Command::OpenPlaylist("PL1".into())]);
        let answer = |visibility| Ok(Reply::Playlist { title: "Road trip".into(), visibility, tracks: songs(1) });
        stage.reply(answer(None));
        assert!(stage.app.overlay.is_none() && stage.screen().contains("belongs to someone else"));

        stage.typed("e");
        stage.reply(answer(Some(Visibility::Unlisted)));
        let screen = stage.screen();
        assert!(screen.contains("Who can see Road trip?") && screen.contains("NOW"));
        assert_eq!(stage.app.focus, 1);
        // The same again changes nothing.
        assert_eq!(stage.press(KeyCode::Enter), []);
        stage.typed("e");
        stage.reply(answer(Some(Visibility::Unlisted)));
        assert_eq!(
            stage.typed("1"),
            change(Change::ShowTo { playlist: "PL1".into(), visibility: Visibility::Private })
        );
        stage.reply(Ok(Reply::Done));
        assert!(stage.screen().contains("Only you can see Road trip now."));

        stage.typed("e");
        stage.reply(answer(Some(Visibility::Private)));
        stage.typed("n!");
        assert_eq!(
            stage.press(KeyCode::Enter),
            change(Change::Rename { playlist: "PL1".into(), title: "Road trip!".into() })
        );
        stage.reply(Ok(Reply::Done));
        assert_eq!(stage.app.playlists.as_ref().unwrap().items[1].title, "Road trip!");
    }

    #[test]
    fn deleting_a_playlist_needs_a_clear_yes() {
        let mut stage = library();
        stage.typed("j");
        let answer = |visibility| Ok(Reply::Playlist { title: "Road trip".into(), visibility, tracks: songs(1) });
        assert_eq!(stage.typed("x"), [Command::OpenPlaylist("PL1".into())]);
        stage.reply(answer(Some(Visibility::Private)));
        assert!(stage.screen().contains("Delete Road trip?"));
        assert_eq!(stage.press(KeyCode::Enter), []);
        assert!(stage.app.overlay.is_none());

        stage.typed("x");
        stage.reply(answer(Some(Visibility::Private)));
        assert_eq!(stage.typed("y"), change(Change::Delete { playlist: "PL1".into() }));
        stage.reply(Ok(Reply::Done));
        assert!(stage.screen().contains("Road trip is deleted."));
        assert_eq!(stage.app.playlists.as_ref().unwrap().items.len(), 2);

        // Playlists of others only leave the library.
        stage.typed("x");
        stage.reply(answer(None));
        assert!(stage.screen().contains("Take Focus out of your library?"));
        assert_eq!(stage.click("TAKE OUT "), []);
        assert_eq!(stage.typed("y"), change(Change::Leave { playlist: "PL2".into() }));
    }

    #[test]
    fn hearts_show_what_the_user_likes() {
        let mut stage = Stage::with_results(3);
        stage.sign_in(true);
        assert_eq!(stage.typed("jv"), change(Change::Like { song: "id1".into(), on: true }));
        assert!(!stage.screen().contains('♥'));
        stage.reply(Ok(Reply::Done));
        assert!(stage.screen().contains('♥'));
        assert_eq!(stage.typed("v"), change(Change::Like { song: "id1".into(), on: false }));
        stage.reply(Ok(Reply::Done));
        assert!(!stage.screen().contains('♥'));

        let player = Player { track: Some(Track { liked: Some(true), ..track("x", "Now") }), ..playing() };
        stage.app.engine_message(EngineMessage::Player(player));
        assert_eq!(stage.click("V ♥"), change(Change::Like { song: "x".into(), on: false }));
        // Another account likes other songs.
        stage.typed("a");
        stage.app.engine_message(EngineMessage::Session(Session::SignedOut));
        assert!(stage.app.overlay.is_none());
    }
}
