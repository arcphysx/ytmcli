//! Removes everything that ytmcli has ever put on this computer.

use crate::{browser, engine, keychain, path, shell, update::Installation, update::Version};
use anyhow::{Context, Result, ensure};
use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{IsTerminal, Write, stdin, stdout},
    path::{Path, PathBuf},
    process::Command,
};
use ytmcli_protocol::paths;

/// Lets the sign-in window use its sandbox on some Linux systems. `install.sh` offers it.
const SANDBOX_RULE: &str = "/etc/apparmor.d/ytmcli";

/// What macOS calls the engine and its sign-in window.
const APP: &str = "ytmcli.engine";

/// Something to remove, and what it is for.
struct Trace {
    place: Place,
    about: &'static str,
}

#[derive(Debug)]
enum Place {
    /// A folder that belongs to ytmcli alone.
    Folder(PathBuf),
    /// Files and folders with odd names.
    Leftovers(Vec<PathBuf>),
    /// The settings, the sign-in and the logs.
    Home(PathBuf),
    /// All installed versions.
    Versions(PathBuf),
    Link(PathBuf),
    /// A few lines in a file of the user's.
    Lines(PathBuf),
    /// The entry in PATH that leads to all installed versions, on Windows.
    SearchPath(PathBuf),
    Keychain([&'static str; 2]),
    /// Needs the administrator.
    SandboxRule,
}

pub fn uninstall(is_sure: bool) -> Result<()> {
    let user = paths::user()?;
    let own = env::current_exe()?.canonicalize()?;
    let versions = Installation::find().map_or_else(paths::versions, |found| Ok(found.folder))?;
    let traces = find(&user, &own, &versions)?;
    let is_installed = own.starts_with(&versions);
    let themes = paths::themes()?;
    if traces.is_empty() {
        println!("There is nothing to remove.");
    } else {
        println!("This removes ytmcli from this computer:\n");
        let names: Vec<_> = traces.iter().map(|trace| trace.place.name(&user)).collect();
        let width = names.iter().map(|name| name.chars().count()).max().unwrap_or_default();
        for (name, trace) in names.iter().zip(&traces) {
            println!("  {name:width$}  {}", trace.about);
        }
        println!("\nYour Google account, your playlists and your music stay as they are.");
        if !contents(&themes).is_empty() {
            println!("Your own themes stay in {}.", shell::shorten(&themes, &user));
        }
        if !is_sure && !confirm()? {
            println!("Nothing was removed.");
            return Ok(());
        }
        // Holds off an update that would put things back.
        let mut lock = if is_managed(&versions) { Some(File::create(versions.join(".lock"))?) } else { None };
        let is_quiet = lock.as_ref().is_none_or(|lock| lock.try_lock().is_ok());
        ensure!(is_quiet, "ytmcli is being updated right now. Try again when that is done");
        engine::stop().context("the player has to stop first")?;
        for trace in &traces {
            if matches!(trace.place, Place::Versions(_)) {
                // Windows keeps a folder as long as a file in it is open.
                drop(lock.take());
            }
            trace.place.remove().with_context(|| format!("cannot remove {}", trace.place.name(&user)))?;
        }
        println!("\nThe tape is out. ytmcli is gone, and thank you for listening!");
    }
    if !is_installed {
        let folder = own.parent().unwrap_or(&own);
        println!("\nThis copy was built from its source. It stays in {}.", shell::shorten(folder, &user));
    }
    Ok(())
}

fn confirm() -> Result<bool> {
    ensure!(stdin().is_terminal(), "nobody is here to confirm this. Add --yes to go ahead");
    print!("\nRemove all of this? [y/N] ");
    stdout().flush()?;
    let mut answer = String::new();
    stdin().read_line(&mut answer)?;
    Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
}

/// The program itself comes last, so that this can be repeated if it fails halfway.
fn find(user: &Path, own: &Path, versions: &Path) -> Result<Vec<Trace>> {
    let mut traces = Vec::new();
    let mut add = |place, about| traces.push(Trace { place, about });
    for entry in [paths::KEYCHAIN_ENTRY, browser::KEYCHAIN_ENTRY] {
        if keychain::has(entry) {
            add(Place::Keychain(entry), "protects your Google sign-in");
        }
    }
    let home = paths::home()?;
    // Nothing but own themes is what an earlier `ytm uninstall` has left.
    let is_done = contents(&home) == ["themes"] && !contents(&home.join("themes")).is_empty();
    if home.exists() && !is_done {
        add(Place::Home(home), "your settings and your Google sign-in");
    }
    let cache = paths::cache()?;
    if cache.exists() && !cache.starts_with(paths::home()?) {
        add(Place::Folder(cache), "things that can be downloaded again");
    }
    let leftovers = leftovers(user);
    if !leftovers.is_empty() {
        add(Place::Leftovers(leftovers), "left behind by the sign-in window");
    }
    for file in shell::changed_files(user) {
        add(Place::Lines(file), "the lines for the tab key");
    }
    if cfg!(target_os = "linux") && Path::new(SANDBOX_RULE).exists() {
        add(Place::SandboxRule, "for the sandbox of the sign-in window (asks for your password)");
    }
    if path::has(versions) {
        add(Place::SearchPath(versions.into()), "the entry that finds ytm");
    }
    for link in links(user, own, versions) {
        add(Place::Link(link), "the command");
    }
    if is_managed(versions) {
        add(Place::Versions(versions.into()), "the app");
    }
    Ok(traces)
}

/// What a folder holds. Nothing, if it can't be read.
fn contents(folder: &Path) -> Vec<OsString> {
    fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.file_name()).collect()
}

/// Whether the installer has made this folder.
fn is_managed(versions: &Path) -> bool {
    versions.join("current").is_symlink()
}

/// Links on the PATH that lead to ytmcli, even if that is already gone.
fn links(user: &Path, own: &Path, versions: &Path) -> Vec<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    let folders = [user.join(".local/bin")].into_iter().chain(env::split_paths(&path));
    let mut links: Vec<_> = folders.map(|folder| folder.join("ytm")).collect();
    links.sort();
    links.dedup();
    links.retain(|link| {
        let leads_to = |target: PathBuf| target.starts_with(versions) || target == own;
        fs::read_link(link).is_ok_and(leads_to) || (link.is_symlink() && link.canonicalize().is_ok_and(leads_to))
    });
    links
}

