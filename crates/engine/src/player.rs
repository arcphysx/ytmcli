//! Plays the queue. It runs on one thread, which never waits for the network:
//! whatever takes time happens elsewhere, and comes back as an [`Event`].

use crate::{
    deck::{Deck, Fill},
    hub::Hub,
    list::{After, List, More},
    memory::{Memory, Place},
    meter::{BANDS, Meter, WINDOW},
    parse::{self, Listing},
    source::Source,
    speaker::Speaker,
    youtube::{Failure, Library, Start},
};
use std::{
    borrow::Cow,
    collections::HashMap,
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};
use ytmcli_protocol::{Command, Player as State, Repeat, Reply, Track};

/// How often terminals hear about the position, and how often about the levels.
const NEWS: Duration = Duration::from_millis(500);
const LEVELS: Duration = Duration::from_millis(66);
/// After this many seconds, a song counts as played, and the next one is made ready.
const SETTLED: f64 = 5.0;
/// Going back within this many seconds means the song before.
const RESTART: f64 = 3.0;
/// How many songs in a row may fail before the music stops.
const FAILURES: usize = 3;
/// How long to wait before looking for a song again when the connection fails.
const PATIENCE: Duration = Duration::from_secs(3);
/// How long a pause may last before the speakers and the decoder go.
const REST: Duration = Duration::from_secs(60);

pub enum Event {
    Command {
        client: u64,
        id: u64,
        command: Command,
    },
    /// A song was found, or not.
    Found {
        id: String,
        result: Result<Source, Failure>,
    },
    /// A new queue is there, or more songs for the current one. Those for a queue
    /// from before have an old ticket.
    Listed {
        ticket: u64,
        result: Result<Listing, Failure>,
    },
    More {
        ticket: u64,
        result: Result<Listing, Failure>,
    },
    /// The user has changed their mind about a song.
    Liked {
        song: String,
        on: bool,
    },
    /// Something may go on now.
    Wake,
    SpeakerLost,
    Quit,
}

/// Opens the speakers.
type Open = Box<dyn Fn() -> Result<Box<dyn Speaker>, String> + Send>;

pub struct Player {
    hub: Arc<Hub>,
    library: Arc<dyn Library>,
    sender: Sender<Event>,
    open: Open,
    memory: Memory,
    speaker: Option<Box<dyn Speaker>>,
    list: List,
    now: Option<Now>,
    /// The current song and the next one.
    sources: HashMap<String, Search>,
    /// What the user wants, even if the song is still loading.
    is_playing: bool,
    stopped_at: Instant,
    /// After a long pause or a new start, nothing happens until the music goes on.
    is_resting: bool,
    volume: u8,
    /// Who waits for the first sound: the client and its request.
    waiting: Option<(u64, u64)>,
    /// Answers go out after the news, so that whoever asks next hears about both.
    answers: Vec<(u64, u64, Result<Reply, String>)>,
    /// A playlist is still loading, and its first song is to play then.
    awaits_list: bool,
    ticket: u64,
    is_listing: bool,
    failures: usize,
    meter: Meter,
    is_silent: bool,
    last_levels: Instant,
    last_news: Instant,
    has_news: bool,
}

struct Now {
    song: Track,
    /// Where to start, in seconds.
    start: f64,
    deck: Option<Deck>,
    has_ended: bool,
    /// Whether it is in the user's history.
    is_counted: bool,
}

enum Search {
    Running,
    Found(Arc<Source>),
    Failed(Failure, Instant),
}

impl Player {
    /// A player that is where the last one was.
    pub fn new(
        hub: Arc<Hub>,
        library: Arc<dyn Library>,
        sender: Sender<Event>,
        open: Open,
        volume: u8,
        memory: Memory,
    ) -> Self {
        let mut player = Self {
            hub,
            library,
            sender,
            open,
            memory,
            speaker: None,
            list: List::default(),
            now: None,
            sources: HashMap::new(),
            is_playing: false,
            stopped_at: Instant::now(),
            is_resting: false,
            volume: volume.min(100),
            waiting: None,
            answers: Vec::new(),
            awaits_list: false,
            ticket: 0,
            is_listing: false,
            failures: 0,
            meter: Meter::default(),
            is_silent: true,
            last_levels: Instant::now(),
            last_news: Instant::now(),
            has_news: true,
        };
        player.go_back();
        player.report();
        player
    }

    /// Goes to where the music was before this start.
    fn go_back(&mut self) {
        let Some(Place { list, position, is_counted }) = self.memory.load() else { return };
        self.list = list.into_owned();
        self.list.take_up();
        let song = self.list.current().cloned();
        self.now = song.map(|song| Now { song, start: position, deck: None, has_ended: false, is_counted });
        self.is_resting = true;
        self.hub.set_queue(self.list.queue());
    }

    fn remember(&self) {
        let Some(now) = &self.now else { return };
        let position = if now.has_ended { 0.0 } else { self.position() };
        let place = Place { list: Cow::Borrowed(&self.list), position, is_counted: now.is_counted };
        if let Err(error) = self.memory.save(&place) {
            eprintln!("cannot remember the queue: {error}");
        }
    }

