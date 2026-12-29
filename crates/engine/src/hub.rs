//! What every terminal gets to hear.

use crate::youtube::lock;
use std::{
    collections::HashMap,
    sync::{Mutex, mpsc::Sender},
    time::{Duration, Instant},
};
use ytmcli_protocol::{EngineMessage, Player, Queue, Reply, Response, Session, VERSION};

/// How long the engine stays around when nothing plays and nobody is connected.
const IDLE_LIMIT: Duration = Duration::from_secs(30 * 60);

pub struct Hub {
    state: Mutex<State>,
}

struct State {
    session: Session,
    /// Whether the sign-in window is open. Terminals hear that instead.
    has_window: bool,
    player: Player,
    queue: Queue,
    clients: HashMap<u64, Client>,
    last_id: u64,
    last_active: Instant,
}

struct Client {
    sender: Sender<EngineMessage>,
    /// Whether this terminal shows the level meter.
    meter: bool,
}

impl Default for Hub {
    fn default() -> Self {
        let state = State {
            session: Session::Loading,
            has_window: false,
            player: Player::default(),
            queue: Queue::default(),
            clients: HashMap::new(),
            last_id: 0,
            last_active: Instant::now(),
        };
        Self { state: Mutex::new(state) }
    }
}

impl Hub {
    pub fn connect(&self, client: Sender<EngineMessage>) -> u64 {
        let mut state = lock(&self.state);
        let greeting = [
            EngineMessage::Hello { version: VERSION, app: env!("CARGO_PKG_VERSION").into() },
            EngineMessage::Session(state.session()),
            EngineMessage::Player(state.player.clone()),
            EngineMessage::Queue(state.queue.clone()),
        ];
        for message in greeting {
            let _ = client.send(message);
        }
        state.last_id += 1;
        let id = state.last_id;
        state.clients.insert(id, Client { sender: client, meter: false });
        id
    }

    pub fn disconnect(&self, client: u64) {
        let mut state = lock(&self.state);
        state.clients.remove(&client);
        state.last_active = Instant::now();
    }

    pub fn reply(&self, client: u64, id: u64, result: Result<Reply, String>) {
        if let Some(client) = lock(&self.state).clients.get(&client) {
            let _ = client.sender.send(EngineMessage::Response(Response { id, result }));
        }
    }

    pub fn status(&self) -> Reply {
        let state = lock(&self.state);
        Reply::Status { session: state.session(), player: state.player.clone() }
    }

    pub fn queue(&self) -> Reply {
        Reply::Queue(lock(&self.state).queue.clone())
    }

    pub fn set_session(&self, session: Session) {
        self.change_session(|state| state.session = session);
    }

    pub fn set_window(&self, is_open: bool) {
        self.change_session(|state| state.has_window = is_open);
    }

    fn change_session(&self, change: impl FnOnce(&mut State)) {
        let mut state = lock(&self.state);
        let before = state.session();
        change(&mut state);
        let session = state.session();
        if session != before {
            state.broadcast(&EngineMessage::Session(session));
        }
    }

    pub fn set_player(&self, player: Player) {
        let mut state = lock(&self.state);
        if state.player.playing || player.playing {
            state.last_active = Instant::now();
        }
        if state.player != player {
            state.player = player.clone();
            state.broadcast(&EngineMessage::Player(player));
        }
    }

    pub fn set_queue(&self, queue: Queue) {
        let mut state = lock(&self.state);
        if state.queue != queue {
            state.queue = queue.clone();
            state.broadcast(&EngineMessage::Queue(queue));
        }
    }

    // ---- The level meter ----

    pub fn set_meter(&self, client: u64, on: bool) {
        if let Some(client) = lock(&self.state).clients.get_mut(&client) {
            client.meter = on;
        }
    }

    /// The music is only measured while someone looks.
    pub fn has_meter(&self) -> bool {
        lock(&self.state).clients.values().any(|client| client.meter)
    }

    pub fn show_levels(&self, levels: &[u8]) {
        for client in lock(&self.state).clients.values().filter(|client| client.meter) {
            let _ = client.sender.send(EngineMessage::Levels(levels.into()));
        }
    }

    pub fn is_idle(&self) -> bool {
        let state = lock(&self.state);
        let is_used = !state.clients.is_empty() || state.player.playing || state.has_window;
        !is_used && state.last_active.elapsed() >= IDLE_LIMIT
    }
}

impl State {
    fn session(&self) -> Session {
        if self.has_window { Session::WindowOpen } else { self.session }
    }

    fn broadcast(&mut self, message: &EngineMessage) {
        self.clients.retain(|_, client| client.sender.send(message.clone()).is_ok());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn everyone_hears_about_changes_once() {
        let hub = Hub::default();
        let connect = || {
            let (send, receive) = channel();
            hub.connect(send);
            assert_eq!(receive.try_iter().count(), 4);
            receive
        };
        let clients = [connect(), connect()];
        let player = Player { playing: true, ..Player::default() };
        for _ in 0..2 {
            hub.set_player(player.clone());
            hub.set_session(Session::SignedOut);
            hub.set_queue(Queue::default());
        }
        for client in clients {
            let news: Vec<_> = client.try_iter().collect();
            assert_eq!(news, [EngineMessage::Player(player.clone()), EngineMessage::Session(Session::SignedOut)]);
        }
        assert!(!hub.is_idle());
    }

    #[test]
    fn an_open_window_hides_the_session() {
        let hub = Hub::default();
        let (send, receive) = channel();
        hub.connect(send);
        hub.set_session(Session::SignedOut);
        hub.set_window(true);
        hub.set_session(Session::SignedIn { premium: true });
        hub.set_window(false);
        let sessions = [Session::SignedOut, Session::WindowOpen, Session::SignedIn { premium: true }];
        assert_eq!(receive.try_iter().skip(4).collect::<Vec<_>>(), sessions.map(EngineMessage::Session));
    }

    #[test]
    fn answers_and_levels_only_reach_those_who_asked() {
        let hub = Hub::default();
        let ((send, first), (other, second)) = (channel(), channel());
        let id = hub.connect(send);
        hub.connect(other);
        assert!(!hub.has_meter());
        hub.set_meter(id, true);
        assert!(hub.has_meter());
        hub.show_levels(&[1, 2]);
        hub.reply(id, 7, Ok(Reply::Done));
        let answer = EngineMessage::Response(Response { id: 7, result: Ok(Reply::Done) });
        assert_eq!(first.try_iter().skip(4).collect::<Vec<_>>(), [EngineMessage::Levels(vec![1, 2]), answer]);
        assert_eq!(second.try_iter().count(), 4);
        hub.disconnect(id);
        assert!(!hub.has_meter());
        hub.reply(id, 8, Ok(Reply::Done));
    }
}
