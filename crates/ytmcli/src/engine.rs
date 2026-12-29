//! Finds, starts and talks to the engine, which plays the music in the background.

use crate::{browser, keychain, settings::Settings, update::Installation};
use anyhow::{Context, Result, anyhow, bail, ensure};
use std::{
    collections::VecDeque,
    env, fs,
    fs::File,
    io,
    io::{BufRead, BufReader, Write},
    os::unix::{net::UnixStream, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    thread,
    time::{Duration, Instant},
};
use ytmcli_protocol::{
    Command, EngineMessage, Reply, Request, Response, Session, VERSION, clean_text, decode, encode, paths,
};

/// The version of this program. The engine carries the same one.
const RELEASE: &str = env!("CARGO_PKG_VERSION");
const KEYCHAIN_HINT: &str = ". If macOS asks for your password, choose Always Allow";
/// Lies next to the sign-in if the keychain protects it.
const KEYCHAIN_MARK: &str = "in-keychain";
const START_LIMIT: Duration = Duration::from_secs(20);
const QUIT_LIMIT: Duration = Duration::from_secs(10);
/// Longer than the engine takes to give up on anything.
const ANSWER_LIMIT: Duration = Duration::from_secs(40);

/// A connection to the running engine.
pub struct Engine {
    pub commands: Commands,
    pub messages: Messages,
    /// Its version, such as `0.1.0`.
    pub release: String,
}

/// Sends commands.
pub struct Commands {
    stream: UnixStream,
    last_id: u64,
}

/// Receives answers and news.
pub struct Messages {
    stream: BufReader<UnixStream>,
    /// Read early, but still to be handed out.
    early: VecDeque<EngineMessage>,
}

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
        match self.early.pop_front() {
            Some(message) => Ok(Some(message)),
            None => self.read(),
        }
    }

    /// Whether a song is loaded, playing or not. The engine says so right after its greeting.
    fn has_song(&mut self) -> bool {
        while let Ok(Some(message)) = self.read() {
            let has_song =
                if let EngineMessage::Player(player) = &message { Some(player.track.is_some()) } else { None };
            self.early.push_back(message);
            if let Some(has_song) = has_song {
                return has_song;
            }
        }
        false
    }

    fn read(&mut self) -> Result<Option<EngineMessage>> {
        let mut line = String::new();
        match self.stream.read_line(&mut line) {
            Ok(0) => Ok(None),
            Ok(_) => decode(&line).map(Some).map_err(|error| anyhow!("the engine sent something unknown: {error}")),
            Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                let hint = if keychain::EXISTS && Settings::load().keychain { KEYCHAIN_HINT } else { "" };
                bail!("YouTube Music did not answer{hint}")
            }
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => Ok(None),
            Err(error) => Err(error).context("lost the connection to the engine"),
        }
    }
}

impl Engine {
    /// Connects to the engine if it is running. One from another version of
    /// ytmcli makes room for its replacement, unless that would lose a song.
    pub fn running() -> Result<Option<Self>> {
        Self::connect(|release, messages| release == RELEASE || messages.has_song())
    }

