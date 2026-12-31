//! Runs the real program against a made-up engine.

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Command as Process, Output},
    sync::mpsc::{Receiver, channel},
    thread,
};
use ytmcli_protocol::{
    Change, Choice, Command, EngineMessage, Lyrics, Player, Playlist, Queue, Reply, Request, Response, Session, Track,
    VERSION, Visibility, decode, encode, system::UnixListener,
};

const RELEASE: &str = env!("CARGO_PKG_VERSION");
/// A program that does not run an engine.
const NO_ENGINE: &str = if cfg!(windows) { r"C:\Windows\System32\where.exe" } else { "/usr/bin/false" };

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        // Socket paths have to be short.
        let path = std::env::temp_dir().join(format!("ytm-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn run(&self, arguments: &[&str]) -> Output {
        self.run_in("C", arguments)
    }

    /// Runs it on a computer that speaks this language.
    fn run_in(&self, locale: &str, arguments: &[&str]) -> Output {
        let mut program = Process::new(env!("CARGO_BIN_EXE_ytm"));
        program.env("YTMCLI_HOME", &self.0).env("YTMCLI_ENGINE", NO_ENGINE).env_remove("LANGUAGE");
        program.args(arguments).env("LC_ALL", locale).output().unwrap()
    }

    /// Serves the socket and reports the commands that arrive.
    fn engine(&self, version: u32, release: &str, has_song: bool) -> Receiver<Command> {
        let release = release.to_owned();
        let path = self.0.join("engine.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let (send, commands) = channel();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut say = |message| writeln!(stream, "{}", encode(&message));
                say(EngineMessage::Hello { version, app: release.clone() }).unwrap();
                let _ = say(EngineMessage::Session(Session::SignedIn { premium: true }));
                let track = has_song.then(song);
                let _ = say(EngineMessage::Player(Player { track, ..Player::default() }));
                for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                    // Linux reports it as an error when a client leaves without reading everything.
                    let Ok(line) = line else { break };
                    let Request { id, command } = decode(&line).unwrap();
                    let result = answer(&command);
                    send.send(command.clone()).unwrap();
                    writeln!(stream, "{}", encode(&EngineMessage::Response(Response { id, result }))).unwrap();
                    if command == Command::Quit {
                        return fs::remove_file(&path).unwrap();
                    }
                }
            }
        });
        commands
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn song() -> Track {
    Track { id: "abc".into(), title: "Song".into(), artist: "Band".into(), length: "3:00".into(), ..Track::default() }
}

/// The first one belongs to the user, the second one to somebody else.
fn road_trip() -> Playlist {
    Playlist { id: "PL1".into(), title: "Road trip".into(), detail: "12 songs".into() }
}

fn road_songs() -> Playlist {
    Playlist { id: "PL2".into(), title: "Road songs".into(), detail: String::new() }
}

fn answer(command: &Command) -> Result<Reply, String> {
    let song = song();
    Ok(match command {
        Command::Search(query) if query == "nobody" => return Err("no songs found".into()),
        Command::Search(query) if query == "there" => {
            Reply::Tracks { title: query.clone(), tracks: vec![Track { id: "there".into(), ..song }] }
        }
        Command::Search(query) => Reply::Tracks { title: query.clone(), tracks: vec![song] },
        Command::Playlists => Reply::Playlists(vec![road_trip(), road_songs()]),
        Command::OpenPlaylist(id) => {
            let other = Track { id: "def".into(), title: "Song two".into(), entry: "e3".into(), ..song.clone() };
            let entry = |entry: &str| Track { entry: entry.into(), ..song.clone() };
            Reply::Playlist {
                title: String::new(),
                visibility: (id == "PL1").then_some(Visibility::Private),
                tracks: vec![entry("e1"), entry("e2"), other],
            }
        }
        Command::Choices(id) => Reply::Choices(vec![Choice { playlist: road_trip(), has_song: id == "there" }]),
        Command::Change(Change::Like { on: false, .. }) => return Err("YouTube Music said no".into()),
        Command::Queue => Reply::Queue(Queue { tracks: vec![song.clone(), song], current: Some(1) }),
        Command::Status => {
            let player = Player {
                track: Some(song),
                playing: true,
                position: 65.0,
                duration: 180.0,
                volume: 40,
                ..Player::default()
            };
            Reply::Status { session: Session::SignedIn { premium: true }, player }
        }
        Command::Lyrics(id) if id == "abc" => {
            Reply::Lyrics(Lyrics { lines: vec!["La la".into(), "".into(), "La".into()], source: "Source: Us".into() })
        }
        _ => Reply::Done,
    })
}