    /// Plays until the user quits. `watch` hears about every change.
    pub fn run(mut self, events: &Receiver<Event>, mut watch: impl FnMut(&State)) {
        let mut pause = Some(Duration::ZERO);
        loop {
            let event = match pause {
                Some(pause) => events.recv_timeout(pause),
                None => events.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match event {
                Ok(Event::Quit) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(event) => self.handle(event),
                Err(RecvTimeoutError::Timeout) => {}
            }
            pause = self.step();
            if self.report() {
                watch(&self.state());
            }
        }
        if let Some(speaker) = &mut self.speaker {
            speaker.pause();
        }
        self.remember();
    }

    // ---- What happens ----

    pub fn handle(&mut self, event: Event) {
        match event {
            Event::Command { client, id, command } => {
                self.has_news = true;
                match self.obey(command) {
                    Ok(true) => {
                        // Whoever asked for another song first is not waiting for this one.
                        if let Some((client, id)) = self.waiting.replace((client, id)) {
                            self.answers.push((client, id, Ok(Reply::Done)));
                        }
                    }
                    result => self.answers.push((client, id, result.map(|_| Reply::Done))),
                }
            }
            Event::Found { id, result } => {
                if let Some(search) = self.sources.get_mut(&id) {
                    *search = match result {
                        Ok(source) => Search::Found(Arc::new(source)),
                        Err(failure) => Search::Failed(failure, Instant::now()),
                    };
                }
            }
            Event::Listed { ticket, result } if ticket == self.ticket => self.listed(result),
            Event::More { ticket, result } if ticket == self.ticket => {
                self.is_listing = false;
                match result {
                    Ok(listing) => self.list.append(listing),
                    Err(failure) => {
                        eprintln!("cannot load more songs: {failure}");
                        self.list.close();
                    }
                }
                self.go_on();
            }
            Event::Liked { song, on } => {
                self.has_news = true;
                self.list.like(&song, on);
                self.hub.set_queue(self.list.queue());
                if let Some(now) = self.now.as_mut().filter(|now| now.song.id == song) {
                    now.song.liked = Some(on);
                }
            }
            Event::SpeakerLost => self.close_speaker(),
            Event::Listed { .. } | Event::More { .. } | Event::Wake | Event::Quit => {}
        }
    }

    /// Does what the user wants. Returns whether the answer has to wait for the
    /// first sound.
    fn obey(&mut self, command: Command) -> Result<bool, String> {
        use Command::{Next, PlayPlaylist, PlayQueueItem, PlayTrack, Previous};
        if matches!(command, Next | Previous | PlayPlaylist(_) | PlayQueueItem(_) | PlayTrack { .. }) {
            self.forget_list();
        }
        match command {
            Command::Play => self.resume()?,
            Command::Pause => self.pause()?,
            Command::Toggle if self.is_playing => self.pause()?,
            Command::Toggle => self.resume()?,
            Command::Next => {
                self.playing()?;
                match self.list.next() {
                    After::Song(at) => self.begin_at(at),
                    After::Unknown => {
                        self.is_playing = true;
                        self.end();
                    }
                    After::Nothing => return Err("this is the last song in the queue".into()),
                }
            }
            Command::Previous => {
                self.playing()?;
                match self.list.previous().filter(|_| self.position() < RESTART) {
                    Some(at) => self.begin_at(at),
                    None => self.jump(0.0),
                }
            }
            Command::SeekTo(seconds) => self.seek(seconds)?,
            Command::SeekBy(seconds) => self.seek(self.position() + seconds)?,
            Command::SetVolume(volume) => {
                self.volume = volume.min(100);
                self.set_volume();
            }
            Command::Shuffle => {
                self.list.toggle_shuffle();
                self.hub.set_queue(self.list.queue());
            }
            Command::Repeat => self.list.toggle_repeat(),
            Command::PlayTrack { id, playlist } => {
                let track = Track { id: id.clone(), ..Track::default() };
                let song = self.library.known(&id).unwrap_or(track);
                self.list.replace(Listing::default(), &song);
                self.begin(song);
                self.list_from(match playlist {
                    Some(playlist) => Start::Playlist { id: playlist, song: Some(id) },
                    None => Start::Song(id),
                });
                return Ok(true);
            }
            Command::PlayPlaylist(id) => {
                self.awaits_list = true;
                self.list_from(Start::Playlist { id, song: None });
                return Ok(true);
            }
            Command::PlayQueueItem(at) if at < self.list.len() => self.begin_at(at),
            Command::PlayQueueItem(_) => return Err("the queue has no such song".into()),
            _ => return Err("this command is for someone else".into()),
        }
        Ok(false)
    }

    fn playing(&self) -> Result<&Now, String> {
        self.now.as_ref().ok_or_else(|| "nothing is playing".into())
    }

    fn resume(&mut self) -> Result<(), String> {
        let has_ended = self.playing()?.has_ended;
        self.is_playing = true;
        if has_ended {
            self.jump(0.0);
        }
        let Some(now) = &self.now else { return Ok(()) };
        if matches!(self.sources.get(&now.song.id), Some(Search::Failed(..))) {
            self.sources.remove(&now.song.id);
        }
        if let (Some(deck), Some(speaker)) = (&now.deck, &mut self.speaker) {
            deck.source().retry();
            return speaker.play().inspect_err(|_| self.is_playing = false);
        }
        Ok(())
    }

    fn pause(&mut self) -> Result<(), String> {
        self.playing()?;
        self.stop();
        Ok(())
    }

    fn stop(&mut self) {
        (self.is_playing, self.stopped_at) = (false, Instant::now());
        if let Some(speaker) = &mut self.speaker {
            speaker.pause();
        }
    }

    /// The song goes on from here when there are speakers again.
    fn close_speaker(&mut self) {
        let position = self.position();
        self.speaker = None;
        if let Some(now) = &mut self.now {
            (now.start, now.deck) = (position, None);
        }
    }

    /// Gives back what only playing needs. What is loaded of the songs stays, so
    /// that nothing has to be loaded again.
    fn rest(&mut self) {
        self.close_speaker();
        self.is_resting = true;
        self.remember();
    }

    fn seek(&mut self, seconds: f64) -> Result<(), String> {
        self.playing()?;
        // Landing exactly on the end would skip the song.
        self.jump(seconds.clamp(0.0, (self.length() - 1.0).max(0.0)));
        Ok(())
    }

    /// Goes to another moment of the same song.
    fn jump(&mut self, seconds: f64) {
        let Some(now) = &mut self.now else { return };
        (now.start, now.deck, now.has_ended) = (seconds, None, false);
        self.has_news = true;
    }

    /// How loud the music is. Like on YouTube Music's page, half the volume is
    /// half the strength.
    fn set_volume(&mut self) {
        if let Some(speaker) = &mut self.speaker {
            speaker.set_volume(f32::from(self.volume) / 100.0);
        }
    }

    // ---- From song to song ----

    fn begin_at(&mut self, at: usize) {
        if let Some(song) = self.list.select(at).cloned() {
            self.begin(song);
            self.hub.set_queue(self.list.queue());
        }
    }

    fn begin(&mut self, song: Track) {
        if matches!(self.sources.get(&song.id), Some(Search::Failed(..))) {
            self.sources.remove(&song.id);
        }
        self.end();
        self.now = Some(Now { song, start: 0.0, deck: None, has_ended: false, is_counted: false });
        self.is_playing = true;
    }

    /// Ends the current song without choosing another one.
    fn end(&mut self) {
        if let Some(speaker) = &mut self.speaker {
            speaker.load(None, 1.0);
        }
        if let Some(now) = &mut self.now {
            (now.deck, now.has_ended) = (None, true);
        }
        self.has_news = true;
    }

    /// The song has played to its end.
    fn ended(&mut self) {
        if self.list.repeat != Repeat::One {
            return self.advance();
        }
        self.jump(0.0);
        if let Some(now) = &mut self.now {
            now.is_counted = false;
        }
    }

    fn advance(&mut self) {
        match self.list.next() {
            After::Song(at) => self.begin_at(at),
            // It goes on as soon as there are more songs.
            After::Unknown => self.end(),
            After::Nothing => {
                self.end();
                self.stop();
            }
        }
    }

    /// Continues with a song that was not known until now.
    fn go_on(&mut self) {
        self.hub.set_queue(self.list.queue());
        if self.is_playing && self.now.as_ref().is_some_and(|now| now.has_ended) {
            self.advance();
        }
    }

    /// Tells whoever wanted this song what became of it. Returns whether anyone did.
    fn answer(&mut self, result: Result<(), String>) -> bool {
        let waiting = self.waiting.take_if(|_| !self.awaits_list);
        if let Some((client, id)) = waiting {
            self.answers.push((client, id, result.map(|()| Reply::Done)));
        }
        waiting.is_some()
    }

    fn failed(&mut self, failure: &Failure) {
        let track = self.now.as_ref().map(|now| now.song.clone()).unwrap_or_default();
        eprintln!("cannot play \"{}\" ({}): {failure}", track.title, track.id);
        self.has_news = true;
        self.failures += 1;
        // After a jump, the song goes on from there.
        let position = self.position();
        if let Some(now) = self.now.as_mut().filter(|now| !now.has_ended) {
            now.start = position;
        }
        if self.answer(Err(failure.to_string())) {
            return self.stop();
        }
        match (failure, self.list.next()) {
            (Failure::Refused(_), After::Song(at)) if self.failures < FAILURES => self.begin_at(at),
            _ => self.stop(),
        }
    }

    // ---- Things that take time ----

    fn find(&mut self, id: String) {
        let is_known = match self.sources.get(&id) {
            Some(Search::Failed(Failure::Offline, since)) => since.elapsed() < PATIENCE,
            search => search.is_some(),
        };
        if is_known {
            return;
        }
        self.sources.insert(id.clone(), Search::Running);
        let (library, sender) = (self.library.clone(), self.sender.clone());
        thread::spawn(move || {
            let wake = sender.clone();
            let result = Source::open(library, &id, move || drop(wake.send(Event::Wake)));
            let _ = sender.send(Event::Found { id, result });
        });
    }

    fn list_from(&mut self, start: Start) {
        self.ticket += 1;
        self.is_listing = true;
        let (library, sender, ticket) = (self.library.clone(), self.sender.clone(), self.ticket);
        thread::spawn(move || {
            let _ = sender.send(Event::Listed { ticket, result: library.queue(&start) });
        });
    }

    /// The playlist that is still loading must not take over any more.
    fn forget_list(&mut self) {
        if std::mem::take(&mut self.awaits_list) {
            self.ticket += 1;
            self.is_listing = false;
        }
    }

    fn listed(&mut self, result: Result<Listing, Failure>) {
        self.is_listing = false;
        if std::mem::take(&mut self.awaits_list) {
            let first = result.map(|listing| (listing.songs.get(listing.current).cloned(), listing));
            match first {
                Ok((Some(song), listing)) => {
                    self.list.replace(listing, &song);
                    self.begin(song);
                }
                other => {
                    let reason = other.err().map(|failure| failure.to_string());
                    self.answer(Err(reason.unwrap_or_else(|| "this playlist is empty".into())));
                    return;
                }
            }
        } else if let Some(now) = &mut self.now {
            // The song plays anyway. Only what follows it is unknown.
            let listing = result.inspect_err(|failure| eprintln!("cannot load the queue: {failure}"));
            self.list.replace(listing.unwrap_or_default(), &now.song);
            if let Some(song) = self.list.current().filter(|song| !song.title.is_empty()) {
                now.song = song.clone();
            }
        }
        self.has_news = true;
        self.go_on();
    }

    /// Asks for more songs when the queue is running out of them.
    fn load_more(&mut self) {
        let Some(more) = self.list.wanted().filter(|_| !self.is_listing).cloned() else { return };
        self.is_listing = true;
        let (library, sender, ticket) = (self.library.clone(), self.sender.clone(), self.ticket);
        thread::spawn(move || {
            let result = match more {
                More::Rest(more) => library.more(&more),
                More::Similar(id) => library.queue(&Start::Song(id)),
            };
            let _ = sender.send(Event::More { ticket, result });
        });
    }

    // ---- What goes on by itself ----

    /// Keeps the music going. Returns when to call this again, at the latest.
    pub fn step(&mut self) -> Option<Duration> {
        self.is_resting &= !self.is_playing;
        if self.is_resting {
            return self.show_levels();
        }
        self.prepare();
        if !self.attach() {
            return Some(Duration::ZERO);
        }
        self.load_more();
        self.count();
        let mut pause = (self.is_playing && self.now.is_some()).then(|| NEWS.saturating_sub(self.last_news.elapsed()));
        if let Some(deck) = self.now.as_mut().and_then(|now| now.deck.as_mut()) {
            let (fill, left) = (deck.fill(), deck.left());
            if deck.has_started() {
                self.failures = 0;
                self.answer(Ok(()));
            }
            match fill {
                Fill::End if self.is_playing && left == 0.0 => {
                    self.ended();
                    return Some(Duration::ZERO);
                }
                Fill::Failed(failure) if self.is_playing && left == 0.0 => {
                    self.failed(&failure);
                    return Some(Duration::ZERO);
                }
                Fill::End | Fill::Failed(_) => pause = pause.map(|pause| pause.min(Duration::from_secs_f64(left))),
                Fill::Full | Fill::Loading => {}
            }
        }
        if !self.is_playing && self.speaker.is_some() {
            let left = REST.saturating_sub(self.stopped_at.elapsed());
            if left.is_zero() {
                self.rest();
            } else {
                pause = Some(left);
            }
        }
        let levels = self.show_levels();
        pause.into_iter().chain(levels).min()
    }

    /// Finds the current song, and in time the next one.
    fn prepare(&mut self) {
        let Some(now) = &self.now else { return };
        let id = now.song.id.clone();
        let next = if let After::Song(at) = self.list.next() { self.list.song(at) } else { None };
        let next = next.map(|song| song.id.clone());
        self.sources.retain(|known, _| *known == id || Some(known) == next.as_ref());
        self.find(id);
        let is_settled = self.position() > SETTLED || self.length() - self.position() < 6.0 * SETTLED;
        if self.is_playing && is_settled && self.now.as_ref().is_some_and(|now| now.deck.is_some()) {
            next.into_iter().for_each(|next| self.find(next));
        }
    }

    /// Puts the current song in as soon as it is found. Returns whether it can
    /// still be played; if not, there is another one now.
    fn attach(&mut self) -> bool {
        let is_wanted = self.is_playing || self.waiting.is_some();
        let Some(now) = self.now.as_mut().filter(|now| is_wanted && now.deck.is_none() && !now.has_ended) else {
            return true;
        };
        let source = match self.sources.get(&now.song.id) {
            Some(Search::Found(source)) => source.clone(),
            // The music goes on by itself when the connection is back.
            Some(Search::Failed(Failure::Offline, _)) if self.waiting.is_none() => return true,
            Some(Search::Failed(failure, _)) => {
                self.failed(&failure.clone());
                return false;
            }
            Some(Search::Running) | None => return true,
        };
        if now.song.title.is_empty() {
            now.song = source.track.clone();
            self.list.describe(&now.song);
        }
        let start = now.start;
        let result = self.load(source, start);
        self.has_news = true;
        if let Err(reason) = &result {
            // No other song would do any better.
            self.failures = FAILURES;
            self.failed(&Failure::Refused(reason.clone()));
        }
        result.is_ok()
    }

    /// Puts the song into the user's history, unless they have only had a glimpse.
    fn count(&mut self) {
        let heard = self.speaker.as_ref().map_or(0.0, |speaker| speaker.heard());
        let is_due = |now: &&mut Now| !now.is_counted && now.deck.is_some() && heard > SETTLED;
        let Some(now) = self.now.as_mut().filter(is_due) else { return };
        now.is_counted = true;
        let (library, id) = (self.library.clone(), now.song.id.clone());
        thread::spawn(move || library.played(&id));
        // In case that the computer is switched off while the music plays.
        self.remember();
    }

    fn load(&mut self, source: Arc<Source>, start: f64) -> Result<(), String> {
        if self.speaker.is_none() {
            self.speaker = Some((self.open)()?);
            self.set_volume();
        }
        let (Some(speaker), Some(now)) = (&mut self.speaker, &mut self.now) else { return Ok(()) };
        let gain = source.gain;
        let (mut deck, sound) = Deck::new(source, start, speaker.rate());
        deck.fill();
        speaker.load(Some(sound), gain);
        now.deck = Some(deck);
        if self.is_playing { speaker.play() } else { Ok(()) }
    }

    /// Measures the music while someone looks. Returns when to do it again.
    fn show_levels(&mut self) -> Option<Duration> {
        if !self.hub.has_meter() {
            self.is_silent = true;
            return None;
        }
        let speaker = self.speaker.as_ref().filter(|_| self.is_playing);
        if speaker.is_none() && self.is_silent {
            return None;
        }
        let wait = LEVELS.saturating_sub(self.last_levels.elapsed());
        if !wait.is_zero() {
            return Some(wait);
        }
        self.last_levels = Instant::now();
        let mut sound = [0.0; WINDOW];
        if let Some(speaker) = speaker {
            speaker.look(&mut sound);
        }
        let levels = self.meter.read(&sound, speaker.map_or(48_000, |speaker| speaker.rate()));
        let was_silent = std::mem::replace(&mut self.is_silent, levels == [0; BANDS]);
        if !(was_silent && self.is_silent) {
            self.hub.show_levels(&levels);
        }
        Some(LEVELS)
    }

    // ---- What there is to see ----

    fn length(&self) -> f64 {
        let Some(now) = &self.now else { return 0.0 };
        match self.sources.get(&now.song.id) {
            Some(Search::Found(source)) => source.length,
            _ => parse::seconds(&now.song.length),
        }
    }

    fn position(&self) -> f64 {
        let position = match (&self.now, &self.speaker) {
            (Some(Now { has_ended: true, .. }), _) => self.length(),
            (Some(Now { deck: Some(deck), .. }), Some(speaker)) => deck.start() + speaker.heard(),
            (Some(now), _) => now.start,
            (None, _) => 0.0,
        };
        position.min(self.length())
    }

    pub fn state(&self) -> State {
        State {
            track: self.now.as_ref().map(|now| now.song.clone()),
            playing: self.is_playing && self.now.is_some(),
            position: (self.position() * 10.0).round() / 10.0,
            duration: self.length().round(),
            volume: self.volume,
            shuffle: Some(self.list.is_shuffled()),
            repeat: Some(self.list.repeat),
        }
    }

    /// Tells the terminals what has changed, and answers them. Returns whether
    /// anything did change.
    fn report(&mut self) -> bool {
        let is_due = self.is_playing && self.last_news.elapsed() >= NEWS;
        let is_reporting = std::mem::take(&mut self.has_news) || is_due;
        if is_reporting {
            self.last_news = Instant::now();
            self.hub.set_player(self.state());
        }
        for (client, id, result) in self.answers.drain(..) {
            self.hub.reply(client, id, result);
        }
        is_reporting
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{deck::tests::silence, source::tests::Shelf, youtube::lock};
    use rtrb::Consumer;
    use std::{
        env, fs,
        path::PathBuf,
        sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering::Relaxed},
            mpsc::channel,
        },
    };
    use ytmcli_protocol::{EngineMessage, Queue, Response};

