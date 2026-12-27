//! What the engine knows, and who needs to hear about it.
//!
//! Nothing here depends on the browser, so all of it can be tested without one.

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, mpsc::Sender},
    time::{Duration, Instant},
};
use ytmcli_protocol::{
    Command, EngineMessage, PageMessage, Player, Queue, Reply, Request, Response, Session, VERSION, decode,
};

/// How long the engine stays around when nothing plays and nobody is connected.
const IDLE_LIMIT: Duration = Duration::from_secs(30 * 60);

/// What the engine asks of the browser.
pub trait Browser: Send + Sync {
    fn send_to_page(&self, request: Request);
    fn sign_in(&self);
    fn show_window(&self);
    fn sign_out(&self);
    fn quit(&self);
}

pub struct Engine<B> {
    pub browser: B,
    state: Mutex<State>,
}

struct State {
    /// What the page says. While the window is open, terminals hear that instead.
    page_session: Session,
    window_open: bool,
    quitting: bool,
    player: Player,
    queue: Queue,
    page_ready: bool,
    clients: HashMap<u64, Client>,
    /// Requests the page is working on: page request ID to client and its request ID.
    running: HashMap<u64, (u64, u64)>,
    /// Requests that arrived before the page was ready.
    waiting: Vec<Request>,
    last_id: u64,
    last_active: Instant,
}

struct Client {
    sender: Sender<EngineMessage>,
    /// Whether this terminal shows the level meter.
    meter: bool,
}

impl<B: Browser> Engine<B> {
    pub fn new(browser: B) -> Self {
        let state = State {
            page_session: Session::Loading,
            window_open: false,
            quitting: false,
            player: Player::default(),
            queue: Queue::default(),
            page_ready: false,
            clients: HashMap::new(),
            running: HashMap::new(),
            waiting: Vec::new(),
            last_id: 0,
            last_active: Instant::now(),
        };
        Self { browser, state: Mutex::new(state) }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    // ---- Terminals ----

    pub fn connect(&self, client: Sender<EngineMessage>) -> u64 {
        let mut state = self.state();
        let id = state.next_id();
        let greeting = [
            EngineMessage::Hello { version: VERSION, app: env!("CARGO_PKG_VERSION").into() },
            EngineMessage::Session(state.session()),
            EngineMessage::Player(state.player.clone()),
            EngineMessage::Queue(state.queue.clone()),
        ];
        for message in greeting {
            let _ = client.send(message);
        }
        state.clients.insert(id, Client { sender: client, meter: false });
        id
    }

    pub fn disconnect(&self, client: u64) {
        let mut state = self.state();
        let had_meter = state.has_meter();
        state.clients.remove(&client);
        state.last_active = Instant::now();
        self.update_meter(state, had_meter);
    }

    /// The page only measures the music while someone looks.
    fn update_meter(&self, mut state: MutexGuard<'_, State>, before: bool) {
        let wanted = state.has_meter();
        if wanted != before && state.page_ready {
            let id = state.next_id();
            drop(state);
            self.browser.send_to_page(Request { id, command: Command::Meter(wanted) });
        }
    }

    pub fn request(&self, client: u64, Request { id, command }: Request) {
        let mut state = self.state();
        let reply = match command {
            Command::Status => Reply::Status { session: state.session(), player: state.player.clone() },
            Command::Queue => Reply::Queue(state.queue.clone()),
            Command::Meter(on) => {
                let before = state.has_meter();
                if let Some(client) = state.clients.get_mut(&client) {
                    client.meter = on;
                }
                state.reply(client, id, Ok(Reply::Done));
                return self.update_meter(state, before);
            }
            Command::SignIn | Command::ShowWindow | Command::SignOut | Command::Quit => {
                state.reply(client, id, Ok(Reply::Done));
                // The browser may call back into this object.
                drop(state);
                return match command {
                    Command::SignIn => self.browser.sign_in(),
                    Command::ShowWindow => self.browser.show_window(),
                    Command::SignOut => self.browser.sign_out(),
                    _ => self.quit(),
                };
            }
            command => {
                let page_id = state.next_id();
                state.running.insert(page_id, (client, id));
                let request = Request { id: page_id, command };
                match state.page_session {
                    _ if state.page_ready => {
                        drop(state);
                        self.browser.send_to_page(request);
                    }
                    Session::Offline => state.fail_all("YouTube Music can't be reached. Check your connection."),
                    Session::NeedsAttention => {
                        state.fail_all("Google is asking you something first. Run `ytm window` to answer it.");
                    }
                    _ => state.waiting.push(request),
                }
                return;
            }
        };
        state.reply(client, id, Ok(reply));
    }

    // ---- The page ----

    pub fn page_message(&self, text: &str) {
        let Ok(message) = decode::<PageMessage>(text) else { return };
        let mut state = self.state();
        match message {
            PageMessage::Ready { signed_in, premium } => {
                state.page_ready = true;
                state.set_session(if signed_in { Session::SignedIn { premium } } else { Session::SignedOut });
                let mut waiting = std::mem::take(&mut state.waiting);
                if state.has_meter() {
                    waiting.push(Request { id: state.next_id(), command: Command::Meter(true) });
                }
                drop(state);
                waiting.into_iter().for_each(|request| self.browser.send_to_page(request));
            }
            PageMessage::Response(Response { id, result }) => {
                if let Some((client, id)) = state.running.remove(&id) {
                    state.reply(client, id, result);
                }
            }
            PageMessage::Player(player) => {
                if state.player.playing || player.playing {
                    state.last_active = Instant::now();
                }
                state.player = player.clone();
                state.broadcast(&EngineMessage::Player(player));
            }
            PageMessage::Queue(queue) => {
                state.queue = queue.clone();
                state.broadcast(&EngineMessage::Queue(queue));
            }
            PageMessage::Levels(levels) => {
                for client in state.clients.values().filter(|client| client.meter) {
                    let _ = client.sender.send(EngineMessage::Levels(levels.clone()));
                }
            }
        }
    }

    /// The page is gone: it is reloading, or it crashed.
    pub fn page_lost(&self) {
        let mut state = self.state();
        if state.page_ready {
            state.fail_all("YouTube Music reloaded. Try again.");
        }
        state.page_ready = false;
        state.player = Player::default();
        state.queue = Queue::default();
        let (player, queue) = (state.player.clone(), state.queue.clone());
        state.broadcast(&EngineMessage::Player(player));
        state.broadcast(&EngineMessage::Queue(queue));
        state.set_session(Session::Loading);
    }

    pub fn set_session(&self, session: Session) {
        let mut state = self.state();
        match session {
            Session::Offline => state.fail_all("YouTube Music can't be reached. Check your connection."),
            Session::NeedsAttention => {
                state.fail_all("Google is asking you something first. Run `ytm window` to answer it.");
            }
            _ => {}
        }
        state.set_session(session);
    }

    pub fn window_opened(&self) {
        self.state().change_session(|state| state.window_open = true);
    }

    /// The window closed. When the user changed something there, the page is
    /// about to load again.
    pub fn window_closed(&self, changed: bool) {
        self.state().change_session(|state| {
            state.window_open = false;
            if changed {
                state.page_session = Session::Loading;
            }
        });
    }

    pub fn quit(&self) {
        self.state().quitting = true;
        self.browser.quit();
    }

    /// Chromium takes a moment to shut down. Nobody new should connect by then.
    pub fn is_quitting(&self) -> bool {
        self.state().quitting
    }

    pub fn is_idle(&self) -> bool {
        let state = self.state();
        state.clients.is_empty()
            && !state.player.playing
            && !state.window_open
            && state.last_active.elapsed() >= IDLE_LIMIT
    }
}

impl State {
    fn next_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    fn reply(&mut self, client: u64, id: u64, result: Result<Reply, String>) {
        if let Some(client) = self.clients.get(&client) {
            let _ = client.sender.send(EngineMessage::Response(Response { id, result }));
        }
    }

