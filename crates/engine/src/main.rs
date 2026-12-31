//! Plays YouTube Music in the background, for the terminals that connect to it.
//!
//! It asks the servers for a song the way YouTube's own apps do, decodes the
//! sound as it arrives, and never writes any of it to the disk.

mod answer;
mod browser;
mod codes;
mod deck;
mod hub;
mod keys;
mod list;
mod memory;
mod meter;
mod mp4;
mod parse;
mod parts;
mod player;
#[cfg(target_os = "linux")]
mod pulse;
mod resample;
mod server;
mod session;
mod source;
mod speaker;
mod vault;
mod window;
mod youtube;

use crate::{
    codes::Shelf,
    hub::Hub,
    memory::Memory,
    player::{Event, Player},
    server::Engine,
    session::Session,
    speaker::{Speaker, System},
    vault::Vault,
    youtube::YouTube,
};
use anyhow::{Context, bail};
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, mpsc::channel},
    thread,
    time::Duration,
};
use ytmcli_protocol::{Player as State, paths, system};

/// How often to look for the servers while they can't be reached.
const RECONNECT: Duration = Duration::from_secs(10);

fn main() -> anyhow::Result<()> {
    // It has done its work, and is not meant for the browser that the user signs in with.
    // SAFETY: There are no other threads yet.
    unsafe { std::env::remove_var(system::THRIFT.0) };
    let has = |option: &str| std::env::args().any(|argument| argument == option);
    if has(codes::OPTION) {
        return codes::main();
    }
    let is_muted = has("--mute-audio");
    let home = paths::create_home().context("cannot create ytmcli's folder")?;
    let socket = paths::socket()?;
    let Some(listener) = server::listen(&socket).context("cannot open the engine's socket")? else {
        bail!("the engine is already running");
    };
    browser::clean_up();
    let hub = Arc::new(Hub::default());
    let news = hub.clone();
    #[cfg(target_os = "macos")]
    let key = (!has("--no-keychain")).then_some(vault::keychain as fn() -> _);
    #[cfg(target_os = "linux")]
    let key = None;
    #[cfg(windows)]
    let key = Some(vault::windows_key as fn() -> _);
    let session = Session::new(Vault::new(paths::session()?, key));
    let youtube = Arc::new(YouTube::new(session, Shelf(paths::cache()?), move |session| news.set_session(session)));
    let (sender, events) = channel();
    let engine = Engine { hub: hub.clone(), youtube: youtube.clone(), player: sender.clone(), window: Arc::default() };
    let window = engine.window.clone();

    let connection = youtube.clone();
    thread::spawn(move || {
        loop {
            if !connection.is_online() {
                let _ = connection.connect();
            }
            thread::sleep(RECONNECT);
        }
    });

    let keys = keys::Keys::new(sender.clone(), youtube.clone());
    let volume = Volume(home.join("volume"));
    let lost = sender.clone();
    let open = move || {
        let lost = lost.clone();
        let speaker = System::open(is_muted, move || drop(lost.send(Event::SpeakerLost)))?;
        Ok(Box::new(speaker) as Box<dyn Speaker>)
    };
    let memory = Memory(paths::queue()?);
    let player = Player::new(hub, youtube, sender, Box::new(open), volume.load(), memory);
    // Whoever connects first already hears about the song from before.
    server::serve(listener, engine);
    let display = keys.display();
    thread::spawn(move || {
        let mut last = volume.load();
        let mut display = display;
        let mut has_played = false;
        player.run(&events, |state| {
            if std::mem::replace(&mut last, state.volume) != state.volume {
                volume.save(state.volume);
            }
            // A song from before only counts for the system once it plays. Until
            // then, the keys may belong to another app.
            has_played |= state.playing;
            let track = state.track.clone().filter(|_| has_played);
            display.show(&State { track, ..state.clone() });
        });
        window.close();
        // The next engine may start as soon as this is gone.
        let _ = fs::remove_file(socket);
        std::process::exit(0);
    });
    keys.run()
}

/// Remembers the volume from one start to the next.
struct Volume(PathBuf);

impl Volume {
    fn load(&self) -> u8 {
        fs::read_to_string(&self.0).ok().and_then(|text| text.trim().parse().ok()).unwrap_or(100)
    }

    fn save(&self, volume: u8) {
        if let Err(error) = fs::write(&self.0, volume.to_string()) {
            eprintln!("cannot remember the volume: {error}");
        }
    }
}