    const RATE: u32 = 44_100;

    #[derive(Default)]
    struct Room {
        sound: Option<Consumer<f32>>,
        heard: usize,
        is_on: bool,
        volume: f32,
        is_broken: bool,
        opened: usize,
    }

    /// Plays only when a test listens.
    struct FakeSpeaker(Arc<Mutex<Room>>);

    impl Speaker for FakeSpeaker {
        fn rate(&self) -> u32 {
            RATE
        }
        fn load(&mut self, sound: Option<Consumer<f32>>, _: f32) {
            let mut room = lock(&self.0);
            (room.sound, room.heard) = (sound, 0);
        }
        fn play(&mut self) -> Result<(), String> {
            lock(&self.0).is_on = true;
            Ok(())
        }
        fn pause(&mut self) {
            lock(&self.0).is_on = false;
        }
        fn set_volume(&mut self, volume: f32) {
            lock(&self.0).volume = volume;
        }
        fn heard(&self) -> f64 {
            lock(&self.0).heard as f64 / f64::from(RATE)
        }
        fn look(&self, sound: &mut [f32; WINDOW]) {
            sound.iter_mut().enumerate().for_each(|(at, sound)| *sound = (at as f32 / 10.0).sin());
        }
    }

    struct Stage {
        player: Player,
        events: Receiver<Event>,
        messages: Receiver<EngineMessage>,
        client: u64,
        hub: Arc<Hub>,
        room: Arc<Mutex<Room>>,
        shelf: Arc<Shelf>,
        file: Arc<File>,
    }