fn text(output: &Output) -> String {
    let bytes = if output.status.success() { &output.stdout } else { &output.stderr };
    String::from_utf8(bytes.clone()).unwrap()
}

#[test]
fn commands_reach_the_running_engine() {
    let home = Home::new("cmd");
    let engine = home.engine(VERSION, RELEASE, true);
    let check = |arguments: &[&str], printed: &str, sent: &[Command]| {
        assert_eq!(text(&home.run(arguments)), printed, "{arguments:?}");
        assert_eq!(engine.try_iter().collect::<Vec<_>>(), sent, "{arguments:?}");
    };
    let play = Command::PlayTrack { id: "abc".into(), playlist: None };
    check(&["play", "some", "song"], "► Song — Band\n", &[Command::Search("some song".into()), play]);
    check(&["play"], "", &[Command::Play]);
    check(&["play", "nobody"], "ytm: no songs found\n", &[Command::Search("nobody".into())]);
    check(&["seek", "-10"], "", &[Command::SeekBy(-10.0)]);
    check(&["seek", "1:30"], "", &[Command::SeekTo(90.0)]);
    check(&["volume"], "40\n", &[Command::Status]);
    check(&["volume", "-5"], "35\n", &[Command::Status, Command::SetVolume(35)]);
    check(&["queue"], "   1     3:00  Song — Band\n►  2     3:00  Song — Band\n", &[Command::Queue]);
    check(&["playlists"], "Road trip  ·  12 songs\nRoad songs\n", &[Command::Playlists]);
    check(&["playlist", "road"], "► Road trip\n", &[Command::Playlists, Command::PlayPlaylist("PL1".into())]);
    check(
        &["status"],
        "Playing: Song — Band\n1:05 / 3:00, volume 40\nSigned in, with YouTube Music Premium.\n",
        &[Command::Status],
    );
    let lyrics = [Command::Status, Command::Lyrics("abc".into())];
    check(&["lyrics"], "Song — Band\n\nLa la\n\nLa\n\nSource: Us\n", &lyrics);
    check(&["login"], "You are already signed in.\n", &[]);
    check(&["quit"], "", &[Command::Quit]);
}

