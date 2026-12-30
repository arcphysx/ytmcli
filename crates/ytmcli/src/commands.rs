//! The commands that print something and return to the shell.

use crate::{
    browser,
    engine::{self, Engine},
    keychain,
    paste::pasted,
    settings::{PLACES, Settings},
    ui::clock,
    update::{self, Installation},
    web,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use std::io::{IsTerminal, Write, stdin, stdout};
use ytmcli_protocol::{
    Change, Command, EngineMessage, Player, Playlist, Queue, Repeat, Reply, Session, Track, Visibility, paths,
};

/// The engine, for commands that make no sense without music.
fn running() -> Result<Engine> {
    Engine::running()?.context("nothing is playing. Try `ytm play <song>`")
}

/// The engine, started if necessary.
fn started() -> Result<Engine> {
    if let Some(engine) = Engine::running()? {
        return Ok(engine);
    }
    eprintln!("Starting YouTube Music…");
    if browser::was_here() {
        eprintln!("This version works without a browser. If you were signed in, run `ytm login` once more.");
    }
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

// ---- Changes to playlists and likes ----

/// Finds the playlist to change. A wrong one would be worse than none.
fn the_playlist<'a>(playlists: impl IntoIterator<Item = &'a Playlist>, name: &str) -> Result<&'a Playlist> {
    let wanted = name.trim().to_lowercase();
    let known = playlists.into_iter().map(|playlist| (playlist.title.to_lowercase(), playlist));
    let similar: Vec<_> = known.filter(|(title, _)| title.contains(&wanted)).collect();
    let same: Vec<_> = similar.iter().filter(|(title, _)| *title == wanted).collect();
    match (same.as_slice(), similar.as_slice()) {
        ([(_, playlist)], _) | ([], [(_, playlist)]) => Ok(playlist),
        ([], []) => bail!("you have no playlist called \"{name}\""),
        ([], _) => {
            let titles: Vec<_> = similar.iter().map(|(_, playlist)| playlist.title.as_str()).collect();
            bail!("\"{name}\" fits several playlists: {}", titles.join(", "))
        }
        _ => bail!("you have several playlists called \"{name}\". Choose one in the full-screen player"),
    }
}

/// The best match for these words, or the song that is playing.
fn the_song(engine: &mut Engine, words: Option<&str>) -> Result<Track> {
    let (song, problem) = match words {
        Some(words) => (tracks_of(engine, Command::Search(words.into()))?.into_iter().next(), "no songs found"),
        None => (status_of(engine)?.1.track, "nothing is playing. Name a song with --song"),
    };
    song.filter(|song| !song.id.is_empty()).context(problem)
}

fn open_playlist(engine: &mut Engine, id: &str) -> Result<(Option<Visibility>, Vec<Track>)> {
    match engine.ask(Command::OpenPlaylist(id.into()))? {
        Reply::Playlist { visibility, tracks, .. } => Ok((visibility, tracks)),
        _ => bail!("the engine gave an unexpected answer"),
    }
}

/// Finds one of the user's own playlists.
fn own_playlist(engine: &mut Engine, name: &str) -> Result<(Playlist, Visibility, Vec<Track>)> {
    let playlist = the_playlist(&playlists_of(engine)?, name)?.clone();
    let (visibility, tracks) = open_playlist(engine, &playlist.id)?;
    let visibility = visibility.with_context(|| format!("{} is not yours, so it can't be changed", playlist.title))?;
    Ok((playlist, visibility, tracks))
}

fn change(engine: &mut Engine, change: Change) -> Result<()> {
    engine.ask(Command::Change(change)).map(drop)
}

pub fn like(on: bool, song: Option<&str>) -> Result<()> {
    let mut engine = started()?;
    let song = the_song(&mut engine, song)?;
    change(&mut engine, Change::Like { song: song.id.clone(), on })?;
    println!(
        "{} {}",
        describe(&song),
        if on { "is in your Liked Music now." } else { "is no longer in your Liked Music." }
    );
    Ok(())
}

