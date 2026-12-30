//! The commands about themes.

use crate::{
    settings::Settings,
    shell::shorten,
    theme::{Entry, Theme, Themes, describe, draft, id_of},
    web,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::{self, File},
    io::{ErrorKind, Write},
    path::Path,
};
use ytmcli_protocol::{clean_text, paths};

/// Stands in a new theme until its author fills in a name.
const NOBODY: &str = "Your name";

fn report_broken(themes: &Themes) -> Result<()> {
    let user = paths::user()?;
    for (file, problem) in &themes.broken {
        eprintln!("{} is no theme. {problem}", shorten(file, &user));
    }
    Ok(())
}

/// Prints all themes.
pub fn list() -> Result<()> {
    let themes = Themes::load();
    let current = themes.position(&Settings::load().theme);
    let width = themes.entries.iter().map(|entry| entry.theme.name.chars().count()).max().unwrap_or_default();
    for (at, Entry { theme, file, .. }) in themes.entries.iter().enumerate() {
        let mark = if at == current { '►' } else { ' ' };
        let own = if file.is_some() { "  (yours)" } else { "" };
        println!("{mark} {:width$}  by {}{own}", theme.name, theme.author);
    }
    println!("\n`ytm theme <name>` chooses one, `ytm themes new <name>` starts your own.");
    report_broken(&themes)
}

/// Chooses a theme.
pub fn choose(name: &str) -> Result<()> {
    let themes = Themes::load();
    let id = id_of(name);
    let is_it = |entry: &&Entry| entry.id == id || id_of(&entry.theme.name) == id;
    let Some(entry) = themes.entries.iter().find(is_it) else {
        report_broken(&themes)?;
        let names: Vec<_> = themes.entries.iter().map(|entry| entry.theme.name.as_str()).collect();
        bail!("there is no theme called \"{}\". There are: {}", clean_text(name), names.join(", "));
    };
    let mut settings = Settings::load();
    settings.theme = entry.id.clone();
    settings.save().context("cannot save your choice")?;
    println!("{} it is. The player shows it when it opens the next time.", entry.theme.name);
    Ok(())
}

/// Starts a new theme as a copy of the first one.
pub fn create(name: &str, author: Option<&str>) -> Result<()> {
    let name = clean_text(name);
    let id = id_of(&name);
    ensure!(!id.is_empty(), "the name needs a letter or a number");
    let text = draft(&name, &clean_text(author.unwrap_or(NOBODY)));
    Theme::read(&text).map_err(|error| anyhow::anyhow!("{}", error.message()))?;
    paths::create_home()?;
    let folder = paths::themes()?;
    fs::create_dir_all(&folder)?;
    let path = folder.join(format!("{id}.toml"));
    let shown = shorten(&path, &paths::user()?);
    let mut file = File::create_new(&path).map_err(|error| match error.kind() {
        ErrorKind::AlreadyExists => anyhow::anyhow!("{shown} exists already"),
        _ => error.into(),
    })?;
    file.write_all(text.as_bytes())?;
    println!("Your theme is in {shown}");
    println!("\n1. Choose it: press t in the player, or run `ytm theme {id}`.");
    println!("2. Change its colours in any editor. The player shows them as soon as you save.");
    println!("3. See whether everything is easy to read: `ytm themes check {id}`.");
    println!("4. Share it with everyone: {}/tree/main/themes", web::PROJECT);
    Ok(())
}

/// Says what is wrong with a theme. It can be a file, or the name of one of the user's.
pub fn check(name: &str) -> Result<()> {
    let own = paths::themes()?.join(format!("{}.toml", id_of(name)));
    let path = if Path::new(name).is_file() { Path::new(name) } else { &own };
    let text = match fs::read_to_string(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => bail!("there is no theme file called \"{name}\""),
        text => text?,
    };
    let theme = Theme::read(&text).map_err(|error| anyhow::anyhow!("{}", describe(&error, &text)))?;
    let mut problems = theme.problems();
    let file = format!("{}.toml", id_of(&theme.name));
    if path.file_name().is_none_or(|name| *name != *file) {
        problems.push(format!("the file has to be called {file}, like the theme"));
    }
    if theme.author.is_empty() || theme.author == NOBODY {
        problems.push("the author has no name yet. Any name that everyone may see will do".into());
    }
    for problem in &problems {
        println!("  {problem}");
    }
    ensure!(problems.is_empty(), "{} is not ready yet", theme.name);
    println!("{} is in order. Share it with everyone: {}/tree/main/themes", theme.name, web::PROJECT);
    Ok(())
}
