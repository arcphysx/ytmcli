//! YouTube Music in your terminal.

mod app;
mod browser;
mod commands;
mod covers;
mod ear;
mod engine;
mod images;
mod input;
mod keychain;
mod lyrics;
mod motion;
mod paste;
mod path;
mod settings;
mod shell;
mod songbook;
mod theme;
mod themes;
mod touchbar;
mod tui;
mod ui;
mod uninstall;
mod update;
mod web;

use anyhow::{Result, ensure};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum, ValueHint};
use commands::{Seek, Volume};
use shell::Shell;
use std::{
    io::{IsTerminal, stdin, stdout},
    process::ExitCode,
};
use update::Installation;
use ytmcli_protocol::{Command, Visibility};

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
    /// Like the song that is playing
    Like {
        /// Like the best match for these words instead
        #[arg(short, long, value_name = "WORDS", value_hint = ValueHint::Other)]
        song: Option<String>,
    },
    /// Take the like back
    Unlike {
        /// Take it from the best match for these words instead
        #[arg(short, long, value_name = "WORDS", value_hint = ValueHint::Other)]
        song: Option<String>,
    },
    /// Add the song that is playing to one of your playlists
    Add {
        #[arg(required = true, value_hint = ValueHint::Other)]
        playlist: Vec<String>,
        /// Add the best match for these words instead
        #[arg(short, long, value_name = "WORDS", value_hint = ValueHint::Other)]
        song: Option<String>,
    },
    /// Take the song that is playing out of one of your playlists
    Remove {
        #[arg(required = true, value_hint = ValueHint::Other)]
        playlist: Vec<String>,
        /// Take out the song with these words in its title or artist instead
        #[arg(short, long, value_name = "WORDS", value_hint = ValueHint::Other)]
        song: Option<String>,
    },
    /// List your playlists, or change them
    #[command(args_conflicts_with_subcommands = true)]
    Playlists {
        #[command(subcommand)]
        task: Option<PlaylistTask>,
    },
    /// Play one of your playlists by name
    Playlist {
        #[arg(required = true, value_hint = ValueHint::Other)]
        name: Vec<String>,
    },
    /// Choose the colours of the player by name
    Theme {
        #[arg(required = true, value_hint = ValueHint::Other)]
        name: Vec<String>,
    },
    /// List the themes, or make your own
    #[command(args_conflicts_with_subcommands = true)]
    Themes {
        #[command(subcommand)]
        task: Option<ThemeTask>,
    },
    /// Print what is playing
    Status {
        /// Print JSON, for scripts
        #[arg(long)]
        json: bool,
    },
    /// Sign in with Google, in your browser
    Login {
        /// Copy the sign-in from any browser instead
        #[arg(long)]
        paste: bool,
        /// Use ytmcli's own window, even if there is a browser for this
        #[arg(long, conflicts_with = "paste")]
        window: bool,
    },
    /// Sign out and forget the Google account
    Logout,
    /// Open YouTube Music itself in your browser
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
    /// Remove ytmcli from this computer
    Uninstall {
        /// Do not ask first
        #[arg(short, long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum PlaylistTask {
    /// List the songs of a playlist
    Show {
        #[arg(required = true, value_hint = ValueHint::Other)]
        name: Vec<String>,
    },
    /// Make a new playlist that only you can see
    Create {
        #[arg(required = true, value_hint = ValueHint::Other)]
        name: Vec<String>,
    },
    /// Give a playlist another name: rename "Road trip" "Trips"
    Rename {
        #[arg(value_hint = ValueHint::Other)]
        name: String,
        #[arg(value_hint = ValueHint::Other)]
        new_name: String,
    },
    /// Choose who can see a playlist: share "Road trip" link
    Share {
        #[arg(value_hint = ValueHint::Other)]
        name: String,
        with: Audience,
    },
    /// Delete a playlist
    Delete {
        #[arg(required = true, value_hint = ValueHint::Other)]
        name: Vec<String>,
        /// Do not ask first
        #[arg(short, long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum ThemeTask {
    /// Start a theme of your own: new "My theme"
    New {
        #[arg(required = true, value_hint = ValueHint::Other)]
        name: Vec<String>,
        /// Who made it, under a name that everyone may see
        #[arg(long, value_hint = ValueHint::Other)]
        author: Option<String>,
    },
    /// See whether a theme is complete and easy to read
    Check {
        /// The name of your theme, or a file
        #[arg(value_hint = ValueHint::FilePath)]
        theme: String,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Audience {
    /// Only you
    Nobody,
    /// Everyone who has the link
    Link,
    Everyone,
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
    let Some(task) = arguments.task else { return full_screen() };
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
        Task::Like { song } => commands::like(true, song.as_deref()),
        Task::Unlike { song } => commands::like(false, song.as_deref()),
        Task::Add { playlist, song } => commands::add(&playlist.join(" "), song.as_deref()),
        Task::Remove { playlist, song } => commands::remove(&playlist.join(" "), song.as_deref()),
        Task::Playlists { task: None } => commands::playlists(),
        Task::Playlists { task: Some(task) } => match task {
            PlaylistTask::Show { name } => commands::show_playlist(&name.join(" ")),
            PlaylistTask::Create { name } => commands::create_playlist(&name.join(" ")),
            PlaylistTask::Rename { name, new_name } => commands::rename_playlist(&name, &new_name),
            PlaylistTask::Share { name, with } => {
                let visibility = match with {
                    Audience::Nobody => Visibility::Private,
                    Audience::Link => Visibility::Unlisted,
                    Audience::Everyone => Visibility::Public,
                };
                commands::show_playlist_to(&name, visibility)
            }
            PlaylistTask::Delete { name, yes } => commands::delete_playlist(&name.join(" "), yes),
        },
        Task::Playlist { name } => commands::playlist(&name.join(" ")),
        Task::Theme { name } => themes::choose(&name.join(" ")),
        Task::Themes { task: None } => themes::list(),
        Task::Themes { task: Some(ThemeTask::New { name, author }) } => {
            themes::create(&name.join(" "), author.as_deref())
        }
        Task::Themes { task: Some(ThemeTask::Check { theme }) } => themes::check(&theme),
        Task::Status { json } => commands::status(json),
        Task::Login { paste, window } => commands::login(paste, window),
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

fn full_screen() -> Result<()> {
    ensure!(stdin().is_terminal() && stdout().is_terminal(), "the player needs a terminal. See `ytm --help`");
    let installation = Installation::find();
    if let Some(message) = tui::run(installation)? {
        println!("{message}");
    }
    Ok(())
}
