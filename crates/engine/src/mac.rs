//! What macOS needs from an app that embeds Chromium.

use cef::application_mac::{CefAppProtocol, CrAppControlProtocol, CrAppProtocol};
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, define_class, extern_methods, msg_send,
    rc::Retained,
    runtime::{Bool, NSObjectProtocol},
};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSEvent};
use std::cell::Cell;

#[derive(Default)]
struct EngineApplicationState {
    handling_event: Cell<bool>,
}

define_class!(
    /// Chromium asks the application whether it is in the middle of an event.
    #[unsafe(super(NSApplication))]
    #[ivars = EngineApplicationState]
    struct EngineApplication;

    impl EngineApplication {
        #[unsafe(method(sendEvent:))]
        unsafe fn send_event(&self, event: &NSEvent) {
            let before = self.ivars().handling_event.replace(true);
            let _: () = unsafe { msg_send![super(self), sendEvent: event] };
            self.ivars().handling_event.set(before);
        }

        /// The default would end the process without letting Chromium save.
        #[unsafe(method(terminate:))]
        unsafe fn terminate(&self, _sender: Option<&objc2::runtime::AnyObject>) {
            crate::window::quit();
        }
    }

    unsafe impl CrAppControlProtocol for EngineApplication {
        #[unsafe(method(setHandlingSendEvent:))]
        unsafe fn set_handling_send_event(&self, handling: Bool) {
            self.ivars().handling_event.set(handling.as_bool());
        }
    }

    unsafe impl CrAppProtocol for EngineApplication {
        #[unsafe(method(isHandlingSendEvent))]
        unsafe fn is_handling_send_event(&self) -> Bool {
            Bool::new(self.ivars().handling_event.get())
        }
    }

    unsafe impl CefAppProtocol for EngineApplication {}
);

impl EngineApplication {
    extern_methods! {
        #[unsafe(method(sharedApplication))]
        fn shared() -> Retained<Self>;
    }
}

/// Must run before anything else asks for the application object.
pub fn set_up_application() {
    let application = EngineApplication::shared();
    assert!(application.isKindOfClass(EngineApplication::class()), "another application object came first");
    show_in_dock(false);
}

/// The engine is only an app with a Dock icon while its window is open.
pub fn show_in_dock(visible: bool) {
    let Some(main_thread) = MainThreadMarker::new() else { return };
    let application = NSApplication::sharedApplication(main_thread);
    if visible {
        application.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        #[allow(deprecated, reason = "the replacement only asks, and the user just requested this window")]
        application.activateIgnoringOtherApps(true);
    } else {
        application.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    }
}
