//! The window on macOS, with the same browser that Safari uses.

use crate::{Cookie, END, session};
use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::{
    MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSMenu, NSMenuItem, NSWindow, NSWindowDelegate,
    NSWindowStyleMask,
};
use objc2_foundation::{
    NSArray, NSHTTPCookie, NSKeyValueObservingOptions, NSNotification, NSObject,
    NSObjectNSKeyValueObserverRegistration, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL, NSURLRequest,
    ns_string,
};
use objc2_web_kit::{
    WKNavigation, WKNavigationAction, WKNavigationDelegate, WKUIDelegate, WKWebView, WKWebViewConfiguration,
    WKWebsiteDataStore, WKWindowFeatures,
};
use std::{
    ffi::c_void,
    io::{Read, Write, stdin, stdout},
    process::exit,
    ptr::{NonNull, null_mut},
    thread,
};

const SIZE: NSSize = NSSize::new(520.0, 720.0);

define_class!(
    /// Hears what happens in the window.
    // SAFETY: NSObject has no demands on its subclasses, and there is no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct Watcher;

    unsafe impl NSObjectProtocol for Watcher {}

    unsafe impl NSWindowDelegate for Watcher {
        #[unsafe(method(windowWillClose:))]
        fn will_close(&self, _: &NSNotification) {
            exit(0);
        }
    }

    unsafe impl WKNavigationDelegate for Watcher {
        #[unsafe(method(webView:didCommitNavigation:))]
        fn did_commit(&self, view: &WKWebView, _: Option<&WKNavigation>) {
            show_address(view);
            finish_if_signed_in(view);
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, view: &WKWebView, _: Option<&WKNavigation>) {
            finish_if_signed_in(view);
        }
    }

    impl Watcher {
        /// Google changes to some of its pages without loading them.
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn address_changed(
            &self,
            _: Option<&NSString>,
            view: Option<&AnyObject>,
            _: Option<&AnyObject>,
            _: *mut c_void,
        ) {
            if let Some(view) = view.and_then(|view| view.downcast_ref()) {
                show_address(view);
            }
        }
    }

    unsafe impl WKUIDelegate for Watcher {
        /// Some companies open their own sign-in page in another window. Here, it
        /// takes the place of Google's.
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn open_window(
            &self,
            view: &WKWebView,
            _: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            _: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            // SAFETY: Called on the main thread, like everything here.
            unsafe { view.loadRequest(&action.request()) };
            None
        }
    }
);

/// The user can check who gets the password.
fn show_address(view: &WKWebView) {
    if let Some(window) = view.window() {
        // SAFETY: A plain getter, called on the main thread.
        let path = unsafe { view.URL() }.and_then(|address| address.path()).map(|path| path.to_string());
        let host = host(view);
        let is_refused = path.is_some_and(|path| crate::is_refusal(&path));
        window.setSubtitle(&NSString::from_str(if is_refused { crate::REFUSED } else { &host }));
    }
}

fn host(view: &WKWebView) -> String {
    // SAFETY: A plain getter, called on the main thread.
    let address = unsafe { view.URL() };
    address.and_then(|address| address.host()).map(|host| host.to_string()).unwrap_or_default()
}

/// Google only leads to YouTube Music once the sign-in is complete.
fn finish_if_signed_in(view: &WKWebView) {
    if host(view) != END {
        return;
    }
    let finish = RcBlock::new(|cookies: NonNull<NSArray<NSHTTPCookie>>| {
        // SAFETY: The system keeps the list alive while it calls this.
        let cookies = unsafe { cookies.as_ref() }.iter().map(|cookie| Cookie {
            domain: cookie.domain().to_string(),
            name: cookie.name().to_string(),
            value: cookie.value().to_string(),
        });
        if let Some(session) = session(cookies) {
            let is_told = writeln!(stdout(), "{session}").is_ok();
            exit(i32::from(!is_told));
        }
    });
    // SAFETY: The block has the right type, and runs on the main thread.
    unsafe { view.configuration().websiteDataStore().httpCookieStore().getAllCookies(&finish) };
}

