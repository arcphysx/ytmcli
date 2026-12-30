//! What ytmcli says, in the language of the user. Every language is a file: the ones in
//! the `languages` folder of the project are part of this program, and people can put
//! their own into [`paths::languages`]. Whatever a file lacks is said in English.
//!
//! The build makes a function of every text in `en.toml`: `say::news::signed_out()`.

use crate::shelf::{Entry, Kind, Shelf, describe};
use std::{cell::OnceCell, env, fmt::Display, fmt::Write, fs, io, path::PathBuf};
use toml::{Table, Value};
use unicode_width::UnicodeWidthStr;
use ytmcli_protocol::{clean_text, paths};

include!(concat!(env!("OUT_DIR"), "/texts.rs"));

/// What comes with this program: the code of each language, and what is in its file.
const BUILT_IN: &[(&str, &str)] = &include!(concat!(env!("OUT_DIR"), "/languages.rs"));
const FIRST: &str = "en";
/// What a file has besides the texts.
const ABOUT: [&str; 3] = ["name", "english", "translators"];
/// How the names of texts begin that come from the engine.
const ENGINE: &str = "engine.";
/// Places that can't grow, and how many columns they have.
const LIMITS: [(&str, usize); 9] = [
    ("commands.yes_or_no", 12),
    ("deck.insert", 26),
    ("deck.on_air", 6),
    ("deck.on_pause", 6),
    ("deck.no_record", 6),
    ("deck.leaving", 6),
    ("deck.coming", 6),
    ("deck.shuffle_short", 6),
    ("deck.repeat_short", 6),
];

/// One text for each of the [`NAMES`].
type Texts = &'static [&'static str];

pub type Languages = Shelf<Language>;

pub struct Language {
    /// Its code, which is also the name of its file: `de`, or `pt-BR`.
    pub id: String,
    /// What the people who speak it call it.
    pub name: String,
    pub english: String,
    pub translators: Vec<String>,
    texts: Vec<String>,
    /// The same for the rest of the program's life, once somebody uses the language.
    used: OnceCell<Texts>,
    /// The names of the texts that are the same as in English, or not there.
    pub untranslated: Vec<&'static str>,
    pub problems: Vec<String>,
}

// ---- The one in use ----

#[cfg(not(test))]
mod current {
    use super::{ENGLISH, Texts};
    use std::sync::{PoisonError, RwLock};

    static CURRENT: RwLock<Texts> = RwLock::new(&ENGLISH);

    pub fn get() -> Texts {
        *CURRENT.read().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set(texts: Texts) {
        *CURRENT.write().unwrap_or_else(PoisonError::into_inner) = texts;
    }
}

/// Tests run side by side, so each one has a language of its own.
#[cfg(test)]
mod current {
    use super::{ENGLISH, Texts};
    use std::cell::Cell;

    thread_local! {
        static CURRENT: Cell<Texts> = const { Cell::new(&ENGLISH) };
    }

    pub fn get() -> Texts {
        CURRENT.get()
    }

    pub fn set(texts: Texts) {
        CURRENT.set(texts);
    }
}

/// The text with this number. The functions in [`say`] know the numbers.
fn text(at: usize) -> &'static str {
    current::get()[at]
}

/// The same with values in the place of the words in braces.
fn filled(at: usize, values: &[(&str, &dyn Display)]) -> String {
    fill(text(at), values)
}

fn fill(text: &str, values: &[(&str, &dyn Display)]) -> String {
    let (mut filled, mut rest) = (String::new(), text);
    while let Some((before, name, after)) = split(rest) {
        filled.push_str(before);
        if let Some((_, value)) = values.iter().find(|(known, _)| *known == name) {
            write!(filled, "{value}").expect("a string takes everything");
        }
        rest = after;
    }
    filled + rest
}

/// Splits a text at its first word in braces.
fn split(text: &str) -> Option<(&str, &str, &str)> {
    let (before, rest) = text.split_once('{')?;
    let (name, after) = rest.split_once('}')?;
    Some((before, name, after))
}

/// Translates what the engine says, which is always in English.
pub fn from_engine(reason: &str) -> String {
    let reason = clean_text(reason);
    if std::ptr::eq(current::get(), ENGLISH.as_slice()) {
        return reason;
    }
    let known = (0..NAMES.len()).filter(|at| NAMES[*at].starts_with(ENGINE));
    let translate = |at: usize| match split(ENGLISH[at]) {
        None => (reason == ENGLISH[at]).then(|| text(at).to_owned()),
        Some((before, name, after)) => {
            let value = reason.strip_prefix(before)?.strip_suffix(after)?;
            Some(fill(text(at), &[(name, &value)]))
        }
    };
    known.into_iter().find_map(translate).unwrap_or(reason)
}

