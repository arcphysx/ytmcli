//! Runs the full-screen player: connects keys, mouse, engine and screen.

use crate::{
    app::{App, Exit, Job, News},
    browser, covers,
    engine::{self, Commands, Engine},
    images::{Images, Way},
    language::{Languages, say},
    lyrics, paste,
    settings::Settings,
    theme::{self, Themes},
    touchbar, ui,
    update::{self, Installation},
    web,
};
use anyhow::Result;
use ratatui::{
    DefaultTerminal,
    crossterm::{
        event::{self, DisableMouseCapture, EnableMouseCapture},
        execute,
        style::Print,
    },
};
use std::{
    io::{Write, stdout},
    path::Path,
    process,
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use ytmcli_protocol::{Command, EngineMessage};

const FRAME: Duration = Duration::from_millis(50);
/// While the opening plays.
const FAST_FRAME: Duration = Duration::from_millis(33);
/// While something glides over the deck.
const SMOOTH_FRAME: Duration = Duration::from_millis(16);
/// Tell the terminal to show everything in between at once.
const HOLD: &str = "\x1b[?2026h";
const RELEASE: &str = "\x1b[?2026l";
/// Without animations, a frame is only needed when something happens.
const IDLE: Duration = Duration::from_secs(60);
/// The same while something may change by itself, such as a theme on the disk.
const WATCHING: Duration = Duration::from_secs(1);

enum Event {
    Terminal(event::Event),
    /// These carry the number of their engine, because one can follow another.
    Connected(u32, Result<Engine>),
    Engine(u32, EngineMessage),
    EngineGone(u32),
    News(News),
}

/// Returns a last message for the user, if there is one.
pub fn run(installation: Option<Installation>) -> Result<Option<&'static str>> {
    let (send, events) = channel();
    let terminal_events = send.clone();
    thread::spawn(move || {
        while let Ok(event) = event::read() {
            if terminal_events.send(Event::Terminal(event)).is_err() {
                return;
            }
        }
    });

    let mut workshop =
        Workshop { send, installation, number: 0, starting: None, engine: None, engine_release: String::new() };
    let had_browser = browser::was_here();
    // The screen opens at once and shows something while the engine starts.
    workshop.start_engine(false);
    let mut screen = Screen::open()?;
    let settings = Settings::load();
    let languages = Languages::in_use(&settings.language);
    let mut app = App::new(Instant::now(), settings, Themes::load(), languages, workshop.installation.is_some());
    app.had_browser = had_browser;
    app.images = Way::find();
    if !app.settings.skip_opening {
        app.open();
    }
    let mut images = Images::new(app.images);
    let is_connected = play_until_exit(&mut screen.0, &mut images, &mut app, &events, &mut workshop);
    stdout().write_all(images.leave().as_bytes())?;
    drop(screen);
    if !is_connected? {
        return Ok(Some(say::commands::engine_stopped()));
    }
    // Whoever leaves at once must not leave a starting engine behind, or half of
    // what was to be forgotten.
    workshop.wait_for_engine(&events)?;
    match app.exit {
        Some(Exit::Detach) => Ok(Some(say::commands::keeps_playing())),
        Some(Exit::Restart) => match workshop.installation {
            Some(installation) => Err(continue_as(&installation.program()).into()),
            None => Ok(None),
        },
        _ => {
            if let Some(engine) = &mut workshop.engine {
                engine.send(Command::Quit)?;
            }
            Ok(None)
        }
    }
}

/// Turns this program into another one. Only returns if that fails.
#[cfg(unix)]
fn continue_as(program: &Path) -> std::io::Error {
    std::os::unix::process::CommandExt::exec(&mut process::Command::new(program))
}

/// Windows can't do that, so this program waits for the other one.
#[cfg(windows)]
fn continue_as(program: &Path) -> std::io::Error {
    match process::Command::new(program).status() {
        Ok(status) => process::exit(status.code().unwrap_or(1)),
        Err(error) => error,
    }
}

/// Returns whether the engine is still there.
fn play_until_exit(
    terminal: &mut DefaultTerminal,
    images: &mut Images,
    app: &mut App,
    events: &Receiver<Event>,
    workshop: &mut Workshop,
) -> Result<bool> {
    let true_color = theme::has_true_color();
    let mut next_frame = Instant::now();
    let mut is_outdated = true;
    while app.exit.is_none() {
        let now = Instant::now();
        if is_outdated && now >= next_frame {
            app.advance(now);
            let mut before = String::new();
            stdout().write_all(HOLD.as_bytes())?;
            let frame = terminal.draw(|frame| {
                ui::draw(frame, app);
                before = images.before(&app.pictures, frame.buffer_mut());
                if !true_color {
                    theme::reduce_colors(frame.buffer_mut());
                }
                // Characters follow that show parts of these pictures.
                let _ = stdout().write_all(before.as_bytes());
            })?;
            let after = images.after(&app.pictures, frame.area.as_size());
            stdout().write_all(after.as_bytes())?;
            stdout().write_all(RELEASE.as_bytes())?;
            stdout().flush()?;
            next_frame = now
                + match () {
                    _ if app.opening_progress().is_some() => FAST_FRAME,
                    _ if app.motion.is_gliding() => SMOOTH_FRAME,
                    _ => FRAME,
                };
            is_outdated = app.is_animated();
        }
        let wait = match () {
            _ if is_outdated => next_frame.saturating_duration_since(Instant::now()),
            _ if app.is_watchful() => WATCHING,
            _ => IDLE,
        };
        let mut event = match events.recv_timeout(wait) {
            Ok(event) => Some(event),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return Ok(false),
        };
        app.now = Instant::now();
        is_outdated = true;
        // Take everything that has piled up before drawing again.
        while let Some(current) = event {
            match current {
                Event::Terminal(event) => {
                    app.terminal_event(event);
                    // Keys and clicks show their effect at once.
                    next_frame = app.now;
                }
                Event::Connected(number, engine) if number == workshop.number => {
                    workshop.connect(engine?)?;
                    app.connected();
                }
                Event::Engine(number, message) if number == workshop.number => app.engine_message(message),
                Event::EngineGone(number) if number == workshop.number => return Ok(false),
                // From an engine that had to go.
                Event::Connected(..) | Event::Engine(..) | Event::EngineGone(_) => {}
                Event::News(news) => app.news(news),
            }
            event = events.try_recv().ok();
        }
        // Until the engine is there, commands wait in the app.
        if let Some(engine) = &mut workshop.engine
            && app.flush(|command| engine.send(command)).is_err()
        {
            return Ok(false);
        }
        while !app.jobs.is_empty() {
            let job = app.jobs.remove(0);
            workshop.start(app, job);
        }
    }
    Ok(true)
}

