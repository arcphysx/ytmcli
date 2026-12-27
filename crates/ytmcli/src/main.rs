//! YouTube Music in your terminal.

mod app;
mod commands;
mod engine;
mod input;
mod lyrics;
mod motion;
mod settings;
mod shell;
mod songbook;
mod theme;
mod touchbar;
mod tui;
mod ui;
mod uninstall;
mod update;
mod web;

use anyhow::{Result, ensure};
use clap::{CommandFactory, Parser, Subcommand, ValueHint};
use commands::{Seek, Volume};
use shell::Shell;
use std::{
    io::{IsTerminal, stdin, stdout},
    process::ExitCode,
};
use update::Installation;
use ytmcli_protocol::Command;

/// YouTube Music in your terminal.
///
/// Without a command, this opens the full-screen player. The commands control
/// the same music from any terminal.
#[derive(Parser)]
#[command(
    name = "ytmcli",
    bin_name = "ytm",
    version,
    long_version = long_version(),
    after_help = "Made by Arcphysx. Not affiliated with YouTube or Google."
)]
struct Arguments {
    /// Opens the sign-in window right away. ytmcli starts itself like this.
    #[arg(long, hide = true)]
    sign_in: bool,
    #[command(subcommand)]
    task: Option<Task>,
}

#[derive(Subcommand)]
enum Task {
    /// Play a song, or continue after a pause
    Play {
        #[arg(value_hint = ValueHint::Other)]
        query: Vec<String>,
    },
    /// Pause the music
    Pause,
    /// Pause or continue
    Toggle,
    /// Play the next song
    Next,
    /// Play the previous song
    #[command(visible_alias = "previous")]
    Prev,
    /// Jump to a time (90, 1:30) or by some seconds (+10, -10)
    Seek {
        #[arg(allow_hyphen_values = true, value_parser = commands::parse_seek, value_hint = ValueHint::Other)]
        target: Seek,
    },
    /// Print the volume or change it (40, +5, -5)
    Volume {
        #[arg(allow_hyphen_values = true, value_parser = commands::parse_volume, value_hint = ValueHint::Other)]
        change: Option<Volume>,
    },
    /// Shuffle the queue
    Shuffle,
    /// Switch between no repeat, repeat all and repeat one
    Repeat,
    /// List matching songs
    Search {
        #[arg(required = true, value_hint = ValueHint::Other)]
        query: Vec<String>,
    },
    /// List the queue
    Queue,
    /// Print the lyrics of the current song
    Lyrics,
    /// List your playlists
    Playlists,
    /// Play one of your playlists by name
    Playlist {
        #[arg(required = true, value_hint = ValueHint::Other)]
        name: Vec<String>,
    },
    /// Print what is playing
    Status {
        /// Print JSON, for scripts
        #[arg(long)]
        json: bool,
    },
    /// Sign in with Google, in a browser window
    Login,
    /// Sign out and forget the Google account
    Logout,
    /// Open YouTube Music in a browser window
    Window,
    /// Stop the music and the background player
    Quit,
    /// Install the newest version of ytmcli
    Update,
    /// Let the tab key complete these commands in your shell
    Completions {
        /// Print the rules for this shell instead of setting it up
        shell: Option<Shell>,
    },
    /// Remove ytmcli and everything it has stored
    Uninstall {
        /// Do not ask first
        #[arg(short, long)]
        yes: bool,
    },
}

fn long_version() -> String {
    // `cargo xtask` knows the commit.
    let build = option_env!("YTMCLI_BUILD").map(|build| format!(" ({build})")).unwrap_or_default();
    format!("{}{build}\nMade by Arcphysx", env!("CARGO_PKG_VERSION"))
}

fn main() -> ExitCode {
    match run(Arguments::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ytm: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(arguments: Arguments) -> Result<()> {
    let Some(task) = arguments.task else { return full_screen(arguments.sign_in) };
    match task {
        Task::Play { query } => commands::play(&query.join(" ")),
        Task::Pause => commands::send(Command::Pause),
        Task::Toggle => commands::send(Command::Toggle),
        Task::Next => commands::send(Command::Next),
        Task::Prev => commands::send(Command::Previous),
        Task::Seek { target } => commands::seek(target),
        Task::Volume { change } => commands::volume(change),
        Task::Shuffle => commands::send(Command::Shuffle),
        Task::Repeat => commands::send(Command::Repeat),
        Task::Search { query } => commands::search(&query.join(" ")),
        Task::Queue => commands::queue(),
        Task::Lyrics => commands::lyrics(),
        Task::Playlists => commands::playlists(),
        Task::Playlist { name } => commands::playlist(&name.join(" ")),
        Task::Status { json } => commands::status(json),
        Task::Login => commands::login(),
        Task::Logout => commands::logout(),
        Task::Window => commands::window(),
        Task::Quit => commands::quit(),
        Task::Update => commands::update(),
        Task::Completions { shell: None } => shell::set_up(),
        Task::Completions { shell: Some(shell) } => {
            print!("{}", shell.rules(&Arguments::command()));
            Ok(())
        }
        Task::Uninstall { yes } => uninstall::uninstall(yes),
    }
}

fn full_screen(sign_in: bool) -> Result<()> {
    ensure!(stdin().is_terminal() && stdout().is_terminal(), "the player needs a terminal. See `ytm --help`");
    let installation = Installation::find();
    if let Some(message) = tui::run(installation, sign_in)? {
        println!("{message}");
    }
    Ok(())
}
