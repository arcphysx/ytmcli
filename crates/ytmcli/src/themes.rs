//! The commands about themes.

use crate::{
    language::say,
    settings::Settings,
    shelf::{Entry, Kind, Shelf, describe},
    shell::shorten,
    theme::{Theme, Themes, draft, id_of},
    ui::pad,
    web,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::{self, File},
    io::{ErrorKind, Write},
    path::Path,
};
use unicode_width::UnicodeWidthStr;
use ytmcli_protocol::{clean_text, paths};

/// Stands in a new theme until its author fills in a name.
const NOBODY: &str = "Your name";

/// Prints the user's files that can't be read. `explain` puts them into words.
pub fn report_broken<T: Kind>(shelf: &Shelf<T>, explain: impl Fn(String, &str) -> String) -> Result<()> {
    let user = paths::user()?;
    for (file, problem) in &shelf.broken {
        eprintln!("{}", explain(shorten(file, &user), problem));
    }
    Ok(())
}

fn no_theme(file: String, problem: &str) -> String {
    say::news::no_theme(file, problem)
}

/// Prints all themes.
pub fn list() -> Result<()> {
    let themes = Themes::load();
    let current = themes.position(&Settings::load().theme);
    let width = themes.entries.iter().map(|entry| entry.item.name.width()).max().unwrap_or_default();
    for (at, Entry { item: theme, file, .. }) in themes.entries.iter().enumerate() {
        let mark = if at == current { '►' } else { ' ' };
        let own = if file.is_some() { format!("  ({})", say::lists::yours()) } else { String::new() };
        println!("{mark} {}  {}{own}", pad(&theme.name, width), say::lists::author(&theme.author));
    }
    println!("\n{}", say::own::themes_help());
    report_broken(&themes, no_theme)
}

/// Chooses a theme.
pub fn choose(name: &str) -> Result<()> {
    let themes = Themes::load();
    let id = id_of(name);
    let is_it = |entry: &&Entry<Theme>| entry.id == id || id_of(&entry.item.name) == id;
    let Some(entry) = themes.entries.iter().find(is_it) else {
        report_broken(&themes, no_theme)?;
        let names: Vec<_> = themes.entries.iter().map(|entry| entry.item.name.as_str()).collect();
        bail!(say::errors::no_theme(clean_text(name), names.join(", ")));
    };
    let mut settings = Settings::load();
    settings.theme = entry.id.clone();
    settings.save().context(say::errors::choice_not_saved())?;
    println!("{}", say::own::theme_kept(&entry.item.name));
    Ok(())
}

/// Starts a new theme as a copy of the first one.
pub fn create(name: &str, author: Option<&str>) -> Result<()> {
    let name = clean_text(name);
    let id = id_of(&name);
    ensure!(!id.is_empty(), say::errors::no_letters());
    let text = draft(&name, &clean_text(author.unwrap_or(NOBODY)));
    Theme::read(&text).map_err(|error| anyhow::anyhow!("{}", error.message()))?;
    paths::create_home()?;
    let folder = paths::themes()?;
    fs::create_dir_all(&folder)?;
    let path = folder.join(format!("{id}.toml"));
    let shown = shorten(&path, &paths::user()?);
    let mut file = File::create_new(&path).map_err(|error| match error.kind() {
        ErrorKind::AlreadyExists => anyhow::anyhow!(say::errors::exists(&shown)),
        _ => error.into(),
    })?;
    file.write_all(text.as_bytes())?;
    println!("{}", say::own::theme_file(shown));
    println!("{}", say::own::theme_steps(id, format_args!("{}/tree/main/themes", web::PROJECT)));
    Ok(())
}

/// Says what is wrong with a theme. It can be a file, or the name of one of the user's.
pub fn check(name: &str) -> Result<()> {
    let own = paths::themes()?.join(format!("{}.toml", id_of(name)));
    let path = if Path::new(name).is_file() { Path::new(name) } else { &own };
    let text = match fs::read_to_string(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => bail!(say::errors::no_theme_file(clean_text(name))),
        text => text?,
    };
    let theme = Theme::read(&text).map_err(|error| anyhow::anyhow!("{}", describe(&error, &text)))?;
    let mut problems = theme.problems();
    let file = format!("{}.toml", id_of(&theme.name));
    if path.file_name().is_none_or(|name| *name != *file) {
        problems.push(say::theme::file_name(file));
    }
    if theme.author.is_empty() || theme.author == NOBODY {
        problems.push(say::theme::no_author().into());
    }
    for problem in &problems {
        println!("  {problem}");
    }
    ensure!(problems.is_empty(), say::errors::not_ready(theme.name));
    let address = format!("{}/tree/main/themes", web::PROJECT);
    println!("{}", say::own::theme_in_order(theme.name, address));
    Ok(())
}