pub fn add(playlist: &str, song: Option<&str>) -> Result<()> {
    let mut engine = started()?;
    let song = the_song(&mut engine, song)?;
    let Reply::Choices(choices) = engine.ask(Command::Choices(song.id.clone()))? else {
        bail!("the engine gave an unexpected answer")
    };
    let Playlist { id, title, .. } = the_playlist(choices.iter().map(|choice| &choice.playlist), playlist)?;
    let is_there = choices.iter().any(|choice| choice.playlist.id == *id && choice.has_song);
    ensure!(!is_there, "{} is already in {title}", describe(&song));
    change(&mut engine, Change::Add { playlist: id.clone(), song: song.id.clone() })?;
    println!("{} is in {title} now.", describe(&song));
    Ok(())
}

pub fn remove(playlist: &str, song: Option<&str>) -> Result<()> {
    let mut engine = started()?;
    let playing = if song.is_none() { Some(the_song(&mut engine, None)?) } else { None };
    let (playlist, _, tracks) = own_playlist(&mut engine, playlist)?;
    let title = playlist.title;
    let wanted = song.unwrap_or_default().to_lowercase();
    let is_wanted = |track: &&Track| match &playing {
        Some(playing) => track.id == playing.id,
        None => describe(track).to_lowercase().contains(&wanted),
    };
    let mut found: Vec<_> = tracks.iter().filter(is_wanted).collect();
    let is_named = |track: &&Track| [track.title.clone(), describe(track)].iter().any(|n| n.to_lowercase() == wanted);
    if found.iter().any(is_named) {
        found.retain(is_named);
    }
    let Some(song) = found.first() else {
        bail!("{} is not in {title}", playing.as_ref().map_or_else(|| format!("\"{wanted}\""), describe))
    };
    if found.iter().any(|other| other.id != song.id) {
        let mut songs: Vec<_> = found.iter().map(|song| describe(song)).collect();
        songs.dedup();
        bail!("\"{wanted}\" fits several songs in {title}:\n  {}", songs.join("\n  "))
    }
    for Track { id, entry, .. } in &found {
        let (playlist, song, entry) = (playlist.id.clone(), id.clone(), entry.clone());
        change(&mut engine, Change::Remove { playlist, song, entry })?;
    }
    println!("{} is out of {title}.", describe(song));
    Ok(())
}

pub fn show_playlist(name: &str) -> Result<()> {
    let mut engine = started()?;
    let playlists = playlists_of(&mut engine)?;
    let playlist =
        find_playlist(&playlists, name).with_context(|| format!("you have no playlist called \"{name}\""))?;
    let (visibility, tracks) = open_playlist(&mut engine, &playlist.id)?;
    let audience = match visibility {
        Some(Visibility::Private) => "  ·  only you can see it",
        Some(Visibility::Unlisted) => "  ·  everyone who has the link can see it",
        Some(Visibility::Public) => "  ·  everyone can see it",
        None => "",
    };
    println!("{}{audience}", playlist.title);
    print_tracks(&tracks, None);
    Ok(())
}

pub fn create_playlist(title: &str) -> Result<()> {
    change(&mut started()?, Change::Create { title: title.into(), song: None })?;
    println!("{title} is ready. Only you can see it.");
    Ok(())
}

pub fn rename_playlist(name: &str, title: &str) -> Result<()> {
    let mut engine = started()?;
    let (playlist, ..) = own_playlist(&mut engine, name)?;
    change(&mut engine, Change::Rename { playlist: playlist.id, title: title.into() })?;
    println!("{} is called {title} now.", playlist.title);
    Ok(())
}

pub fn show_playlist_to(name: &str, visibility: Visibility) -> Result<()> {
    let mut engine = started()?;
    let (playlist, before, _) = own_playlist(&mut engine, name)?;
    if visibility != before {
        change(&mut engine, Change::ShowTo { playlist: playlist.id, visibility })?;
    }
    let who = match visibility {
        Visibility::Private => "Only you",
        Visibility::Unlisted => "Everyone who has the link",
        Visibility::Public => "Everyone",
    };
    println!("{who} can see {}.", playlist.title);
    Ok(())
}

