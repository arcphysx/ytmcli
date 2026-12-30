//! The window on Linux, with WebKitGTK, which is also the browser of GNOME.

use crate::{Cookie, END, session};
use gtk4::{
    Widget, Window,
    gio::Cancellable,
    glib::{self, MainContext, MainLoop, Propagation, Uri, UriFlags, closure_local},
    prelude::*,
};
use std::{
    fs,
    io::{Read, Write, stdin, stdout},
    process::{Command, Stdio, exit},
    thread,
};
use webkit6::{LoadEvent, NavigationAction, NetworkSession, WebView, prelude::*};

/// Whether only programs that the administrator has named may use sandboxes.
const RESTRICTION: &str = "/proc/sys/kernel/apparmor_restrict_unprivileged_userns";

/// Shows the window until the user has signed in or closed it.
pub fn open(start: &str) {
    // WebKitGTK would show an empty window, or crash.
    if fs::read_to_string(RESTRICTION).is_ok_and(|text| text.trim() == "1") && !has_sandbox() {
        exit(ytmcli_protocol::NO_SANDBOX);
    }
    if let Err(error) = gtk4::init() {
        eprintln!("ytmcli-signin: {error}");
        exit(1);
    }
    // Forgets everything when the window closes.
    let view = WebView::builder().network_session(&NetworkSession::new_ephemeral()).build();
    let window = Window::builder().default_width(520).default_height(720).child(&view).build();
    show_address(&window, "");
    window.connect_close_request(|_| -> Propagation { exit(0) });

    // Google changes to some of its pages without loading them.
    let titled = window.clone();
    view.connect_uri_notify(move |view| {
        let host = host(view);
        let is_refused = view.uri().is_some_and(|address| crate::is_refusal(&address));
        show_address(&titled, if is_refused { crate::REFUSED } else { &host });
    });
    view.connect_load_changed(|view, event| {
        if matches!(event, LoadEvent::Committed | LoadEvent::Finished) {
            finish_if_signed_in(view);
        }
    });
    // Some companies open their own sign-in page in another window. Here, it
    // takes the place of Google's.
    let create = closure_local!(|view: WebView, mut action: NavigationAction| -> Option<Widget> {
        if let Some(request) = action.request() {
            view.load_request(&request);
        }
        None
    });
    view.connect_closure("create", false, create);

    view.load_uri(start);
    window.present();
    crate::is_open();
    listen();
    MainLoop::new(None, false).run();
}

/// Tries the program that WebKitGTK uses to keep web pages away from the user's files.
fn has_sandbox() -> bool {
    let mut trial = Command::new("bwrap");
    trial.args(["--ro-bind", "/", "/", "true"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    trial.status().is_ok_and(|status| status.success())
}

/// The user can check who gets the password.
fn show_address(window: &Window, host: &str) {
    let separator = if host.is_empty() { "" } else { " · " };
    window.set_title(Some(&format!("{host}{separator}Sign in to ytmcli")));
}

fn host(view: &WebView) -> String {
    let address = view.uri().and_then(|address| Uri::parse(&address, UriFlags::NONE).ok());
    address.and_then(|address| address.host()).map(Into::into).unwrap_or_default()
}

/// Google only leads to YouTube Music once the sign-in is complete.
fn finish_if_signed_in(view: &WebView) {
    let cookies = view.network_session().and_then(|session| session.cookie_manager());
    let Some(cookies) = cookies.filter(|_| host(view) == END) else { return };
    cookies.cookies(&format!("https://{END}/"), Cancellable::NONE, |cookies| {
        let cookies = cookies.unwrap_or_default().into_iter().map(|mut cookie| Cookie {
            domain: cookie.domain().unwrap_or_default().into(),
            name: cookie.name().unwrap_or_default().into(),
            value: cookie.value().unwrap_or_default().into(),
        });
        if let Some(session) = session(cookies) {
            let is_told = writeln!(stdout(), "{session}").is_ok();
            exit(i32::from(!is_told));
        }
    });
}

/// The engine sends a line to bring the window to the front. The window closes
/// together with the engine.
fn listen() {
    thread::spawn(|| {
        for byte in stdin().lock().bytes() {
            if byte.is_err() {
                break;
            }
            MainContext::default().invoke(|| {
                for window in Window::list_toplevels() {
                    if let Ok(window) = window.downcast::<Window>() {
                        window.present();
                    }
                }
            });
        }
        exit(0);
    });
}
