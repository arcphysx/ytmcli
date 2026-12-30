//! How browsers work on Windows.

use anyhow::Result;
use std::{
    env, fs, io,
    io::{Read, Write},
    os::windows::io::AsRawHandle,
    path::{Path, PathBuf},
    process::{Child, Command},
};
use windows::{
    Win32::UI::Shell::{ASSOCF_NONE, ASSOCSTR_EXECUTABLE, AssocQueryStringW},
    core::{PCWSTR, PWSTR, w},
};
use ytmcli_protocol::system::{detach, set_inherited};

/// The browsers that this works with: a part of the path to their program, and all of
/// it, inside one of the folders for programs.
pub const KNOWN: [(&str, &[&str]); 5] = [
    (r"\brave-browser\", &[r"BraveSoftware\Brave-Browser\Application\brave.exe"]),
    (r"\google\chrome\", &[r"Google\Chrome\Application\chrome.exe"]),
    (r"\microsoft\edge\", &[r"Microsoft\Edge\Application\msedge.exe"]),
    (r"\chromium\", &[r"Chromium\Application\chrome.exe"]),
    (r"\vivaldi\", &[r"Vivaldi\Application\vivaldi.exe"]),
];
/// Edge would stay in the background after the user has closed it.
pub const OPTIONS: &[&str] = &["--disable-background-mode"];

/// Where the sign-in ends, the way the browser remembers it.
const END: &[u8] = b"https://music.youtube.com/";

/// Whether the browser has settled in its folder. It locks this file.
pub fn has_settled(folder: &Path) -> bool {
    folder.join("lockfile").exists()
}

/// Whether the user has arrived at YouTube Music. On Windows, nobody can look at the
/// cookies while the browser is open, but it writes down where it has been.
pub fn has_arrived(folder: &Path) -> bool {
    let has_end = |data: Vec<u8>| data.windows(END.len()).any(|part| part == END);
    ["History", "History-wal"].iter().any(|name| fs::read(folder.join("Default").join(name)).is_ok_and(has_end))
}

/// Closes a program's windows, as if the user did it.
pub fn ask_to_quit(process: &Child) {
    let mut command = Command::new("taskkill.exe");
    let _ = detach(command.args(["/PID", &process.id().to_string()])).output();
}

/// Starts the browser with a line for questions and one for answers.
pub fn connect(browser: &Command) -> Result<(Child, impl Write + use<>, impl Read + use<>)> {
    let ((its_questions, questions), (answers, its_answers)) = (io::pipe()?, io::pipe()?);
    set_inherited(&its_questions, true)?;
    set_inherited(&its_answers, true)?;
    let (read, write) = (its_questions.as_raw_handle() as usize, its_answers.as_raw_handle() as usize);
    let mut command = Command::new(browser.get_program());
    command.args(browser.get_args()).arg("--remote-debugging-pipe");
    command.arg(format!("--remote-debugging-io-pipes={read},{write}"));
    // This process closes its copies of the browser's ends when it returns.
    Ok((detach(&mut command).spawn()?, questions, answers))
}

/// The program that opens links, in small letters.
pub fn usual() -> Option<String> {
    let mut text = [0; 1024];
    let mut length = text.len() as u32;
    let (link, nothing) = (w!("https"), PCWSTR::null());
    let place = PWSTR(text.as_mut_ptr());
    // SAFETY: Windows writes at most `length` characters into the text.
    let result =
        unsafe { AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_EXECUTABLE, link, nothing, Some(place), &mut length) };
    result.ok().ok()?;
    // The length includes the zero at the end.
    let text = text.get(..length.saturating_sub(1) as usize)?;
    Some(String::from_utf16_lossy(text).to_lowercase())
}

pub fn locate(program: &str) -> Option<PathBuf> {
    let places = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"].into_iter().filter_map(env::var_os);
    places.map(|place| Path::new(&place).join(program)).find(|program| program.is_file())
}
