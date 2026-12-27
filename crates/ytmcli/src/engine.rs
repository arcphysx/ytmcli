//! Finds, starts and talks to the engine, which plays the music in the background.

use anyhow::{Context, Result, anyhow, bail, ensure};
use std::{
    env, fs,
    fs::File,
    io,
    io::{BufRead, BufReader, Write},
    os::unix::{net::UnixStream, process::CommandExt},
    path::PathBuf,
    process::{Child, Stdio},
    thread,
    time::{Duration, Instant},
};
use ytmcli_protocol::{
    Command, EngineMessage, Reply, Request, Response, Session, VERSION, clean_text, decode, encode, paths,
};

const START_LIMIT: Duration = Duration::from_secs(20);
const QUIT_LIMIT: Duration = Duration::from_secs(10);
/// Longer than the page module takes to give up on anything.
const ANSWER_LIMIT: Duration = Duration::from_secs(40);

/// A connection to the running engine.
pub struct Engine {
    pub commands: Commands,
    pub messages: Messages,
}

/// Sends commands.
pub struct Commands {
    stream: UnixStream,
    last_id: u64,
}

/// Receives answers and news.
pub struct Messages(BufReader<UnixStream>);

impl Commands {
    /// Returns the ID that the answer will carry.
    pub fn send(&mut self, command: Command) -> io::Result<u64> {
        self.last_id += 1;
        writeln!(self.stream, "{}", encode(&Request { id: self.last_id, command }))?;
        Ok(self.last_id)
    }
}

impl Messages {
    /// Waits for the next message. `None` means that the engine has quit.
    pub fn next(&mut self) -> Result<Option<EngineMessage>> {
        let mut line = String::new();
        match self.0.read_line(&mut line) {
            Ok(0) => Ok(None),
            Ok(_) => decode(&line).map(Some).map_err(|error| anyhow!("the engine sent something unknown: {error}")),
            Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                bail!("YouTube Music did not answer")
            }
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => Ok(None),
            Err(error) => Err(error).context("lost the connection to the engine"),
        }
    }
}

impl Engine {
    /// Connects to the engine if it is running.
    pub fn running() -> Result<Option<Self>> {
        let Ok(stream) = UnixStream::connect(paths::socket()?) else { return Ok(None) };
        stream.set_read_timeout(Some(ANSWER_LIMIT))?;
        let messages = Messages(BufReader::new(stream.try_clone()?));
        let mut engine = Self { commands: Commands { stream, last_id: 0 }, messages };
        match engine.messages.next() {
            Ok(Some(EngineMessage::Hello { version: VERSION })) => Ok(Some(engine)),
            // It is about to be gone.
            Ok(None) => {
                wait_until_gone()?;
                Ok(None)
            }
            // It belongs to another version of ytmcli.
            _ => {
                let _ = engine.commands.send(Command::Quit);
                wait_until_gone()?;
                Ok(None)
            }
        }
    }

    /// Connects to the engine, starting it first if necessary.
    pub fn start() -> Result<Self> {
        if let Some(engine) = Self::running()? {
            return Ok(engine);
        }
        let mut child = launch()?;
        let started = Instant::now();
        while started.elapsed() < START_LIMIT {
            if let Some(engine) = Self::running()? {
                return Ok(engine);
            }
            if let Some(status) = child.try_wait()? {
                // Another terminal may have started an engine at the same moment.
                if let Some(engine) = Self::running()? {
                    return Ok(engine);
                }
                bail!("the player engine stopped ({status}){}", last_log_line());
            }
            thread::sleep(Duration::from_millis(50));
        }
        bail!("the player engine did not start in time{}", last_log_line());
    }

    /// Sends a command and waits for its answer.
    pub fn ask(&mut self, command: Command) -> Result<Reply> {
        let sent = self.commands.send(command)?;
        loop {
            if let EngineMessage::Response(Response { id, result }) = self.next()?
                && id == sent
            {
                return result.map_err(|reason| anyhow!(clean_text(&reason)));
            }
        }
    }

    pub fn next(&mut self) -> Result<EngineMessage> {
        self.messages.next()?.context("the engine has stopped")
    }

    /// Waits until YouTube Music has loaded.
    pub fn wait_until_loaded(&mut self) -> Result<Session> {
        loop {
            if let EngineMessage::Session(session) = self.next()?
                && session != Session::Loading
            {
                return Ok(session);
            }
        }
    }

    /// Lets the next message take as long as it needs.
    pub fn wait_forever(&self) -> Result<()> {
        Ok(self.commands.stream.set_read_timeout(None)?)
    }
}

/// Waits until a quitting engine has closed its socket.
pub fn wait_until_gone() -> Result<()> {
    let path = paths::socket()?;
    let started = Instant::now();
    while path.exists() && UnixStream::connect(&path).is_ok() {
        ensure!(started.elapsed() < QUIT_LIMIT, "the running engine does not quit");
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

fn launch() -> Result<Child> {
    let program = program()?;
    paths::create_home().context("cannot create ytmcli's folder")?;
    let log = File::create(paths::log()?).context("cannot write the engine's log")?;
    std::process::Command::new(&program)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        // Keeps playing when this terminal closes, and ignores its Ctrl+C.
        .process_group(0)
        .spawn()
        .with_context(|| format!("cannot start the player engine at {}", program.display()))
}

/// The engine sits next to this program. `YTMCLI_ENGINE` overrides it.
fn program() -> Result<PathBuf> {
    if let Some(program) = env::var_os("YTMCLI_ENGINE").filter(|value| !value.is_empty()) {
        return Ok(program.into());
    }
    let own = env::current_exe()?.canonicalize()?;
    let name = if cfg!(target_os = "macos") {
        "ytmcli-engine.app/Contents/MacOS/ytmcli-engine"
    } else {
        "engine/ytmcli-engine"
    };
    let program = own.parent().context("ytmcli is not in a folder")?.join(name);
    ensure!(program.exists(), "the player engine is missing. Build both parts with `cargo xtask build`");
    Ok(program)
}

fn last_log_line() -> String {
    let log = paths::log().and_then(fs::read_to_string).unwrap_or_default();
    let line = log.lines().rev().map(clean_text).find(|line| !line.is_empty());
    line.map(|line| format!(": {line}")).unwrap_or_default()
}
