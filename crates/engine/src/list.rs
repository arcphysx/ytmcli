//! The queue: which song is next, and in what order.

use crate::parse::Listing;
use serde::{Deserialize, Serialize};
use std::hash::{BuildHasher, RandomState};
use ytmcli_protocol::{Queue, Repeat, Track};

/// Load more songs when no more than this many are left, with the current one.
const RESERVE: usize = 8;
const LAST_RESERVE: usize = 2;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct List {
    items: Vec<Item>,
    current: usize,
    pub repeat: Repeat,
    is_shuffled: bool,
    more: Option<More>,
    is_endless: bool,
    added: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Item {
    /// Its place without shuffling.
    place: usize,
    song: Track,
}

/// What to ask YouTube Music for to get more songs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum More {
    /// The rest of this queue.
    Rest(String),
    /// Songs like this one, after the end of a playlist.
    Similar(String),
}

/// What follows a song.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum After {
    /// The song with this number.
    Song(usize),
    /// More songs have to be loaded first.
    Unknown,
    Nothing,
}

impl Default for List {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            current: 0,
            repeat: Repeat::Off,
            is_shuffled: false,
            more: None,
            is_endless: false,
            added: 0,
        }
    }
}

impl List {
    /// Starts over with a new queue, in which this song is playing.
    pub fn replace(&mut self, mut listing: Listing, playing: &Track) {
        let is_playing = |song: &Track| song.id == playing.id;
        if !listing.songs.get(listing.current).is_some_and(is_playing) {
            // Some songs come back as another version of themselves.
            listing.current = listing.songs.iter().position(is_playing).unwrap_or_else(|| {
                listing.songs.insert(0, playing.clone());
                0
            });
        }
        (self.items, self.current, self.added) = (Vec::new(), listing.current, 0);
        // The playing song and those before it stay where they are.
        let is_shuffled = std::mem::take(&mut self.is_shuffled);
        self.append(listing);
        if is_shuffled {
            self.toggle_shuffle();
        }
    }

    /// Adds the next songs that YouTube Music has for this queue.
    pub fn append(&mut self, listing: Listing) {
        self.is_endless = listing.is_endless;
        let first = self.items.len();
        for song in listing.songs {
            // A radio likes to bring back songs that already played.
            if first == 0 || self.items[..first].iter().all(|item| item.song.id != song.id) {
                self.items.push(Item { place: self.added, song });
                self.added += 1;
            }
        }
        self.more = listing.more.map(More::Rest).or(self.similar()).filter(|_| self.len() > first);
        if self.is_shuffled {
            shuffle(&mut self.items[first..]);
        }
    }

    fn similar(&self) -> Option<More> {
        self.items.last().map(|item| More::Similar(item.song.id.clone()))
    }

