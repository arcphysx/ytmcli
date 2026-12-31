//! The commands that print something and return to the shell.

use crate::{
    browser,
    engine::{self, Engine},
    keychain,
    language::say,
    lyrics::Words,
    paste::pasted,
    settings::{Settings, places},
    ui::{clock, pad, wrap},
    update::{self, Installation},
    web,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use std::io::{IsTerminal, Write, stdin, stdout};
use unicode_width::UnicodeWidthStr;
use ytmcli_protocol::{
    Change, Command, EngineMessage, Player, Playlist, Queue, Repeat, Reply, Session, Track, Visibility, paths,
};

/// The engine, for commands that make no sense without music.
fn running() -> Result<Engine> {
    Engine::running()?.context(say::errors::nothing_plays_hint())
}

/// The engine, started if necessary.
fn started() -> Result<Engine> {
    if let Some(engine) = Engine::running()? {
        return Ok(engine);
    }
    eprintln!("{}", say::commands::starting());
    if browser::was_here() {
        eprintln!("{}", say::commands::no_browser_inside());
    }
    Engine::start()
}

pub fn send(command: Command) -> Result<()> {
    running()?.ask(command).map(drop)
}

/// Goes on with the music, even if the player has quit since then.
pub fn go_on(command: Command) -> Result<()> {
    let mut engine = if paths::queue()?.exists() { started()? } else { running()? };
    engine.ask(command).map(drop)
}

fn status_of(engine: &mut Engine) -> Result<(Session, Player)> {
    match engine.ask(Command::Status)? {
        Reply::Status { session, player } => Ok((session, player)),
        _ => bail!(say::errors::odd_answer()),
    }
}

fn tracks_of(engine: &mut Engine, command: Command) -> Result<Vec<Track>> {
    match engine.ask(command)? {
        Reply::Tracks { tracks, .. } => Ok(tracks),
        _ => bail!(say::errors::odd_answer()),
    }
}

fn playlists_of(engine: &mut Engine) -> Result<Vec<Playlist>> {
    match engine.ask(Command::Playlists)? {
        Reply::Playlists(playlists) => Ok(playlists),
        _ => bail!(say::errors::odd_answer()),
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
        return go_on(Command::Play);
    }
    let mut engine = started()?;
    let tracks = tracks_of(&mut engine, Command::Search(query.into()))?;
    let track = tracks.first().context(say::errors::no_songs())?;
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
        bail!(say::errors::odd_answer())
    };
    ensure!(!tracks.is_empty(), say::errors::queue_empty());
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
    let track = player.track.filter(|track| !track.id.is_empty()).context(say::errors::nothing_plays())?;
    let Reply::Lyrics(lyrics) = engine.ask(Command::Lyrics(track.id.clone()))? else {
        bail!(say::errors::odd_answer())
    };
    println!("{}\n", describe(&track));
    for line in &lyrics.lines {
        println!("{line}");
    }
    if !lyrics.source.is_empty() {
        println!("\n{}", Words::plain(&lyrics).source);
    }
    Ok(())
}

/// Plays the playlist whose name matches best.
pub fn playlist(name: &str) -> Result<()> {
    let mut engine = started()?;
    let playlists = playlists_of(&mut engine)?;
    let playlist = find_playlist(&playlists, name).with_context(|| say::errors::no_playlist(name))?;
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
        ([], []) => bail!(say::errors::no_playlist(name)),
        ([], _) => {
            let titles: Vec<_> = similar.iter().map(|(_, playlist)| playlist.title.as_str()).collect();
            bail!(say::errors::several_playlists(name, titles.join(", ")))
        }
        _ => bail!(say::errors::same_playlists(name)),
    }
}

/// The best match for these words, or the song that is playing.
fn the_song(engine: &mut Engine, words: Option<&str>) -> Result<Track> {
    let (song, problem) = match words {
        Some(words) => (tracks_of(engine, Command::Search(words.into()))?.into_iter().next(), say::errors::no_songs()),
        None => (status_of(engine)?.1.track, say::errors::nothing_plays_song()),
    };
    song.filter(|song| !song.id.is_empty()).context(problem)
}