/// Shows the window until the user has signed in or closed it.
pub fn open(start: &str) {
    let main_thread = MainThreadMarker::new().expect("the window belongs to the main thread");
    let application = NSApplication::sharedApplication(main_thread);
    application.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    application.setMainMenu(Some(&menu(main_thread)));
    // SAFETY: The class has no state of its own.
    let watcher: Retained<Watcher> = unsafe { msg_send![Watcher::alloc(main_thread), init] };

    let frame = NSRect::new(NSPoint::ZERO, SIZE);
    // SAFETY: Everything is used on the main thread, and with the right types.
    let (window, view) = unsafe {
        let configuration = WKWebViewConfiguration::new(main_thread);
        // Forgets everything when the window closes.
        configuration.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(main_thread));
        let view = WKWebView::initWithFrame_configuration(WKWebView::alloc(main_thread), frame, &configuration);
        view.setCustomUserAgent(Some(&NSString::from_str(ytmcli_protocol::SAFARI)));
        view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*watcher)));
        view.setUIDelegate(Some(ProtocolObject::from_ref(&*watcher)));
        let options = NSKeyValueObservingOptions::empty();
        view.addObserver_forKeyPath_options_context(&watcher, ns_string!("URL"), options, null_mut());

        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable;
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(main_thread),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        (window, view)
    };
    window.setTitle(&NSString::from_str("Sign in to ytmcli"));
    window.setDelegate(Some(ProtocolObject::from_ref(&*watcher)));
    window.setContentView(Some(&view));
    window.center();

    let address = NSURL::URLWithString(&NSString::from_str(start)).expect("the address is well-formed");
    // SAFETY: As above.
    unsafe { view.loadRequest(&NSURLRequest::requestWithURL(&address)) };
    come_to_front(&window);
    crate::is_open();
    listen();
    application.run();
}

fn come_to_front(window: &NSWindow) {
    window.makeKeyAndOrderFront(None);
    #[allow(deprecated, reason = "the replacement only asks, and the user just requested this window")]
    NSApplication::sharedApplication(window.mtm()).activateIgnoringOtherApps(true);
}

/// The engine sends a line to bring the window to the front. The window closes
/// together with the engine.
fn listen() {
    thread::spawn(|| {
        for byte in stdin().lock().bytes() {
            if byte.is_err() {
                break;
            }
            DispatchQueue::main().exec_async(|| {
                let main_thread = MainThreadMarker::new().expect("this runs on the main thread");
                if let Some(window) = NSApplication::sharedApplication(main_thread).windows().firstObject() {
                    come_to_front(&window);
                }
            });
        }
        exit(0);
    });
}

type Entry = (&'static str, Sel, &'static str);

/// Without a menu, the keys to copy and paste would do nothing.
fn menu(main_thread: MainThreadMarker) -> Retained<NSMenu> {
    let bar = NSMenu::new(main_thread);
    let menus: [(&str, &[Entry]); 2] = [
        ("ytmcli", &[("Close Window", sel!(performClose:), "w"), ("Quit", sel!(terminate:), "q")]),
        (
            "Edit",
            &[
                ("Undo", sel!(undo:), "z"),
                ("Redo", sel!(redo:), "Z"),
                ("Cut", sel!(cut:), "x"),
                ("Copy", sel!(copy:), "c"),
                ("Paste", sel!(paste:), "v"),
                ("Select All", sel!(selectAll:), "a"),
            ],
        ),
    ];
    for (title, entries) in menus {
        let menu = NSMenu::initWithTitle(NSMenu::alloc(main_thread), &NSString::from_str(title));
        for (name, action, key) in entries {
            let (name, key) = (NSString::from_str(name), NSString::from_str(key));
            // SAFETY: All of these are standard actions with one argument.
            unsafe { menu.addItemWithTitle_action_keyEquivalent(&name, Some(*action), &key) };
        }
        let item = NSMenuItem::new(main_thread);
        item.setSubmenu(Some(&menu));
        bar.addItem(&item);
    }
    bar
}