#[test]
fn commands_change_playlists_and_likes() {
    let home = Home::new("change");
    let engine = home.engine(VERSION, RELEASE, true);
    let check = |arguments: &[&str], printed: &str, sent: &[Command]| {
        assert_eq!(text(&home.run(arguments)), printed, "{arguments:?}");
        assert_eq!(engine.try_iter().collect::<Vec<_>>(), sent, "{arguments:?}");
    };
    let (search, playlist) = (Command::Search("some song".into()), || "PL1".to_owned());
    let (like, open) = (|on| Command::Change(Change::Like { song: "abc".into(), on }), Command::OpenPlaylist);
    check(&["like"], "Song — Band is in your Liked Music now.\n", &[Command::Status, like(true)]);
    check(&["unlike", "--song", "some song"], "ytm: YouTube Music said no\n", &[search.clone(), like(false)]);

    let add = Command::Change(Change::Add { playlist: playlist(), song: "abc".into() });
    let choices = Command::Choices("abc".into());
    check(&["add", "road"], "Song — Band is in Road trip now.\n", &[Command::Status, choices.clone(), add.clone()]);
    check(&["add", "road trip", "--song", "some song"], "Song — Band is in Road trip now.\n", &[search, choices, add]);

    let there = [Command::Search("there".into()), Command::Choices("there".into())];
    check(&["add", "road trip", "--song", "there"], "ytm: Song — Band is already in Road trip\n", &there);

    // The song is in there twice.
    let remove =
        |entry: &str| Command::Change(Change::Remove { playlist: playlist(), song: "abc".into(), entry: entry.into() });
    check(
        &["remove", "road trip"],
        "Song — Band is out of Road trip.\n",
        &[Command::Status, Command::Playlists, open(playlist()), remove("e1"), remove("e2")],
    );
    let looked = [Command::Playlists, open(playlist())];
    let unsure = "ytm: \"band\" fits several songs in Road trip:\n  Song — Band\n  Song two — Band\n";
    check(&["remove", "road trip", "--song", "band"], unsure, &looked);
    let (removed, twice) = ("Song — Band is out of Road trip.\n", [remove("e1"), remove("e2")]);
    check(&["remove", "road trip", "--song", "song"], removed, &[&looked[..], &twice].concat());

    let changed = |change| [Command::Playlists, open(playlist()), Command::Change(change)];
    let created = Command::Change(Change::Create { title: "Night drive".into(), song: None });
    check(&["playlists", "create", "Night drive"], "Night drive is ready. Only you can see it.\n", &[created]);
    let renamed = Change::Rename { playlist: playlist(), title: "Trips".into() };
    check(&["playlists", "rename", "road trip", "Trips"], "Road trip is called Trips now.\n", &changed(renamed));
    let shared = Change::ShowTo { playlist: playlist(), visibility: Visibility::Unlisted };
    let link = "Everyone who has the link can see Road trip.\n";
    check(&["playlists", "share", "road trip", "link"], link, &changed(shared));
    check(&["playlists", "share", "road trip", "nobody"], "Only you can see Road trip.\n", &looked);
    let alone = "ytm: nobody is here to confirm this. Add --yes to go ahead\n";
    check(&["playlists", "delete", "road trip"], alone, &looked);
    let deleted = changed(Change::Delete { playlist: playlist() });
    check(&["playlists", "delete", "road trip", "--yes"], "Road trip is deleted.\n", &deleted);
    let songs = "   1     3:00  Song — Band\n   2     3:00  Song — Band\n   3     3:00  Song two — Band\n";
    check(&["playlists", "show", "road"], &format!("Road trip  ·  only you can see it\n{songs}"), &looked);

    // Nothing happens to a playlist that was not meant, or that belongs to somebody else.
    let several = "ytm: \"road\" fits several playlists: Road trip, Road songs\n";
    check(&["playlists", "delete", "road", "--yes"], several, &[Command::Playlists]);
    let not_yours = "ytm: Road songs is not yours, so it can't be changed\n";
    let looked = [Command::Playlists, open("PL2".into())];
    check(&["playlists", "rename", "road songs", "Trips"], not_yours, &looked);
}

#[test]
fn without_an_engine_nothing_starts_by_accident() {
    let home = Home::new("none");
    let paused = home.run(&["pause"]);
    assert!(!paused.status.success() && text(&paused).contains("nothing is playing"));
    assert_eq!(text(&home.run(&["status", "--json"])), "{\"running\":false}\n");
    assert!(home.run(&["quit"]).status.success());
    let failed = home.run(&["search", "x"]);
    assert!(!failed.status.success() && text(&failed).contains("the player engine stopped"));
    let hint = format!("It was {NO_ENGINE}, because YTMCLI_ENGINE is set");
    assert!(text(&failed).contains(&hint), "{}", text(&failed));
    // There is only something to go on with if a player left it behind.
    for has_queue in [false, true] {
        for command in ["play", "toggle"] {
            assert_eq!(text(&home.run(&[command])).contains(&hint), has_queue, "{command}");
        }
        fs::create_dir_all(home.0.join("account")).unwrap();
        fs::write(home.0.join("account/queue.json"), "").unwrap();
    }
}

#[test]
fn an_engine_from_another_version_is_replaced() {
    let home = Home::new("old");
    let engine = home.engine(VERSION + 1, RELEASE, true);
    // The replacement is `false`, which cannot serve anything.
    assert!(!home.run(&["search", "x"]).status.success());
    assert_eq!(engine.try_iter().collect::<Vec<_>>(), [Command::Quit]);
}

