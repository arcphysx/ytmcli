//! The window where the user signs in with Google.
//!
//! It shows Google's own pages in the system's browser and only waits until
//! these have led to YouTube Music. Then it prints YouTube's cookies for the
//! engine that has started it, and is gone. It keeps nothing, and it neither
//! reads nor changes what is on the pages.

#![cfg_attr(windows, allow(dead_code))]

#[cfg_attr(target_os = "macos", path = "mac.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "none.rs")]
mod system;

use std::io::{Write, stdout};

/// Where Google's sign-in page leads in the end.
const END: &str = "music.youtube.com";
/// What the window says when Google does not let anyone sign in here, which it
/// decides anew for every computer.
const REFUSED: &str = "Google refuses this window. Use: ytm login --paste";

fn main() {
    system::open(ytmcli_protocol::SIGN_IN);
}

/// Tells the engine that the user can see the window: with an empty line, before
/// the one with the cookies.
fn is_open() {
    let _ = writeln!(stdout());
}

/// Whether this is the page that says so.
fn is_refusal(address: &str) -> bool {
    address.contains("/signin/rejected")
}

/// Picks YouTube's cookies, the way browsers send them. `None` unless they are
/// those of someone who has signed in.
fn session(cookies: impl IntoIterator<Item = Cookie>) -> Option<String> {
    // The most general ones, because the engine also talks to www.youtube.com.
    let ours: Vec<_> = cookies.into_iter().filter(|cookie| cookie.domain == ".youtube.com").collect();
    let has = |name: &str| ours.iter().any(|cookie| cookie.name == name);
    let is_complete = has("LOGIN_INFO") && (has("SAPISID") || has("__Secure-3PAPISID"));
    let pairs = ours.iter().map(|cookie| format!("{}={}", cookie.name, cookie.value));
    is_complete.then(|| pairs.collect::<Vec<_>>().join("; "))
}

struct Cookie {
    domain: String,
    name: String,
    value: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_youtubes_cookies_leave_the_window() {
        let cookie = |domain: &str, name: &str| Cookie { domain: domain.into(), name: name.into(), value: "x".into() };
        let all = |last: &str| {
            [
                cookie(".google.com", "SAPISID"),
                cookie(".youtube.com", "SAPISID"),
                cookie("accounts.google.com", "LSID"),
                cookie("notyoutube.com", "A"),
                cookie(END, "B"),
                cookie(".youtube.com", last),
            ]
        };
        assert_eq!(session(all("LOGIN_INFO")).as_deref(), Some("SAPISID=x; LOGIN_INFO=x"));
        assert_eq!(session(all("PREF")), None);
        assert_eq!(session([]), None);
    }

    #[test]
    fn refusals_have_a_page_of_their_own() {
        assert!(is_refusal("/v3/signin/rejected"));
        assert!(!is_refusal("/v3/signin/identifier"));
    }
}