pub fn delete_playlist(name: &str, is_sure: bool) -> Result<()> {
    let mut engine = started()?;
    let (Playlist { id, title, .. }, _, tracks) = own_playlist(&mut engine, name)?;
    if !is_sure {
        let count = tracks.len();
        ensure!(stdin().is_terminal(), "nobody is here to confirm this. Add --yes to go ahead");
        print!(
            "Delete {title} with {count} {}? This can't be undone. [y/N] ",
            if count == 1 { "song" } else { "songs" }
        );
        stdout().flush()?;
        let mut answer = String::new();
        stdin().read_line(&mut answer)?;
        if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
            println!("Nothing has changed.");
            return Ok(());
        }
    }
    change(&mut engine, Change::Delete { playlist: id })?;
    println!("{title} is deleted.");
    Ok(())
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
            println!("{}: {}", if player.playing { "Playing" } else { "Paused" }, describe(track));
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
            Session::WindowOpen => "The sign-in window is open.",
            Session::Offline => "YouTube Music can't be reached.",
        }
    );
    Ok(())
}

const HOW_TO_PASTE: &str = "\
Your own browser can sign in for ytmcli:

  1  Open a private window and sign in at https://music.youtube.com
  2  Open the developer tools there, and their Network tab. Filter for \"browse\"
  3  Click on Explore. Then right-click the new line and choose Copy > Copy as cURL
     (on Windows: Copy as cURL (bash))
  4  Close the window without signing out, or Google ends this sign-in soon

Paste it here. For your safety, it stays invisible.";

/// Signs in, in a browser or a window, or with what the user has copied.
pub fn login(paste: bool, in_own_window: bool) -> Result<()> {
    let mut engine = started()?;
    if matches!(engine.wait_until_loaded()?, Session::SignedIn { .. }) {
        println!("You are already signed in.");
        return Ok(());
    }
    if keychain::EXISTS && stdin().is_terminal() && stdout().is_terminal() && choose_place()? {
        drop(engine);
        engine::forget()?;
        engine = started()?;
        engine.wait_until_loaded()?;
    }
    if paste {
        let text = pasted(HOW_TO_PASTE)?;
        engine.ask(Command::SignInWith(text))?;
        println!("You are signed in.");
        return Ok(());
    }
    engine.ask(Command::SignIn { in_own_window })?;
    println!("Sign in inside the window that has opened. Half a minute later at most, it closes by itself.");
    engine.wait_forever()?;
    loop {
        match engine.next()? {
            EngineMessage::Session(Session::SignedIn { .. }) => break println!("You are signed in."),
            // This is only news once the window has closed.
            EngineMessage::Session(Session::SignedOut) => {
                bail!("you are not signed in. The window was closed too early, or Google did not agree")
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

/// Forgets the Google account, whatever state YouTube Music is in.
pub fn logout() -> Result<()> {
    if paths::session()?.exists() || browser::was_here() {
        engine::forget()?;
        println!("You are signed out.");
    } else {
        println!("You are not signed in.");
    }
    Ok(())
}

/// Opens YouTube Music itself, in the user's own browser.
pub fn window() -> Result<()> {
    ensure!(web::show(web::MUSIC), "no browser has opened. The address is {}", web::MUSIC);
    Ok(())
}

pub fn quit() -> Result<()> {
    engine::stop()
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
    let mut is_line_open = false;
    let result = installation.install(version, &in_use, |percent| {
        is_line_open = percent < 100;
        match percent {
            100 => eprintln!("\rUnpacking version {version}…       "),
            _ => eprint!("\rDownloading version {version}… {percent}%"),
        }
    });
    if is_line_open {
        eprintln!();
    }
    result?;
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
    fn a_change_needs_a_clear_name() {
        let list = |title: &str| Playlist { id: title.into(), title: title.into(), detail: String::new() };
        let playlists = [list("Late Night Drive"), list("Driving"), list("Drive"), list("Twins"), list("Twins")];
        let found =
            |name| the_playlist(&playlists, name).map(|list| list.title.as_str()).map_err(|error| error.to_string());
        assert_eq!(found("drive"), Ok("Drive"));
        assert_eq!(found("late"), Ok("Late Night Drive"));
        assert_eq!(found("driv").unwrap_err(), "\"driv\" fits several playlists: Late Night Drive, Driving, Drive");
        assert!(found("twins").unwrap_err().contains("several playlists called"));
        assert_eq!(found("jazz").unwrap_err(), "you have no playlist called \"jazz\"");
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
