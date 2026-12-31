//! Loads a song part by part, a little ahead of what is playing. Nothing is ever
//! written to the disk.

use crate::{
    parts::Format,
    youtube::{Failure, Library, Stream, lock},
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Condvar, Mutex},
    thread,
    time::Duration,
};
use ytmcli_protocol::Track;

/// How many parts of 5 seconds each are loaded before a song is played at all,
/// and how many while it plays.
const READY: usize = 2;
const AHEAD: usize = 8;
/// How many parts stay in memory behind the current one, for jumping back.
const BEHIND: usize = 12;
/// How long to wait before a new attempt when the connection fails: at first, and
/// after a while.
const PATIENCE: (Duration, Duration) = (Duration::from_millis(250), Duration::from_secs(8));

/// A song that is being loaded.
pub struct Source {
    shared: Arc<Shared>,
    pub track: Track,
    pub gain: f32,
    /// Seconds.
    pub length: f64,
    /// See [`Stream::format`].
    pub format: Option<Format>,
    /// Where every part starts, in seconds.
    starts: Vec<f64>,
}

struct Shared {
    library: Arc<dyn Library>,
    state: Mutex<State>,
    changed: Condvar,
    /// Called after every part.
    wake: Box<dyn Fn() + Send + Sync>,
}

struct State {
    stream: Stream,
    parts: BTreeMap<usize, Arc<[u8]>>,
    /// The part that is needed first.
    wanted: usize,
    reach: usize,
    failure: Option<Failure>,
    is_closed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Ready(Arc<[u8]>),
    Loading,
    /// The song has no such part.
    End,
    Failed(Failure),
}

impl Source {
    /// Finds a song and starts to load it.
    pub fn open(library: Arc<dyn Library>, id: &str, wake: impl Fn() + Send + Sync + 'static) -> Result<Self, Failure> {
        let stream = library.stream(id)?;
        let (track, gain, format) = (stream.track.clone(), stream.gain, stream.format);
        let length = stream.parts.last().map(|part| part.start + part.length).unwrap_or_default();
        let starts = stream.parts.iter().map(|part| part.start).collect();
        let state = State { stream, parts: BTreeMap::new(), wanted: 0, reach: READY, failure: None, is_closed: false };
        let shared =
            Arc::new(Shared { library, state: Mutex::new(state), changed: Condvar::new(), wake: Box::new(wake) });
        let loader = shared.clone();
        let id = id.to_owned();
        thread::spawn(move || loader.load(&id));
        Ok(Self { shared, track, gain, length, format, starts })
    }

    /// Finds the part for a moment of the song, and where that part starts.
    pub fn find(&self, seconds: f64) -> (usize, f64) {
        let at = self.starts.partition_point(|start| *start <= seconds).saturating_sub(1);
        (at, self.starts.get(at).copied().unwrap_or_default())
    }

    /// Hands out a part if it is there, and makes sure that it comes if not.
    pub fn piece(&self, at: usize) -> Piece {
        let mut state = lock(&self.shared.state);
        if (state.wanted, state.reach) != (at, AHEAD) {
            (state.wanted, state.reach) = (at, AHEAD);
            self.shared.changed.notify_all();
        }
        match (state.parts.get(&at), &state.failure) {
            (Some(part), _) => Piece::Ready(part.clone()),
            _ if at >= state.stream.parts.len() => Piece::End,
            (None, Some(failure)) => Piece::Failed(failure.clone()),
            (None, None) => Piece::Loading,
        }
    }

    /// Tries again after a failure, or right now instead of a little later.
    pub fn retry(&self) {
        lock(&self.shared.state).failure = None;
        self.shared.changed.notify_all();
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        lock(&self.shared.state).is_closed = true;
        self.shared.changed.notify_all();
    }
}

impl State {
    fn missing(&self) -> Option<usize> {
        let last = (self.wanted + self.reach).min(self.stream.parts.len());
        (self.wanted..last).find(|at| !self.parts.contains_key(at)).filter(|_| self.failure.is_none())
    }
}