/// What the browser of macOS keeps for every app that shows a page. There is
/// nothing about the user in it, because the window itself forgets everything.
fn leftovers(user: &Path) -> Vec<PathBuf> {
    if !cfg!(target_os = "macos") || paths::is_home_moved() {
        return Vec::new();
    }
    let library = user.join("Library");
    let own = [library.join("WebKit").join(APP), library.join(format!("Preferences/{APP}.plist"))];
    let temporary = env::temp_dir();
    let caches = temporary.parent().map(|folder| folder.join("C"));
    let folders = [Some(temporary), caches].into_iter().flatten();
    let entries = folders.filter_map(|folder| fs::read_dir(folder).ok()).flatten().flatten();
    // Versions before 0.3.0 had folders with longer names.
    let is_ours = |name: &str| name == APP || name.starts_with("ytmcli.engine.") || name.ends_with("+ytmcli.engine");
    let ours = entries.filter(|entry| entry.file_name().to_str().is_some_and(is_ours));
    own.into_iter().filter(|path| path.exists()).chain(ours.map(|entry| entry.path())).collect()
}

impl Place {
    fn name(&self, user: &Path) -> String {
        match self {
            Self::Folder(path) | Self::Home(path) | Self::Versions(path) | Self::Link(path) | Self::Lines(path) => {
                shell::shorten(path, user)
            }
            Self::SearchPath(_) => "PATH".into(),
            Self::Leftovers(_) => "temporary files".into(),
            Self::Keychain([name, _]) => format!("\"{name}\" in the macOS keychain"),
            Self::SandboxRule => SANDBOX_RULE.into(),
        }
    }

    fn remove(&self) -> Result<()> {
        match self {
            Self::Folder(path) => engine::remove_folder(path)?,
            Self::Leftovers(paths) => {
                for path in paths {
                    if path.is_dir() { engine::remove_folder(path)? } else { fs::remove_file(path)? }
                }
            }
            Self::Home(path) => {
                // Goes only if it is empty: themes are the work of whoever made them.
                let _ = fs::remove_dir(path.join("themes"));
                remove_known(path, |name| {
                    let folders = ["account", "cache", "browser"];
                    let files = ["browser.log", "engine.log", "engine.sock", "volume"];
                    folders.contains(&name) || files.contains(&name) || name.starts_with("settings.")
                })?
            }
            Self::Versions(path) => {
                leave(path)?;
                remove_known(path, |name| {
                    let is_version = name.parse::<Version>().is_ok();
                    is_version || [".lock", ".new", ".link", "current"].contains(&name) || name.starts_with(".install.")
                })?
            }
            Self::Link(path) => fs::remove_file(path)?,
            Self::Lines(path) => shell::clean(path)?,
            Self::SearchPath(versions) => path::clean(versions)?,
            Self::Keychain(entry) => keychain::remove(*entry)?,
            Self::SandboxRule => {
                // Takes effect at once, and stays away after a restart.
                let script = format!("apparmor_parser -R {SANDBOX_RULE}; rm -f {SANDBOX_RULE}");
                let is_done = Command::new("sudo").args(["sh", "-c", &script]).status()?.success();
                ensure!(is_done, "run this yourself: sudo sh -c '{script}'");
            }
        }
        Ok(())
    }
}

/// Other systems delete programs that are running.
#[cfg(unix)]
fn leave(_: &Path) -> Result<()> {
    Ok(())
}

/// Windows does not. So this program moves to the temporary files, where a copy of it
/// deletes it as soon as it has ended, and then itself.
#[cfg(windows)]
fn leave(versions: &Path) -> Result<()> {
    let own = env::current_exe()?.canonicalize()?;
    if !own.starts_with(versions) {
        return Ok(());
    }
    // One of these may still be open somewhere. Then this can be repeated.
    let installation = Installation { folder: versions.into() };
    for (_, folder) in installation.versions().filter(|(_, folder)| !own.starts_with(folder)) {
        engine::remove_folder(&folder).context("close all other windows with ytm first")?;
    }
    Ok(self_replace::self_delete_outside_path(versions)?)
}

/// Removes what is known to be ytmcli's, and the folder if nothing else is in
/// it. A wrong setting must not cost anyone their own files.
fn remove_known(folder: &Path, is_known: impl Fn(&str) -> bool) -> Result<()> {
    let mut others = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        match (name.to_str().is_some_and(&is_known), entry.file_type()?.is_dir()) {
            (true, true) => engine::remove_folder(&entry.path())?,
            // Windows takes links to folders for folders here.
            (true, false) => fs::remove_file(entry.path())
                .or_else(|error| if cfg!(windows) { fs::remove_dir(entry.path()) } else { Err(error) })?,
            (false, _) => others.push(name.to_string_lossy().into_owned()),
        }
    }
    match others.is_empty() {
        true => Ok(fs::remove_dir(folder)?),
        false => {
            println!("{} stays, because it also holds: {}", folder.display(), others.join(", "));
            Ok(())
        }
    }
}
