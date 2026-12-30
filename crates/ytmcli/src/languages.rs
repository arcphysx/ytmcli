//! The commands about languages.

use crate::{
    language::{self, Language, Languages, draft, find, is_code, of_computer, say},
    settings::Settings,
    shelf::{Entry, Kind},
    shell::shorten,
    themes::report_broken,
    ui::pad,
    web,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use std::{
    fs::{self, File},
    io::{ErrorKind, Write},
    path::Path,
};
use unicode_width::UnicodeWidthStr;
use ytmcli_protocol::{clean_text, paths};

/// Goes back to the language of the computer.
const AUTOMATIC: &str = "auto";
/// How many untranslated texts a check names. With more, it is clear what to do.
const NAMED: usize = 40;
/// A list says how much of a language is translated if it is less than this, in percent.
const NEARLY_ALL: usize = 98;

fn no_language(file: String, problem: &str) -> String {
    say::news::no_language(file, problem)
}

/// Where everybody can add a language.
fn address() -> String {
    format!("{}/tree/main/languages", web::PROJECT)
}

/// Prints all languages.
pub fn list() -> Result<()> {
    let languages = Languages::load();
    let current = current(&languages);
    let columns = |text: fn(&Language) -> &str| {
        languages.entries.iter().map(|entry| text(&entry.item).width()).max().unwrap_or_default()
    };
    let (ids, names, english) =
        (columns(|language| &language.id), columns(|language| &language.name), columns(|language| &language.english));
    for Entry { id, item, file } in &languages.entries {
        let mark = if *id == current { '►' } else { ' ' };
        let mut line = format!("{mark} {}  {}  {}", pad(id, ids), pad(&item.name, names), pad(&item.english, english));
        if item.share() < NEARLY_ALL {
            line += &format!("  {}", say::own::translated(item.share()));
        }
        if item.translators.is_empty() {
            line += &format!("  {}", say::lists::unchecked());
        }
        if file.is_some() {
            line += &format!("  ({})", say::lists::yours());
        }
        println!("{}", line.trim_end());
    }
    println!("\n{}\n{}", say::own::languages_help(), say::own::languages_help_new());
    report_broken(&languages, no_language)
}

/// The code of the language in use.
fn current(languages: &Languages) -> String {
    let chosen = Settings::load().language;
    if languages.entries.iter().any(|entry| entry.id == chosen) {
        return chosen;
    }
    of_computer(&languages.entries.iter().map(|entry| entry.id.clone()).collect::<Vec<_>>())
}

/// Chooses a language.
pub fn choose(name: &str) -> Result<()> {
    let languages = Languages::load();
    let id = match find(&languages, name) {
        Some(entry) => entry.id.clone(),
        None if name.trim().eq_ignore_ascii_case(AUTOMATIC) => String::new(),
        None => {
            report_broken(&languages, no_language)?;
            let names: Vec<_> =
                languages.entries.iter().map(|entry| format!("{} ({})", entry.item.name, entry.id)).collect();
            bail!(say::errors::no_language(clean_text(name), names.join(", ")));
        }
    };
    let mut settings = Settings::load();
    settings.language = id;
    settings.save().context(say::errors::choice_not_saved())?;
    let language = languages.find(&current(&languages));
    language::speak(&language);
    println!("{}", say::own::language_kept(&language.name));
    Ok(())
}

/// Starts a translation, or a better one of a language that ytmcli has.
pub fn create(code: &str) -> Result<()> {
    ensure!(is_code(code), say::errors::no_code(clean_text(code)));
    let folder = paths::languages()?;
    paths::create_home()?;
    fs::create_dir_all(&folder)?;
    let path = folder.join(format!("{code}.toml"));
    let shown = shorten(&path, &paths::user()?);
    let mut file = File::create_new(&path).map_err(|error| match error.kind() {
        ErrorKind::AlreadyExists => anyhow!(say::errors::exists(&shown)),
        _ => error.into(),
    })?;
    file.write_all(draft(code).as_bytes())?;
    println!("{}", say::own::language_file(shown));
    println!("{}", say::own::language_steps(code, address()));
    Ok(())
}

/// Says what is wrong with a translation. It can be a file, or the code of one of the user's.
pub fn check(name: &str) -> Result<()> {
    let own = paths::languages()?.join(format!("{name}.toml"));
    let path = match Path::new(name).is_file() {
        true => Path::new(name),
        false if is_code(name) => &own,
        false => bail!(say::errors::no_language_file(clean_text(name))),
    };
    let text = match fs::read_to_string(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => bail!(say::errors::no_language_file(clean_text(name))),
        text => text?,
    };
    let id = path.file_stem().unwrap_or_default().to_string_lossy();
    let language = Language::read_file(&id, &text).map_err(|error| anyhow!(error))?;
    let mut problems = language.problems.clone();
    if !is_code(&id) {
        problems.push(say::language::file_name().into());
    }
    if language.translators.is_empty() {
        problems.push(say::language::nobody().into());
    }
    for problem in &problems {
        println!("  {problem}");
    }
    if !language.untranslated.is_empty() {
        let more = if language.untranslated.len() > NAMED { ", …" } else { "" };
        let names: Vec<_> = language.untranslated.iter().take(NAMED).copied().collect();
        println!("  {}", say::own::still_english(names.join(", ") + more));
        println!("  {}", say::own::translated(language.share()));
    }
    ensure!(problems.is_empty(), say::errors::not_ready(language.name));
    println!("{}", say::own::language_in_order(language.name, address()));
    Ok(())
}
