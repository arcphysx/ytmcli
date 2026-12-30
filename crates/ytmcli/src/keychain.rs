//! Finds and removes entries in the macOS keychain. Neither makes macOS ask for
//! a password. Only the engine reads them.

use crate::language::say;
use anyhow::{Result, ensure};
use std::process::{Command, Stdio};
use ytmcli_protocol::paths;

/// Whether the system asks before a program may use another one's saved keys.
pub const EXISTS: bool = cfg!(target_os = "macos");

/// The entries belong to the usual folder, so another one leaves them alone.
pub fn has(entry: [&str; 2]) -> bool {
    EXISTS && !paths::is_home_moved() && run("find-generic-password", entry).is_ok_and(|found| found)
}

pub fn remove(entry: [&str; 2]) -> Result<()> {
    ensure!(run("delete-generic-password", entry)?, say::errors::keychain());
    Ok(())
}

fn run(task: &str, [service, account]: [&str; 2]) -> Result<bool> {
    let mut command = Command::new("/usr/bin/security");
    command.args([task, "-s", service, "-a", account]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    Ok(command.status()?.success())
}