fn open_playlist(engine: &mut Engine, id: &str) -> Result<(Option<Visibility>, Vec<Track>)> {
    match engine.ask(Command::OpenPlaylist(id.into()))? {
        Reply::Playlist { visibility, tracks, .. } => Ok((visibility, tracks)),
        _ => bail!(say::errors::odd_answer()),
    }
}

/// Finds one of the user's own playlists.
fn own_playlist(engine: &mut Engine, name: &str) -> Result<(Playlist, Visibility, Vec<Track>)> {
    let playlist = the_playlist(&playlists_of(engine)?, name)?.clone();
    let (visibility, tracks) = open_playlist(engine, &playlist.id)?;
    let visibility = visibility.with_context(|| say::errors::not_yours(&playlist.title))?;
    Ok((playlist, visibility, tracks))
}

fn change(engine: &mut Engine, change: Change) -> Result<()> {
    engine.ask(Command::Change(change)).map(drop)
}

pub fn like(on: bool, song: Option<&str>) -> Result<()> {
    let mut engine = started()?;
    let song = the_song(&mut engine, song)?;
    change(&mut engine, Change::Like { song: song.id.clone(), on })?;
    let song = describe(&song);
    println!("{}", if on { say::commands::liked(song) } else { say::commands::unliked(song) });
    Ok(())
}

pub fn add(playlist: &str, song: Option<&str>) -> Result<()> {
    let mut engine = started()?;
    let song = the_song(&mut engine, song)?;
    let Reply::Choices(choices) = engine.ask(Command::Choices(song.id.clone()))? else {
        bail!(say::errors::odd_answer())
    };
    let Playlist { id, title, .. } = the_playlist(choices.iter().map(|choice| &choice.playlist), playlist)?;
    let is_there = choices.iter().any(|choice| choice.playlist.id == *id && choice.has_song);
    ensure!(!is_there, say::errors::already_in(describe(&song), title));
    change(&mut engine, Change::Add { playlist: id.clone(), song: song.id.clone() })?;
    println!("{}", say::commands::added(describe(&song), title));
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
        let song = playing.as_ref().map_or_else(|| format!("\"{wanted}\""), describe);
        bail!(say::errors::not_in(song, title))
    };
    if found.iter().any(|other| other.id != song.id) {
        let mut songs: Vec<_> = found.iter().map(|song| describe(song)).collect();
        songs.dedup();
        bail!("{}\n  {}", say::errors::several_songs(wanted, title), songs.join("\n  "))
    }
    for Track { id, entry, .. } in &found {
        let (playlist, song, entry) = (playlist.id.clone(), id.clone(), entry.clone());
        change(&mut engine, Change::Remove { playlist, song, entry })?;
    }
    println!("{}", say::commands::taken_out(describe(song), title));
    Ok(())
}

pub fn show_playlist(name: &str) -> Result<()> {
    let mut engine = started()?;
    let playlists = playlists_of(&mut engine)?;
    let playlist = find_playlist(&playlists, name).with_context(|| say::errors::no_playlist(name))?;
    let (visibility, tracks) = open_playlist(&mut engine, &playlist.id)?;
    let audience = match visibility {
        Some(Visibility::Private) => say::commands::seen_by_nobody(),
        Some(Visibility::Unlisted) => say::commands::seen_by_link(),
        Some(Visibility::Public) => say::commands::seen_by_everyone(),
        None => "",
    };
    println!("{}{}{audience}", playlist.title, if audience.is_empty() { "" } else { "  ·  " });
    print_tracks(&tracks, None);
    Ok(())
}

pub fn create_playlist(title: &str) -> Result<()> {
    change(&mut started()?, Change::Create { title: title.into(), song: None })?;
    println!("{}", say::commands::created(title));
    Ok(())
}

