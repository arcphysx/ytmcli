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
mod language;
mod languages;
mod lyrics;
mod motion;
mod paste;
mod path;
mod settings;
mod shelf;
mod shell;
mod songbook;
mod theme;
mod themes;
mod touchbar;
mod tui;
mod ui;
mod uninstall;
mod update;
mod usage;
mod web;

use anyhow::{Result, ensure};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum, ValueHint};
use commands::{Seek, Volume};
use language::say;
use settings::Settings;
use shell::Shell;
use std::{
    io::{IsTerminal, stdin, stdout},
    process::ExitCode,
};
use update::Installation;
use ytmcli_protocol::{Command, Visibility};

/// What can be typed behind `ytm`. The language is known before anything asks for this.
#[derive(Parser)]
#[command(
    name = "ytmcli",
    bin_name = "ytm",
    version,
    long_version = long_version(),
    about = say::usage::about(),
    long_about = format!("{}\n\n{}", say::usage::about(), say::usage::about_more()),
    after_help = say::usage::credit()
)]
struct Arguments {
    #[command(subcommand)]
    task: Option<Task>,
}

#[derive(Subcommand)]
enum Task {
    #[command(about = say::usage::play())]
    Play {
        #[arg(value_hint = ValueHint::Other)]
        query: Vec<String>,
    },
    #[command(about = say::usage::pause())]
    Pause,
    #[command(about = say::usage::toggle())]
    Toggle,
    #[command(about = say::usage::next())]
    Next,
    #[command(about = say::usage::prev(), visible_alias = "previous")]
    Prev,
    #[command(about = say::usage::seek())]
    Seek {
        #[arg(allow_hyphen_values = true, value_parser = commands::parse_seek, value_hint = ValueHint::Other)]
        target: Seek,
    },
    #[command(about = say::usage::volume())]
    Volume {
        #[arg(allow_hyphen_values = true, value_parser = commands::parse_volume, value_hint = ValueHint::Other)]
        change: Option<Volume>,
    },
    #[command(about = say::usage::shuffle())]
    Shuffle,
    #[command(about = say::usage::repeat())]
    Repeat,
    #[command(about = say::usage::search())]
    Search {
        #[arg(required = true, value_hint = ValueHint::Other)]
        query: Vec<String>,
    },
    #[command(about = say::usage::queue())]
    Queue,
    #[command(about = say::usage::lyrics())]
    Lyrics,
    #[command(about = say::usage::like())]
    Like {
        #[arg(help = say::usage::like_song(), short, long, value_name = "WORDS", value_hint = ValueHint::Other)]
        song: Option<String>,
    },
    #[command(about = say::usage::unlike())]
    Unlike {
        #[arg(help = say::usage::unlike_song(), short, long, value_name = "WORDS", value_hint = ValueHint::Other)]
        song: Option<String>,
    },
    #[command(about = say::usage::add())]
    Add {
        #[arg(required = true, value_hint = ValueHint::Other)]
        playlist: Vec<String>,
        #[arg(help = say::usage::add_song(), short, long, value_name = "WORDS", value_hint = ValueHint::Other)]
        song: Option<String>,
    },
    #[command(about = say::usage::remove())]
    Remove {
        #[arg(required = true, value_hint = ValueHint::Other)]
        playlist: Vec<String>,
        #[arg(help = say::usage::remove_song(), short, long, value_name = "WORDS", value_hint = ValueHint::Other)]
        song: Option<String>,
    },
    #[command(about = say::usage::playlists(), args_conflicts_with_subcommands = true)]
    Playlists {
        #[command(subcommand)]
        task: Option<PlaylistTask>,
    },
    #[command(about = say::usage::playlist())]
    Playlist {
        #[arg(required = true, value_hint = ValueHint::Other)]
        name: Vec<String>,
    },
    #[command(about = say::usage::theme())]
    Theme {
        #[arg(required = true, value_hint = ValueHint::Other)]
        name: Vec<String>,
    },
    #[command(about = say::usage::themes(), args_conflicts_with_subcommands = true)]
    Themes {
        #[command(subcommand)]
        task: Option<ThemeTask>,
    },
    #[command(about = say::usage::language())]
    Language {
        #[arg(required = true, value_hint = ValueHint::Other)]
        name: Vec<String>,
    },
    #[command(about = say::usage::languages(), args_conflicts_with_subcommands = true)]
    Languages {
        #[command(subcommand)]
        task: Option<LanguageTask>,
    },
    #[command(about = say::usage::status())]
    Status {
        #[arg(help = say::usage::status_json(), long)]
        json: bool,
    },
    #[command(about = say::usage::login())]
    Login {
        #[arg(help = say::usage::login_paste(), long)]
        paste: bool,
        #[arg(help = say::usage::login_window(), long, conflicts_with = "paste")]
        window: bool,
    },
    #[command(about = say::usage::logout())]
    Logout,
    #[command(about = say::usage::window())]
    Window,
    #[command(about = say::usage::quit())]
    Quit,
    #[command(about = say::usage::update())]
    Update,
    #[command(about = say::usage::completions())]
    Completions {
        #[arg(help = say::usage::completions_shell())]
        shell: Option<Shell>,
    },
    #[command(about = say::usage::uninstall())]
    Uninstall {
        #[arg(help = say::usage::yes(), short, long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum PlaylistTask {
    #[command(about = say::usage::playlists_show())]
    Show {
        #[arg(required = true, value_hint = ValueHint::Other)]
        name: Vec<String>,
    },
    #[command(about = say::usage::playlists_create())]
    Create {
        #[arg(required = true, value_hint = ValueHint::Other)]
        name: Vec<String>,
    },
    #[command(about = say::usage::playlists_rename())]
    Rename {
        #[arg(value_hint = ValueHint::Other)]
        name: String,
        #[arg(value_hint = ValueHint::Other)]
        new_name: String,
    },
    #[command(about = say::usage::playlists_share())]
    Share {
        #[arg(value_hint = ValueHint::Other)]
        name: String,
        #[arg(help = say::usage::playlists_with())]
        with: Audience,
    },
    #[command(about = say::usage::playlists_delete())]
    Delete {
        #[arg(required = true, value_hint = ValueHint::Other)]
        name: Vec<String>,
        #[arg(help = say::usage::yes(), short, long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum ThemeTask {
    #[command(about = say::usage::themes_new())]
    New {
        #[arg(required = true, value_hint = ValueHint::Other)]
        name: Vec<String>,
        #[arg(help = say::usage::themes_author(), long, value_hint = ValueHint::Other)]
        author: Option<String>,
    },
    #[command(about = say::usage::themes_check())]
    Check {
        #[arg(help = say::usage::themes_file(), value_hint = ValueHint::FilePath)]
        theme: String,
    },
}

#[derive(Subcommand)]
enum LanguageTask {
    #[command(about = say::usage::languages_new())]
    New {
        #[arg(help = say::usage::languages_code(), value_hint = ValueHint::Other)]
        code: String,
    },
    #[command(about = say::usage::languages_check())]
    Check {
        #[arg(help = say::usage::languages_file(), value_hint = ValueHint::FilePath)]
        language: String,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Audience {
    Nobody,
    Link,
    Everyone,
}

fn long_version() -> String {
    // `cargo xtask` knows the commit.
    let build = option_env!("YTMCLI_BUILD").map(|build| format!(" ({build})")).unwrap_or_default();
    format!("{}{build}\nMade by Arcphysx", env!("CARGO_PKG_VERSION"))
}

fn main() -> ExitCode {
    language::start(&Settings::load().language);
    let arguments = usage::translated(Arguments::command());
    let arguments = arguments.try_get_matches().and_then(|found| Arguments::from_arg_matches(&found));
    match run(arguments.unwrap_or_else(|error| usage::explain(&error))) {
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
        Task::Toggle => commands::go_on(Command::Toggle),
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
        Task::Language { name } => languages::choose(&name.join(" ")),
        Task::Languages { task: None } => languages::list(),
        Task::Languages { task: Some(LanguageTask::New { code }) } => languages::create(&code),
        Task::Languages { task: Some(LanguageTask::Check { language }) } => languages::check(&language),
        Task::Status { json } => commands::status(json),
        Task::Login { paste, window } => commands::login(paste, window),
        Task::Logout => commands::logout(),
        Task::Window => commands::window(),
        Task::Quit => commands::quit(),
        Task::Update => commands::update(),
        Task::Completions { shell: None } => shell::set_up(),
        Task::Completions { shell: Some(shell) } => {
            print!("{}", shell.rules(&usage::translated(Arguments::command())));
            Ok(())
        }
        Task::Uninstall { yes } => uninstall::uninstall(yes),
    }
}

fn full_screen() -> Result<()> {
    ensure!(stdin().is_terminal() && stdout().is_terminal(), say::errors::no_terminal());
    #[cfg(target_os = "macos")]
    ytmcli_protocol::system::be_thrifty();
    let installation = Installation::find();
    if let Some(message) = tui::run(installation)? {
        println!("{message}");
    }
    Ok(())
}