#[test]
fn after_an_update_the_old_engine_keeps_its_song() {
    let home = Home::new("song");
    let engine = home.engine(VERSION, "0.0.1", true);
    assert!(home.run(&["pause"]).status.success());
    assert_eq!(engine.try_iter().collect::<Vec<_>>(), [Command::Pause]);

    let home = Home::new("idle");
    let engine = home.engine(VERSION, "0.0.1", false);
    assert!(!home.run(&["pause"]).status.success());
    assert_eq!(engine.try_iter().collect::<Vec<_>>(), [Command::Quit]);
}

#[test]
fn signing_out_forgets_everything_without_asking_the_engine() {
    let home = Home::new("out");
    // The second one is from a version with a browser inside.
    let saved = [home.0.join("account/session"), home.0.join("browser/profile/Cookies")];
    for file in &saved {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "").unwrap();
    }
    fs::write(home.0.join("settings.json"), "{}").unwrap();
    let engine = home.engine(VERSION, RELEASE, true);
    assert_eq!(text(&home.run(&["logout"])), "You are signed out.\n");
    assert_eq!(engine.try_iter().collect::<Vec<_>>(), [Command::Quit]);
    assert!(!saved.iter().any(|file| file.exists()) && home.0.join("settings.json").exists());
    assert_eq!(text(&home.run(&["logout"])), "You are not signed in.\n");
}

/// Even if ytmcli was stopped right after the choice.
#[test]
fn a_sign_in_never_stays_where_it_should_not_be() {
    let home = Home::new("place");
    let (saved, mark) = (home.0.join("account/session"), home.0.join("account/in-keychain"));
    // Whether the sign-in survives the start of an engine, and lies in the keychain then.
    let start = |in_keychain: bool| {
        fs::write(home.0.join("settings.json"), format!("{{\"keychain\":{in_keychain}}}")).unwrap();
        fs::create_dir_all(saved.parent().unwrap()).unwrap();
        fs::write(&saved, "").unwrap();
        assert!(!home.run(&["search", "x"]).status.success());
        (saved.exists(), mark.exists())
    };
    let has_keychain = cfg!(target_os = "macos");
    assert_eq!(start(false), (true, false));
    assert_eq!(start(true), (!has_keychain, has_keychain));
    assert_eq!(start(true), (true, has_keychain));
    assert_eq!(start(false), (!has_keychain, false));
}

#[test]
fn the_browser_of_old_versions_goes_with_the_first_start() {
    let home = Home::new("browser");
    let old = [home.0.join("browser/profile/Cookies"), home.0.join("browser.log"), home.0.join("cache/browser/x")];
    for file in &old {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "").unwrap();
    }
    let first = text(&home.run(&["search", "x"]));
    assert!(first.contains("run `ytm login` once more"), "{first}");
    assert!(!old.iter().any(|file| file.exists()) && !home.0.join("browser").exists());
    assert!(!text(&home.run(&["search", "x"])).contains("once more"));
}

#[test]
fn people_make_and_choose_themes() {
    let home = Home::new("themes");
    let error = |arguments: &[&str]| String::from_utf8(home.run(arguments).stderr).unwrap();
    assert!(text(&home.run(&["themes"])).contains("► Sunset Drive"));
    assert!(text(&home.run(&["theme", "nord"])).starts_with("Nord it is."));
    assert!(text(&home.run(&["themes"])).contains("► Nord"));
    assert!(error(&["theme", "nothing"]).contains("there is no theme called \"nothing\". There are: Sunset Drive"));

    let answer = text(&home.run(&["themes", "new", "My", "Theme"]));
    assert!(answer.contains("my-theme.toml") && answer.contains("ytm theme my-theme"));
    assert!(error(&["themes", "new", "my theme"]).contains("exists already"));
    assert!(error(&["themes", "new", "★"]).contains("needs a letter"));
    let checked = home.run(&["themes", "check", "my-theme"]);
    assert!(!checked.status.success() && String::from_utf8_lossy(&checked.stdout).contains("the author has no name"));
    let file = home.0.join("themes/my-theme.toml");
    let theme = fs::read_to_string(&file).unwrap().replace("Your name", "Someone");
    fs::write(&file, &theme).unwrap();
    assert!(text(&home.run(&["themes", "check", "my-theme"])).starts_with("My Theme is in order."));
    assert!(text(&home.run(&["themes", "check", file.to_str().unwrap()])).starts_with("My Theme is in order."));
    assert!(text(&home.run(&["theme", "my theme"])).starts_with("My Theme it is."));
    assert!(text(&home.run(&["themes"])).contains("by Someone  (yours)"));

    fs::write(&file, theme.replace("panel = \"#", "panel = \"")).unwrap();
    assert!(error(&["themes", "check", "my-theme"]).contains("line 8: "));
    assert!(error(&["themes"]).contains("my-theme.toml is no theme. line 8: "));
    assert!(error(&["themes", "check", "nowhere"]).contains("there is no theme file"));
}

