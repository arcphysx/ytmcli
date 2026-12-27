//! YouTube Music in your terminal.

mod app;
mod commands;
mod engine;
mod input;
mod theme;
mod tui;
mod ui;

use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};
use commands::{Seek, Volume};
use std::{
    io::{IsTerminal, stdin, stdout},
    process::ExitCode,
};
use ytmcli_protocol::Command;

/// YouTube Music in your terminal.
///
/// Without a command, this opens the full-screen player. The commands control
/// the same music from any terminal.
#[derive(Parser)]
#[command(version)]
struct Arguments {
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
}

fn main() -> ExitCode {
    match run(Arguments::parse().task) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ytmcli: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(task: Option<Task>) -> Result<()> {
    let Some(task) = task else { return full_screen() };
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
        Task::Playlists => commands::playlists(),
        Task::Playlist { name } => commands::playlist(&name.join(" ")),
        Task::Status { json } => commands::status(json),
        Task::Login => commands::login(),
        Task::Logout => commands::logout(),
        Task::Window => commands::window(),
        Task::Quit => commands::quit(),
    }
}

fn full_screen() -> Result<()> {
    ensure!(stdin().is_terminal() && stdout().is_terminal(), "the player needs a terminal. See `ytmcli --help`");
    if let Some(message) = tui::run(commands::started()?)? {
        println!("{message}");
    }
    Ok(())
}