    /// What the player remembers, until the test is over.
    struct File(PathBuf);

    impl Drop for File {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    fn listing(ids: &[&str], more: Option<&str>) -> Listing {
        let all = Track { length: "0:10".into(), ..Track::default() };
        let song = |id: &&str| Track { id: id.to_string(), title: format!("Title {id}"), ..all.clone() };
        Listing { songs: ids.iter().map(song).collect(), more: more.map(Into::into), ..Listing::default() }
    }

    impl Stage {
        /// Songs of 10 seconds each. The listings answer the questions for queues, in order.
        fn new(listings: impl IntoIterator<Item = Listing>) -> Self {
            let shelf = Shelf::new(silence(2));
            *lock(&shelf.listings) = listings.into_iter().collect::<Vec<_>>().into_iter().rev().collect();
            static COUNT: AtomicUsize = AtomicUsize::new(0);
            let name = format!("ytmcli-queue-{}-{}.json", std::process::id(), COUNT.fetch_add(1, Relaxed));
            Self::start_with(shelf, Arc::new(File(env::temp_dir().join(name))))
        }

        /// Quits, and starts again.
        fn restart(self) -> Self {
            let _ = self.player.sender.send(Event::Quit);
            self.player.run(&self.events, |_| {});
            Self::start_with(self.shelf, self.file)
        }