impl Shared {
    fn load(&self, id: &str) {
        loop {
            let mut state = lock(&self.state);
            let at = loop {
                if state.is_closed {
                    return;
                }
                if let Some(at) = state.missing() {
                    break at;
                }
                state = self.changed.wait(state).unwrap_or_else(|poisoned| poisoned.into_inner());
            };
            drop(state);
            let part = self.fetch(id, at);
            let mut state = lock(&self.state);
            match part {
                Ok(part) => {
                    state.parts.insert(at, part.into());
                    let near = state.wanted.saturating_sub(BEHIND)..=state.wanted + AHEAD;
                    state.parts.retain(|at, _| near.contains(at));
                }
                Err(failure) => state.failure = Some(failure),
            }
            drop(state);
            (self.wake)();
        }
    }

    /// Loads a part. Without a connection, this waits until there is one.
    fn fetch(&self, id: &str, at: usize) -> Result<Vec<u8>, Failure> {
        let (mut pause, longest) = PATIENCE;
        let mut is_renewed = false;
        let has_changed = || Failure::Refused("the song changed while it played".into());
        loop {
            let address = lock(&self.state).stream.parts.get(at).map(|part| part.address.clone());
            let address = address.ok_or_else(has_changed)?;
            let failure = match self.library.part(&address) {
                Ok(part) => return Ok(part),
                // The addresses expire after a few hours.
                Err(Failure::Refused(_)) if !is_renewed => match self.library.stream(id) {
                    Ok(stream) => {
                        let mut state = lock(&self.state);
                        let kind = |stream: &Stream| (stream.format, stream.parts.len());
                        if kind(&stream) != kind(&state.stream) {
                            return Err(has_changed());
                        }
                        is_renewed = true;
                        state.stream = stream;
                        continue;
                    }
                    Err(failure) => failure,
                },
                Err(failure) => failure,
            };
            let state = lock(&self.state);
            if failure != Failure::Offline || state.is_closed {
                return Err(failure);
            }
            drop(self.changed.wait_timeout(state, pause));
            pause = (pause * 2).min(longest);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{parse::Listing, parts::Part, youtube::Start};
    use std::sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{Receiver, channel},
    };

    /// Serves songs from memory. Its addresses expire when `edition` changes.
    #[derive(Default)]
    pub struct Shelf {
        pub parts: Vec<Vec<u8>>,
        pub edition: Mutex<usize>,
        /// Whether nothing can be reached.
        pub is_offline: AtomicBool,
        pub log: Mutex<Vec<String>>,
        /// The answers to the next questions about queues.
        pub listings: Mutex<Vec<Listing>>,
    }

    impl Shelf {
        pub fn new(parts: Vec<Vec<u8>>) -> Arc<Self> {
            Arc::new(Self { parts, ..Self::default() })
        }
    }

    impl Source {
        /// Whether parts are missing that should be there soon.
        pub fn is_loading(&self) -> bool {
            lock(&self.shared.state).missing().is_some()
        }
    }

    impl Library for Shelf {
        fn known(&self, _: &str) -> Option<Track> {
            None
        }

        fn queue(&self, start: &Start) -> Result<Listing, Failure> {
            self.more(&format!("{start:?}"))
        }

        fn more(&self, more: &str) -> Result<Listing, Failure> {
            lock(&self.log).push(more.into());
            lock(&self.listings).pop().ok_or(Failure::Refused("no more".into()))
        }

        fn stream(&self, id: &str) -> Result<Stream, Failure> {
            if self.is_offline.load(Relaxed) {
                return Err(Failure::Offline);
            }
            if id.starts_with("bad") {
                return Err(Failure::Refused("no such song".into()));
            }
            let edition = *lock(&self.edition);
            let part = |at| Part { start: at as f64 * 5.0, length: 5.0, address: format!("{edition}/{at}") };
            let track = Track { id: id.into(), title: format!("Song {id}"), ..Track::default() };
            Ok(Stream { parts: (0..self.parts.len()).map(part).collect(), format: None, gain: 1.0, track })
        }

        fn played(&self, id: &str) {
            lock(&self.log).push(format!("played {id}"));
        }

        fn part(&self, address: &str) -> Result<Vec<u8>, Failure> {
            if self.is_offline.load(Relaxed) {
                return Err(Failure::Offline);
            }
            lock(&self.log).push(address.into());
            let (edition, at) = address.split_once('/').unwrap();
            if edition != lock(&self.edition).to_string() {
                return Err(Failure::Refused("too old".into()));
            }
            Ok(self.parts[at.parse::<usize>().unwrap()].clone())
        }
    }

    fn open(shelf: &Arc<Shelf>) -> (Source, Receiver<()>) {
        let (send, receive) = channel();
        let source = Source::open(shelf.clone(), "x", move || send.send(()).unwrap_or_default()).unwrap();
        (source, receive)
    }

    fn wait(receive: &Receiver<()>, count: usize) {
        for _ in 0..count {
            receive.recv_timeout(Duration::from_secs(5)).expect("a part arrives");
        }
        assert!(receive.recv_timeout(Duration::from_millis(50)).is_err(), "no more parts than needed");
    }

    #[test]
    fn a_song_is_loaded_as_far_as_needed() {
        let shelf = Shelf::new((0..40).map(|at| vec![at]).collect());
        let (source, receive) = open(&shelf);
        assert_eq!((source.length, source.track.title.as_str()), (200.0, "Song x"));
        wait(&receive, READY);
        assert_eq!(source.piece(0), Piece::Ready(Arc::new([0])));
        wait(&receive, AHEAD - READY);
        assert_eq!(source.piece(30), Piece::Loading);
        wait(&receive, AHEAD);
        assert_eq!(source.piece(30), Piece::Ready(Arc::new([30])));
        // The start had to make room.
        assert_eq!(source.piece(0), Piece::Loading);
        assert_eq!(source.piece(40), Piece::End);
    }

    #[test]
    fn moments_have_a_part() {
        let (source, _receive) = open(&Shelf::new(vec![vec![]; 3]));
        assert_eq!((source.find(0.0), source.find(4.9), source.find(5.0)), ((0, 0.0), (0, 0.0), (1, 5.0)));
        assert_eq!((source.find(99.0), source.find(-1.0)), ((2, 10.0), (0, 0.0)));
    }

    #[test]
    fn expired_addresses_are_renewed_once() {
        let shelf = Shelf::new(vec![vec![7]; 20]);
        let (source, receive) = open(&shelf);
        wait(&receive, READY);
        *lock(&shelf.edition) = 1;
        lock(&shelf.log).clear();
        assert_eq!(source.piece(2), Piece::Loading);
        wait(&receive, AHEAD);
        assert_eq!(lock(&shelf.log)[..3], ["0/2", "1/2", "1/3"]);
        assert_eq!(source.piece(2), Piece::Ready(Arc::new([7])));
    }

    #[test]
    fn loading_goes_on_when_the_connection_is_back() {
        let shelf = Shelf::new(vec![vec![7]; 20]);
        let (source, receive) = open(&shelf);
        wait(&receive, READY);
        shelf.is_offline.store(true, Relaxed);
        assert_eq!(source.piece(2), Piece::Loading);
        wait(&receive, 0);
        thread::sleep(Duration::from_millis(400));
        assert_eq!(source.piece(2), Piece::Loading);
        shelf.is_offline.store(false, Relaxed);
        wait(&receive, AHEAD);
        assert_eq!(source.piece(2), Piece::Ready(Arc::new([7])));
    }

    #[test]
    fn a_missing_song_is_an_error() {
        let result = Source::open(Shelf::new(vec![]), "bad", || {});
        assert_eq!(result.err(), Some(Failure::Refused("no such song".into())));
    }
}
