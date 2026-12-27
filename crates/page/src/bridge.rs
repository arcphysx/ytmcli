//! Connects this module to the engine.

use crate::{dom, meter::Meter, music};
use js_sys::Function;
use std::cell::RefCell;
use wasm_bindgen::{JsCast, JsValue, prelude::*};
use ytmcli_protocol::{PageMessage, Player, Queue, Request, Response, decode, encode};

const REFRESH_MILLISECONDS: i32 = 500;
const METER_MILLISECONDS: i32 = 66;

thread_local! {
    static SEND: RefCell<Option<Function>> = const { RefCell::new(None) };
    static LAST: RefCell<(Player, Queue)> = RefCell::default();
    static METER: RefCell<Option<Meter>> = const { RefCell::new(None) };
}

/// Called once by the loader. `send` takes one text message for the engine.
#[wasm_bindgen]
pub fn start(send: Function) {
    SEND.set(Some(send));
    wasm_bindgen_futures::spawn_local(async {
        while !music::is_loaded() {
            dom::sleep(100).await;
        }
        post(&PageMessage::Ready { signed_in: music::is_signed_in(), premium: music::is_premium() });
        repeat(refresh, REFRESH_MILLISECONDS);
        repeat(measure, METER_MILLISECONDS);
    });
}

/// Called by the engine with an encoded [`Request`].
#[wasm_bindgen]
pub fn handle(request: String) {
    let Ok(Request { id, command }) = decode::<Request>(&request) else { return };
    wasm_bindgen_futures::spawn_local(async move {
        let result = music::run(command).await;
        // Show the effect at once instead of at the next refresh.
        refresh();
        post(&PageMessage::Response(Response { id, result }));
    });
}

fn repeat(task: fn(), milliseconds: i32) {
    let task = Closure::<dyn Fn()>::new(task).into_js_value();
    let _ = dom::window().set_interval_with_callback_and_timeout_and_arguments_0(task.unchecked_ref(), milliseconds);
}

pub fn set_meter(on: bool) {
    METER.set(on.then(Meter::default));
}

fn measure() {
    let levels = METER.with_borrow_mut(|meter| meter.as_mut()?.read());
    if let Some(levels) = levels {
        post(&PageMessage::Levels(levels));
    }
}

/// Reports whatever changed since the last time.
fn refresh() {
    let (player, queue) = (music::player(), music::queue());
    LAST.with_borrow_mut(|last| {
        if last.0 != player {
            post(&PageMessage::Player(player.clone()));
            last.0 = player;
        }
        if last.1 != queue {
            post(&PageMessage::Queue(queue.clone()));
            last.1 = queue;
        }
    });
}

fn post(message: &PageMessage) {
    SEND.with_borrow(|send| {
        if let Some(send) = send {
            let _ = send.call1(&JsValue::NULL, &encode(message).into());
        }
    });
}
