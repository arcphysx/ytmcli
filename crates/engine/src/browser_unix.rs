//! How browsers work on macOS and Linux.

use anyhow::Result;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};
#[cfg(target_os = "macos")]
use ytmcli_protocol::paths;
use ytmcli_protocol::system::detach;

/// The browsers that this works with: how the system calls them, and their programs.
#[cfg(target_os = "macos")]
pub const KNOWN: [(&str, &[&str]); 5] = [
    ("Brave Browser", &["Brave Browser"]),
    ("Google Chrome", &["Google Chrome"]),
    ("Microsoft Edge", &["Microsoft Edge"]),
    ("Chromium", &["Chromium"]),
    ("Vivaldi", &["Vivaldi"]),
];
#[cfg(not(target_os = "macos"))]
pub const KNOWN: [(&str, &[&str]); 5] = [
    ("brave", &["brave-browser", "brave-browser-stable", "brave"]),
    ("chrome", &["google-chrome", "google-chrome-stable"]),
    ("edge", &["microsoft-edge", "microsoft-edge-stable"]),
    ("chromium", &["chromium", "chromium-browser"]),
    ("vivaldi", &["vivaldi", "vivaldi-stable"]),
];
/// Its folder is gone in a few minutes. That is not worth a question about the keyring.
#[cfg(target_os = "linux")]
pub const OPTIONS: &[&str] = &["--password-store=basic"];
#[cfg(not(target_os = "linux"))]
pub const OPTIONS: &[&str] = &[];

/// The browser reads questions from 3 and answers on 4.
const CONNECT: &str = r#"exec "$0" "$@" 3<&0 4>&1 </dev/null >/dev/null 2>&1"#;

/// Whether the browser has settled in its folder. It makes a link there.
pub fn has_settled(folder: &Path) -> bool {
    fs::symlink_metadata(folder.join("SingletonLock")).is_ok()
}

/// What tells that the user is done, besides the cookies.
pub fn has_arrived(_folder: &Path) -> bool {
    false
}

/// Asks a program to quit.
pub fn ask_to_quit(process: &Child) {
    let _ = Command::new("/bin/kill").arg(process.id().to_string()).status();
}

/// Starts the browser with a line for questions and one for answers.
pub fn connect(browser: &Command) -> Result<(Child, impl Write + use<>, impl Read + use<>)> {
    let mut shell = Command::new("/bin/sh");
    shell.args(["-c", CONNECT]).arg(browser.get_program()).args(browser.get_args()).arg("--remote-debugging-pipe");
    let mut process = detach(shell.stdin(Stdio::piped()).stdout(Stdio::piped())).spawn()?;
    let lines = process.stdin.take().zip(process.stdout.take());
    let (questions, answers) = lines.expect("both were asked for");
    Ok((process, questions, answers))
}

/// What the system calls the browser that opens links.
#[cfg(target_os = "macos")]
pub fn usual() -> Option<String> {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSURL, ns_string};
    let link = NSURL::URLWithString(ns_string!("https://music.youtube.com"))?;
    NSWorkspace::sharedWorkspace().URLForApplicationToOpenURL(&link)?.path().map(|path| path.to_string())
}

#[cfg(not(target_os = "macos"))]
pub fn usual() -> Option<String> {
    let answer = Command::new("xdg-settings").args(["get", "default-web-browser"]).stderr(Stdio::null()).output();
    answer.ok().map(|answer| String::from_utf8_lossy(&answer.stdout).to_lowercase())
}

#[cfg(target_os = "macos")]
pub fn locate(program: &str) -> Option<PathBuf> {
    let own = paths::user().map(|user| user.join("Applications")).ok();
    let places = [Some("/Applications".into()), own].into_iter().flatten();
    let mut programs = places.map(|place| place.join(format!("{program}.app/Contents/MacOS/{program}")));
    programs.find(|program| program.exists())
}

#[cfg(not(target_os = "macos"))]
pub fn locate(program: &str) -> Option<PathBuf> {
    use std::env;
    let places = env::var_os("PATH")?;
    env::split_paths(&places).map(|place| place.join(program)).find(|program| program.is_file() && !is_snap(program))
}

/// Snap keeps its browsers away from ytmcli's folder.
#[cfg(not(target_os = "macos"))]
fn is_snap(program: &Path) -> bool {
    let target = fs::canonicalize(program).unwrap_or_default();
    let is_script = |target: &Path| fs::metadata(target).is_ok_and(|file| file.len() < 1 << 14);
    target.ends_with("snap")
        || (is_script(&target) && fs::read_to_string(&target).is_ok_and(|text| text.contains("/snap/")))
}