pub fn rename_playlist(name: &str, title: &str) -> Result<()> {
    let mut engine = started()?;
    let (playlist, ..) = own_playlist(&mut engine, name)?;
    change(&mut engine, Change::Rename { playlist: playlist.id, title: title.into() })?;
    println!("{}", say::commands::renamed(playlist.title, title));
    Ok(())
}

pub fn show_playlist_to(name: &str, visibility: Visibility) -> Result<()> {
    let mut engine = started()?;
    let (playlist, before, _) = own_playlist(&mut engine, name)?;
    if visibility != before {
        change(&mut engine, Change::ShowTo { playlist: playlist.id, visibility })?;
    }
    let title = playlist.title;
    let news = match visibility {
        Visibility::Private => say::commands::shown_to_nobody(title),
        Visibility::Unlisted => say::commands::shown_to_link(title),
        Visibility::Public => say::commands::shown_to_everyone(title),
    };
    println!("{news}");
    Ok(())
}

/// Asks a question that only a clear yes answers.
pub fn confirm(question: &str) -> Result<bool> {
    ensure!(stdin().is_terminal(), say::errors::nobody_here());
    print!("{question} {} ", say::commands::yes_or_no());
    stdout().flush()?;
    let mut answer = String::new();
    stdin().read_line(&mut answer)?;
    let answer = answer.trim().to_lowercase();
    Ok(answer == "y" || say::commands::yes().split_whitespace().any(|yes| yes == answer))
}

pub fn delete_playlist(name: &str, is_sure: bool) -> Result<()> {
    let mut engine = started()?;
    let (Playlist { id, title, .. }, _, tracks) = own_playlist(&mut engine, name)?;
    if !is_sure && !confirm(&say::commands::delete_question(&title, tracks.len()))? {
        println!("{}", say::commands::nothing_changed());
        return Ok(());
    }
    change(&mut engine, Change::Delete { playlist: id })?;
    println!("{}", say::commands::deleted(title));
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
    let parts = parts.filter(|parts| parts.len() <= 3).ok_or_else(say::errors::seek_format)?;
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
    let number: i16 = text.parse().map_err(|_| say::errors::volume_format())?;
    match text.starts_with(['+', '-']) {
        true => Ok(Volume::By(number.clamp(-100, 100))),
        false => u8::try_from(number)
            .ok()
            .filter(|to| *to <= 100)
            .map(Volume::To)
            .ok_or_else(|| say::errors::volume_format().into()),
    }
}

/// Changes the volume, or prints it.
pub fn volume(change: Option<Volume>) -> Result<()> {
    let mut engine = running()?;
    let (_, player) = status_of(&mut engine)?;
    ensure!(player.track.is_some(), say::errors::nothing_plays());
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
        let nothing = json!({ "running": false }).to_string();
        println!("{}", if as_json { &nothing } else { say::commands::not_running() });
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
        None => println!("{}", say::commands::nothing_plays()),
        Some(track) => {
            let song = describe(track);
            println!("{}", if player.playing { say::commands::playing(song) } else { say::commands::paused(song) });
            let time = format!("{} / {}", clock(player.position), clock(player.duration));
            let repeat = match player.repeat {
                Some(Repeat::All) => Some(say::commands::repeat_all().to_owned()),
                Some(Repeat::One) => Some(say::commands::repeat_one().to_owned()),
                _ => None,
            };
            let state = [Some(time), Some(say::commands::volume(player.volume)), repeat];
            println!("{}", state.into_iter().flatten().collect::<Vec<_>>().join(", "));
        }
    }
    println!(
        "{}",
        match session {
            Session::Loading => say::commands::loading(),
            Session::SignedOut => say::commands::guest(),
            Session::SignedIn { premium: true } => say::commands::premium(),
            Session::SignedIn { premium: false } => say::commands::signed_in(),
            Session::WindowOpen => say::commands::window_open(),
            Session::Offline => say::commands::offline(),
        }
    );
    Ok(())
}

