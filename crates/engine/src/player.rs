//! The invisible browser that plays the music.

use crate::{
    browser::{Host, MUSIC_URL, is_google, is_music},
    process::bridge_config,
    state::Engine,
};
use cef::{
    wrapper::message_router::{
        BrowserSideCallback, BrowserSideHandler, BrowserSideRouter, MessageRouterBrowserSide,
        MessageRouterBrowserSideHandlerCallbacks,
    },
    *,
};
use std::sync::{Arc, Mutex};
use ytmcli_protocol::{Request, Session, encode};

const PAGE_LOADER: &str = include_str!(concat!(env!("OUT_DIR"), "/page.js"));
const PAGE_MODULE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/page.wasm"));

/// Large enough for the page's desktop layout, which the page module reads.
const SIZE: (i32, i32) = (1280, 900);

pub fn has_page_module() -> bool {
    !PAGE_LOADER.is_empty() && !PAGE_MODULE.is_empty()
}

pub fn open(engine: &Arc<Engine<Host>>) {
    crate::window::set_engine(engine.clone());
    let router = BrowserSideRouter::new(bridge_config());
    router.add_handler(Arc::new(PageMessages(engine.clone())), false);
    let window =
        WindowInfo { windowless_rendering_enabled: 1, runtime_style: RuntimeStyle::ALLOY, ..WindowInfo::default() };
    // Nobody sees this browser, so it hardly has to draw.
    let settings = BrowserSettings { windowless_frame_rate: 1, ..BrowserSettings::default() };
    let mut client = PlayerClient::new(engine.clone(), router);
    browser_host_create_browser(Some(&window), Some(&mut client), Some(&MUSIC_URL.into()), Some(&settings), None, None);
}

/// Hands a request to the page module.
pub fn send(browser: &Browser, request: &Request) {
    let Some(frame) = browser.main_frame() else { return };
    // Encoding the JSON text once more makes it a safe JavaScript string.
    let script = format!("window.ytmcli?.handle({})", encode(&encode(request)));
    frame.execute_java_script(Some(&script.as_str().into()), None, 0);
}

fn load_page_module(frame: &Frame) {
    let module = CefString::from(&base64_encode(Some(PAGE_MODULE))).to_string();
    let script = PAGE_LOADER.replacen("YTMCLI_MODULE", &module, 1);
    frame.execute_java_script(Some(&script.as_str().into()), None, 0);
}

fn frame_url(frame: &Frame) -> String {
    CefString::from(&frame.url()).to_string()
}

struct PageMessages(Arc<Engine<Host>>);

impl BrowserSideHandler for PageMessages {
    fn on_query_str(
        &self,
        _browser: Option<Browser>,
        frame: Option<Frame>,
        _query_id: i64,
        request: &str,
        _persistent: bool,
        callback: Arc<Mutex<dyn BrowserSideCallback>>,
    ) -> bool {
        // Embedded frames, such as adverts, have no business here.
        if !frame.is_some_and(|frame| frame.is_main() == 1 && is_music(&frame_url(&frame))) {
            return false;
        }
        self.0.page_message(request);
        if let Ok(callback) = callback.lock() {
            callback.success_str("");
        }
        true
    }
}

wrap_client! {
    struct PlayerClient {
        engine: Arc<Engine<Host>>,
        router: Arc<BrowserSideRouter>,
    }

    impl Client {
        fn render_handler(&self) -> Option<RenderHandler> {
            Some(NoScreen::new())
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(PlayerLife::new(self.engine.clone(), self.router.clone()))
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(PlayerLoad::new(self.engine.clone()))
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            Some(PlayerRequests::new(self.engine.clone(), self.router.clone()))
        }

        fn on_process_message_received(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            source_process: ProcessId,
            message: Option<&mut ProcessMessage>,
        ) -> i32 {
            self.router
                .on_process_message_received(browser.cloned(), frame.cloned(), source_process, message.cloned())
                .into()
        }
    }
}

wrap_render_handler! {
    struct NoScreen;

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let Some(rect) = rect {
                (rect.width, rect.height) = SIZE;
            }
        }
    }
}

wrap_life_span_handler! {
    struct PlayerLife {
        engine: Arc<Engine<Host>>,
        router: Arc<BrowserSideRouter>,
    }

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            self.engine.browser.open().player = browser.cloned();
        }

        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: i32,
            _target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            _target_disposition: WindowOpenDisposition,
            _user_gesture: i32,
            _popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut i32>,
        ) -> i32 {
            // The invisible browser never opens windows.
            1
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            self.router.on_before_close(browser.cloned());
            let mut open = self.engine.browser.open();
            open.player = None;
            if open.window.is_none() {
                quit_message_loop();
            }
        }
    }
}

wrap_load_handler! {
    struct PlayerLoad {
        engine: Arc<Engine<Host>>,
    }

    impl LoadHandler {
        fn on_load_start(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, _transition_type: TransitionType) {
            if frame.is_some_and(|frame| frame.is_main() == 1) {
                self.engine.page_lost();
            }
        }

        fn on_load_end(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, http_status_code: i32) {
            let Some(frame) = frame.filter(|frame| frame.is_main() == 1) else { return };
            let url = frame_url(frame);
            if http_status_code >= 500 {
                self.engine.set_session(Session::Offline);
            } else if is_music(&url) {
                load_page_module(frame);
            } else if is_google(&url) {
                // Such as a cookie consent form. That is the user's choice to make.
                self.engine.set_session(Session::NeedsAttention);
            }
        }

        fn on_load_error(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            error_code: Errorcode,
            _error_text: Option<&CefString>,
            _failed_url: Option<&CefString>,
        ) {
            let aborted = error_code == Errorcode::from(sys::cef_errorcode_t::ERR_ABORTED);
            if !aborted && frame.is_some_and(|frame| frame.is_main() == 1) {
                self.engine.set_session(Session::Offline);
            }
        }
    }
}

wrap_request_handler! {
    struct PlayerRequests {
        engine: Arc<Engine<Host>>,
        router: Arc<BrowserSideRouter>,
    }

    impl RequestHandler {
        fn on_before_browse(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut cef::Request>,
            _user_gesture: i32,
            _is_redirect: i32,
        ) -> i32 {
            let is_main = frame.as_ref().is_some_and(|frame| frame.is_main() == 1);
            let url = request.map(|request| CefString::from(&request.url()).to_string()).unwrap_or_default();
            if is_main && !is_google(&url) {
                return 1;
            }
            self.router.on_before_browse(browser.cloned(), frame.cloned());
            0
        }

        fn on_render_process_terminated(
            &self,
            browser: Option<&mut Browser>,
            _status: TerminationStatus,
            _error_code: i32,
            _error_string: Option<&CefString>,
        ) {
            self.router.on_render_process_terminated(browser.cloned());
            self.engine.page_lost();
            self.engine.browser.reload_player();
        }
    }
}
