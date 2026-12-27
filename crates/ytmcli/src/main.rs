//! YouTube Music in your terminal.

mod app;
mod commands;
mod engine;
mod input;
mod lyrics;
mod motion;
mod settings;
mod songbook;
mod theme;
mod touchbar;
mod tui;
mod ui;
mod update;
mod web;

use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};
use commands::{Seek, Volume};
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
    long_version = concat!(env!("CARGO_PKG_VERSION"), "\nMade by Arcphysx"),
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
    Play { query: Vec<String> },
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
        #[arg(allow_hyphen_values = true, value_parser = commands::parse_seek)]
        target: Seek,
    },
    /// Print the volume or change it (40, +5, -5)
    Volume {
        #[arg(allow_hyphen_values = true, value_parser = commands::parse_volume)]
        change: Option<Volume>,
    },
    /// Shuffle the queue
    Shuffle,
    /// Switch between no repeat, repeat all and repeat one
    Repeat,
    /// List matching songs
    Search {
        #[arg(required = true)]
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
        #[arg(required = true)]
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
    }
}

fn full_screen(sign_in: bool) -> Result<()> {
    ensure!(stdin().is_terminal() && stdout().is_terminal(), "the player needs a terminal. See `ytm --help`");
    let installation = Installation::find();
    if let Some(message) = tui::run(commands::started()?, installation, sign_in)? {
        println!("{message}");
    }
    Ok(())
}