#[test]
fn people_make_and_choose_languages() {
    let home = Home::new("languages");
    let error = |arguments: &[&str]| String::from_utf8(home.run(arguments).stderr).unwrap();
    let shown = |arguments: &[&str]| String::from_utf8(home.run(arguments).stdout).unwrap();
    assert!(shown(&["languages"]).contains("English") && shown(&["languages"]).contains("ytm languages new"));
    assert!(error(&["language", "nothing"]).contains("there is no language called \"nothing\". There are: English"));

    let answer = shown(&["languages", "new", "xx"]);
    assert!(answer.contains("xx.toml") && answer.contains("ytm language xx"), "{answer}");
    assert!(error(&["languages", "new", "xx"]).contains("exists already"));
    assert!(error(&["languages", "new", "../xx"]).contains("is not the code of a language"));
    let file = home.0.join("languages/xx.toml");
    let draft = fs::read_to_string(&file).unwrap();
    // Nobody has translated anything yet.
    assert!(!home.run(&["languages", "check", "xx"]).status.success());

    let own = draft.replace("name = \"xx\"", "name = \"Mirror\"").replace("translators = []", "translators = [\"Me\"]");
    let own = own.replace("\"nothing is playing. Try", "\"gniyalp si gnihton. Try");
    fs::write(&file, own.replace("\"Print what is playing\"", "\"GNIYALP SI TAHW\"")).unwrap();
    assert!(shown(&["languages", "check", "xx"]).contains("Mirror"), "{}", shown(&["languages", "check", "xx"]));
    // Both the choice and the computer decide.
    assert!(text(&home.run_in("xx_XX.UTF-8", &["pause"])).contains("gniyalp si gnihton"));
    assert!(text(&home.run(&["pause"])).contains("nothing is playing"));
    assert!(shown(&["language", "mirror"]).contains("Mirror"));
    assert!(text(&home.run(&["pause"])).contains("gniyalp si gnihton"));
    assert!(shown(&["--help"]).contains("GNIYALP SI TAHW") && shown(&["help", "status"]).contains("GNIYALP SI TAHW"));
    // Scripts still find the same.
    assert_eq!(shown(&["status", "--json"]), "{\"running\":false}\n");
    assert!(shown(&["language", "auto"]).contains("English"));
    assert!(text(&home.run(&["pause"])).contains("nothing is playing"));

    fs::write(&file, "name = \"Mirror\"\n[tabs]\nserach = \"x\"\n").unwrap();
    let checked = home.run(&["languages", "check", file.to_str().unwrap()]);
    assert!(!checked.status.success());
    assert!(String::from_utf8_lossy(&checked.stdout).contains("tabs.serach: ytmcli has no such text"));
    fs::write(&file, "name = ").unwrap();
    assert!(error(&["languages"]).contains("xx.toml is no language. line 1: "));
}

/// A mistake in a command is explained in the same words as everything else.
#[test]
fn mistakes_in_commands_are_explained() {
    let home = Home::new("mistakes");
    let error = |arguments: &[&str]| {
        let output = home.run(arguments);
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
        String::from_utf8(output.stderr).unwrap()
    };
    let unknown = error(&["statsu"]);
    assert!(unknown.starts_with("ytm: there is no command called 'statsu'"), "{unknown}");
    assert!(unknown.contains("Did you mean 'status'?"), "{unknown}");
    assert!(error(&["pley"]).contains("Did you mean 'playlist', 'play'?"));
    assert!(error(&["pause", "--now"]).contains("'--now' is not expected here"));
    assert!(error(&["seek"]).contains("something is missing: <"));
    assert!(error(&["seek", "x"]).contains("use seconds, m:ss"));
    assert!(error(&["playlists", "share", "a", "b"]).contains("Possible: "));
}

