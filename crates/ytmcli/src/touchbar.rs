//! Labels for the function keys on a MacBook's Touch Bar.
//!
//! iTerm2 lets programs name them. Other terminals show plain F-keys, and the
//! Touch Bar's own media controls work through the browser in any terminal.

use std::{env, fmt::Write};

const LABELS: [(u8, &str); 7] =
    [(1, "Search"), (2, "Queue"), (3, "Playlists"), (4, "Lyrics"), (7, "◄◄"), (8, "►/▌▌"), (9, "►►")];

fn is_supported() -> bool {
    env::var("TERM_PROGRAM").is_ok_and(|name| name == "iTerm.app") && env::var_os("TMUX").is_none()
}

/// What to send to the terminal at the start.
pub fn labels() -> String {
    let mut codes = String::new();
    if is_supported() {
        codes += "\x1b]1337;PushKeyLabels=ytmcli\x07";
        for (key, label) in LABELS {
            let _ = write!(codes, "\x1b]1337;SetKeyLabel=F{key}={label}\x07");
        }
    }
    codes
}

/// What to send at the end, which brings back the labels from before.
pub fn restore() -> &'static str {
    if is_supported() { "\x1b]1337;PopKeyLabels=ytmcli\x07" } else { "" }
}
