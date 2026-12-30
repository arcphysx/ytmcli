//! The local socket that terminals connect to, and what they can ask for.

use crate::{
    hub::Hub,
    player::Event,
    session::Cookies,
    window::Window,
    youtube::{Failure, YouTube},
};
use std::{
    fs, io,
    io::{BufRead, BufReader, Write},
    path::Path,
    sync::{
        Arc,
        mpsc::{Sender, channel},
    },
    thread,
    time::Duration,
};
use ytmcli_protocol::{
    Change, Command, Reply, Request, decode, encode,
    system::{UnixListener, UnixStream},
};

#[derive(Clone)]
pub struct Engine {
    pub hub: Arc<Hub>,
    pub youtube: Arc<YouTube>,
    pub player: Sender<Event>,
    pub window: Arc<Window>,
}

impl Engine {
    fn request(&self, client: u64, Request { id, command }: Request) {
        let result = match command {
            Command::Status => Ok(self.hub.status()),
            Command::Queue => Ok(self.hub.queue()),
            Command::Meter(on) => {
                self.hub.set_meter(client, on);
                let _ = self.player.send(Event::Wake);
                Ok(Reply::Done)
            }
            Command::Search(words) => {
                return self.look_up(client, id, move |youtube| {
                    let tracks = youtube.search(&words)?;
                    Ok(Reply::Tracks { title: words, tracks })
                });
            }
            Command::OpenPlaylist(list) => {
                return self.look_up(client, id, move |youtube| youtube.playlist(&list));
            }
            Command::Choices(song) => {
                return self.look_up(client, id, move |youtube| youtube.choices(&song).map(Reply::Choices));
            }
            Command::Change(change) => {
                let player = self.player.clone();
                return self.look_up(client, id, move |youtube| {
                    let reply = youtube.change(&change)?;
                    if let Change::Like { song, on } = change {
                        let _ = player.send(Event::Liked { song, on });
                    }
                    Ok(reply)
                });
            }
            Command::Lyrics(song) => {
                return self.look_up(client, id, move |youtube| youtube.lyrics(&song).map(Reply::Lyrics));
            }
            Command::Playlists => {
                return self.look_up(client, id, |youtube| youtube.playlists().map(Reply::Playlists));
            }
            Command::SignIn { in_own_window } => self.window.open(self, in_own_window).map(|()| Reply::Done),
            Command::SignInWith(text) => match Cookies::read(&text) {
                Some(cookies) => {
                    return self.look_up(client, id, |youtube| youtube.sign_in(cookies).map(|()| Reply::Done));
                }
                None => Err("this has no sign-in for YouTube Music in it".into()),
            },
            Command::Quit => {
                self.hub.reply(client, id, Ok(Reply::Done));
                let _ = self.player.send(Event::Quit);
                return;
            }
            command => {
                let _ = self.player.send(Event::Command { client, id, command });
                return;
            }
        };
        self.hub.reply(client, id, result);
    }

    /// Answers once YouTube Music has. Meanwhile, the client can go on.
    fn look_up(&self, client: u64, id: u64, ask: impl FnOnce(&YouTube) -> Result<Reply, Failure> + Send + 'static) {
        let (hub, youtube) = (self.hub.clone(), self.youtube.clone());
        thread::spawn(move || hub.reply(client, id, ask(&youtube).map_err(|failure| failure.to_string())));
    }
}

/// Opens the socket. `None` means that another engine already serves it.
pub fn listen(path: &Path) -> io::Result<Option<UnixListener>> {
    if UnixStream::connect(path).is_ok() {
        return Ok(None);
    }
    // Left behind by an engine that was killed.
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(path)?;
    #[cfg(unix)]
    fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    Ok(Some(listener))
}

pub fn serve(listener: UnixListener, engine: Engine) {
    let idle = engine.clone();
    thread::spawn(move || {
        while !idle.hub.is_idle() {
            thread::sleep(Duration::from_secs(60));
        }
        let _ = idle.player.send(Event::Quit);
    });
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let engine = engine.clone();
            thread::spawn(move || attend(stream, &engine));
        }
    });
}

fn attend(stream: UnixStream, engine: &Engine) {
    let Ok(mut writer) = stream.try_clone() else { return };
    let (send, receive) = channel();
    let client = engine.hub.connect(send);
    let writing = thread::spawn(move || {
        for message in receive {
            if writeln!(writer, "{}", encode(&message)).is_err() {
                break;
            }
        }
    });
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { break };
        // A terminal from another version may send something unknown.
        let Ok(request) = decode::<Request>(&line) else { break };
        engine.request(client, request);
    }
    engine.hub.disconnect(client);
    let _ = writing.join();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{codes::Shelf, session::Session, vault::Vault};
    use ytmcli_protocol::EngineMessage;

    #[test]
    fn one_engine_serves_and_stale_sockets_are_replaced() {
        let directory = std::env::temp_dir().join(format!("ytmcli-engine-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("s.sock");
        drop(UnixListener::bind(&path).unwrap());

        let listener = listen(&path).unwrap().expect("the stale socket is replaced");
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&path).unwrap().permissions()) & 0o777, 0o600);
        let (player, events) = channel();
        let youtube =
            Arc::new(YouTube::new(Session::new(Vault::new(path.clone(), None)), Shelf(directory.clone()), |_| {}));
        serve(listener, Engine { hub: Arc::default(), youtube, player, window: Arc::default() });
        assert!(listen(&path).unwrap().is_none());

        let mut stream = UnixStream::connect(&path).unwrap();
        let mut ask = |id, command| writeln!(stream, "{}", encode(&Request { id, command })).unwrap();
        ask(1, Command::Queue);
        ask(2, Command::SignInWith("hello".into()));
        ask(3, Command::Next);
        ask(4, Command::Quit);
        let messages = BufReader::new(stream).lines().map(|line| decode::<EngineMessage>(&line.unwrap()).unwrap());
        let mut messages = messages.skip_while(|message| !matches!(message, EngineMessage::Response(_)));
        let mut answer = || if let Some(EngineMessage::Response(answer)) = messages.next() { answer } else { panic!() };
        assert!(matches!(answer().result, Ok(Reply::Queue(_))));
        assert!(answer().result.is_err());
        // The player answers this one itself.
        assert!(matches!(events.recv().unwrap(), Event::Command { id: 3, command: Command::Next, .. }));
        assert_eq!(answer().id, 4);
        assert!(matches!(events.recv().unwrap(), Event::Quit));
        fs::remove_dir_all(directory).unwrap();
    }
}