    fn broadcast(&mut self, message: &EngineMessage) {
        self.clients.retain(|_, client| client.sender.send(message.clone()).is_ok());
    }

    fn has_meter(&self) -> bool {
        self.clients.values().any(|client| client.meter)
    }

    fn session(&self) -> Session {
        if self.window_open { Session::WindowOpen } else { self.page_session }
    }

    fn set_session(&mut self, session: Session) {
        self.change_session(|state| state.page_session = session);
    }

    fn change_session(&mut self, change: impl FnOnce(&mut Self)) {
        let before = self.session();
        change(self);
        if self.session() != before {
            self.broadcast(&EngineMessage::Session(self.session()));
        }
    }

    fn fail_all(&mut self, reason: &str) {
        self.waiting.clear();
        for (client, id) in std::mem::take(&mut self.running).into_values() {
            self.reply(client, id, Err(reason.into()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, channel};
    use ytmcli_protocol::encode;

    #[derive(Default)]
    struct FakeBrowser(Mutex<Vec<String>>);

    impl FakeBrowser {
        fn log(&self, text: String) {
            self.0.lock().unwrap().push(text);
        }
        fn take(&self) -> Vec<String> {
            std::mem::take(&mut self.0.lock().unwrap())
        }
    }

    impl Browser for FakeBrowser {
        fn send_to_page(&self, request: Request) {
            self.log(format!("page {} {:?}", request.id, request.command));
        }
        fn sign_in(&self) {
            self.log("sign in".into());
        }
        fn show_window(&self) {
            self.log("window".into());
        }
        fn sign_out(&self) {
            self.log("sign out".into());
        }
        fn quit(&self) {
            self.log("quit".into());
        }
    }

    fn engine() -> (Engine<FakeBrowser>, u64, Receiver<EngineMessage>) {
        let engine = Engine::new(FakeBrowser::default());
        let (send, receive) = channel();
        let client = engine.connect(send);
        assert_eq!(receive.try_iter().count(), 4);
        (engine, client, receive)
    }

    fn ready(engine: &Engine<FakeBrowser>) {
        engine.page_message(&encode(&PageMessage::Ready { signed_in: false, premium: false }));
    }

    fn responses(receive: &Receiver<EngineMessage>) -> Vec<Response> {
        receive.try_iter().filter_map(|m| if let EngineMessage::Response(r) = m { Some(r) } else { None }).collect()
    }

    #[test]
    fn requests_wait_for_the_page_and_answers_find_their_sender() {
        let (engine, client, receive) = engine();
        engine.request(client, Request { id: 42, command: Command::Next });
        assert!(engine.browser.take().is_empty());
        ready(&engine);
        assert_eq!(engine.browser.take(), ["page 2 Next"]);
        engine.page_message(&encode(&PageMessage::Response(Response { id: 2, result: Ok(Reply::Done) })));
        assert_eq!(responses(&receive), [Response { id: 42, result: Ok(Reply::Done) }]);
    }

    #[test]
    fn a_reload_fails_running_requests() {
        let (engine, client, receive) = engine();
        ready(&engine);
        engine.request(client, Request { id: 1, command: Command::Play });
        engine.page_lost();
        assert!(responses(&receive)[0].result.is_err());
        // A late answer from the old page goes nowhere.
        engine.page_message(&encode(&PageMessage::Response(Response { id: 2, result: Ok(Reply::Done) })));
        assert!(responses(&receive).is_empty());
    }

    #[test]
    fn the_first_load_keeps_waiting_requests() {
        let (engine, client, receive) = engine();
        engine.request(client, Request { id: 1, command: Command::Play });
        engine.page_lost();
        ready(&engine);
        assert_eq!(engine.browser.take(), ["page 2 Play"]);
        assert!(responses(&receive).is_empty());
    }

    #[test]
    fn being_offline_is_reported_instead_of_waiting() {
        let (engine, client, receive) = engine();
        engine.request(client, Request { id: 1, command: Command::Play });
        engine.set_session(Session::Offline);
        engine.request(client, Request { id: 2, command: Command::Play });
        let failed: Vec<_> = responses(&receive).into_iter().map(|r| (r.id, r.result.is_err())).collect();
        assert_eq!(failed, [(1, true), (2, true)]);
    }

    #[test]
    fn sign_in_goes_to_the_browser_and_never_to_the_page() {
        let (engine, client, receive) = engine();
        ready(&engine);
        engine.request(client, Request { id: 1, command: Command::SignIn });
        assert_eq!(engine.browser.take(), ["sign in"]);
        assert_eq!(responses(&receive).len(), 1);
    }

    #[test]
    fn the_window_hides_what_the_page_says_until_it_closes() {
        let (engine, _, receive) = engine();
        engine.window_opened();
        ready(&engine);
        engine.window_closed(false);
        // After a sign-in, the page loads again before it knows the user.
        engine.window_opened();
        engine.window_closed(true);
        engine.page_message(&encode(&PageMessage::Ready { signed_in: true, premium: true }));
        let sessions =
            receive.try_iter().filter_map(|m| if let EngineMessage::Session(s) = m { Some(s) } else { None });
        use Session::{Loading, SignedIn, SignedOut, WindowOpen};
        assert_eq!(
            sessions.collect::<Vec<_>>(),
            [WindowOpen, SignedOut, WindowOpen, Loading, SignedIn { premium: true }]
        );
    }

    #[test]
    fn the_page_measures_only_while_someone_looks() {
        let (engine, client, receive) = engine();
        let (send, other) = channel();
        let second = engine.connect(send);
        engine.request(client, Request { id: 1, command: Command::Meter(true) });
        assert!(engine.browser.take().is_empty());
        ready(&engine);
        assert_eq!(engine.browser.take(), ["page 3 Meter(true)"]);
        engine.request(second, Request { id: 1, command: Command::Meter(true) });
        engine.request(client, Request { id: 2, command: Command::Meter(false) });
        assert!(engine.browser.take().is_empty());
        receive.try_iter().count();
        other.try_iter().count();
        engine.page_message(&encode(&PageMessage::Levels(vec![1, 2])));
        assert_eq!(receive.try_iter().count(), 0);
        assert_eq!(other.try_iter().collect::<Vec<_>>(), [EngineMessage::Levels(vec![1, 2])]);
        engine.disconnect(second);
        assert_eq!(engine.browser.take(), ["page 4 Meter(false)"]);
    }

    #[test]
    fn everyone_hears_about_changes() {
        let (engine, _, first) = engine();
        let (send, second) = channel();
        engine.connect(send);
        second.try_iter().count();
        let player = Player { playing: true, ..Player::default() };
        engine.page_message(&encode(&PageMessage::Player(player.clone())));
        for receive in [first, second] {
            assert_eq!(receive.try_iter().collect::<Vec<_>>(), [EngineMessage::Player(player.clone())]);
        }
        assert!(!engine.is_idle());
    }
}
