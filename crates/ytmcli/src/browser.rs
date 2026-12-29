//! The browser that versions before 0.3.0 had inside. It has left its profile
//! behind, which may still be signed in to Google and which nobody needs any more.

use crate::{engine::remove_folder, keychain};
use anyhow::{Context, Result};
use std::{fs, io, path::PathBuf};
use ytmcli_protocol::paths;

/// The key that protected its sign-in on macOS.
pub const KEYCHAIN_ENTRY: [&str; 2] = ["ytmcli", "ytmcli browser"];

fn profile() -> io::Result<PathBuf> {
    Ok(paths::home()?.join("browser"))
}

/// Whether there is something left of it. It had a profile even without an account.
pub fn was_here() -> bool {
    profile().is_ok_and(|profile| profile.exists())
}

pub fn remove() -> Result<()> {
    if !was_here() {
        return Ok(());
    }
    remove_folder(&paths::cache()?.join("browser"))?;
    let _ = fs::remove_file(paths::home()?.join("browser.log"));
    if keychain::has(KEYCHAIN_ENTRY) {
        keychain::remove(KEYCHAIN_ENTRY)?;
    }
    // Comes last, because it tells that there is something left to do.
    remove_folder(&profile()?).context("cannot remove the browser of the old version")
}
