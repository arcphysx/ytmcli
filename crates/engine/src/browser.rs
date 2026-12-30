//! Signs in with a browser that the user already has. Google often refuses to
//! sign anyone in inside another program's window, but trusts a real browser.
//!
//! The browser gets an empty folder of its own, so it knows nobody and forgets
//! everything afterwards. Nothing controls it while the user signs in. Only when
//! it has closed does it open that folder once more, out of sight, and hand over
//! YouTube's cookies through its interface for developers.

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, BufRead, BufReader, Write},
    os::unix::{fs::DirBuilderExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant},
};
use ytmcli_protocol::paths;

/// Names another browser, which has to be made from Chromium.
const OVERRIDE: &str = "YTMCLI_BROWSER";
/// The browsers that this works with: how systems call them, and their programs.
#[cfg(target_os = "macos")]
const KNOWN: [(&str, &[&str]); 5] = [
    ("Brave Browser", &["Brave Browser"]),
    ("Google Chrome", &["Google Chrome"]),
    ("Microsoft Edge", &["Microsoft Edge"]),
    ("Chromium", &["Chromium"]),
    ("Vivaldi", &["Vivaldi"]),
];
#[cfg(not(target_os = "macos"))]
const KNOWN: [(&str, &[&str]); 5] = [
    ("brave", &["brave-browser", "brave-browser-stable", "brave"]),
    ("chrome", &["google-chrome", "google-chrome-stable"]),
    ("edge", &["microsoft-edge", "microsoft-edge-stable"]),
    ("chromium", &["chromium", "chromium-browser"]),
    ("vivaldi", &["vivaldi", "vivaldi-stable"]),
];
/// What a browser's cookies look like on the disk once someone has signed in. The
/// values are encrypted, but not the names.
const SIGNED_IN: &[u8] = b".youtube.comLOGIN_INFO";
/// The browser reads questions from 3 and answers on 4.
const CONNECT: &str = r#"exec "$0" "$@" 3<&0 4>&1 </dev/null >/dev/null 2>&1"#;
const START_LIMIT: Duration = Duration::from_secs(10);
const QUIT_LIMIT: Duration = Duration::from_secs(8);
const ANSWER_LIMIT: Duration = Duration::from_secs(20);
const LOOK_EVERY: Duration = Duration::from_millis(500);

/// A browser with an empty folder, waiting for the user to sign in.
pub struct Guest {
    program: PathBuf,
    folder: PathBuf,
    process: Child,
}

impl Guest {
    /// Opens the user's browser with this page. `None` if there is none that can do this.
    pub fn open(start: &str) -> Option<Self> {
        let program = find()?;
        let folder = paths::account().map(|account| account.join("browser")).map_err(Into::into);
        let guest = folder.and_then(|folder| Self::open_in(program, folder, start));
        guest.inspect_err(|error| eprintln!("the sign-in can't use your browser: {error:#}")).ok()
    }