/// Uses this language from now on.
pub fn speak(language: &Language) {
    current::set(language.used.get_or_init(|| {
        let texts: Vec<&str> = language.texts.iter().map(|text| &*text.clone().leak()).collect();
        texts.leak()
    }));
}

/// Uses the language that the user has chosen, or that of the computer.
pub fn start(chosen: &str) {
    if let Some(language) = open(&code(chosen, &known())) {
        speak(&language);
    }
}

/// The code of the language to use: the chosen one, or else that of the computer.
pub fn code(chosen: &str, known: &[String]) -> String {
    let is_known = known.iter().any(|id| id == chosen);
    if is_known { chosen.to_owned() } else { of_computer(known) }
}

impl Languages {
    /// The language to use, without most of the others.
    pub fn in_use(chosen: &str) -> Self {
        Self::load_only(&code(chosen, &known()))
    }
}

/// Reads one language, without looking at the others.
fn open(id: &str) -> Option<Language> {
    let own = paths::languages().and_then(|folder| fs::read_to_string(folder.join(format!("{id}.toml"))));
    let own = own.ok().and_then(|text| Language::read_file(id, &text).ok());
    own.or_else(|| {
        let (_, text) = BUILT_IN.iter().find(|(known, _)| *known == id)?;
        Language::read_file(id, text).ok()
    })
}

/// The codes of all languages that ytmcli has here.
fn known() -> Vec<String> {
    let own = paths::languages().and_then(fs::read_dir).into_iter().flatten().flatten();
    let own = own.filter_map(|file| Some(file.file_name().to_str()?.strip_suffix(".toml")?.to_owned()));
    BUILT_IN.iter().map(|(id, _)| (*id).to_owned()).chain(own).collect()
}

// ---- The one of the computer ----

/// The code of the language that this computer speaks. English, if ytmcli has it not.
pub fn of_computer(known: &[String]) -> String {
    if cfg!(test) {
        // Every developer sees the same.
        return FIRST.into();
    }
    let set = |name| env::var(name).ok().filter(|value| !value.is_empty());
    // What the terminal says comes first, because it is easier to change.
    let wanted = match ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(set) {
        Some(locale) => match set("LANGUAGE").filter(|_| !is_plain(&locale)) {
            Some(languages) => languages.split(':').map(str::to_owned).chain([locale]).collect(),
            None => vec![locale],
        },
        None => sys_locale::get_locales().collect(),
    };
    choose(&wanted, known).unwrap_or(FIRST).to_owned()
}

/// The first wanted language that is there.
fn choose<'a>(wanted: &[String], known: &'a [String]) -> Option<&'a str> {
    wanted.iter().find_map(|locale| {
        if is_plain(locale) {
            return Some(FIRST);
        }
        let code = locale.split(['.', '@']).next().unwrap_or_default().replace('_', "-").to_lowercase();
        let same = known.iter().find(|id| id.to_lowercase() == code);
        same.or_else(|| known.iter().find(|id| family(&id.to_lowercase()) == family(&code))).map(String::as_str)
    })
}

/// Whether a locale asks for no language at all, as scripts do.
fn is_plain(locale: &str) -> bool {
    ["C", "POSIX"].contains(&locale.split('.').next().unwrap_or_default())
}

/// The language without its country. Whoever reads one kind of Chinese characters may
/// not read the other.
fn family(code: &str) -> (&str, bool) {
    let language = code.split('-').next().unwrap_or_default();
    let is_traditional = language == "zh" && ["hant", "tw", "hk", "mo"].iter().any(|part| code[2..].contains(part));
    (language, is_traditional)
}

// ---- Files ----

impl Kind for Language {
    const BUILT_IN: &'static [(&'static str, &'static str)] = BUILT_IN;
    const FIRST: &'static str = FIRST;

    fn folder() -> io::Result<PathBuf> {
        paths::languages()
    }

