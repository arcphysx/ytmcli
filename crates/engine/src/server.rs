//! The local socket that terminals connect to.

use crate::state::{Browser, Engine};
use std::{
    fs, io,
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::Path,
    sync::{Arc, mpsc::channel},
    thread,
    time::Duration,
};
use ytmcli_protocol::{Request, decode, encode};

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
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(Some(listener))
}

pub fn serve<B: Browser + 'static>(listener: UnixListener, engine: Arc<Engine<B>>) {
    let idle = engine.clone();
    thread::spawn(move || {
        while !idle.is_idle() {
            thread::sleep(Duration::from_secs(60));
        }
        idle.quit();
    });
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let engine = engine.clone();
            thread::spawn(move || attend(stream, &engine));
        }
    });
}

fn attend<B: Browser>(stream: UnixStream, engine: &Engine<B>) {
    if engine.is_quitting() {
        return;
    }
    let Ok(mut writer) = stream.try_clone() else { return };
    let (send, receive) = channel();
    let client = engine.connect(send);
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
    engine.disconnect(client);
    let _ = writing.join();
}

#[cfg(test)]
mod tests {
    use super::*;
    use ytmcli_protocol::{Command, EngineMessage, Reply};

    struct NoBrowser;
    impl Browser for NoBrowser {
        fn send_to_page(&self, _: Request) {}
        fn show_page(&self, _: bool) {}
        fn sign_in(&self) {}
        fn show_window(&self) {}
        fn quit(&self) {}
    }

    #[test]
    fn one_engine_serves_and_stale_sockets_are_replaced() {
        let directory = std::env::temp_dir().join(format!("ytmcli-server-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("s.sock");
        drop(UnixListener::bind(&path).unwrap());

        let listener = listen(&path).unwrap().expect("the stale socket is replaced");
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let engine = Arc::new(Engine::new(NoBrowser));
        serve(listener, engine.clone());
        assert!(listen(&path).unwrap().is_none());

        let mut stream = UnixStream::connect(&path).unwrap();
        writeln!(stream, "{}", encode(&Request { id: 9, command: Command::Queue })).unwrap();
        let mut messages = BufReader::new(stream).lines().map(|line| decode::<EngineMessage>(&line.unwrap()).unwrap());
        assert!(matches!(messages.next(), Some(EngineMessage::Hello { .. })));
        let response = messages.find_map(|m| if let EngineMessage::Response(r) = m { Some(r) } else { None }).unwrap();
        assert_eq!((response.id, matches!(response.result, Ok(Reply::Queue(_)))), (9, true));

        engine.quit();
        let late = UnixStream::connect(&path).unwrap();
        assert_eq!(BufReader::new(late).lines().count(), 0);
        fs::remove_dir_all(directory).unwrap();
    }
}