        fn start_with(shelf: Arc<Shelf>, file: Arc<File>) -> Self {
            let (hub, room) = (Arc::<Hub>::default(), Arc::<Mutex<Room>>::default());
            let (sender, events) = channel();
            let speakers = room.clone();
            let open = move || {
                let mut room = lock(&speakers);
                room.opened += 1;
                match room.is_broken {
                    true => Err("no speakers".into()),
                    false => Ok(Box::new(FakeSpeaker(speakers.clone())) as Box<dyn Speaker>),
                }
            };
            let memory = Memory(file.0.clone());
            let player = Player::new(hub.clone(), shelf.clone(), sender, Box::new(open), 80, memory);
            let (send, messages) = channel();
            let client = hub.connect(send);
            messages.try_iter().count();
            Self { player, events, messages, client, hub, room, shelf, file }
        }

        /// Lets everything happen that does not need time to pass.
        fn settle(&mut self) {
            loop {
                while self.player.step() == Some(Duration::ZERO) {
                    self.player.report();
                }
                self.player.report();
                let is_online = !self.shelf.is_offline.load(Relaxed);
                let is_busy = self.player.is_listing
                    || self.player.sources.values().any(|search| match search {
                        Search::Running => true,
                        Search::Found(source) => is_online && source.is_loading(),
                        Search::Failed(..) => false,
                    });
                match self.events.recv_timeout(Duration::from_millis(if is_busy { 5_000 } else { 30 })) {
                    Ok(event) => self.player.handle(event),
                    Err(_) => return,
                }
            }
        }

        fn answers(&mut self) -> Vec<Result<Reply, String>> {
            let messages = self.messages.try_iter();
            messages
                .filter_map(
                    |m| if let EngineMessage::Response(Response { result, .. }) = m { Some(result) } else { None },
                )
                .collect()
        }

        fn ask(&mut self, command: Command) -> Result<Reply, String> {
            self.player.handle(Event::Command { client: self.client, id: 1, command });
            self.settle();
            self.answers().pop().expect("every command gets an answer")
        }

        fn start(&mut self, id: &str) -> Result<Reply, String> {
            self.ask(Command::PlayTrack { id: id.into(), playlist: None })
        }

        /// Plays this many seconds.
        fn listen(&mut self, seconds: f64) {
            let mut left = (seconds * f64::from(RATE)) as usize;
            let mut dry = 0;
            while left > 0 && dry < 20 {
                let mut room = lock(&self.room);
                if !room.is_on {
                    break;
                }
                let mut count = 0;
                if let Some(sound) = &mut room.sound {
                    while count < left && sound.pop().is_ok() && sound.pop().is_ok() {
                        count += 1;
                    }
                }
                room.heard += count;
                left -= count;
                dry = if count == 0 { dry + 1 } else { 0 };
                drop(room);
                self.settle();
            }
        }

        fn now(&self) -> (String, f64, bool) {
            let state = self.player.state();
            (state.track.unwrap_or_default().id, state.position, state.playing)
        }

        /// What YouTube was asked for.
        fn requests(&self) -> Vec<String> {
            lock(&self.shelf.log).iter().filter(|line| !line.starts_with("played ")).cloned().collect()
        }