    fn read_file(id: &str, text: &str) -> Result<Self, String> {
        let file: Table = text.parse().map_err(|error| describe(&error, text))?;
        let string = |name| file.get(name).and_then(Value::as_str).map(clean_text).unwrap_or_default();
        let (name, english) = (string("name"), string("english"));
        if name.is_empty() {
            return Err(say::language::no_name().into());
        }
        let translators = file.get("translators").and_then(Value::as_array).into_iter().flatten();
        let translators = translators.filter_map(Value::as_str).map(clean_text).filter(|name| !name.is_empty());
        let mut language = Self {
            id: id.into(),
            name,
            english,
            translators: translators.collect(),
            texts: ENGLISH.iter().map(|text| (*text).to_owned()).collect(),
            used: OnceCell::new(),
            untranslated: Vec::new(),
            problems: Vec::new(),
        };
        for (part, texts) in file.iter().filter(|(part, _)| !ABOUT.contains(&part.as_str())) {
            match texts {
                Value::Table(texts) => texts.iter().for_each(|(name, text)| {
                    language.take(&format!("{part}.{name}"), text);
                }),
                _ => language.problems.push(say::language::unknown(clean_text(part))),
            }
        }
        let texts = language.texts.iter().zip(ENGLISH).zip(NAMES);
        let same = texts.filter(|((text, english), _)| text == english).map(|(_, name)| name);
        language.untranslated = if id == FIRST { Vec::new() } else { same.collect() };
        Ok(language)
    }
}

impl Language {
    /// Uses a text from the file, unless something is wrong with it.
    fn take(&mut self, name: &str, value: &Value) {
        let shown = clean_text(name);
        let Ok(at) = NAMES.binary_search(&name) else {
            return self.problems.push(say::language::unknown(shown));
        };
        let Value::String(text) = value else {
            return self.problems.push(say::language::no_text(shown));
        };
        if let Some(problem) = problem_of(&shown, text, ENGLISH[at]) {
            return self.problems.push(problem);
        }
        let limit = LIMITS.iter().find(|(limited, _)| *limited == name);
        if let Some((_, limit)) = limit.filter(|(_, limit)| text.width() > *limit) {
            self.problems.push(say::language::too_long(shown, text.width(), limit));
        }
        self.texts[at].clone_from(text);
    }

    /// How much of it is translated, in percent. A few words are the same in any language.
    pub fn share(&self) -> usize {
        const SAME_ANYWAY: usize = NAMES.len() / 20;
        let translated = NAMES.len() - self.untranslated.len();
        (translated * 100 / (NAMES.len() - SAME_ANYWAY)).min(100)
    }
}

/// What makes a text unusable.
fn problem_of(name: &str, text: &str, english: &str) -> Option<String> {
    let is_visible = |line: &str| clean_text(line) == line.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.trim().is_empty() || !text.split('\n').all(is_visible) {
        return Some(say::language::unprintable(name));
    }
    if text.contains('\n') && !english.contains('\n') {
        return Some(say::language::one_line(name));
    }
    let (needed, found) = (placeholders(english), placeholders(text));
    let shown = |placeholder: &&str| format!("{{{}}}", clean_text(placeholder));
    if let Some(placeholder) = found.iter().find(|placeholder| !needed.contains(placeholder)) {
        return Some(say::language::invents(name, shown(placeholder)));
    }
    let lacks = needed.iter().find(|placeholder| !found.contains(placeholder));
    lacks.map(|placeholder| say::language::lacks(name, shown(placeholder)))
}

/// All words in braces. An open brace without its other half is one too.
fn placeholders(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some((before, name, after)) = split(rest) {
        found.extend(before.contains('}').then_some("}"));
        found.push(name);
        rest = after;
    }
    found.extend(rest.contains(['{', '}']).then_some("{"));
    found
}