/// Knows the engine, and does the jobs that need the internet or the disk.
struct Workshop {
    send: Sender<Event>,
    installation: Option<Installation>,
    /// How many engines there have been.
    number: u32,
    starting: Option<JoinHandle<()>>,
    /// `None` while the engine is still starting.
    engine: Option<Commands>,
    /// The version of the running engine.
    engine_release: String,
}

impl Workshop {
    /// Connects to the engine in the background. A fresh one knows nothing from before.
    fn start_engine(&mut self, is_fresh: bool) {
        self.number += 1;
        self.engine = None;
        let (number, send, earlier) = (self.number, self.send.clone(), self.starting.take());
        self.starting = Some(thread::spawn(move || {
            // An engine that is just starting could still write what has to go.
            if let Some(earlier) = earlier {
                let _ = earlier.join();
            }
            let cleared = if is_fresh { engine::forget() } else { Ok(()) };
            let _ = send.send(Event::Connected(number, cleared.and_then(|()| Engine::start())));
        }));
    }

    fn connect(&mut self, engine: Engine) -> Result<()> {
        engine.wait_forever()?;
        let Engine { mut commands, mut messages, release } = engine;
        let (number, events) = (self.number, self.send.clone());
        thread::spawn(move || {
            while let Ok(Some(message)) = messages.next() {
                if events.send(Event::Engine(number, message)).is_err() {
                    return;
                }
            }
            let _ = events.send(Event::EngineGone(number));
        });
        // The level meter moves with the real sound.
        commands.send(Command::Meter(true))?;
        (self.engine, self.engine_release) = (Some(commands), release);
        Ok(())
    }

    fn wait_for_engine(&mut self, events: &Receiver<Event>) -> Result<()> {
        while self.engine.is_none() {
            if let Event::Connected(number, engine) = events.recv()?
                && number == self.number
            {
                self.connect(engine?)?;
            }
        }
        Ok(())
    }

    fn start(&mut self, app: &mut App, job: Job) {
        let send = self.send.clone();
        let report = move |news| drop(send.send(Event::News(news)));
        match job {
            Job::SaveSettings => {
                if let Err(error) = app.settings.save() {
                    app.news(News::NotSaved(error.to_string()));
                }
            }
            Job::FindLyrics(song) => drop(thread::spawn(move || {
                let result = lyrics::find(&song).map_err(|error| format!("{error:#}"));
                report(News::Lyrics { song: song.id, result });
            })),
            Job::FindCover(address) => drop(thread::spawn(move || {
                // Without its cover, a song looks as good as it can.
                if let Ok(cover) = covers::fetch(&address) {
                    report(News::Cover(address, Arc::new(cover)));
                }
            })),
            Job::CheckForUpdate => drop(thread::spawn(move || {
                let newest = update::newest().map(|version| version.map(|version| version.to_string()));
                report(News::Newest(newest.map_err(|error| format!("{error:#}"))));
            })),
            Job::Install(version) => {
                let Some(installation) = self.installation.clone() else { return };
                let in_use = self.engine_release.clone();
                thread::spawn(move || {
                    let progress = |percent| report(News::Downloaded(percent));
                    let result = version
                        .parse()
                        .and_then(|number| installation.install(number, &in_use, progress))
                        .map_err(|error| format!("{error:#}"));
                    report(News::Installed(result.map(|()| version)));
                });
            }
            Job::StartOver => {
                app.disconnected();
                self.start_engine(true);
            }
            Job::ShowPage(address) => drop(thread::spawn(move || {
                if !web::show(address) {
                    report(News::NotShown(address));
                }
            })),
        }
    }
}

/// The terminal in full-screen mode. Dropping it restores the terminal.
struct Screen(DefaultTerminal);

impl Screen {
    fn open() -> Result<Self> {
        let screen = Self(ratatui::try_init()?);
        let restore = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic| {
            let _ = execute!(stdout(), Print(touchbar::restore()), Print(paste::OFF), DisableMouseCapture);
            restore(panic);
        }));
        execute!(stdout(), EnableMouseCapture, Print(paste::ON), Print(touchbar::labels()))?;
        Ok(screen)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(stdout(), Print(touchbar::restore()), Print(paste::OFF), DisableMouseCapture);
        ratatui::restore();
    }
}