        /// The songs that counted. This waits for as many as there should be, and
        /// a little longer in case that there are more.
        fn played(&self, count: usize) -> Vec<String> {
            let songs = || -> Vec<String> {
                lock(&self.shelf.log).iter().filter_map(|line| line.strip_prefix("played ").map(Into::into)).collect()
            };
            let start = Instant::now();
            while songs().len() < count && start.elapsed() < Duration::from_secs(5) {
                thread::sleep(Duration::from_millis(5));
            }
            thread::sleep(Duration::from_millis(50));
            songs()
        }

        fn queue(&self) -> (Vec<String>, Option<usize>) {
            let Reply::Queue(Queue { tracks, current }) = self.hub.queue() else { panic!() };
            (tracks.into_iter().map(|track| track.id).collect(), current)
        }
    }

    fn now(id: &str, position: f64, playing: bool) -> (String, f64, bool) {
        (id.into(), position, playing)
    }

    fn queue(ids: &[&str], current: usize) -> (Vec<String>, Option<usize>) {
        (ids.iter().map(|id| id.to_string()).collect(), Some(current))
    }

    #[test]
    fn a_chosen_song_plays_and_similar_ones_follow() {
        let mut stage = Stage::new([listing(&["a", "b", "c"], None)]);
        assert_eq!(stage.start("a"), Ok(Reply::Done));
        assert_eq!((stage.now(), stage.queue()), (now("a", 0.0, true), queue(&["a", "b", "c"], 0)));
        assert!(stage.requests().contains(&"Song(\"a\")".into()));
        let state = stage.player.state();
        assert_eq!((state.track.unwrap().title.as_str(), state.duration, state.volume), ("Title a", 10.0, 80));
        stage.listen(4.0);
        assert_eq!(stage.now(), now("a", 4.0, true));
        stage.listen(6.5);
        let (id, position, playing) = stage.now();
        assert!(id == "b" && (0.4..0.6).contains(&position) && playing, "{id} {position}");
        assert_eq!(stage.queue().1, Some(1));
    }

    #[test]
    fn nothing_plays_before_a_song_is_chosen() {
        let mut stage = Stage::new([]);
        for command in
            [Command::Play, Command::Pause, Command::Toggle, Command::Next, Command::Previous, Command::SeekTo(3.0)]
        {
            assert_eq!(stage.ask(command), Err("nothing is playing".into()));
        }
        assert_eq!(stage.ask(Command::PlayQueueItem(0)), Err("the queue has no such song".into()));
        assert_eq!(stage.ask(Command::SetVolume(30)), Ok(Reply::Done));
        assert_eq!((stage.player.state().volume, lock(&stage.room).opened), (30, 0));
    }

    #[test]
    fn pausing_and_jumping() {
        let mut stage = Stage::new([listing(&["a", "b"], None)]);
        stage.start("a").unwrap();
        assert_eq!(lock(&stage.room).volume, 0.8);
        stage.listen(3.0);
        stage.ask(Command::Toggle).unwrap();
        assert_eq!((stage.now(), lock(&stage.room).is_on), (now("a", 3.0, false), false));
        stage.ask(Command::SeekBy(4.0)).unwrap();
        assert_eq!(stage.now(), now("a", 7.0, false));
        stage.ask(Command::Play).unwrap();
        assert_eq!(stage.now(), now("a", 7.0, true));
        stage.listen(1.0);
        assert_eq!(stage.now(), now("a", 8.0, true));
        // The end itself is out of reach.
        stage.ask(Command::SeekTo(99.0)).unwrap();
        assert_eq!(stage.now(), now("a", 9.0, true));
        stage.ask(Command::SeekBy(-99.0)).unwrap();
        assert_eq!(stage.now(), now("a", 0.0, true));
    }

    #[test]
    fn going_back_means_the_start_of_the_song_first() {
        let mut stage = Stage::new([listing(&["a", "b"], None)]);
        stage.start("a").unwrap();
        stage.ask(Command::Next).unwrap();
        stage.listen(4.0);
        stage.ask(Command::Previous).unwrap();
        assert_eq!(stage.now(), now("b", 0.0, true));
        stage.ask(Command::Previous).unwrap();
        assert_eq!(stage.now(), now("a", 0.0, true));
        stage.ask(Command::Previous).unwrap();
        assert_eq!((stage.now(), stage.queue().1), (now("a", 0.0, true), Some(0)));
    }

    #[test]
    fn a_like_shows_everywhere() {
        let mut stage = Stage::new([listing(&["a", "b", "a"], None)]);
        stage.start("a").unwrap();
        stage.player.handle(Event::Liked { song: "a".into(), on: true });
        let likes = |stage: &Stage| {
            let Reply::Queue(Queue { tracks, .. }) = stage.hub.queue() else { panic!() };
            (tracks.iter().map(|track| track.liked).collect(), stage.player.state().track.unwrap().liked)
        };
        assert_eq!(likes(&stage), (vec![Some(true), None, Some(true)], Some(true)));
        // The song that plays hears nothing about another one.
        stage.player.handle(Event::Liked { song: "b".into(), on: false });
        assert_eq!(likes(&stage), (vec![Some(true), Some(false), Some(true)], Some(true)));
    }

    #[test]
    fn repeating() {
        let mut stage = Stage::new([Listing { is_endless: true, ..listing(&["a", "b"], None) }]);
        stage.start("b").unwrap();
        stage.ask(Command::Repeat).unwrap();
        stage.listen(10.5);
        assert_eq!(stage.now().0, "a");
        stage.ask(Command::Repeat).unwrap();
        stage.listen(10.5);
        assert_eq!((stage.now().0.as_str(), stage.player.state().repeat), ("a", Some(Repeat::One)));
        // Skipping still works.
        stage.ask(Command::Next).unwrap();
        assert_eq!(stage.now().0, "b");
    }

