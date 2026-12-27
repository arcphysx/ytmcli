//! Where ytmcli keeps its files.

use std::{env, fs, io, path::PathBuf};

/// The private folder holding the browser profile and the engine's socket.
///
/// `YTMCLI_HOME` overrides it, which the tests rely on.
pub fn home() -> io::Result<PathBuf> {
    let set = |name| env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    if let Some(home) = set("YTMCLI_HOME") {
        return Ok(home);
    }
    let user = set("HOME").ok_or_else(|| io::Error::other("the HOME variable is not set"))?;
    Ok(if cfg!(target_os = "macos") {
        user.join("Library/Application Support/ytmcli")
    } else {
        set("XDG_DATA_HOME").unwrap_or_else(|| user.join(".local/share")).join("ytmcli")
    })
}

/// Creates [`home`] so that only the current user can read it. The browser
/// profile inside holds the user's Google session.
pub fn create_home() -> io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let home = home()?;
    fs::create_dir_all(&home)?;
    fs::set_permissions(&home, fs::Permissions::from_mode(0o700))?;
    Ok(home)
}

/// Everything that Chromium keeps, including the sign-in.
pub fn browser() -> io::Result<PathBuf> {
    Ok(home()?.join("browser"))
}

pub fn socket() -> io::Result<PathBuf> {
    Ok(home()?.join("engine.sock"))
}

/// The user's choices in the full-screen player.
pub fn settings() -> io::Result<PathBuf> {
    Ok(home()?.join("settings.json"))
}

pub fn log() -> io::Result<PathBuf> {
    Ok(home()?.join("engine.log"))
}
