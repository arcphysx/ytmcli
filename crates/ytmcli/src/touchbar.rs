//! Labels for the function keys on a MacBook's Touch Bar.
//!
//! iTerm2 lets programs name them. Other terminals show plain F-keys, and the
//! Touch Bar's own media controls work through the engine in any terminal.

use crate::language::say::tabs;
use std::{env, fmt::Write};

fn is_supported() -> bool {
    env::var("TERM_PROGRAM").is_ok_and(|name| name == "iTerm.app") && env::var_os("TMUX").is_none()
}

/// What to send to the terminal at the start.
pub fn labels() -> String {
    let mut codes = String::new();
    if is_supported() {
        codes += "\x1b]1337;PushKeyLabels=ytmcli\x07";
        let tabs = [(1, tabs::search()), (2, tabs::queue()), (3, tabs::playlists()), (4, tabs::lyrics())];
        for (key, label) in tabs.into_iter().chain([(7, "◄◄"), (8, "►/▌▌"), (9, "►►")]) {
            let _ = write!(codes, "\x1b]1337;SetKeyLabel=F{key}={label}\x07");
        }
    }
    codes
}

/// What to send at the end, which brings back the labels from before.
pub fn restore() -> &'static str {
    if is_supported() { "\x1b]1337;PopKeyLabels=ytmcli\x07" } else { "" }
}