    #[test]
    fn songs_count_once_they_are_heard() {
        let mut stage = Stage::new([listing(&["a", "b", "c"], None)]);
        stage.start("a").unwrap();
        stage.listen(4.0);
        // Looking around in a song is not listening to it.
        stage.ask(Command::SeekTo(5.0)).unwrap();
        stage.listen(2.0);
        stage.ask(Command::Next).unwrap();
        assert!(stage.played(0).is_empty());
        stage.listen(6.0);
        assert_eq!(stage.played(1), ["b"]);
        stage.ask(Command::SeekTo(0.0)).unwrap();
        stage.listen(6.0);
        assert_eq!(stage.played(1), ["b"]);
        // Every repetition counts.
        stage.ask(Command::Repeat).unwrap();
        stage.ask(Command::Repeat).unwrap();
        stage.listen(10.0);
        assert_eq!((stage.now().0.as_str(), stage.played(2)), ("b", vec!["b".into(), "b".into()]));
    }

    #[test]
    fn the_music_stops_at_the_end_of_the_queue() {
        let mut stage = Stage::new([listing(&["a"], None)]);
        stage.start("a").unwrap();
        stage.listen(10.0);
        // There were no similar songs either.
        assert_eq!((stage.now(), lock(&stage.room).is_on), (now("a", 10.0, false), false));
        assert_eq!(stage.ask(Command::Next), Err("this is the last song in the queue".into()));
        stage.ask(Command::Play).unwrap();
        assert_eq!(stage.now(), now("a", 0.0, true));
    }

    #[test]
    fn the_queue_grows_before_it_ends() {
        let mut stage =
            Stage::new([listing(&["a", "b"], Some("rest")), listing(&["b", "c"], None), listing(&["c", "d"], None)]);
        stage.start("a").unwrap();
        assert_eq!(stage.queue(), queue(&["a", "b", "c"], 0));
        stage.ask(Command::PlayQueueItem(1)).unwrap();
        assert_eq!(stage.queue(), queue(&["a", "b", "c", "d"], 1));
        assert_eq!(
            stage.requests().iter().filter(|line| !line.contains('/')).collect::<Vec<_>>(),
            ["Song(\"a\")", "rest", "Song(\"c\")"]
        );
    }

    #[test]
    fn songs_that_do_not_play_are_reported_or_skipped() {
        let mut stage = Stage::new([listing(&["a", "bad1", "b", "bad2", "bad3", "bad4", "c"], None)]);
        assert_eq!(stage.start("bad"), Err("no such song".into()));
        assert_eq!((stage.now().2, stage.queue().1), (false, Some(0)));
        stage.ask(Command::PlayQueueItem(2)).unwrap();
        assert_eq!(stage.now(), now("b", 0.0, true));
        // Three in a row are no accident.
        stage.ask(Command::Next).unwrap();
        assert_eq!((stage.now().0.as_str(), stage.now().2), ("bad4", false));
        stage.ask(Command::Next).unwrap();
        assert_eq!(stage.now(), now("c", 0.0, true));
    }

    #[test]
    fn a_lost_connection_only_interrupts_the_music() {
        let mut stage = Stage::new([listing(&["a", "b", "c", "d"], None)]);
        stage.start("a").unwrap();
        stage.shelf.is_offline.store(true, Relaxed);
        // The next song was ready in time, but not the one after that.
        stage.listen(10.5);
        assert_eq!(stage.now(), now("b", 0.5, true));
        stage.listen(10.0);
        assert_eq!(stage.now(), now("c", 0.0, true));
        // Whoever asks for a song now should know why there is none.
        assert_eq!(stage.ask(Command::PlayTrack { id: "c".into(), playlist: None }), Err(Failure::Offline.to_string()));
        stage.ask(Command::Play).unwrap();
        assert_eq!(stage.now(), now("c", 0.0, true));
        stage.shelf.is_offline.store(false, Relaxed);
        thread::sleep(PATIENCE);
        stage.settle();
        stage.listen(1.0);
        assert_eq!(stage.now(), now("c", 1.0, true));
    }

    #[test]
    fn a_playlist_takes_over_once_it_is_there() {
        let mut stage = Stage::new([listing(&["a", "b", "c"], None), listing(&["x", "y", "z"], None)]);
        stage.start("a").unwrap();
        stage.listen(2.0);
        stage.player.handle(Event::Command { client: stage.client, id: 5, command: Command::PlayPlaylist("p".into()) });
        stage.player.step();
        assert_eq!(stage.now(), now("a", 2.0, true));
        assert_eq!(stage.answers(), []);
        stage.settle();
        assert_eq!((stage.now(), stage.queue()), (now("x", 0.0, true), queue(&["x", "y", "z"], 0)));
        assert_eq!(stage.answers(), [Ok(Reply::Done)]);
        // One that does not exist changes nothing.
        stage.listen(1.0);
        assert_eq!(stage.ask(Command::PlayPlaylist("q".into())), Err("no more".into()));
        assert_eq!((stage.now(), stage.queue()), (now("x", 1.0, true), queue(&["x", "y", "z"], 0)));
    }

    #[test]
    fn a_playlist_does_not_take_over_after_another_choice() {
        let mut stage = Stage::new([listing(&["a", "b", "c", "d"], None), listing(&["x", "y", "z"], None)]);
        stage.start("a").unwrap();
        for command in [Command::PlayPlaylist("p".into()), Command::Next] {
            stage.player.handle(Event::Command { client: stage.client, id: 5, command });
        }
        stage.settle();
        assert_eq!((stage.now(), stage.queue()), (now("b", 0.0, true), queue(&["a", "b", "c", "d"], 1)));
        assert_eq!(stage.answers(), [Ok(Reply::Done), Ok(Reply::Done)]);
    }

    #[test]
    fn skipping_waits_for_more_songs_even_while_one_repeats() {
        let mut stage = Stage::new([listing(&["a"], Some("rest")), listing(&["b", "c", "d"], None)]);
        stage.player.handle(Event::Command {
            client: stage.client,
            id: 5,
            command: Command::PlayTrack { id: "a".into(), playlist: None },
        });
        stage.player.handle(Event::Command { client: stage.client, id: 6, command: Command::Repeat });
        stage.player.handle(Event::Command { client: stage.client, id: 7, command: Command::Repeat });
        stage.player.handle(Event::Command { client: stage.client, id: 8, command: Command::Next });
        stage.settle();
        assert_eq!((stage.now(), stage.player.state().repeat), (now("b", 0.0, true), Some(Repeat::One)));
        assert_eq!(stage.queue(), queue(&["a", "b", "c", "d"], 1));
    }