    fn connect(accept: impl Fn(&str, &mut Messages) -> bool) -> Result<Option<Self>> {
        let Ok(stream) = UnixStream::connect(paths::socket()?) else { return Ok(None) };
        stream.set_read_timeout(Some(ANSWER_LIMIT))?;
        let messages = Messages { stream: BufReader::new(stream.try_clone()?), early: VecDeque::new() };
        let mut engine = Self { commands: Commands { stream, last_id: 0 }, messages, release: String::new() };
        match engine.messages.next() {
            // After an update, the old engine keeps its song and queue until it is told to quit.
            Ok(Some(EngineMessage::Hello { version: VERSION, app })) if accept(&app, &mut engine.messages) => {
                Ok(Some(Self { release: app, ..engine }))
            }
            // It is about to be gone.
            Ok(None) => {
                wait_until_gone()?;
                Ok(None)
            }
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
            if let Some(engine) = Self::connect(|_, _| true)? {
                return Ok(engine);
            }
            if let Some(status) = child.try_wait()? {
                // Another terminal may have started an engine at the same moment.
                if let Some(engine) = Self::connect(|_, _| true)? {
                    return Ok(engine);
                }
                bail!("the player engine stopped ({status}){}{}", last_log_line(), hint_at_override());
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

/// Stops the engine and forgets everything that it knew, most of all the sign-in.
/// Nothing in there needs to be readable for that, and it works offline.
pub fn forget() -> Result<()> {
    stop()?;
    clear()?;
    browser::remove()
}

fn clear() -> Result<()> {
    [paths::account()?, paths::cache()?].iter().try_for_each(|folder| remove_folder(folder))?;
    Ok(())
}

/// Makes sure that the sign-in has the protection that the settings ask for. One
/// from before that choice must not stay behind without it.
fn protect_account(in_keychain: bool) -> Result<()> {
    let folder = paths::account()?;
    let mark = folder.join(KEYCHAIN_MARK);
    if folder.exists() && mark.exists() != in_keychain {
        clear()?;
    }
    if in_keychain && !mark.exists() {
        fs::create_dir_all(&folder)?;
        File::create(mark)?;
    }
    Ok(())
}

/// Stops the engine, if it is running.
pub fn stop() -> Result<()> {
    if let Some(mut engine) = Engine::running()? {
        engine.commands.send(Command::Quit)?;
        wait_until_gone()?;
    }
    Ok(())
}

/// Removes a folder that a quitting engine may still write its last files to.
pub fn remove_folder(folder: &Path) -> io::Result<()> {
    let started = Instant::now();
    loop {
        match fs::remove_dir_all(folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) if started.elapsed() < Duration::from_secs(3) => thread::sleep(Duration::from_millis(50)),
            result => return result,
        }
    }
}

/// Waits until a quitting engine has closed its socket.
fn wait_until_gone() -> Result<()> {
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
    browser::remove()?;
    if let Some(installation) = Installation::find() {
        // No engine is running, so nobody needs them any more.
        installation.remove_older();
    }
    let in_keychain = keychain::EXISTS && Settings::load().keychain;
    protect_account(in_keychain).context("cannot prepare the place for your sign-in")?;
    let mut command = std::process::Command::new(&program);
    if !in_keychain {
        command.arg("--no-keychain");
    }
    command
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        // Keeps playing when this terminal closes, and ignores its Ctrl+C.
        .process_group(0)
        .spawn()
        .with_context(|| format!("cannot start the player engine at {}", program.display()))
}

fn chosen_program() -> Option<PathBuf> {
    env::var_os("YTMCLI_ENGINE").filter(|value| !value.is_empty()).map(Into::into)
}

/// Whoever has forgotten that variable would look for the mistake elsewhere.
fn hint_at_override() -> String {
    let program = chosen_program();
    program.map(|program| format!(". It was {}, because YTMCLI_ENGINE is set", program.display())).unwrap_or_default()
}

/// The engine comes with this program. `YTMCLI_ENGINE` overrides it.
fn program() -> Result<PathBuf> {
    if let Some(program) = chosen_program() {
        return Ok(program);
    }
    let own = env::current_exe()?.canonicalize()?;
    let folder = own.parent().context("ytmcli is not in a folder")?;
    let installed = if cfg!(target_os = "macos") {
        "ytmcli-engine.app/Contents/MacOS/ytmcli-engine"
    } else {
        "engine/ytmcli-engine"
    };
    // The second one is where Cargo puts it.
    let mut places = [installed, "ytmcli-engine"].into_iter().map(|place| folder.join(place));
    places.find(|program| program.exists()).context("the player engine is missing. `cargo build` makes it")
}

fn last_log_line() -> String {
    let log = paths::log().and_then(fs::read_to_string).unwrap_or_default();
    let line = log.lines().rev().map(clean_text).find(|line| !line.is_empty());
    line.map(|line| format!(": {line}")).unwrap_or_default()
}
