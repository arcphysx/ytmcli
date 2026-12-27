//! Runs the real program against a made-up engine.

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixListener,
    path::PathBuf,
    process::{Command as Process, Output},
    sync::mpsc::{Receiver, channel},
    thread,
};
use ytmcli_protocol::{
    Command, EngineMessage, Player, Playlist, Queue, Reply, Request, Response, Session, Track, VERSION, decode, encode,
};

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        // Socket paths have to be short.
        let path = std::env::temp_dir().join(format!("ytm-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn run(&self, arguments: &[&str]) -> Output {
        let mut program = Process::new(env!("CARGO_BIN_EXE_ytmcli"));
        program.args(arguments).env("YTMCLI_HOME", &self.0).env("YTMCLI_ENGINE", "/usr/bin/false").output().unwrap()
    }

    /// Serves the socket and reports the commands that arrive.
    fn engine(&self, version: u32) -> Receiver<Command> {
        let path = self.0.join("engine.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let (send, commands) = channel();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut say = |message| writeln!(stream, "{}", encode(&message));
                say(EngineMessage::Hello { version }).unwrap();
                let _ = say(EngineMessage::Session(Session::SignedIn));
                for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                    let Request { id, command } = decode(&line.unwrap()).unwrap();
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

fn answer(command: &Command) -> Result<Reply, String> {
    let song = Track {
        id: "abc".into(),
        title: "Song".into(),
        artist: "Band".into(),
        length: "3:00".into(),
        ..Track::default()
    };
    Ok(match command {
        Command::Search(query) if query == "nobody" => return Err("no songs found".into()),
        Command::Search(query) => Reply::Tracks { title: query.clone(), tracks: vec![song] },
        Command::Playlists => {
            Reply::Playlists(vec![Playlist { id: "PL1".into(), title: "Road trip".into(), detail: "12 songs".into() }])
        }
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
            Reply::Status { session: Session::SignedIn, player }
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
    let engine = home.engine(VERSION);
    let check = |arguments: &[&str], printed: &str, sent: &[Command]| {
        assert_eq!(text(&home.run(arguments)), printed, "{arguments:?}");
        assert_eq!(engine.try_iter().collect::<Vec<_>>(), sent, "{arguments:?}");
    };
    let play = Command::PlayTrack { id: "abc".into(), playlist: None };
    check(&["play", "some", "song"], "► Song — Band\n", &[Command::Search("some song".into()), play]);
    check(&["play"], "", &[Command::Play]);
    check(&["play", "nobody"], "ytmcli: no songs found\n", &[Command::Search("nobody".into())]);
    check(&["seek", "-10"], "", &[Command::SeekBy(-10.0)]);
    check(&["seek", "1:30"], "", &[Command::SeekTo(90.0)]);
    check(&["volume"], "40\n", &[Command::Status]);
    check(&["volume", "-5"], "35\n", &[Command::Status, Command::SetVolume(35)]);
    check(&["queue"], "   1     3:00  Song — Band\n►  2     3:00  Song — Band\n", &[Command::Queue]);
    check(&["playlists"], "Road trip  ·  12 songs\n", &[Command::Playlists]);
    check(&["playlist", "road"], "► Road trip\n", &[Command::Playlists, Command::PlayPlaylist("PL1".into())]);
    check(&["status"], "Playing: Song — Band\n1:05 / 3:00, volume 40\nSigned in.\n", &[Command::Status]);
    check(&["login"], "You are already signed in.\n", &[]);
    check(&["quit"], "", &[Command::Quit]);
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
}

#[test]
fn an_engine_from_another_version_is_replaced() {
    let home = Home::new("old");
    let engine = home.engine(VERSION + 1);
    // The replacement is `false`, which cannot serve anything.
    assert!(!home.run(&["search", "x"]).status.success());
    assert_eq!(engine.try_iter().collect::<Vec<_>>(), [Command::Quit]);
}
