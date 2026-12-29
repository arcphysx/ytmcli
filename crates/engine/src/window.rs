//! The window where the user signs in. It is a program of its own, so that its
//! browser is only in memory while someone needs it.

use crate::{server::Engine, session::Cookies, youtube::lock};
use std::{
    env, fs,
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    path::PathBuf,
    process::{ChildStdin, Command, Stdio},
    sync::Mutex,
    thread,
};
use ytmcli_protocol::NO_SANDBOX;

const PROGRAM: &str = "ytmcli-signin";
/// How a program ends when the system lacks a library that it needs.
const INCOMPLETE: i32 = 127;
/// What the packages of WebKitGTK are called.
const PACKAGES: &str = "libwebkitgtk-6.0-4 on Debian and Ubuntu, webkitgtk6.0 on Fedora, webkitgtk-6.0 on Arch";
/// More than any browser sends.
const LIMIT: u64 = 1 << 16;

#[derive(Default)]
pub struct Window {
    /// Writing here brings an open window to the front. It closes with this.
    open: Mutex<Option<ChildStdin>>,
}

impl Window {
    /// Opens the window, or brings it to the front.
    pub fn open(&self, engine: &Engine) -> Result<(), String> {
        let mut open = lock(&self.open);
        if open.as_mut().is_some_and(|window| window.write_all(b"\n").is_ok()) {
            return Ok(());
        }
        let program = program().map_err(|error| error.to_string())?;
        let mut command = Command::new(program);
        let window = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn();
        let mut window = window.map_err(|error| match error.kind() {
            ErrorKind::NotFound => "there is no sign-in window here. Use `ytm login --paste`".into(),
            _ => format!("the sign-in window does not open: {error}"),
        })?;
        let (input, output) = (window.stdin.take(), window.stdout.take());
        let mut output = BufReader::new(output.ok_or("the sign-in window is out of reach")?.take(LIMIT));
        // It says so when the user can see it.
        if output.read_line(&mut String::new()).unwrap_or_default() == 0 {
            let reason = match window.wait().ok().and_then(|status| status.code()) {
                Some(INCOMPLETE) => format!("needs WebKitGTK ({PACKAGES})"),
                Some(NO_SANDBOX) => "needs a sandbox, which this system blocks. The installer can allow it".into(),
                _ => "does not open here".into(),
            };
            return Err(format!("the sign-in window {reason}. Or use `ytm login --paste`"));
        }
        *open = input;
        engine.hub.set_window(true);
        let engine = engine.clone();
        thread::spawn(move || {
            // Without an answer, nobody has signed in.
            let mut text = String::new();
            let result = output.read_line(&mut text);
            let _ = window.wait();
            *lock(&engine.window.open) = None;
            if result.is_ok()
                && let Some(cookies) = Cookies::read(&text)
                && let Err(error) = engine.youtube.sign_in(cookies)
            {
                eprintln!("the sign-in failed: {error}");
            }
            engine.hub.set_window(false);
        });
        Ok(())
    }
}

/// The window's program sits next to this one.
fn program() -> std::io::Result<PathBuf> {
    Ok(fs::canonicalize(env::current_exe()?)?.with_file_name(PROGRAM))
}
