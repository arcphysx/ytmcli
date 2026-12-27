//! The built-in browser: Chromium, embedded through CEF.
//!
//! It keeps one invisible browser on YouTube Music, and opens a normal window
//! when the user has to deal with Google directly, such as to sign in.

mod browser;
#[cfg(target_os = "macos")]
mod mac;
mod player;
mod process;
mod server;
mod state;
mod window;

pub use process::{run_browser, run_subprocess};
