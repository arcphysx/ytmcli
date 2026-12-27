//! The visible window, where the user deals with Google directly.
//!
//! ytmcli adds nothing to the pages in this window and reads nothing from them,
//! so a password typed here stays between the user and Google. The address bar
//! lets the user check that.

use crate::{
    browser::{Host, is_music},
    state::Engine,
};
use cef::*;
use std::{
    cell::RefCell,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

static ENGINE: OnceLock<Arc<Engine<Host>>> = OnceLock::new();

pub fn set_engine(engine: Arc<Engine<Host>>) {
    let _ = ENGINE.set(engine);
}

/// Opens the window, or brings it to the front. Runs on the main thread.
pub fn open(url: &str) {
    let Some(engine) = ENGINE.get() else { return };
    if let Some(mut browser) = engine.browser.open().window.clone() {
        if let Some(window) = browser_view_get_for_browser(Some(&mut browser)).and_then(|view| view.window()) {
            window.activate();
        }
        return bring_to_front();
    }
    let is_sign_in = !is_music(url);
    let mut client = WindowClient::new(engine.clone(), is_sign_in, Arc::new(AtomicBool::new(!is_sign_in)));
    let settings = BrowserSettings::default();
    let mut delegate = WindowView::new(ChromeToolbarType::LOCATION);
    let view =
        browser_view_create(Some(&mut client), Some(&url.into()), Some(&settings), None, None, Some(&mut delegate));
    window_create_top_level(Some(&mut WindowFrame::new(RefCell::new(view))));
    engine.window_opened();
    bring_to_front();
}

/// Quits the engine from the window's own menu.
#[cfg(target_os = "macos")]
pub fn quit() {
    if let Some(engine) = ENGINE.get() {
        engine.quit();
    }
}

fn bring_to_front() {
    #[cfg(target_os = "macos")]
    crate::mac::show_in_dock(true);
}

wrap_browser_view_delegate! {
    struct WindowView {
        toolbar: ChromeToolbarType,
    }

    impl ViewDelegate {}

    impl BrowserViewDelegate {
        fn chrome_toolbar_type(&self, _browser_view: Option<&mut BrowserView>) -> ChromeToolbarType {
            self.toolbar
        }

        fn browser_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::CHROME
        }
    }
}

wrap_window_delegate! {
    struct WindowFrame {
        view: RefCell<Option<BrowserView>>,
    }

    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: 960, height: 760 }
        }
    }

    impl PanelDelegate {}

    impl WindowDelegate {
        fn on_window_created(&self, window: Option<&mut Window>) {
            if let (Some(window), Some(view)) = (window, self.view.borrow().as_ref()) {
                window.set_title(Some(&"ytmcli".into()));
                window.add_child_view(Some(&mut View::from(view)));
                window.show();
            }
        }

        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            *self.view.borrow_mut() = None;
        }

        fn can_close(&self, _window: Option<&mut Window>) -> i32 {
            let host = self.view.borrow().as_ref().and_then(|view| view.browser()).and_then(|browser| browser.host());
            host.map_or(1, |host| host.try_close_browser())
        }

        fn window_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::CHROME
        }
    }
}

wrap_client! {
    struct WindowClient {
        engine: Arc<Engine<Host>>,
        is_sign_in: bool,
        // Whether the invisible player has to load the page again afterwards.
        changed: Arc<AtomicBool>,
    }

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(WindowLife::new(self.engine.clone(), self.changed.clone()))
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(WindowLoad::new(self.is_sign_in, self.changed.clone()))
        }
    }
}

wrap_life_span_handler! {
    struct WindowLife {
        engine: Arc<Engine<Host>>,
        changed: Arc<AtomicBool>,
    }

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            // Pages may open popups, which close on their own.
            let mut open = self.engine.browser.open();
            if open.window.is_none() {
                open.window = browser.cloned();
            }
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            let quitting = {
                let mut open = self.engine.browser.open();
                let is_window = open.window.as_ref().zip(browser).is_some_and(|(window, closed)| window.is_same(Some(closed)) == 1);
                if !is_window {
                    return;
                }
                open.window = None;
                if open.player.is_none() {
                    quit_message_loop();
                }
                open.quitting
            };
            #[cfg(target_os = "macos")]
            crate::mac::show_in_dock(false);
            if quitting {
                return;
            }
            let changed = self.changed.load(Ordering::Relaxed);
            self.engine.window_closed(changed);
            if changed {
                self.engine.browser.reload_player();
            }
        }
    }
}

wrap_load_handler! {
    struct WindowLoad {
        is_sign_in: bool,
        changed: Arc<AtomicBool>,
    }

    impl LoadHandler {
        fn on_load_end(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, _http_status_code: i32) {
            let (Some(browser), Some(frame)) = (browser, frame) else { return };
            let url = CefString::from(&frame.url()).to_string();
            // Google only returns to YouTube Music once the sign-in is complete.
            if self.is_sign_in && frame.is_main() == 1 && is_music(&url) {
                self.changed.store(true, Ordering::Relaxed);
                if let Some(host) = browser.host() {
                    host.close_browser(0);
                }
            }
        }
    }
}
