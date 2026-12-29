//! The media keys of Linux, and the music in its panels and lock screens.
//!
//! All of them speak MPRIS with whoever plays music, over D-Bus:
//! <https://specifications.freedesktop.org/mpris-spec/latest/>.

use super::{NOBODY, Shown};
use crate::{player::Event, youtube::Library};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};
use ytmcli_protocol::{Command, Player};
use zbus::{
    block_on,
    blocking::connection::Builder,
    interface,
    object_server::SignalEmitter,
    zvariant::{ObjectPath, Value},
};

const NAME: &str = "org.mpris.MediaPlayer2.ytmcli";
const PATH: &str = "/org/mpris/MediaPlayer2";
const NO_SONG: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";
/// MPRIS counts in microseconds.
const SECOND: f64 = 1e6;

pub struct Keys {
    player: Sender<Event>,
    display: Sender<Shown>,
    news: Receiver<Shown>,
}

/// Tells the system what is playing.
pub struct Display {
    system: Sender<Shown>,
    shown: Shown,
}

impl Keys {
    pub fn new(player: Sender<Event>, _: Arc<dyn Library>) -> Self {
        let (display, news) = channel();
        Self { player, display, news }
    }

    pub fn display(&self) -> Display {
        Display { system: self.display.clone(), shown: Shown::new(&Player::default(), "") }
    }

    /// Waits for keys, until the program ends.
    pub fn run(self) -> ! {
        if let Err(error) = self.listen() {
            eprintln!("the media keys do not work here: {error}");
        }
        loop {
            thread::park();
        }
    }

    fn listen(self) -> zbus::Result<()> {
        let remote = Remote { player: self.player, shown: Shown::new(&Player::default(), "") };
        let bus = Builder::session()?.serve_at(PATH, App)?.serve_at(PATH, remote)?.name(NAME)?.build()?;
        let remote = bus.object_server().interface::<_, Remote>(PATH)?;
        for shown in self.news {
            let last = std::mem::replace(&mut remote.get_mut().shown, shown);
            block_on(remote.get().tell(&last, remote.signal_emitter()))?;
        }
        Ok(())
    }
}

impl Display {
    pub fn show(&mut self, player: &Player, cover: &str) {
        let shown = Shown::new(player, cover);
        if shown.is_news(&self.shown) {
            self.shown = shown.clone();
            let _ = self.system.send(shown);
        }
    }
}

struct App;

#[interface(name = "org.mpris.MediaPlayer2")]
impl App {
    fn raise(&self) {}

    fn quit(&self) {}

    #[zbus(property)]
    fn can_raise(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn can_quit(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn identity(&self) -> &str {
        "ytmcli"
    }

    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

struct Remote {
    player: Sender<Event>,
    shown: Shown,
}

impl Remote {
    fn send(&self, command: Command) {
        let _ = self.player.send(Event::Command { client: NOBODY, id: 0, command });
    }

    async fn tell(&self, last: &Shown, system: &SignalEmitter<'_>) -> zbus::Result<()> {
        self.metadata_changed(system).await?;
        self.playback_status_changed(system).await?;
        self.volume_changed(system).await?;
        if self.shown.has_jumped(last) {
            Self::seeked(system, self.position()).await?;
        }
        Ok(())
    }
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Remote {
    fn play(&self) {
        self.send(Command::Play);
    }

    fn pause(&self) {
        self.send(Command::Pause);
    }

    fn play_pause(&self) {
        self.send(Command::Toggle);
    }

    fn stop(&self) {
        self.send(Command::Pause);
    }

    fn next(&self) {
        self.send(Command::Next);
    }

    fn previous(&self) {
        self.send(Command::Previous);
    }

    fn seek(&self, offset: i64) {
        self.send(Command::SeekBy(offset as f64 / SECOND));
    }

    fn set_position(&self, song: ObjectPath<'_>, position: i64) {
        // Whoever asks may not know yet that there is another song.
        if song == song_path(&self.shown) {
            self.send(Command::SeekTo(position as f64 / SECOND));
        }
    }

    fn open_uri(&self, _address: &str) -> zbus::fdo::Result<()> {
        Err(zbus::fdo::Error::NotSupported("use `ytm play`".into()))
    }

    #[zbus(signal)]
    async fn seeked(system: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> &str {
        match (&self.shown.track, self.shown.is_playing) {
            (None, _) => "Stopped",
            (_, true) => "Playing",
            (_, false) => "Paused",
        }
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<&str, Value<'_>> {
        let mut facts = HashMap::from([("mpris:trackid", song_path(&self.shown).into())]);
        if let Some(track) = &self.shown.track {
            facts.insert("mpris:length", ((self.shown.duration * SECOND) as i64).into());
            facts.insert("mpris:artUrl", self.shown.cover.as_str().into());
            facts.insert("xesam:title", track.title.as_str().into());
            facts.insert("xesam:artist", vec![track.artist.as_str()].into());
            facts.insert("xesam:album", track.album.as_str().into());
        }
        facts
    }

    #[zbus(property)]
    fn volume(&self) -> f64 {
        f64::from(self.shown.volume) / 100.0
    }

    #[zbus(property)]
    fn set_volume(&self, volume: f64) {
        self.send(Command::SetVolume((volume.clamp(0.0, 1.0) * 100.0).round() as u8));
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        (self.shown.position().min(self.shown.duration) * SECOND) as i64
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn set_rate(&self, _rate: f64) {}

    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        true
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_control(&self) -> bool {
        true
    }
}

/// D-Bus allows fewer characters in names than YouTube.
fn song_path(shown: &Shown) -> ObjectPath<'static> {
    let Some(track) = &shown.track else { return ObjectPath::from_static_str_unchecked(NO_SONG) };
    let name: String = track.id.bytes().map(|byte| format!("{byte:02x}")).collect();
    ObjectPath::from_string_unchecked(format!("/ytmcli/song/{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ytmcli_protocol::Track;

    #[test]
    fn songs_have_names_that_the_bus_accepts() {
        let shown = |track| Shown::new(&Player { track, ..Player::default() }, "");
        let track = Track { id: "a-_1".into(), title: "T".into(), ..Track::default() };
        assert_eq!(song_path(&shown(Some(track))).as_str(), "/ytmcli/song/612d5f31");
        assert_eq!(song_path(&shown(None)).as_str(), NO_SONG);
        for path in ["/ytmcli/song/612d5f31", "/ytmcli/song/61", NO_SONG] {
            assert!(ObjectPath::try_from(path).is_ok());
        }
    }
}