    /// Takes up a queue from before. YouTube Music's radios don't wait that long,
    /// so another one follows.
    pub fn take_up(&mut self) {
        if self.is_endless && matches!(self.more, Some(More::Rest(_))) {
            self.more = self.similar();
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn song(&self, at: usize) -> Option<&Track> {
        self.items.get(at).map(|item| &item.song)
    }

    pub fn current(&self) -> Option<&Track> {
        self.song(self.current)
    }

    pub fn select(&mut self, at: usize) -> Option<&Track> {
        if at < self.len() {
            self.current = at;
        }
        self.song(at)
    }

    /// Fills in what is known about the current song by now.
    pub fn describe(&mut self, song: &Track) {
        if let Some(item) = self.items.get_mut(self.current) {
            item.song = song.clone();
        }
    }

    /// Remembers whether the user likes a song.
    pub fn like(&mut self, id: &str, on: bool) {
        for item in self.items.iter_mut().filter(|item| item.song.id == id) {
            item.song.liked = Some(on);
        }
    }

    pub fn next(&self) -> After {
        match self.current + 1 {
            next if next < self.len() => After::Song(next),
            _ if self.repeats() && !self.items.is_empty() => After::Song(0),
            _ if self.more.is_some() => After::Unknown,
            _ => After::Nothing,
        }
    }

    /// A playlist repeats once all of it is known. A radio would never end.
    fn repeats(&self) -> bool {
        self.repeat == Repeat::All && (self.is_endless || !matches!(self.more, Some(More::Rest(_))))
    }

    pub fn previous(&self) -> Option<usize> {
        self.current.checked_sub(1)
    }

    pub fn is_shuffled(&self) -> bool {
        self.is_shuffled
    }

    /// Mixes the songs that are still to come, or puts all of them back in order.
    pub fn toggle_shuffle(&mut self) {
        self.is_shuffled = !self.is_shuffled;
        if self.is_shuffled {
            let next = (self.current + 1).min(self.len());
            shuffle(&mut self.items[next..]);
        } else if let Some(place) = self.items.get(self.current).map(|item| item.place) {
            self.items.sort_by_key(|item| item.place);
            self.current = self.items.iter().position(|item| item.place == place).unwrap_or_default();
        }
    }

    pub fn toggle_repeat(&mut self) {
        self.repeat = match self.repeat {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        };
    }

    /// What to ask for if the songs are running out.
    pub fn wanted(&self) -> Option<&More> {
        let left = self.len().saturating_sub(self.current);
        let reserve = if matches!(self.more, Some(More::Rest(_))) { RESERVE } else { LAST_RESERVE };
        self.more.as_ref().filter(|_| left <= reserve && !self.repeats())
    }

    /// Nothing more comes, for example because loading it failed.
    pub fn close(&mut self) {
        self.more = None;
    }

    pub fn queue(&self) -> Queue {
        Queue {
            tracks: self.items.iter().map(|item| item.song.clone()).collect(),
            current: (!self.items.is_empty()).then_some(self.current),
        }
    }
}

fn shuffle<T>(items: &mut [T]) {
    // The standard library has no random numbers, but it does have random keys.
    let random = RandomState::new();
    for last in (1..items.len()).rev() {
        items.swap(last, (random.hash_one(last) % (last as u64 + 1)) as usize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: usize) -> Track {
        Track { id: id.to_string(), ..Track::default() }
    }

    fn listing(ids: impl IntoIterator<Item = usize>, more: Option<&str>) -> Listing {
        Listing { songs: ids.into_iter().map(song).collect(), more: more.map(Into::into), ..Listing::default() }
    }

    fn list(count: usize, more: Option<&str>) -> List {
        let mut list = List::default();
        list.replace(listing(0..count, more), &song(0));
        list
    }

    fn rest(token: &str) -> More {
        More::Rest(token.into())
    }

    fn ids(list: &List) -> Vec<usize> {
        list.queue().tracks.iter().map(|track| track.id.parse().unwrap()).collect()
    }

    #[test]
    fn a_queue_plays_to_its_end() {
        let mut list = list(3, None);
        assert_eq!((list.next(), list.previous(), list.wanted()), (After::Song(1), None, None));
        list.select(2);
        // Similar songs follow, unless there are none.
        assert_eq!((list.next(), list.previous()), (After::Unknown, Some(1)));
        assert_eq!(list.wanted(), Some(&More::Similar("2".into())));
        list.close();
        assert_eq!((list.next(), list.wanted()), (After::Nothing, None));
        assert!(list.select(3).is_none());
        assert_eq!(list.current().unwrap().id, "2");
        assert_eq!(List::default().next(), After::Nothing);
        assert_eq!(List::default().queue(), Queue::default());
    }

    #[test]
    fn repeating_waits_for_the_whole_playlist_but_not_for_a_radio() {
        let mut list = list(1, Some("more"));
        assert_eq!(list.next(), After::Unknown);
        list.toggle_repeat();
        assert_eq!((list.repeat, list.next()), (Repeat::All, After::Unknown));
        list.append(listing([1], None));
        list.select(1);
        assert_eq!((list.next(), list.wanted()), (After::Song(0), None));
        list.append(Listing { is_endless: true, ..listing([2], Some("more")) });
        list.select(2);
        assert_eq!((list.next(), list.wanted()), (After::Song(0), None));
        list.toggle_repeat();
        list.toggle_repeat();
        assert_eq!((list.repeat, list.next(), list.wanted()), (Repeat::Off, After::Unknown, Some(&rest("more"))));
    }

    #[test]
    fn more_songs_are_wanted_in_time() {
        let mut list = list(30, Some("more"));
        assert_eq!(list.wanted(), None);
        list.select(22);
        assert_eq!(list.wanted(), Some(&rest("more")));
        list.append(listing(25..50, Some("even more")));
        assert_eq!(ids(&list), (0..50).collect::<Vec<_>>());
        assert_eq!(list.wanted(), None);
        // Nothing but songs that are there already: this goes in circles.
        list.select(49);
        list.append(listing(0..50, Some("the same")));
        assert_eq!((list.wanted(), list.next()), (None, After::Nothing));
    }

    #[test]
    fn a_radio_from_before_goes_on_with_similar_songs() {
        let mut radio = list(3, None);
        radio.append(Listing { is_endless: true, ..listing([3], Some("old")) });
        let mut playlist = list(3, Some("the rest"));
        radio.take_up();
        playlist.take_up();
        assert_eq!((radio.wanted(), playlist.wanted()), (None, Some(&rest("the rest"))));
        radio.select(3);
        assert_eq!(radio.wanted(), Some(&More::Similar("3".into())));
    }

    #[test]
    fn a_playlist_may_hold_a_song_twice() {
        let mut list = List::default();
        list.replace(Listing { current: 2, ..listing([1, 2, 1], None) }, &song(1));
        assert_eq!((ids(&list), list.queue().current), (vec![1, 2, 1], Some(2)));
    }

    #[test]
    fn the_playing_song_is_always_in_the_queue() {
        let mut list = List::default();
        list.replace(listing([1, 2, 3], None), &song(3));
        assert_eq!((ids(&list), list.queue().current), (vec![1, 2, 3], Some(2)));
        list.replace(listing([1, 2, 3], None), &song(9));
        assert_eq!((ids(&list), list.queue().current), (vec![9, 1, 2, 3], Some(0)));
        list.replace(Listing::default(), &song(9));
        assert_eq!((ids(&list), list.queue().current), (vec![9], Some(0)));
    }

    #[test]
    fn shuffling_only_mixes_what_is_to_come_and_can_be_undone() {
        let mut list = list(40, Some("more"));
        list.select(10);
        list.toggle_shuffle();
        let mixed = ids(&list);
        assert_eq!(mixed[..11], (0..11).collect::<Vec<_>>());
        assert_ne!(mixed, (0..40).collect::<Vec<_>>());
        list.append(listing(40..60, None));
        assert_eq!(ids(&list)[..40], mixed);
        let playing = list.select(30).unwrap().id.clone();
        list.toggle_shuffle();
        assert_eq!(ids(&list), (0..60).collect::<Vec<_>>());
        assert_eq!(list.current().unwrap().id, playing);
        // It stays on for the next queue.
        list.toggle_shuffle();
        list.replace(listing(0..40, None), &song(0));
        assert!(list.is_shuffled() && list.current().unwrap().id == "0");
        assert_ne!(ids(&list), (0..40).collect::<Vec<_>>());
    }
}