    fn open_in(program: PathBuf, folder: PathBuf, start: &str) -> Result<Self> {
        remove(&folder)?;
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder)?;
        let process = match command(&program, &folder).arg(start).spawn() {
            Ok(process) => process,
            Err(error) => {
                remove(&folder)?;
                return Err(error).context("it does not start");
            }
        };
        let mut guest = Self { program, folder, process };
        let started = Instant::now();
        // It makes this link when it settles in.
        while fs::symlink_metadata(guest.folder.join("SingletonLock")).is_err() {
            ensure!(!guest.has_quit(), "it has quit");
            ensure!(started.elapsed() < START_LIMIT, "it takes too long");
            thread::sleep(Duration::from_millis(50));
        }
        Ok(guest)
    }

    /// Waits in the background for the user to sign in. Then it hands over
    /// YouTube's cookies, or `None` if there are none.
    pub fn wait(mut self, finish: impl FnOnce(Option<String>) + Send + 'static) -> Visit {
        let (program, folder) = (self.program.clone(), self.folder.clone());
        let (is_wanted, (done, end)) = (Arc::new(AtomicBool::new(true)), channel());
        let goes_on = is_wanted.clone();
        thread::spawn(move || {
            while goes_on.load(Ordering::Relaxed) && !self.is_signed_in() && !self.has_quit() {
                thread::sleep(LOOK_EVERY);
            }
            self.close();
            let is_signed_in = goes_on.load(Ordering::Relaxed) && self.is_signed_in();
            let cookies = is_signed_in.then(|| self.cookies());
            // Its folder should be gone before anyone hears about the result.
            drop(self);
            finish(cookies.and_then(|cookies| {
                cookies.inspect_err(|error| eprintln!("the browser keeps its cookies: {error:#}")).ok()
            }));
            let _ = done.send(());
        });
        Visit { program, folder, is_wanted, end }
    }

    fn has_quit(&mut self) -> bool {
        !matches!(self.process.try_wait(), Ok(None))
    }

    /// Whether the user has signed in, as far as the disk knows. That can be half
    /// a minute late.
    fn is_signed_in(&self) -> bool {
        let places = ["Default/Cookies", "Default/Network/Cookies"].map(|place| self.folder.join(place));
        let has_mark = |data: Vec<u8>| data.windows(SIGNED_IN.len()).any(|part| part == SIGNED_IN);
        places.iter().any(|place| fs::read(place).is_ok_and(has_mark))
    }

    /// Lets the browser quit by itself, because it writes its last cookies then.
    fn close(&mut self) {
        let _ = Command::new("/bin/kill").arg(self.process.id().to_string()).status();
        let asked = Instant::now();
        while !self.has_quit() && asked.elapsed() < QUIT_LIMIT {
            thread::sleep(Duration::from_millis(50));
        }
        let _ = self.process.kill();
        let _ = self.process.wait();
    }

    /// Asks the browser for YouTube's cookies in the folder.
    fn cookies(&self) -> Result<String> {
        let mut browser = Command::new("/bin/sh");
        browser.args(["-c", CONNECT]).arg(&self.program).args(options(&self.folder));
        browser.args(["--headless=new", "--remote-debugging-pipe", "about:blank"]);
        let mut browser = browser.stdin(Stdio::piped()).stdout(Stdio::piped()).process_group(0).spawn()?;
        let (mut questions, answers) = (browser.stdin.take(), browser.stdout.take());
        let mut ask = |id: u32, method: &str| {
            let questions = questions.as_mut().context("the browser is deaf")?;
            Ok::<_, anyhow::Error>(write!(questions, "{}\0", json!({ "id": id, "method": method }))?)
        };
        let (send, receive) = channel();
        let answers = BufReader::new(answers.context("the browser is mute")?);
        thread::spawn(move || {
            let parsed = answers.split(0).map_while(Result::ok).filter_map(|text| serde_json::from_slice(&text).ok());
            for answer in parsed {
                if send.send(answer).is_err() {
                    break;
                }
            }
        });
        let result = ask(1, "Storage.getCookies").and_then(|()| {
            loop {
                let answer: Value = receive.recv_timeout(ANSWER_LIMIT).context("the browser does not answer")?;
                if answer["id"] == 1 {
                    return header(&answer).context("the browser has no cookies");
                }
            }
        });
        let _ = ask(2, "Browser.close");
        let asked = Instant::now();
        while matches!(browser.try_wait(), Ok(None)) && asked.elapsed() < QUIT_LIMIT {
            thread::sleep(Duration::from_millis(50));
        }
        let _ = browser.kill();
        let _ = browser.wait();
        result
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        if !self.has_quit() {
            self.close();
        }
        if let Err(error) = remove(&self.folder) {
            eprintln!("cannot remove the browser's folder: {error}");
        }
    }
}

/// A browser that is waiting for the user.
pub struct Visit {
    program: PathBuf,
    folder: PathBuf,
    is_wanted: Arc<AtomicBool>,
    end: Receiver<()>,
}

impl Visit {
    /// Shows this page, in front of everything else. A second start only tells
    /// the running browser to do so.
    pub fn show(&self, page: &str) {
        if let Ok(mut messenger) = command(&self.program, &self.folder).arg(page).spawn() {
            thread::spawn(move || messenger.wait());
        }
    }

    /// Closes the browser, and waits until all of it is gone.
    pub fn end(self) {
        self.is_wanted.store(false, Ordering::Relaxed);
        let _ = self.end.recv_timeout(QUIT_LIMIT);
    }
}

/// An engine that was killed could not remove it.
pub fn clean_up() {
    if let Err(error) = paths::account().and_then(|account| remove(&account.join("browser"))) {
        eprintln!("cannot remove the browser's folder: {error}");
    }
}

/// A browser may still write into its folder for a moment.
fn remove(folder: &Path) -> io::Result<()> {
    let started = Instant::now();
    loop {
        match fs::remove_dir_all(folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) if started.elapsed() < Duration::from_secs(3) => thread::sleep(Duration::from_millis(50)),
            result => return result,
        }
    }
}

fn options(folder: &Path) -> Vec<OsString> {
    let mut place = OsString::from("--user-data-dir=");
    place.push(folder);
    let mut options = vec![place, "--no-first-run".into(), "--no-default-browser-check".into()];
    if cfg!(target_os = "linux") {
        // The folder is gone in a few minutes. That is not worth a question about the keyring.
        options.push("--password-store=basic".into());
    }
    options
}

