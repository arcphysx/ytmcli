//! Starts and stops Chromium. It runs as several processes; this one owns the
//! others and talks to the terminals.

use crate::{browser::Host, server, state::Engine};
use anyhow::{Context, bail, ensure};
use cef::{
    args::Args,
    wrapper::message_router::{
        MessageRouterConfig, MessageRouterRendererSide, MessageRouterRendererSideHandlerCallbacks, RendererSideRouter,
    },
    *,
};
use std::sync::Arc;
use ytmcli_protocol::paths;

/// The only switches that Chromium gets from the engine's own command line. With
/// others, such as those for debugging, any program could read the user's session.
const SWITCHES: [&str; 2] = ["use-mock-keychain", "mute-audio"];

/// Chromium keeps a spare process for the next page, which never comes. Google's
/// pages still get processes of their own, apart from YouTube's.
const PROCESS_LIMIT: &str = "1";

/// Both sides of the bridge between page and engine must use the same names.
pub fn bridge_config() -> MessageRouterConfig {
    MessageRouterConfig {
        js_query_function: "ytmcliQuery".into(),
        js_cancel_function: "ytmcliQueryCancel".into(),
        ..MessageRouterConfig::default()
    }
}

/// Runs the engine until the user quits it.
pub fn run_browser() -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    let _library = load_library(false)?;
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);

    let args = Args::new();
    // On Linux, Chromium starts this same program again for its subprocesses.
    let code = execute_process(Some(args.as_main_args()), Some(&mut app(None)), std::ptr::null_mut());
    if code >= 0 {
        std::process::exit(code);
    }

    ensure!(crate::player::has_page_module(), "this engine was built without its page module; use `cargo xtask build`");
    #[cfg(target_os = "linux")]
    ensure!(
        ["DISPLAY", "WAYLAND_DISPLAY"]
            .into_iter()
            .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty())),
        "there is no graphical session, which the built-in browser needs even while it is invisible"
    );
    let home = paths::create_home().context("cannot create ytmcli's folder")?;
    let Some(listener) = server::listen(&paths::socket()?).context("cannot open the engine's socket")? else {
        bail!("the engine is already running");
    };

    #[cfg(target_os = "macos")]
    crate::mac::set_up_application();

    let engine = Arc::new(Engine::new(Host::default()));
    let browser = paths::browser()?;
    let settings = Settings {
        windowless_rendering_enabled: 1,
        command_line_args_disabled: 1,
        root_cache_path: path_string(&browser),
        cache_path: path_string(&browser.join("profile")),
        log_file: path_string(&home.join("browser.log")),
        log_severity: LogSeverity::ERROR,
        // The page module reads a few English labels.
        locale: "en-US".into(),
        accept_language_list: "en-US,en".into(),
        keychain_service_name: paths::KEYCHAIN_ENTRY[0].into(),
        keychain_account_name: paths::KEYCHAIN_ENTRY[1].into(),
        ..Settings::default()
    };
    let mut app = app(Some(engine.clone()));
    let started = initialize(Some(args.as_main_args()), Some(&settings), Some(&mut app), std::ptr::null_mut());
    ensure!(started == 1, "Chromium did not start; see {}", home.join("browser.log").display());

    server::serve(listener, engine);
    run_message_loop();
    shutdown();
    // The next engine may start as soon as this is gone.
    let _ = std::fs::remove_file(paths::socket()?);
    Ok(())
}

/// Runs one of Chromium's subprocesses, on macOS.
pub fn run_subprocess() {
    let args = Args::new();
    #[cfg(target_os = "macos")]
    let _sandbox = {
        let mut sandbox = cef::sandbox::Sandbox::new();
        sandbox.initialize(args.as_main_args());
        sandbox
    };
    #[cfg(target_os = "macos")]
    let _library = load_library(true).expect("the browser framework is part of the app");
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let code = execute_process(Some(args.as_main_args()), Some(&mut app(None)), std::ptr::null_mut());
    std::process::exit(code.max(0));
}

#[cfg(target_os = "macos")]
fn load_library(helper: bool) -> anyhow::Result<library_loader::LibraryLoader> {
    let program = std::env::current_exe()?;
    let framework = program
        .parent()
        .context("the program has no folder")?
        .join(if helper { "../../.." } else { "../Frameworks" })
        .join("Chromium Embedded Framework.framework");
    ensure!(framework.exists(), "the browser is missing; run the engine from its app, built with `cargo xtask build`");
    let library = library_loader::LibraryLoader::new(&program, helper);
    ensure!(library.load(), "the browser framework could not be loaded");
    Ok(library)
}

fn path_string(path: &std::path::Path) -> CefString {
    path.to_string_lossy().as_ref().into()
}

fn app(engine: Option<Arc<Engine<Host>>>) -> App {
    // Chromium asks for this handler again and again, but every page is tied to
    // the router it started with, so there must only be one.
    EngineApp::new(engine, PageProcessHandler::new(RendererSideRouter::new(bridge_config())))
}

wrap_app! {
    struct EngineApp {
        // Only the main process has an engine.
        engine: Option<Arc<Engine<Host>>>,
        pages: RenderProcessHandler,
    }

    impl App {
        fn on_before_command_line_processing(&self, process_type: Option<&CefString>, command_line: Option<&mut CommandLine>) {
            let is_main = process_type.is_none_or(|name| name.to_string().is_empty());
            if let (true, Some(command_line)) = (is_main, command_line) {
                // The user presses play in the terminal, which Chromium can't see.
                command_line.append_switch_with_value(
                    Some(&"autoplay-policy".into()),
                    Some(&"no-user-gesture-required".into()),
                );
                command_line.append_switch_with_value(Some(&"renderer-process-limit".into()), Some(&PROCESS_LIMIT.into()));
                // The page is mostly hidden, but still has to answer at once.
                command_line.append_switch(Some(&"disable-background-timer-throttling".into()));
                for name in SWITCHES {
                    if std::env::args().any(|argument| argument.strip_prefix("--") == Some(name)) {
                        command_line.append_switch(Some(&name.into()));
                    }
                }
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            self.engine.clone().map(StartHandler::new)
        }

        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            Some(self.pages.clone())
        }
    }
}

wrap_browser_process_handler! {
    struct StartHandler {
        engine: Arc<Engine<Host>>,
    }

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            crate::player::open(&self.engine);
        }
    }
}

wrap_render_process_handler! {
    struct PageProcessHandler {
        router: Arc<RendererSideRouter>,
    }

    impl RenderProcessHandler {
        fn on_context_created(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, context: Option<&mut V8Context>) {
            self.router.on_context_created(browser.cloned(), frame.cloned(), context.cloned());
        }

        fn on_context_released(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, context: Option<&mut V8Context>) {
            self.router.on_context_released(browser.cloned(), frame.cloned(), context.cloned());
        }

        fn on_process_message_received(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            source_process: ProcessId,
            message: Option<&mut ProcessMessage>,
        ) -> i32 {
            self.router
                .on_process_message_received(browser.cloned(), frame.cloned(), Some(source_process), message.cloned())
                .into()
        }
    }
}
