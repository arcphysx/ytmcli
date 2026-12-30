//! Small files that everybody can add to ytmcli: themes and languages. Some come with
//! the program, and people can put their own into a folder.

use std::{
    fs, io,
    path::{Path, PathBuf},
    rc::Rc,
    time::SystemTime,
};
use ytmcli_protocol::clean_text;

/// What such a file can be.
pub trait Kind: Sized {
    /// What comes with this program: the name of each file, and what is in it.
    const BUILT_IN: &'static [(&'static str, &'static str)];
    /// The name of the one at the top.
    const FIRST: &'static str;
    /// Where the user's own ones are.
    fn folder() -> io::Result<PathBuf>;
    /// Reads a file with this name, or says what is wrong with it.
    fn read_file(id: &str, text: &str) -> Result<Self, String>;
}

pub struct Entry<T> {
    /// The name of its file, without the ending.
    pub id: String,
    pub item: Rc<T>,
    /// `None` if it came with this program.
    pub file: Option<PathBuf>,
}

/// Everything of one kind that the user can choose.
pub struct Shelf<T> {
    pub entries: Vec<Entry<T>>,
    /// The user's files that can't be read, and what is wrong with them.
    pub broken: Vec<(PathBuf, String)>,
    /// Where the user's are, and what was there.
    folder: Option<PathBuf>,
    stamp: Stamp,
}

type Stamp = Vec<(PathBuf, Option<SystemTime>)>;

impl<T: Kind> Shelf<T> {
    /// The ones that come with this program.
    pub fn built_in() -> Self {
        Self::read(None, |_| true)
    }

    /// Those and the user's own, which come right after the first one.
    pub fn load() -> Self {
        Self::read(T::folder().ok(), |_| true)
    }

    pub fn load_from(folder: PathBuf) -> Self {
        Self::read(Some(folder), |_| true)
    }

    /// Only this one and the one at the top, to save memory. [`Self::reload`] reads the others.
    pub fn load_only(id: &str) -> Self {
        Self::read(T::folder().ok(), |known| known == id || known == T::FIRST)
    }

    fn read(folder: Option<PathBuf>, is_wanted: impl Fn(&str) -> bool) -> Self {
        let entry = |(id, text): &(&str, &str)| {
            let item = T::read_file(id, text).expect("a test reads all of them");
            Entry { id: (*id).into(), item: Rc::new(item), file: None }
        };
        let mut entries: Vec<_> = T::BUILT_IN.iter().filter(|(id, _)| is_wanted(id)).map(entry).collect();
        entries.sort_by_key(|entry| entry.id != T::FIRST);
        let stamp = folder.as_deref().map(stamp).unwrap_or_default();
        let mut broken = Vec::new();
        for (file, _) in stamp.iter().rev() {
            let id = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            if !is_wanted(&id) {
                continue;
            }
            let text = fs::read_to_string(file).map_err(|error| error.to_string());
            match text.and_then(|text| T::read_file(&id, &text)) {
                Ok(item) => {
                    let place = entries.iter().position(|entry| entry.id == id);
                    let entry = Entry { id, item: Rc::new(item), file: Some(file.clone()) };
                    match place {
                        Some(place) => entries[place] = entry,
                        None => entries.insert(1, entry),
                    }
                }
                Err(problem) => broken.push((file.clone(), problem)),
            }
        }
        Self { entries, broken, folder, stamp }
    }

    pub fn ids(&self) -> Vec<String> {
        self.entries.iter().map(|entry| entry.id.clone()).collect()
    }

    /// The place of an entry, or that of the first one if it is gone.
    pub fn position(&self, id: &str) -> usize {
        self.entries.iter().position(|entry| entry.id == id).unwrap_or_default()
    }

    pub fn find(&self, id: &str) -> Rc<T> {
        self.entries[self.position(id)].item.clone()
    }

    /// Whether this one is there, or still the one at the top.
    pub fn has(&self, id: &str) -> bool {
        self.position(id) > 0 || id.is_empty() || id == T::FIRST
    }

    /// Whether the user made this one. It may change while they look at it, even if
    /// there is a mistake in it right now.
    pub fn is_own(&self, id: &str) -> bool {
        let is_broken = |(file, _): &(PathBuf, String)| file.file_stem().is_some_and(|name| name == id);
        self.entries[self.position(id)].file.is_some() || self.broken.iter().any(is_broken)
    }

    /// Whether the user has changed something in the folder since.
    pub fn is_outdated(&self) -> bool {
        self.folder.as_ref().is_some_and(|folder| stamp(folder) != self.stamp)
    }

    /// Reads the folder again.
    pub fn reload(&mut self) {
        *self = self.folder.take().map_or_else(Self::built_in, Self::load_from);
    }

    /// The first file with a mistake in it, and what that is.
    pub fn first_problem(&self) -> Option<(String, &str)> {
        let (file, problem) = self.broken.first()?;
        Some((file.file_name().unwrap_or_default().to_string_lossy().into_owned(), problem))
    }
}

/// The user's files, and when each has changed.
fn stamp(folder: &Path) -> Stamp {
    let files = fs::read_dir(folder).into_iter().flatten().flatten().map(|file| file.path());
    let ours = files.filter(|file| file.extension().is_some_and(|kind| kind == "toml"));
    let mut stamp: Stamp = ours
        .map(|file| {
            let changed = fs::metadata(&file).and_then(|data| data.modified()).ok();
            (file, changed)
        })
        .collect();
    stamp.sort();
    stamp
}

/// What is wrong with a file and where, in one line.
pub fn describe(error: &toml::de::Error, text: &str) -> String {
    let problem = clean_text(error.message());
    match error.span() {
        Some(span) => {
            let line = text[..span.start.min(text.len())].matches('\n').count() + 1;
            crate::language::say::theme::line(line, problem)
        }
        None => problem,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::Languages;

    #[test]
    fn the_others_are_read_when_somebody_asks_for_them() {
        let folder = std::env::temp_dir().join(format!("ytmcli-shelf-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        for id in ["fr", "nl", "de"] {
            fs::write(folder.join(format!("{id}.toml")), format!("name = \"My {id}\"")).unwrap();
        }
        for (id, name) in [("fr", "My fr"), ("nl", "My nl"), ("es", "Español")] {
            let mut shelf = Languages::read(Some(folder.clone()), |known| known == id || known == "en");
            assert_eq!(shelf.ids(), ["en", id]);
            assert_eq!(shelf.find(id).name, name);
            assert!(!shelf.is_outdated());
            shelf.reload();
            assert_eq!(shelf.entries.len(), Languages::built_in().entries.len() + 2);
            assert_eq!(shelf.find(id).name, name);
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
