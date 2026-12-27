//! Runs the full-screen player: connects keys, mouse, engine and screen.

use crate::{
    app::{App, Exit},
    engine::Engine,
    theme, ui,
};
use anyhow::Result;
use ratatui::{
    DefaultTerminal,
    crossterm::{
        event::{self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture},
        execute,
    },
};
use std::{
    io::stdout,
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    thread,
    time::{Duration, Instant},
};
use ytmcli_protocol::{Command, EngineMessage};

const FRAME: Duration = Duration::from_millis(125);
/// Without animations, a frame is only needed when something happens.
const IDLE: Duration = Duration::from_secs(60);

enum Event {
    Terminal(event::Event),
    Engine(EngineMessage),
    EngineGone,
}

/// Returns a last message for the user, if there is one.
pub fn run(engine: Engine) -> Result<Option<&'static str>> {
    engine.wait_forever()?;
    let Engine { mut commands, mut messages } = engine;
    let (send, events) = channel();
    let engine_events = send.clone();
    thread::spawn(move || {
        while let Ok(Some(message)) = messages.next() {
            if engine_events.send(Event::Engine(message)).is_err() {
                return;
            }
        }
        let _ = engine_events.send(Event::EngineGone);
    });
    thread::spawn(move || {
        while let Ok(event) = event::read() {
            if send.send(Event::Terminal(event)).is_err() {
                return;
            }
        }
    });

    let mut screen = Screen::open()?;
    let mut app = App::new(Instant::now());
    let is_connected = play_until_exit(&mut screen.0, &mut app, &events, |command| commands.send(command))?;
    drop(screen);
    if !is_connected {
        return Ok(Some("The player engine has stopped."));
    }
    Ok(match app.exit {
        Some(Exit::Detach) => {
            Some("The music keeps playing. `ytmcli` brings this screen back, `ytmcli quit` stops it.")
        }
        _ => {
            commands.send(Command::Quit)?;
            None
        }
    })
}

/// Returns whether the engine is still there.
fn play_until_exit(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    events: &Receiver<Event>,
    mut send: impl FnMut(Command) -> std::io::Result<u64>,
) -> Result<bool> {
    let theme = &theme::THEMES[0];
    let true_color = theme::has_true_color();
    let mut next_frame = Instant::now();
    while app.exit.is_none() {
        terminal.draw(|frame| {
            ui::draw(frame, app, theme);
            if !true_color {
                theme::reduce_colors(frame.buffer_mut());
            }
        })?;
        let mut event = match events.recv_timeout(if app.is_animated() {
            next_frame.saturating_duration_since(Instant::now())
        } else {
            IDLE
        }) {
            Ok(event) => Some(event),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return Ok(false),
        };
        app.now = Instant::now();
        if app.now >= next_frame {
            app.frame = app.frame.wrapping_add(1);
            next_frame = app.now + FRAME;
        }
        // Take everything that has piled up before drawing again.
        while let Some(current) = event {
            match current {
                Event::Terminal(event) => app.terminal_event(event),
                Event::Engine(message) => app.engine_message(message),
                Event::EngineGone => return Ok(false),
            }
            event = events.try_recv().ok();
        }
        if app.flush(&mut send).is_err() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The terminal in full-screen mode. Dropping it restores the terminal.
struct Screen(DefaultTerminal);

impl Screen {
    fn open() -> Result<Self> {
        let screen = Self(ratatui::try_init()?);
        let restore = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic| {
            let _ = execute!(stdout(), DisableBracketedPaste, DisableMouseCapture);
            restore(panic);
        }));
        execute!(stdout(), EnableMouseCapture, EnableBracketedPaste)?;
        Ok(screen)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(stdout(), DisableBracketedPaste, DisableMouseCapture);
        ratatui::restore();
    }
}