/// Signs in, in a browser or a window, or with what the user has copied.
pub fn login(paste: bool, in_own_window: bool) -> Result<()> {
    let mut engine = started()?;
    if matches!(engine.wait_until_loaded()?, Session::SignedIn { .. }) {
        println!("{}", say::commands::already_signed_in());
        return Ok(());
    }
    if keychain::EXISTS && stdin().is_terminal() && stdout().is_terminal() && choose_place()? {
        drop(engine);
        engine::forget()?;
        engine = started()?;
        engine.wait_until_loaded()?;
    }
    if paste {
        let text = pasted(say::commands::how_to_paste())?;
        engine.ask(Command::SignInWith(text))?;
        println!("{}", say::commands::now_signed_in());
        return Ok(());
    }
    engine.ask(Command::SignIn { in_own_window })?;
    println!("{}", say::commands::window_opened());
    engine.wait_forever()?;
    loop {
        match engine.next()? {
            EngineMessage::Session(Session::SignedIn { .. }) => break println!("{}", say::commands::now_signed_in()),
            // This is only news once the window has closed.
            EngineMessage::Session(Session::SignedOut) => {
                bail!(say::errors::not_signed_in())
            }
            EngineMessage::Session(Session::Offline) => bail!(say::errors::offline()),
            _ => {}
        }
    }
    Ok(())
}

/// Asks where the sign-in is kept. Returns whether that is new.
fn choose_place() -> Result<bool> {
    let mut settings = Settings::load();
    println!("{}\n", say::keychain::question());
    for (number, (name, about)) in (1..).zip(places()) {
        let note = if number == 1 { say::commands::recommended() } else { "" };
        println!("  {number}  {name} {note}");
        wrap(about, 70).iter().for_each(|row| println!("     {row}"));
        println!();
    }
    print!("{} [{}]: ", say::commands::choose_place(), if settings.keychain { 2 } else { 1 });
    stdout().flush()?;
    let mut answer = String::new();
    stdin().read_line(&mut answer)?;
    let in_keychain = match answer.trim() {
        "" => settings.keychain,
        "1" => false,
        "2" => true,
        _ => bail!(say::errors::neither()),
    };
    let is_new = in_keychain != settings.keychain;
    if is_new {
        settings.keychain = in_keychain;
        settings.save().context(say::errors::choice_not_saved())?;
    }
    Ok(is_new)
}

/// Forgets the Google account, whatever state YouTube Music is in.
pub fn logout() -> Result<()> {
    if paths::session()?.exists() || browser::was_here() {
        engine::forget()?;
        println!("{}", say::commands::now_signed_out());
    } else {
        println!("{}", say::commands::not_signed_in());
    }
    Ok(())
}

/// Opens YouTube Music itself, in the user's own browser.
pub fn window() -> Result<()> {
    ensure!(web::show(web::MUSIC), say::errors::no_browser(web::MUSIC));
    Ok(())
}

pub fn quit() -> Result<()> {
    engine::stop()
}

/// Installs the newest version.
pub fn update() -> Result<()> {
    let installation = Installation::find().context(say::errors::built_from_source())?;
    let Some(version) = update::newest()? else {
        println!("{}", say::commands::newest(env!("CARGO_PKG_VERSION")));
        return Ok(());
    };
    let in_use = Engine::running()?.map(|engine| engine.release).unwrap_or_default();
    let mut is_line_open = false;
    let downloading = say::update::downloading(version);
    let result = installation.install(version, &in_use, |percent| {
        is_line_open = percent < 100;
        match percent {
            // Longer than what it replaces.
            100 => eprintln!("\r{}       ", pad(&say::update::unpacking(version), downloading.width())),
            _ => eprint!("\r{downloading} {percent}%"),
        }
    });
    if is_line_open {
        eprintln!();
    }
    result?;
    println!("{}", say::commands::installed(version));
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
