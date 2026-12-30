//! Puts every file from the `themes` and `languages` folders into the program, so that
//! a new one only needs a new file. Every English text also becomes a function, so
//! that the compiler finds a wrong name, a forgotten value and a text that nobody uses.

use std::{collections::BTreeMap, env, fmt::Write, fs, path::Path};
use toml::{Table, Value};

const THEMES: &str = "../../themes";
const LANGUAGES: &str = "../../languages";
/// What the engine says. The program looks for these texts itself.
const NO_FUNCTIONS: &str = "engine";
/// Texts that only one kind of system needs.
const ONLY: [(&str, &str); 1] = [("errors.close_windows", "windows")];

fn main() {
    let folder = env::var_os("OUT_DIR").expect("Cargo names a folder");
    for (folder_of_files, list) in [(THEMES, "themes.rs"), (LANGUAGES, "languages.rs")] {
        println!("cargo::rerun-if-changed={folder_of_files}");
        fs::write(Path::new(&folder).join(list), files(folder_of_files)).expect("the folder can be written to");
    }
    let english = fs::read_to_string(Path::new(LANGUAGES).join("en.toml")).expect("the English texts are there");
    let english = english.parse().unwrap_or_else(|error| panic!("languages/en.toml: {error}"));
    fs::write(Path::new(&folder).join("texts.rs"), texts(&english)).expect("the folder can be written to");
}

/// A list of all TOML files in a folder: their names, and what is in them.
fn files(folder: &str) -> String {
    let files = fs::read_dir(folder).expect("the folder is there").map(|file| file.expect("a readable folder").path());
    let mut files: Vec<_> = files.filter(|file| file.extension().is_some_and(|kind| kind == "toml")).collect();
    files.sort();
    let mut list = String::from("[\n");
    for file in files {
        let id = file.file_stem().expect("a file with a name").to_string_lossy();
        let text = fs::read_to_string(&file).expect("a readable file");
        writeln!(list, "({id:?}, {text:?}),").expect("a string takes everything");
    }
    list.push(']');
    list
}

/// The names of all texts, the English ones, and a module with functions for each part.
fn texts(english: &Table) -> String {
    let parts: BTreeMap<&String, &Table> =
        english.iter().filter_map(|(part, texts)| Some((part, texts.as_table()?))).collect();
    let (mut names, mut english, mut modules) = (String::new(), String::new(), String::new());
    let mut at = 0;
    for (part, texts) in parts {
        let mut functions = String::new();
        for (name, text) in texts {
            let Value::String(text) = text else { panic!("languages/en.toml: {part}.{name} is no text") };
            write!(names, "{:?}, ", format!("{part}.{name}")).expect("a string takes everything");
            write!(english, "{text:?}, ").expect("a string takes everything");
            let only = ONLY.iter().find(|(only, _)| *only == format!("{part}.{name}"));
            functions += &only.map(|(_, system)| format!("#[cfg({system})]\n")).unwrap_or_default();
            functions += &function(name, at, &placeholders(text));
            at += 1;
        }
        if part != NO_FUNCTIONS {
            writeln!(modules, "pub mod {part} {{\n{functions}}}").expect("a string takes everything");
        }
    }
    format!(
        "pub const NAMES: [&str; {at}] = [{names}];\npub static ENGLISH: [&str; {at}] = [{english}];\n\
        #[rustfmt::skip]\n#[allow(clippy::needless_pass_by_value)]\npub mod say {{\n{modules}}}\n"
    )
}

fn function(name: &str, at: usize, placeholders: &[&str]) -> String {
    if placeholders.is_empty() {
        return format!("pub fn {name}() -> &'static str {{ crate::language::text({at}) }}\n");
    }
    let (mut parameters, mut values) = (String::new(), String::new());
    for placeholder in placeholders {
        write!(parameters, "{placeholder}: impl std::fmt::Display, ").expect("a string takes everything");
        write!(values, "({placeholder:?}, &{placeholder}), ").expect("a string takes everything");
    }
    format!("pub fn {name}({parameters}) -> String {{ crate::language::filled({at}, &[{values}]) }}\n")
}

/// The words in braces, in the order in which they first appear.
fn placeholders(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    for part in text.split('{').skip(1) {
        let (name, _) =
            part.split_once('}').unwrap_or_else(|| panic!("languages/en.toml: a brace is open in {text:?}"));
        if !found.contains(&name) {
            found.push(name);
        }
    }
    found
}