fn command(program: &Path, folder: &Path) -> Command {
    let mut command = Command::new(program);
    command.args(options(folder)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    command
}

/// YouTube's cookies in the browser's answer, the way browsers send them.
fn header(answer: &Value) -> Option<String> {
    let cookies = answer["result"]["cookies"].as_array()?.iter().filter(|cookie| cookie["domain"] == ".youtube.com");
    let pairs =
        cookies.filter_map(|cookie| Some(format!("{}={}", cookie["name"].as_str()?, cookie["value"].as_str()?)));
    Some(pairs.collect::<Vec<_>>().join("; "))
}

// ---- Which browser ----

/// The user's usual browser if it can do this, or another one that can.
fn find() -> Option<PathBuf> {
    if let Some(chosen) = env::var_os(OVERRIDE) {
        return (!chosen.is_empty()).then(|| chosen.into());
    }
    let usual = usual().unwrap_or_default();
    let mut known = KNOWN;
    known.sort_by_key(|(name, _)| !usual.contains(name));
    known.iter().flat_map(|(_, programs)| programs.iter()).find_map(|program| locate(program))
}

/// What the system calls the browser that opens links.
#[cfg(target_os = "macos")]
fn usual() -> Option<String> {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSURL, ns_string};
    let link = NSURL::URLWithString(ns_string!("https://music.youtube.com"))?;
    NSWorkspace::sharedWorkspace().URLForApplicationToOpenURL(&link)?.path().map(|path| path.to_string())
}

#[cfg(not(target_os = "macos"))]
fn usual() -> Option<String> {
    let answer = Command::new("xdg-settings").args(["get", "default-web-browser"]).stderr(Stdio::null()).output();
    answer.ok().map(|answer| String::from_utf8_lossy(&answer.stdout).to_lowercase())
}

#[cfg(target_os = "macos")]
fn locate(program: &str) -> Option<PathBuf> {
    let own = paths::user().map(|user| user.join("Applications")).ok();
    let places = [Some("/Applications".into()), own].into_iter().flatten();
    let mut programs = places.map(|place| place.join(format!("{program}.app/Contents/MacOS/{program}")));
    programs.find(|program| program.exists())
}

#[cfg(not(target_os = "macos"))]
fn locate(program: &str) -> Option<PathBuf> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// Does what a browser does: settles in its folder, writes a cookie to the disk
    /// after a moment, and answers questions when nobody can see it.
    const BROWSER: &str = r#"#!/bin/bash
        folder=${1#--user-data-dir=}
        case "$*" in
        *--headless*)
            while read -r -d '' question <&3; do
                case "$question" in
                *getCookies*) printf '{"method":"news"}\0{"id":1,"result":{"cookies":[COOKIES]}}\0' >&4 ;;
                *close*) exit ;;
                esac
            done ;;
        *)
            ln -s here "$folder/SingletonLock"
            mkdir "$folder/Default"
            trap 'printf late >>"$folder/Default/Cookies"; exit' TERM
            sleep 0.2
            printf 'SQLite .youtube.comMARK v11' >"$folder/Default/Cookies"
            while :; do sleep 0.05; done ;;
        esac
    "#;
    const COOKIES: &str = r#"{"domain":".google.com","name":"SID","value":"g"},
        {"domain":".youtube.com","name":"SAPISID","value":"a/b"},{"domain":".youtube.com","name":"LOGIN_INFO","value":"c="}"#;

    fn stage(name: &str, mark: &str) -> (PathBuf, PathBuf) {
        let place = env::temp_dir().join(format!("ytmcli-browser-{name}-{}", std::process::id()));
        fs::create_dir_all(&place).unwrap();
        let program = place.join("browser");
        let cookies = COOKIES.replace('\n', " ");
        fs::write(&program, BROWSER.replace("COOKIES", &cookies).replace("MARK", mark)).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        (program, place)
    }

    #[test]
    fn only_youtubes_cookies_leave_the_browser() {
        let (program, place) = stage("full", "LOGIN_INFO");
        let folder = place.join("account/browser");
        let guest = Guest::open_in(program, folder.clone(), "https://example.com").unwrap();
        assert_eq!(fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
        let (send, receive) = channel();
        let left = folder.clone();
        let _visit = guest.wait(move |cookies| send.send((cookies, left.exists())).unwrap());
        let (cookies, is_folder_left) = receive.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(cookies.as_deref(), Some("SAPISID=a/b; LOGIN_INFO=c="));
        assert!(!is_folder_left);
        fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn a_sign_in_can_be_called_off() {
        let (program, place) = stage("off", "PREF");
        let folder = place.join("guest");
        let guest = Guest::open_in(program, folder.clone(), "https://example.com").unwrap();
        let (send, receive) = channel();
        guest.wait(move |cookies| send.send(cookies).unwrap()).end();
        assert_eq!(receive.recv_timeout(Duration::from_secs(1)), Ok(None));
        assert!(!folder.exists());
        fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn a_browser_that_does_not_open_is_no_help() {
        let place = env::temp_dir().join(format!("ytmcli-browser-none-{}", std::process::id()));
        assert!(Guest::open_in("/usr/bin/false".into(), place.clone(), "x").is_err());
        assert!(Guest::open_in("/nowhere".into(), place.clone(), "x").is_err());
        assert!(!place.exists());
    }
}
