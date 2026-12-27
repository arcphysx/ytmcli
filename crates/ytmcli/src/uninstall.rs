//! Removes everything that ytmcli has ever put on this computer.

use crate::{engine, shell, update};
use anyhow::{Context, Result, ensure};
use std::{
    env,
    fs::{self, File},
    io::{IsTerminal, Write, stdin, stdout},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use ytmcli_protocol::paths;

/// Lets Chromium use its sandbox on some Linux systems. `install.sh` offers it.
const SANDBOX_RULE: &str = "/etc/apparmor.d/ytmcli";

/// Something to remove, and what it is for.
struct Trace {
    place: Place,
    about: &'static str,
}

#[derive(Debug)]
enum Place {
    /// A folder that belongs to ytmcli alone.
    Folder(PathBuf),
    /// The same, but many of them with odd names.
    Leftovers(Vec<PathBuf>),
    /// The settings, the sign-in and the logs.
    Home(PathBuf),
    /// All installed versions.
    Versions(PathBuf),
    Link(PathBuf),
    /// A few lines in a file of the user's.
    Lines(PathBuf),
    Keychain,
    /// Needs the administrator.
    SandboxRule,
}

pub fn uninstall(is_sure: bool) -> Result<()> {
    let user = paths::user()?;
    let own = env::current_exe()?.canonicalize()?;
    let versions = update::Installation::find().map_or_else(|| user.join(".local/lib/ytmcli"), |found| found.folder);
    let traces = find(&user, &own, &versions)?;
    let is_installed = own.starts_with(&versions);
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
        if cfg!(target_os = "linux") {
            println!("So does \"Chromium Safe Storage\" in your keyring, because Chromium itself uses that as well.");
        }
        if !is_sure && !confirm()? {
            println!("Nothing was removed.");
            return Ok(());
        }
        // Holds off an update that would put things back.
        let lock = if is_managed(&versions) { Some(File::create(versions.join(".lock"))?) } else { None };
        let is_quiet = lock.as_ref().is_none_or(|lock| lock.try_lock().is_ok());
        ensure!(is_quiet, "ytmcli is being updated right now. Try again when that is done");
        engine::stop().context("the player has to stop first")?;
        for trace in &traces {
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
    if has_keychain_entry() {
        add(Place::Keychain, "protects your Google sign-in");
    }
    let home = paths::home()?;
    if home.exists() {
        add(Place::Home(home), "your settings and your Google sign-in");
    }
    if let Some(cache) = paths::cache()?.filter(|cache| cache.exists()) {
        add(Place::Folder(cache), "the browser's cache");
    }
    let leftovers = leftovers();
    if !leftovers.is_empty() {
        add(Place::Leftovers(leftovers), "left behind by the browser");
    }
    for file in shell::changed_files(user) {
        add(Place::Lines(file), "the lines for the tab key");
    }
    if cfg!(target_os = "linux") && Path::new(SANDBOX_RULE).exists() {
        add(Place::SandboxRule, "allows the browser's sandbox (asks for your password)");
    }
    for link in links(user, own, versions) {
        add(Place::Link(link), "the command");
    }
    if is_managed(versions) {
        add(Place::Versions(versions.into()), "the app");
    }
    Ok(traces)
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

/// What Chromium leaves in the system's folders for temporary files on macOS.
fn leftovers() -> Vec<PathBuf> {
    if !cfg!(target_os = "macos") || paths::is_home_moved() {
        return Vec::new();
    }
    let temporary = env::temp_dir();
    let caches = temporary.parent().map(|folder| folder.join("C"));
    let folders = [Some(temporary), caches].into_iter().flatten();
    let entries = folders.filter_map(|folder| fs::read_dir(folder).ok()).flatten().flatten();
    let is_ours = |name: &str| name == "ytmcli.engine" || name.starts_with("ytmcli.engine.");
    let ours = entries.filter(|entry| entry.file_name().to_str().is_some_and(is_ours));
    ours.map(|entry| entry.path()).filter(|path| path.is_dir()).collect()
}

/// The entry belongs to the usual profile, so another one leaves it alone.
fn has_keychain_entry() -> bool {
    engine::HAS_KEYCHAIN && !paths::is_home_moved() && keychain("find-generic-password").is_ok_and(|found| found)
}

/// Neither finding nor deleting an entry makes macOS ask for a password.
fn keychain(task: &str) -> Result<bool> {
    let [service, account] = paths::KEYCHAIN_ENTRY;
    let mut command = Command::new("/usr/bin/security");
    command.args([task, "-s", service, "-a", account]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    Ok(command.status()?.success())
}

impl Place {
    fn name(&self, user: &Path) -> String {
        match self {
            Self::Folder(path) | Self::Home(path) | Self::Versions(path) | Self::Link(path) | Self::Lines(path) => {
                shell::shorten(path, user)
            }
            Self::Leftovers(_) => "temporary files".into(),
            Self::Keychain => format!("\"{}\" in the macOS keychain", paths::KEYCHAIN_ENTRY[0]),
            Self::SandboxRule => SANDBOX_RULE.into(),
        }
    }

    fn remove(&self) -> Result<()> {
        match self {
            Self::Folder(path) => engine::remove_folder(path)?,
            Self::Leftovers(folders) => {
                folders.iter().try_for_each(|folder| engine::remove_folder(folder))?;
            }
            Self::Home(path) => remove_known(path, |name| {
                ["browser", "browser.log", "engine.log", "engine.sock"].contains(&name) || name.starts_with("settings.")
            })?,
            Self::Versions(path) => remove_known(path, |name| {
                let is_version = name.parse::<update::Version>().is_ok();
                is_version || [".lock", ".new", ".link", "current"].contains(&name) || name.starts_with(".install.")
            })?,
            Self::Link(path) => fs::remove_file(path)?,
            Self::Lines(path) => shell::clean(path)?,
            Self::Keychain => ensure!(keychain("delete-generic-password")?, "the keychain refused"),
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

/// Removes what is known to be ytmcli's, and the folder if nothing else is in
/// it. A wrong setting must not cost anyone their own files.
fn remove_known(folder: &Path, is_known: impl Fn(&str) -> bool) -> Result<()> {
    let mut others = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        match (name.to_str().is_some_and(&is_known), entry.file_type()?.is_dir()) {
            (true, true) => engine::remove_folder(&entry.path())?,
            (true, false) => fs::remove_file(entry.path())?,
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