/// Whether this can be the code of a language: `de`, `pt-BR` or `zh-Hant`.
pub fn is_code(code: &str) -> bool {
    let mut parts = code.split('-');
    let is_language = parts
        .next()
        .is_some_and(|part| (2..=3).contains(&part.len()) && part.chars().all(|letter| letter.is_ascii_lowercase()));
    is_language && parts.all(|part| (2..=8).contains(&part.len()) && part.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// The file to start a translation with: the one that ytmcli has, or the English one.
pub fn draft(id: &str) -> String {
    let find = |wanted: &str| BUILT_IN.iter().find(|(id, _)| *id == wanted).map(|(_, text)| *text);
    match find(id) {
        Some(text) => text.into(),
        None => {
            let english = find(FIRST).expect("English is built in");
            english.replacen("name = \"English\"", &format!("name = {id:?}"), 1).replacen(
                "translators = [\"Arcphysx\"]",
                "translators = []",
                1,
            )
        }
    }
}

/// The language that somebody means: its code, its own name or the English one.
pub fn find<'a>(languages: &'a Languages, name: &str) -> Option<&'a Entry<Language>> {
    let wanted = name.trim().to_lowercase().replace('_', "-");
    let is_it = |entry: &&Entry<Language>| {
        let Language { name, english, .. } = &*entry.item;
        [&entry.id, name, english].iter().any(|known| known.to_lowercase() == wanted)
    };
    languages.entries.iter().find(is_it)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const SMALL: &str = "name = \"Test\"\n[tabs]\nsearch = \"FIND\"\n[news]\nadded = \"{playlist}: {song}\"\n";

    /// The text with this name in the language in use, or all of a part: `help.`
    pub fn named(name: &str) -> impl Iterator<Item = &'static str> {
        let is_part = name.ends_with('.');
        let is_it = move |at: &usize| NAMES[*at] == name || (is_part && NAMES[*at].starts_with(name));
        (0..NAMES.len()).filter(is_it).map(text)
    }

    fn read(text: &str) -> Language {
        Language::read_file("xx", text).unwrap()
    }

    #[test]
    fn texts_are_found_by_their_names() {
        assert!(NAMES.is_sorted());
        assert_eq!((say::tabs::search(), say::deck::loading()), ("SEARCH", "Loading…"));
        assert_eq!(say::news::added("One", "Two"), "\"One\" is in Two now.");
        // A value is no text: whatever a song is called, nothing happens to it.
        assert_eq!(say::news::added("{playlist}", "{"), "\"{playlist}\" is in { now.");
        for (name, _) in LIMITS {
            assert!(NAMES.contains(&name), "{name}");
        }
    }

    /// This is what checks a language that someone wants to add or correct.
    #[test]
    fn every_language_that_comes_with_ytmcli_is_in_order() {
        let (mut names, mut problems) = (BTreeSet::new(), Vec::new());
        for (id, text) in BUILT_IN {
            let language = Language::read_file(id, text).unwrap_or_else(|error| panic!("languages/{id}.toml: {error}"));
            assert!(is_code(id), "languages/{id}.toml needs the code of its language as its name");
            assert!(names.insert(language.name.clone()), "there are two languages called {}", language.name);
            assert!(!language.english.is_empty(), "languages/{id}.toml: what is it called in English?");
            problems.extend(language.problems.iter().map(|problem| format!("languages/{id}.toml: {problem}")));
        }
        assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
        assert_eq!(Languages::built_in().entries[0].id, FIRST);
    }

    #[test]
    fn what_a_language_lacks_is_said_in_english() {
        let language = read(SMALL);
        assert!(language.problems.is_empty() && language.untranslated.len() == NAMES.len() - 2);
        let half = Language { untranslated: NAMES[NAMES.len() / 2..].to_vec(), ..read(SMALL) };
        assert_eq!([language.share(), half.share(), read(&draft("en")).share()], [0, 52, 0]);
        speak(&language);
        assert_eq!((say::tabs::search(), say::tabs::queue()), ("FIND", "QUEUE"));
        assert_eq!(say::news::added("One", "Two"), "Two: One");
        speak(&read(&draft("en")));
        assert_eq!(say::tabs::search(), "SEARCH");
    }

    #[test]
    fn mistakes_are_explained_and_not_used() {
        let problem = |from: &str, to: &str| {
            let language = read(&SMALL.replacen(from, to, 1));
            speak(&language);
            let texts = (say::tabs::search(), say::news::added("One", "Two"));
            speak(&read(&draft("en")));
            (language.problems.join("\n"), texts.0, texts.1)
        };
        let english = "\"One\" is in Two now.";
        assert_eq!(problem("{song}", ""), ("news.added: {song} is missing".into(), "FIND", english.into()));
        assert_eq!(problem("{song}", "{songs}").0, "news.added: {songs} has no meaning here");
        assert_eq!(problem("{song}", "{song} {").0, "news.added: {{} has no meaning here");
        assert_eq!(problem("search", "serach").0, "tabs.serach: ytmcli has no such text");
        assert_eq!(problem("\"FIND\"", "5").0, "tabs.search: this has to be a text in quotes");
        assert_eq!(problem("FIND", "A\\nB").0, "tabs.search: this has to be one line");
        // Nobody can hide a command for the terminal in a translation.
        let odd = "tabs.search: there is a character in it that can't be shown";
        assert_eq!(problem("FIND", "\\u001b[2J"), (odd.into(), "SEARCH", "Two: One".into()));
        assert_eq!([problem("FIND", "\\u202e").0, problem("FIND", " ").0], [odd, odd]);
        let long = read("name = \"x\"\n[deck]\non_air = \"播放中了\"");
        assert_eq!(long.problems, ["deck.on_air: this has 8 columns, and 6 fit"]);
        let error = |text| Language::read_file("xx", text).err().unwrap();
        assert_eq!(error("english = \"x\""), "the language needs a name");
        assert!(error("name = \"x\"\n[tabs]\nsearch = x").starts_with("line 3: "));
    }

    #[test]
    fn the_computer_says_which_language_it_speaks() {
        let known = ["en", "es", "pt-BR", "zh-CN", "zh-TW"].map(String::from);
        let chosen = |wanted: &[&str]| {
            let wanted: Vec<_> = wanted.iter().map(|&code| code.to_owned()).collect();
            choose(&wanted, &known).map(str::to_owned)
        };
        for (wanted, expected) in [
            ("es_MX.UTF-8", "es"),
            ("es-419", "es"),
            ("pt_BR.UTF-8", "pt-BR"),
            ("pt-PT", "pt-BR"),
            ("en_ID@euro", "en"),
            ("zh-Hans-SG", "zh-CN"),
            ("zh", "zh-CN"),
            ("zh-Hant-HK", "zh-TW"),
            ("C", "en"),
            ("C.UTF-8", "en"),
            ("POSIX", "en"),
        ] {
            assert_eq!(chosen(&[wanted]).as_deref(), Some(expected), "{wanted}");
        }
        assert_eq!(chosen(&["de-DE", "es-ES", "en-US"]).as_deref(), Some("es"));
        assert_eq!((chosen(&["de-DE", ""]), chosen(&[])), (None, None));
        // Whoever reads traditional characters gets another language of theirs.
        assert_eq!(choose(&["zh-TW".into()], &known[..4]), None);
    }

    #[test]
    fn languages_have_codes_and_names() {
        assert!(["de", "pt-BR", "zh-Hant", "fil", "es-419"].iter().all(|code| is_code(code)));
        assert!(!["", "german", "../de", "DE", "de-", "de/x", "d", "de_DE"].iter().any(|code| is_code(code)));
        let languages = Languages::built_in();
        let found = |name| find(&languages, name).map(|entry| entry.id.as_str());
        assert_eq!([found("en"), found("ENGLISH"), found("xx")], [Some("en"), Some("en"), None]);
    }

    /// The engine only speaks English, so both sides have to use the same words.
    #[test]
    fn the_engine_says_what_is_in_the_file() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../engine/src");
        let mut code = String::new();
        for folder in [folder.to_owned(), format!("{folder}/youtube")] {
            let files = fs::read_dir(folder).unwrap().map(|file| file.unwrap().path()).filter(|file| file.is_file());
            files.for_each(|file| code += &fs::read_to_string(file).unwrap());
        }
        for (name, english) in NAMES.iter().zip(ENGLISH).filter(|(name, _)| name.starts_with(ENGINE)) {
            let (before, after) = split(english).map_or((english, ""), |(before, _, after)| (before, after));
            let is_there = code.lines().any(|line| {
                let rest = line.split_once(before).map(|(_, rest)| rest);
                rest.is_some_and(|rest| rest.contains(&format!("{after}\"")))
            });
            assert!(is_there, "{name}: no line in crates/engine says this");
        }
    }

    #[test]
    fn what_the_engine_says_is_translated() {
        let file = "name = \"x\"\n[engine]\nlast_song = \"DAS LETZTE\"\nrefused = \"NEIN ({code})\"\nnot_done_because = \"{reason}: NEIN\"";
        assert_eq!(from_engine("no songs\u{1b} found"), "no songs found");
        speak(&read(file));
        assert_eq!(from_engine("this is the last song in the queue"), "DAS LETZTE");
        assert_eq!(from_engine("YouTube Music refused this (error 403)"), "NEIN (403)");
        assert_eq!(from_engine("YouTube Music did not do this: Full"), "Full: NEIN");
        assert_eq!(from_engine("something else"), "something else");
    }
}
