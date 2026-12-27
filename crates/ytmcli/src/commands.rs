//! The commands that print something and return to the shell.

use crate::{
    engine::{self, Engine, HAS_KEYCHAIN},
    settings::{PLACES, Settings},
    ui::clock,
    update::{self, Installation},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use std::io::{IsTerminal, Write, stdin, stdout};
use ytmcli_protocol::{Command, EngineMessage, Player, Playlist, Queue, Repeat, Reply, Session, Track};

/// The engine, for commands that make no sense without music.
fn running() -> Result<Engine> {
    Engine::running()?.context("nothing is playing. Try `ytm play <song>`")
}

/// The engine, started if necessary.
pub fn started() -> Result<Engine> {
    if let Some(engine) = Engine::running()? {
        return Ok(engine);
    }
    eprintln!("Starting YouTube Music…");
    Engine::start()
}

pub fn send(command: Command) -> Result<()> {
    running()?.ask(command).map(drop)
}

fn status_of(engine: &mut Engine) -> Result<(Session, Player)> {
    match engine.ask(Command::Status)? {
        Reply::Status { session, player } => Ok((session, player)),
        _ => bail!("the engine gave an unexpected answer"),
    }
}

fn tracks_of(engine: &mut Engine, command: Command) -> Result<Vec<Track>> {
    match engine.ask(command)? {
        Reply::Tracks { tracks, .. } => Ok(tracks),
        _ => bail!("the engine gave an unexpected answer"),
    }
}

fn playlists_of(engine: &mut Engine) -> Result<Vec<Playlist>> {
    match engine.ask(Command::Playlists)? {
        Reply::Playlists(playlists) => Ok(playlists),
        _ => bail!("the engine gave an unexpected answer"),
    }
}

fn describe(track: &Track) -> String {
    if track.artist.is_empty() { track.title.clone() } else { format!("{} — {}", track.title, track.artist) }
}

fn print_tracks(tracks: &[Track], current: Option<usize>) {
    for (at, track) in tracks.iter().enumerate() {
        let mark = if current == Some(at) { '►' } else { ' ' };
        println!("{mark}{:>3}  {:>7}  {}", at + 1, track.length, describe(track));
    }
}

/// Plays the best match, or continues when there is nothing to look for.
pub fn play(query: &str) -> Result<()> {
    if query.is_empty() {
        return send(Command::Play);
    }
    let mut engine = started()?;
    let tracks = tracks_of(&mut engine, Command::Search(query.into()))?;
    let track = tracks.first().context("no songs found")?;
    engine.ask(Command::PlayTrack { id: track.id.clone(), playlist: None })?;
    println!("► {}", describe(track));
    Ok(())
}

pub fn search(query: &str) -> Result<()> {
    print_tracks(&tracks_of(&mut started()?, Command::Search(query.into()))?, None);
    Ok(())
}

pub fn queue() -> Result<()> {
    let Reply::Queue(Queue { tracks, current }) = running()?.ask(Command::Queue)? else {
        bail!("the engine gave an unexpected answer")
    };
    ensure!(!tracks.is_empty(), "the queue is empty");
    print_tracks(&tracks, current);
    Ok(())
}

pub fn playlists() -> Result<()> {
    for Playlist { title, detail, .. } in playlists_of(&mut started()?)? {
        println!("{title}{}{detail}", if detail.is_empty() { "" } else { "  ·  " });
    }
    Ok(())
}

/// Prints the words of the song that is playing.
pub fn lyrics() -> Result<()> {
    let mut engine = running()?;
    let (_, player) = status_of(&mut engine)?;
    let track = player.track.filter(|track| !track.id.is_empty()).context("nothing is playing")?;
    let Reply::Lyrics(lyrics) = engine.ask(Command::Lyrics(track.id.clone()))? else {
        bail!("the engine gave an unexpected answer")
    };
    println!("{}\n", describe(&track));
    for line in &lyrics.lines {
        println!("{line}");
    }
    if !lyrics.source.is_empty() {
        println!("\n{}", lyrics.source);
    }
    Ok(())
}

/// Plays the playlist whose name matches best.
pub fn playlist(name: &str) -> Result<()> {
    let mut engine = started()?;
    let playlists = playlists_of(&mut engine)?;
    let playlist =
        find_playlist(&playlists, name).with_context(|| format!("you have no playlist called \"{name}\""))?;
    engine.ask(Command::PlayPlaylist(playlist.id.clone()))?;
    println!("► {}", playlist.title);
    Ok(())
}

fn find_playlist<'a>(playlists: &'a [Playlist], name: &str) -> Option<&'a Playlist> {
    let name = name.to_lowercase();
    let find =
        |matches: fn(&str, &str) -> bool| playlists.iter().find(|list| matches(&list.title.to_lowercase(), &name));
    find(|title, name| title == name)
        .or_else(|| find(|title, name| title.starts_with(name)))
        .or_else(|| find(|title, name| title.contains(name)))
}