#[test]
fn versions_can_be_asked_for() {
    let home = Home::new("version");
    // The installer and the updater compare this.
    assert_eq!(text(&home.run(&["-V"])), format!("ytmcli {RELEASE}\n"));
    let long = text(&home.run(&["--version"]));
    assert!(long.starts_with(&format!("ytmcli {RELEASE}")) && long.ends_with("\nMade by Arcphysx\n"), "{long}");
}

#[test]
fn shells_learn_the_commands() {
    let home = Home::new("shells");
    for shell in ["zsh", "bash", "fish", "powershell"] {
        let rules = text(&home.run(&["completions", shell]));
        assert!(rules.contains("playlist") && rules.contains("uninstall"), "{shell}");
    }
}

/// Everything goes, except what somebody else has put there.
#[cfg(unix)]
#[test]
fn uninstalling_removes_what_belongs_to_ytmcli() {
    use std::os::unix::fs::symlink;
    let home = Home::new("gone");
    let user = home.0.join("user");
    let (data, versions, programs) = (user.join("data"), user.join(".local/lib/ytmcli"), user.join(".local/bin"));
    for folder in [data.join("account"), data.join("browser/Default"), versions.join("0.0.1"), programs.clone()] {
        fs::create_dir_all(folder).unwrap();
    }
    fs::write(data.join("settings.json"), "{}").unwrap();
    fs::write(versions.join("0.0.1/ytm"), "").unwrap();
    symlink("0.0.1", versions.join("current")).unwrap();
    symlink(versions.join("current/ytm"), programs.join("ytm")).unwrap();
    fs::write(programs.join("other"), "").unwrap();
    fs::write(user.join(".zshrc"), "alias a=b\n").unwrap();
    let run = |arguments: &[&str]| {
        let mut program = Process::new(env!("CARGO_BIN_EXE_ytm"));
        program.args(arguments).env_clear().env("PATH", "/usr/bin:/bin").env("SHELL", "/bin/zsh").env("LC_ALL", "C");
        program.env("HOME", &user).env("YTMCLI_HOME", &data).output().unwrap()
    };
    assert!(run(&["completions"]).status.success());
    assert!(fs::read_to_string(user.join(".zshrc")).unwrap().contains("ytm completions zsh"));

    // Without anyone to ask, nothing happens.
    let unsure = run(&["uninstall"]);
    assert!(!unsure.status.success() && text(&unsure).contains("--yes"));
    assert!(data.join("settings.json").exists() && versions.join("0.0.1/ytm").exists());

    fs::write(data.join("mine.txt"), "").unwrap();
    let done = run(&["uninstall", "--yes"]);
    assert!(done.status.success(), "{}", text(&done));
    assert!(text(&done).contains("~/.zshrc") && text(&done).contains("mine.txt"));
    let left = |folder: &PathBuf| {
        let names = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap());
        names.collect::<Vec<_>>()
    };
    assert_eq!((left(&data), left(&programs)), (vec!["mine.txt".into()], vec!["other".into()]));
    assert!(!versions.exists());
    assert_eq!(fs::read_to_string(user.join(".zshrc")).unwrap(), "alias a=b\n");

    // Own themes are somebody's work. An empty folder is not.
    fs::remove_file(data.join("mine.txt")).unwrap();
    assert!(run(&["themes", "new", "My Theme"]).status.success());
    fs::write(data.join("settings.json"), "{}").unwrap();
    let done = run(&["uninstall", "--yes"]);
    assert!(done.status.success() && text(&done).contains("have made yourself stays in"), "{}", text(&done));
    assert_eq!((left(&data), left(&data.join("themes")).len()), (vec!["themes".into()], 1));
    assert!(text(&run(&["uninstall"])).contains("nothing to remove"));
    fs::remove_dir_all(data.join("themes")).unwrap();
    fs::create_dir(data.join("themes")).unwrap();
    assert!(run(&["uninstall", "--yes"]).status.success());
    assert!(!data.exists());
    assert!(text(&run(&["uninstall"])).contains("nothing to remove"));
}