    #[test]
    fn the_last_choice_wins() {
        let mut stage = Stage::new([listing(&["a", "z"], None), listing(&["b", "z"], None)]);
        for (id, song) in [(1, "a"), (2, "b")] {
            let command = Command::PlayTrack { id: song.into(), playlist: None };
            stage.player.handle(Event::Command { client: stage.client, id, command });
        }
        stage.settle();
        assert_eq!(stage.now(), now("b", 0.0, true));
        assert_eq!(stage.queue().0[0], "b");
        assert_eq!(stage.answers(), [Ok(Reply::Done), Ok(Reply::Done)]);
    }

    #[test]
    fn new_speakers_continue_where_the_old_ones_stopped() {
        let mut stage = Stage::new([listing(&["a", "b"], None)]);
        stage.start("a").unwrap();
        stage.listen(3.0);
        stage.player.handle(Event::SpeakerLost);
        stage.settle();
        let (id, position, playing) = stage.now();
        assert!(id == "a" && (position - 3.0).abs() < 0.1 && playing, "{position}");
        let opened = |stage: &Stage| lock(&stage.room).opened;
        assert_eq!((opened(&stage), lock(&stage.room).volume), (2, 0.8));
        // Without any, the music stops instead of running through the queue.
        lock(&stage.room).is_broken = true;
        stage.player.handle(Event::SpeakerLost);
        stage.settle();
        assert_eq!((stage.now().0.as_str(), stage.now().2, opened(&stage)), ("a", false, 3));
        assert_eq!(stage.start("b"), Err("no speakers".into()));
    }

    #[test]
    fn a_long_pause_gives_the_speakers_back_and_loads_nothing_again() {
        let mut stage = Stage::new([listing(&["a", "b"], None)]);
        stage.start("a").unwrap();
        stage.listen(3.0);
        stage.ask(Command::Pause).unwrap();
        assert!(stage.player.step().is_some_and(|pause| pause <= REST) && stage.player.speaker.is_some());
        let loaded = stage.requests();
        stage.player.stopped_at -= REST;
        stage.settle();
        assert!(stage.player.speaker.is_none() && stage.player.step().is_none());
        assert_eq!(stage.now(), now("a", 3.0, false));
        stage.ask(Command::SeekBy(1.0)).unwrap();
        assert!(stage.player.speaker.is_none());
        stage.ask(Command::Play).unwrap();
        assert_eq!((stage.now(), lock(&stage.room).opened), (now("a", 4.0, true), 2));
        assert_eq!((lock(&stage.room).volume, stage.requests()), (0.8, loaded));
        stage.listen(2.0);
        assert_eq!(stage.now(), now("a", 6.0, true));
    }

    #[test]
    fn the_music_is_where_it_was_after_a_new_start() {
        let mut stage = Stage::new([listing(&["a", "b", "c", "d"], Some("rest")), listing(&["e"], None)]);
        stage.start("a").unwrap();
        stage.ask(Command::Next).unwrap();
        stage.ask(Command::Repeat).unwrap();
        stage.listen(6.0);
        let (queue, loaded) = (stage.queue(), stage.requests());
        let mut stage = stage.restart();
        stage.settle();
        let state = stage.player.state();
        assert_eq!((stage.now(), stage.queue(), state.duration), (now("b", 6.0, false), queue, 10.0));
        assert_eq!((state.track.unwrap().title.as_str(), state.repeat), ("Title b", Some(Repeat::All)));
        // Until the music goes on, nobody is asked for anything.
        assert_eq!((stage.requests(), lock(&stage.room).opened), (loaded, 0));
        stage.ask(Command::Play).unwrap();
        stage.listen(1.0);
        assert_eq!(stage.now(), now("b", 7.0, true));
        stage.listen(3.5);
        assert_eq!(stage.now(), now("c", 0.5, true));
        // Nor does a song count twice.
        assert_eq!(stage.played(1), ["b"]);
    }

    #[test]
    fn another_choice_after_a_new_start_leaves_the_old_song_alone() {
        let mut stage = Stage::new([listing(&["a", "b"], None)]);
        stage.start("a").unwrap();
        let mut stage = stage.restart();
        assert_eq!(stage.now(), now("a", 0.0, false));
        lock(&stage.shelf.listings).push(listing(&["x", "y"], None));
        stage.player.handle(Event::Command { client: stage.client, id: 5, command: Command::PlayPlaylist("p".into()) });
        stage.player.step();
        assert!(stage.player.sources.is_empty());
        stage.settle();
        assert_eq!((stage.now(), stage.queue()), (now("x", 0.0, true), queue(&["x", "y"], 0)));
    }

    #[test]
    fn a_damaged_memory_is_no_memory() {
        let stage = Stage::new([]);
        for text in ["", "{}", "[", r#"{"list":{"items":[],"current":3},"position":1}"#] {
            fs::write(&stage.file.0, text).unwrap();
            assert!(Memory(stage.file.0.clone()).load().is_none());
        }
    }

    #[test]
    fn levels_are_only_measured_while_someone_looks() {
        let mut stage = Stage::new([listing(&["a", "b"], None)]);
        stage.start("a").unwrap();
        let levels = |stage: &mut Stage| {
            for _ in 0..12 {
                thread::sleep(LEVELS / 4);
                stage.player.step();
            }
            let messages = stage.messages.try_iter();
            messages
                .filter_map(|m| if let EngineMessage::Levels(levels) = m { Some(levels) } else { None })
                .collect::<Vec<_>>()
        };
        assert!(levels(&mut stage).is_empty());
        stage.hub.set_meter(stage.client, true);
        assert!(levels(&mut stage).iter().any(|levels| levels.iter().any(|level| *level > 50)));
        // They fall to nothing after a pause, and are not repeated then.
        stage.ask(Command::Pause).unwrap();
        for _ in 0..12 {
            levels(&mut stage);
        }
        assert!(levels(&mut stage).is_empty());
        assert!(stage.player.step().is_some_and(|pause| pause > LEVELS));
    }
}