pub fn seek(target: Seek) -> Result<()> {
    send(match target {
        Seek::To(seconds) => Command::SeekTo(seconds),
        Seek::By(seconds) => Command::SeekBy(seconds),
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seek {
    To(f64),
    By(f64),
}

/// Reads `90`, `1:30`, `+10` or `-10`.
pub fn parse_seek(text: &str) -> Result<Seek, String> {
    let (sign, time) = match text.strip_prefix('-') {
        Some(time) => (Some(-1.0), time),
        None => text.strip_prefix('+').map_or((None, text), |time| (Some(1.0), time)),
    };
    let parts: Option<Vec<u32>> =
        time.split(':').map(|part| part.parse().ok().filter(|_| !part.starts_with('+'))).collect();
    let parts = parts.filter(|parts| parts.len() <= 3).ok_or("use seconds, m:ss, or +10 and -10 to jump")?;
    let seconds = parts.into_iter().fold(0.0, |total, part| total * 60.0 + f64::from(part));
    Ok(sign.map_or(Seek::To(seconds), |sign| Seek::By(sign * seconds)))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Volume {
    To(u8),
    By(i16),
}

/// Reads `40`, `+5` or `-5`.
pub fn parse_volume(text: &str) -> Result<Volume, String> {
    let number: i16 = text.parse().map_err(|_| "use a number from 0 to 100, or +5 and -5 to change it")?;
    match text.starts_with(['+', '-']) {
        true => Ok(Volume::By(number.clamp(-100, 100))),
        false => u8::try_from(number).ok().filter(|to| *to <= 100).map(Volume::To).ok_or_else(|| "use 0 to 100".into()),
    }
}

/// Changes the volume, or prints it.
pub fn volume(change: Option<Volume>) -> Result<()> {
    let mut engine = running()?;
    let (_, player) = status_of(&mut engine)?;
    ensure!(player.track.is_some(), "nothing is playing");
    let volume = match change {
        None => player.volume,
        Some(Volume::To(volume)) => volume,
        Some(Volume::By(by)) => (i16::from(player.volume) + by).clamp(0, 100) as u8,
    };
    if change.is_some() {
        engine.ask(Command::SetVolume(volume))?;
    }
    println!("{volume}");
    Ok(())
}

pub fn status(as_json: bool) -> Result<()> {
    let Some(mut engine) = Engine::running()? else {
        println!("{}", if as_json { json!({ "running": false }).to_string() } else { "ytmcli is not running.".into() });
        return Ok(());
    };
    let (session, player) = status_of(&mut engine)?;
    if as_json {
        let premium = session == Session::SignedIn { premium: true };
        let session = match session {
            Session::SignedIn { .. } => json!("signed_in"),
            other => json!(other),
        };
        println!("{}", json!({ "running": true, "session": session, "premium": premium, "player": player }));
        return Ok(());
    }
    match &player.track {
        None => println!("Nothing is playing."),
        Some(track) => {
            let state = match (player.ad, player.playing) {
                (true, true) => "Advert before",
                (true, false) => "Paused advert before",
                (false, true) => "Playing",
                (false, false) => "Paused",
            };
            println!("{state}: {}", describe(track));
            let repeat = match player.repeat {
                Some(Repeat::All) => ", repeat all",
                Some(Repeat::One) => ", repeat one",
                _ => "",
            };
            println!("{} / {}, volume {}{repeat}", clock(player.position), clock(player.duration), player.volume);
        }
    }
    println!(
        "{}",
        match session {
            Session::Loading => "YouTube Music is loading.",
            Session::SignedOut => "Not signed in.",
            Session::SignedIn { premium: true } => "Signed in, with YouTube Music Premium.",
            Session::SignedIn { premium: false } => "Signed in.",
            Session::WindowOpen => "The browser window is open.",
            Session::NeedsAttention => "Google is asking something. Run `ytm window` to answer it.",
            Session::Offline => "YouTube Music can't be reached.",
        }
    );
    Ok(())
}

pub fn login() -> Result<()> {
    let mut engine = started()?;
    if matches!(engine.wait_until_loaded()?, Session::SignedIn { .. }) {
        println!("You are already signed in.");
        return Ok(());
    }
    if HAS_KEYCHAIN && stdin().is_terminal() && stdout().is_terminal() && choose_place()? {
        drop(engine);
        engine::start_over()?;
        engine = started()?;
        engine.wait_until_loaded()?;
    }
    engine.ask(Command::SignIn)?;
    println!("Sign in inside the browser window. It closes by itself when you are done.");
    engine.wait_forever()?;
    let mut has_opened = false;
    loop {
        match engine.next()? {
            EngineMessage::Session(Session::WindowOpen) => has_opened = true,
            EngineMessage::Session(Session::SignedIn { .. }) => break println!("You are signed in."),
            EngineMessage::Session(Session::SignedOut | Session::NeedsAttention) if has_opened => {
                bail!("you are not signed in. The window was closed too early")
            }
            EngineMessage::Session(Session::Offline) => bail!("YouTube Music can't be reached"),
            _ => {}
        }
    }
    Ok(())
}

/// Asks where the sign-in is kept. Returns whether that is new.
fn choose_place() -> Result<bool> {
    let mut settings = Settings::load();
    println!("Where should ytmcli keep your Google sign-in?\n");
    for (number, (name, about)) in (1..).zip(PLACES) {
        let note = if number == 1 { " (recommended)" } else { "" };
        println!("  {number}  {name}{note}\n     {}\n     {}\n", about[0], about[1]);
    }
    print!("Choose 1 or 2 [{}]: ", if settings.keychain { 2 } else { 1 });
    stdout().flush()?;
    let mut answer = String::new();
    stdin().read_line(&mut answer)?;
    let in_keychain = match answer.trim() {
        "" => settings.keychain,
        "1" => false,
        "2" => true,
        _ => bail!("that is neither 1 nor 2"),
    };
    let is_new = in_keychain != settings.keychain;
    if is_new {
        settings.keychain = in_keychain;
        settings.save().context("cannot save your choice")?;
    }
    Ok(is_new)
}

/// Forgets the Google account.
pub fn logout() -> Result<()> {
    let mut engine = started()?;
    if engine.wait_until_loaded()? == Session::SignedOut {
        println!("You are not signed in.");
        return Ok(());
    }
    engine.ask(Command::SignOut)?;
    loop {
        match engine.next()? {
            EngineMessage::Session(Session::SignedOut) => break println!("You are signed out."),
            EngineMessage::Session(Session::Offline) => bail!("YouTube Music can't be reached"),
            _ => {}
        }
    }
    Ok(())
}

pub fn window() -> Result<()> {
    started()?.ask(Command::ShowWindow).map(drop)
}

pub fn quit() -> Result<()> {
    if let Some(mut engine) = Engine::running()? {
        engine.ask(Command::Quit)?;
        engine::wait_until_gone()?;
    }
    Ok(())
}

/// Installs the newest version.
pub fn update() -> Result<()> {
    let installation = Installation::find()
        .context("this copy was built from its source. Update that and build it again, or use the installer")?;
    let Some(version) = update::newest()? else {
        println!("You have the newest version, {}.", env!("CARGO_PKG_VERSION"));
        return Ok(());
    };
    let in_use = Engine::running()?.map(|engine| engine.release).unwrap_or_default();
    installation.install(version, &in_use, |percent| match percent {
        100 => eprintln!("\rUnpacking version {version}…       "),
        _ => eprint!("\rDownloading version {version}… {percent}%"),
    })?;
    println!("ytmcli {version} is installed.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seek_targets() {
        assert_eq!(parse_seek("90"), Ok(Seek::To(90.0)));
        assert_eq!(parse_seek("1:30"), Ok(Seek::To(90.0)));
        assert_eq!(parse_seek("1:00:01"), Ok(Seek::To(3601.0)));
        assert_eq!(parse_seek("-10"), Ok(Seek::By(-10.0)));
        assert_eq!(parse_seek("+1:00"), Ok(Seek::By(60.0)));
        for wrong in ["", "x", "1:", "--5", "+-5", "1:2:3:4"] {
            assert!(parse_seek(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn volumes() {
        assert_eq!(parse_volume("40"), Ok(Volume::To(40)));
        assert_eq!(parse_volume("+5"), Ok(Volume::By(5)));
        assert_eq!(parse_volume("-5"), Ok(Volume::By(-5)));
        assert!(parse_volume("101").is_err() && parse_volume("loud").is_err());
    }

    #[test]
    fn the_closest_playlist_name_wins() {
        let list = |title: &str| Playlist { id: title.into(), title: title.into(), detail: String::new() };
        let playlists = [list("Late Night Drive"), list("Driving"), list("Drive")];
        let found = |name| find_playlist(&playlists, name).map(|list| list.title.as_str());
        assert_eq!(found("drive"), Some("Drive"));
        assert_eq!(found("driv"), Some("Driving"));
        assert_eq!(found("night"), Some("Late Night Drive"));
        assert_eq!(found("jazz"), None);
    }
}
