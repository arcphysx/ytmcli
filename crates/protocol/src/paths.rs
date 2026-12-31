//! Where ytmcli keeps its files.

use std::{env, fs, io, path::PathBuf};

/// The name of the entry in the macOS keychain, and the account it is for.
pub const KEYCHAIN_ENTRY: [&str; 2] = ["ytmcli", "ytmcli sign-in"];

/// A variable's value, unless it is empty.
fn set(name: &str) -> Option<PathBuf> {
    env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from)
}

/// Whether [`home`] is somewhere else than usual.
pub fn is_home_moved() -> bool {
    set("YTMCLI_HOME").is_some()
}

/// The user's own folder.
pub fn user() -> io::Result<PathBuf> {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    set(name).ok_or_else(|| io::Error::other(format!("the {name} variable is not set")))
}

/// The folder of everybody's programs and data on Windows, for this user alone.
fn local_data() -> io::Result<PathBuf> {
    set("LOCALAPPDATA").map_or_else(|| Ok(user()?.join(r"AppData\Local")), Ok)
}

/// Where `install.sh` and `install.ps1` put all versions of the app.
pub fn versions() -> io::Result<PathBuf> {
    Ok(if cfg!(windows) { local_data()?.join(r"Programs\ytmcli") } else { user()?.join(".local/lib/ytmcli") })
}

/// The private folder with the sign-in, the settings and the engine's socket.
///
/// `YTMCLI_HOME` overrides it, which the tests rely on.
pub fn home() -> io::Result<PathBuf> {
    if let Some(home) = set("YTMCLI_HOME") {
        return Ok(home);
    }
    let user = user()?;
    Ok(if cfg!(target_os = "macos") {
        user.join("Library/Application Support/ytmcli")
    } else if cfg!(windows) {
        local_data()?.join("ytmcli")
    } else {
        set("XDG_DATA_HOME").unwrap_or_else(|| user.join(".local/share")).join("ytmcli")
    })
}

/// Creates [`home`] so that only the current user can read it.
pub fn create_home() -> io::Result<PathBuf> {
    let home = home()?;
    fs::create_dir_all(&home)?;
    #[cfg(unix)]
    fs::set_permissions(&home, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(home)
}

/// The folder of everything that has to go when the user signs out.
pub fn account() -> io::Result<PathBuf> {
    Ok(home()?.join("account"))
}

/// The user's Google session.
pub fn session() -> io::Result<PathBuf> {
    Ok(account()?.join("session"))
}

/// The queue, for the next start.
pub fn queue() -> io::Result<PathBuf> {
    Ok(account()?.join("queue.json"))
}

/// What the engine can get again at any time. macOS has a place of its own for that.
pub fn cache() -> io::Result<PathBuf> {
    match cfg!(target_os = "macos") && !is_home_moved() {
        true => Ok(user()?.join("Library/Caches/ytmcli")),
        false => Ok(home()?.join("cache")),
    }
}

pub fn socket() -> io::Result<PathBuf> {
    Ok(home()?.join("engine.sock"))
}

/// The user's choices in the full-screen player.
pub fn settings() -> io::Result<PathBuf> {
    Ok(home()?.join("settings.json"))
}

/// Themes that the user has made or got from someone.
pub fn themes() -> io::Result<PathBuf> {
    Ok(home()?.join("themes"))
}

/// Languages that the user has added or corrected.
pub fn languages() -> io::Result<PathBuf> {
    Ok(home()?.join("languages"))
}

pub fn log() -> io::Result<PathBuf> {
    Ok(home()?.join("engine.log"))
}
