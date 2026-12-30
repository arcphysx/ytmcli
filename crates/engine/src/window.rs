//! Where the user signs in: in a browser that is on this computer, or in a window
//! of ytmcli's own. That is another program, so that its browser is only in
//! memory while someone needs it.

use crate::{
    browser::{Guest, Visit},
    server::Engine,
    session::Cookies,
    youtube::lock,
};
use std::{
    env, fs,
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    path::PathBuf,
    process::{ChildStdin, Command, Stdio},
    sync::Mutex,
    thread,
};
use ytmcli_protocol::{NO_SANDBOX, SIGN_IN};

const PROGRAM: &str = "ytmcli-signin";
/// How a program ends when the system lacks a library that it needs.
const INCOMPLETE: i32 = 127;
/// What the packages of WebKitGTK are called.
const BLOCKED: &str = "the sign-in window needs a sandbox, which this system blocks. The installer can allow it. Or use `ytm login --paste`";
const PACKAGES: &str = "libwebkitgtk-6.0-4 on Debian and Ubuntu, webkitgtk6.0 on Fedora, webkitgtk-6.0 on Arch";
/// More than any browser sends.
const LIMIT: u64 = 1 << 16;

#[derive(Default)]
pub struct Window {
    open: Mutex<Option<Open>>,
}

enum Open {
    Browser(Visit),
    /// Writing here brings the window to the front. It closes with this.
    Own(ChildStdin),
}

impl Window {
    /// Opens a place to sign in, or brings it to the front.
    pub fn open(&self, engine: &Engine, in_own_window: bool) -> Result<(), String> {
        let mut open = lock(&self.open);
        match &mut *open {
            Some(Open::Browser(visit)) => {
                visit.show(SIGN_IN);
                return Ok(());
            }
            Some(Open::Own(window)) => {
                if window.write_all(b"\n").is_ok() {
                    return Ok(());
                }
            }
            None => {}
        }
        let guest = if in_own_window { None } else { Guest::open(SIGN_IN) };
        *open = Some(match guest {
            Some(guest) => {
                let engine = engine.clone();
                Open::Browser(guest.wait(move |text| finish(&engine, text.as_deref())))
            }
            None => Open::Own(open_own(engine)?),
        });
        engine.hub.set_window(true);
        Ok(())
    }

    /// Closes everything before the engine quits.
    pub fn close(&self) {
        let open = lock(&self.open).take();
        if let Some(Open::Browser(visit)) = open {
            visit.end();
        }
    }
}

/// The user has signed in or changed their mind.
fn finish(engine: &Engine, text: Option<&str>) {
    *lock(&engine.window.open) = None;
    if let Some(cookies) = text.and_then(Cookies::read)
        && let Err(error) = engine.youtube.sign_in(cookies)
    {
        eprintln!("the sign-in failed: {error}");
    }
    engine.hub.set_window(false);
}

fn open_own(engine: &Engine) -> Result<ChildStdin, String> {
    let program = program().map_err(|error| error.to_string())?;
    let window = Command::new(program).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn();
    let mut window = window.map_err(|error| match error.kind() {
        ErrorKind::NotFound => "there is no sign-in window here. Use `ytm login --paste`".into(),
        _ => format!("the sign-in window does not open: {error}"),
    })?;
    let out_of_reach = "the sign-in window is out of reach";
    let (input, output) = (window.stdin.take().ok_or(out_of_reach)?, window.stdout.take().ok_or(out_of_reach)?);
    let mut output = BufReader::new(output.take(LIMIT));
    // It says so when the user can see it.
    if output.read_line(&mut String::new()).unwrap_or_default() == 0 {
        return Err(match window.wait().ok().and_then(|status| status.code()) {
            Some(INCOMPLETE) => {
                format!("the sign-in window needs WebKitGTK ({PACKAGES}). Or use `ytm login --paste`")
            }
            Some(NO_SANDBOX) => BLOCKED.into(),
            _ => "the sign-in window does not open here. Or use `ytm login --paste`".into(),
        });
    }
    let engine = engine.clone();
    thread::spawn(move || {
        // Without an answer, nobody has signed in.
        let mut text = String::new();
        let result = output.read_line(&mut text);
        let _ = window.wait();
        finish(&engine, result.is_ok().then_some(&text));
    });
    Ok(input)
}

/// The window's program sits next to this one.
fn program() -> std::io::Result<PathBuf> {
    Ok(fs::canonicalize(env::current_exe()?)?.with_file_name(PROGRAM))
}
