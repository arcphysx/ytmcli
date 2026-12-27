//! Carries out what the engine asks of the browser.
//!
//! Chromium only takes orders on its main thread, while requests arrive on
//! socket threads, so everything here is handed over first.

use crate::{player, state, window};
use cef::*;
use std::sync::{Mutex, MutexGuard};
use ytmcli_protocol::Request;

pub const MUSIC_URL: &str = "https://music.youtube.com/";
pub const SIGN_IN_URL: &str = "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26next%3Dhttps%253A%252F%252Fmusic.youtube.com%252F";

/// The open browsers.
#[derive(Default)]
pub struct Host {
    open: Mutex<Open>,
}

#[derive(Default)]
pub struct Open {
    pub player: Option<Browser>,
    pub window: Option<Browser>,
    pub quitting: bool,
}

impl Host {
    pub fn open(&self) -> MutexGuard<'_, Open> {
        self.open.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn player(&self) -> Option<Browser> {
        self.open().player.clone()
    }

    pub fn reload_player(&self) {
        if let Some(frame) = self.player().and_then(|browser| browser.main_frame()) {
            frame.load_url(Some(&MUSIC_URL.into()));
        }
    }
}

impl state::Browser for Host {
    fn send_to_page(&self, request: Request) {
        let Some(browser) = self.player() else { return };
        on_main_thread(move || player::send(&browser, &request));
    }

    fn sign_in(&self) {
        on_main_thread(|| window::open(SIGN_IN_URL));
    }

    fn show_window(&self) {
        on_main_thread(|| window::open(MUSIC_URL));
    }

    fn sign_out(&self) {
        let Some(browser) = self.player() else { return };
        on_main_thread(move || {
            let mut done = SignedOut::new(browser);
            if let Some(cookies) = cookie_manager_get_global_manager(None) {
                cookies.delete_cookies(None, None, Some(&mut done));
            }
        });
    }

    fn quit(&self) {
        let browsers = {
            let mut open = self.open();
            open.quitting = true;
            [open.window.clone(), open.player.clone()]
        };
        on_main_thread(move || {
            let hosts: Vec<_> = browsers.iter().flatten().filter_map(|browser| browser.host()).collect();
            if hosts.is_empty() {
                quit_message_loop();
            }
            // The message loop ends once the last browser has closed.
            hosts.iter().for_each(|host| host.close_browser(1));
        });
    }
}

wrap_delete_cookies_callback! {
    struct SignedOut {
        player: Browser,
    }

    impl DeleteCookiesCallback {
        fn on_complete(&self, _deleted: i32) {
            if let Some(frame) = self.player.main_frame() {
                frame.load_url(Some(&MUSIC_URL.into()));
            }
        }
    }
}

type Job = Box<dyn FnOnce() + Send>;

pub fn on_main_thread(job: impl FnOnce() + Send + 'static) {
    let job: Job = Box::new(job);
    post_task(ThreadId::UI, Some(&mut RunJob::new(std::sync::Arc::new(Mutex::new(Some(job))))));
}

wrap_task! {
    struct RunJob {
        job: std::sync::Arc<Mutex<Option<Job>>>,
    }

    impl Task {
        fn execute(&self) {
            let job = self.job.lock().ok().and_then(|mut job| job.take());
            if let Some(job) = job {
                job();
            }
        }
    }
}

/// The host of a web address, such as `music.youtube.com`.
pub fn host_of(url: &str) -> &str {
    let Some((_, rest)) = url.split_once("://") else { return "" };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    host.split(':').next().unwrap_or_default()
}

pub fn is_music(url: &str) -> bool {
    url.starts_with("https://") && host_of(url) == "music.youtube.com"
}

/// Google's own pages, which are all the browser is for.
pub fn is_google(url: &str) -> bool {
    let host = host_of(url);
    let is = |domain: &str| host == domain || host.strip_suffix(domain).is_some_and(|rest| rest.ends_with('.'));
    // Google passes a sign-in through its country domains, such as google.co.id.
    let country = host
        .strip_prefix("accounts.google.")
        .is_some_and(|rest| rest.len() <= 6 && rest.split('.').all(|part| (2..=3).contains(&part.len())));
    url.starts_with("https://") && (is("youtube.com") || is("google.com") || country)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_real_site_counts_as_youtube_music() {
        assert!(is_music("https://music.youtube.com/watch?v=x"));
        for url in [
            "http://music.youtube.com/",
            "https://music.youtube.com.evil.example/",
            "https://evil.example/https://music.youtube.com/",
            "https://music.youtube.com@evil.example/",
            "https://www.youtube.com/",
        ] {
            assert!(!is_music(url), "{url}");
        }
    }

    #[test]
    fn google_addresses() {
        for url in
            [SIGN_IN_URL, MUSIC_URL, "https://accounts.google.co.id/x", "https://consent.youtube.com/m?continue=x"]
        {
            assert!(is_google(url), "{url}");
        }
        for url in [
            "https://notgoogle.com/",
            "https://accounts.google.evil.example/",
            "http://accounts.google.com/",
            "about:blank",
        ] {
            assert!(!is_google(url), "{url}");
        }
    }
}
