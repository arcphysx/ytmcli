//! Knows how the YouTube Music page is built. When Google changes the page,
//! this is the file to fix.

use crate::{
    dom::{self, call, click, find, find_all, find_all_in, find_in, get, get_text, is_visible, text, text_in},
    parse,
};
use js_sys::JSON;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{CustomEvent, CustomEventInit, Element, HtmlMediaElement};
use ytmcli_protocol::{Command, Player, Playlist, Queue, Repeat, Reply, Track};

/// Limits search results to songs. This is what the page's "Songs" filter sends.
const SONGS_ONLY: &str = "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D";
const LIBRARY_PLAYLISTS: &str = "FEmusic_liked_playlists";

const SONG_ROWS: &str = "ytmusic-search-page ytmusic-shelf-renderer ytmusic-responsive-list-item-renderer";
const PLAYLIST_ROWS: &str = "ytmusic-playlist-shelf-renderer ytmusic-responsive-list-item-renderer";
const PLAYLIST_TILES: &str = "ytmusic-browse-response ytmusic-two-row-item-renderer";
const QUEUE_ROWS: &str = "ytmusic-player-queue ytmusic-player-queue-item";

const POLL_MILLISECONDS: i32 = 150;
const TIMEOUT_MILLISECONDS: i32 = 12_000;

pub fn is_loaded() -> bool {
    find("ytmusic-app-layout").is_some() && get(&dom::window(), "ytcfg").is_some()
}

pub fn is_signed_in() -> bool {
    let config = get(&dom::window(), "ytcfg");
    let value = config.and_then(|config| call(&config, "get", &["LOGGED_IN".into()]));
    value.is_some_and(|value| value.is_truthy())
}

pub fn is_premium() -> bool {
    let config = get(&dom::window(), "ytcfg");
    config.and_then(|config| call(&config, "get", &["IS_SUBSCRIBER".into()])).is_some_and(|value| value.is_truthy())
}

pub async fn run(command: Command) -> Result<Reply, String> {
    match command {
        Command::Play => return resume().await,
        Command::Toggle if !player().playing => return resume().await,
        Command::Pause | Command::Toggle => pause().await?,
        Command::Next => skip(Skip::Next)?,
        Command::Previous => skip(Skip::Previous)?,
        Command::SeekTo(seconds) => seek(seconds)?,
        Command::SeekBy(seconds) => seek(player().position + seconds)?,
        Command::SetVolume(volume) => set_volume(volume)?,
        Command::Shuffle => press(control(Control::Shuffle), "shuffle")?,
        Command::Repeat => press(control(Control::Repeat), "repeat")?,
        Command::Search(query) => return search(&query).await,
        Command::Playlists => return playlists().await,
        Command::OpenPlaylist(id) => return open_playlist(&id).await,
        Command::PlayPlaylist(id) => {
            play(&format!(r#"{{"watchPlaylistEndpoint":{{"playlistId":{}}}}}"#, quote(&id))).await?
        }
        Command::PlayTrack { id, playlist } => {
            let playlist = playlist.map(|id| format!(r#","playlistId":{}"#, quote(&id))).unwrap_or_default();
            play(&format!(r#"{{"watchEndpoint":{{"videoId":{}{playlist}}}}}"#, quote(&id))).await?;
        }
        Command::PlayQueueItem(at) => play_queue_item(at)?,
        Command::Lyrics(id) => return lyrics(&id).await,
        Command::Meter(on) => crate::bridge::set_meter(on),
        Command::Status | Command::Queue | Command::SignIn | Command::SignOut | Command::ShowWindow | Command::Quit => {
            return Err("the engine handles this command itself".into());
        }
    }
    Ok(Reply::Done)
}

// ---- Reading the player ----

fn movie_player() -> Option<Element> {
    find("#movie_player")
}

pub fn media() -> Option<HtmlMediaElement> {
    find("#movie_player video, video")?.dyn_into().ok()
}

pub fn player() -> Player {
    let (Some(element), Some(media)) = (movie_player(), media()) else { return Player::default() };
    let ad = element.class_list().contains("ad-showing");
    let details = call(&element, "getVideoData", &[]);
    let id = details.as_ref().map(|details| get_text(details, "video_id")).unwrap_or_default();
    let number = |method| call(&element, method, &[]).and_then(|value| value.as_f64());
    // While an advert runs, the media element describes the advert.
    let (position, duration) = if ad {
        (media.current_time(), media.duration())
    } else {
        (number("getCurrentTime").unwrap_or_default(), number("getDuration").unwrap_or_default())
    };
    Player {
        track: details.filter(|_| !id.is_empty()).map(|details| now_playing(id, &details, ad)),
        playing: !media.paused() && !media.ended(),
        position: (finite(position) * 10.0).round() / 10.0,
        duration: finite(duration).round(),
        volume: number("getVolume").map(|volume| volume.clamp(0.0, 100.0) as u8).unwrap_or_default(),
        ad,
        shuffle: control(Control::Shuffle).and_then(|button| pressed(&button)),
        repeat: repeat_mode(),
    }
}

fn finite(seconds: f64) -> f64 {
    if seconds.is_finite() { seconds.max(0.0) } else { 0.0 }
}

fn now_playing(id: String, details: &JsValue, ad: bool) -> Track {
    // The queue has the full artist list. The media session has the album, but
    // describes the advert while one runs.
    let row = queue_rows().into_iter().find(|row| row.has_attribute("selected")).map(|row| queue_track(&row));
    let session = get(&dom::window(), "navigator")
        .and_then(|navigator| get(&navigator, "mediaSession"))
        .and_then(|session| get(&session, "metadata"));
    let session = session.filter(|_| !ad);
    let from_session = |name| session.as_ref().map(|session| get_text(session, name)).unwrap_or_default();
    let first = |options: [String; 3]| options.into_iter().find(|text| !text.is_empty()).unwrap_or_default();
    let row = row.filter(|row| row.id.is_empty() || row.id == id).unwrap_or_default();
    Track {
        title: first([row.title, get_text(details, "title"), from_session("title")]),
        artist: first([row.artist, from_session("artist"), get_text(details, "author")]),
        album: from_session("album"),
        length: row.length,
        id,
    }
}

fn queue_rows() -> Vec<Element> {
    // A song with a video version appears twice, once hidden as its counterpart.
    let is_counterpart = |row: &Element| row.closest("#counterpart-renderer").ok().flatten().is_some();
    find_all(QUEUE_ROWS).into_iter().filter(|row| !is_counterpart(row)).collect()
}

fn queue_track(row: &Element) -> Track {
    Track {
        id: get(row, "data").map(|data| get_text(&data, "videoId")).unwrap_or_default(),
        title: text_in(row, ".song-title"),
        artist: text_in(row, ".byline"),
        album: String::new(),
        length: text_in(row, ".duration"),
    }
}

pub fn queue() -> Queue {
    let rows = queue_rows();
    Queue {
        current: rows.iter().position(|row| row.has_attribute("selected")),
        tracks: rows.iter().map(queue_track).collect(),
    }
}

// ---- Player controls ----

#[derive(Clone, Copy)]
enum Control {
    Shuffle,
    Previous,
    Next,
    Repeat,
}

/// Finds a player button. Google serves two versions of the player bar.
fn control(control: Control) -> Option<Element> {
    let (class, place) = match control {
        Control::Shuffle => (".shuffle", 0),
        Control::Previous => (".previous-button", 1),
        Control::Next => (".next-button", 3),
        Control::Repeat => (".repeat", 4),
    };
    if let Some(button) = find(&format!("ytmusic-player-bar {class}")) {
        return Some(button);
    }
    // The newer bar has no names for its buttons, only a fixed order. Buttons
    // meant for podcasts are present but hidden.
    let buttons = find_all("ytmusic-wiz-player-controls button");
    let mut buttons: Vec<_> = buttons.into_iter().filter(is_visible).collect();
    (buttons.len() == 5).then(|| buttons.swap_remove(place))
}

fn pressed(button: &Element) -> Option<bool> {
    button.get_attribute("aria-pressed").map(|pressed| pressed == "true")
}

fn repeat_mode() -> Option<Repeat> {
    if let Some(mode) = find("ytmusic-player-bar").and_then(|bar| bar.get_attribute("repeat-mode")) {
        return parse::repeat(&mode);
    }
    parse::repeat(&control(Control::Repeat)?.get_attribute("aria-label")?)
}

fn press(button: Option<Element>, name: &str) -> Result<(), String> {
    match button {
        Some(button) if click(&button) => Ok(()),
        _ => Err(format!("YouTube Music is not showing its {name} button right now")),
    }
}

enum Skip {
    Previous,
    Next,
}

fn skip(direction: Skip) -> Result<(), String> {
    let button = match direction {
        Skip::Previous => control(Control::Previous),
        Skip::Next => control(Control::Next),
    };
    if button.is_some_and(|button| click(&button)) {
        return Ok(());
    }
    // Without a button, pick the neighbour in the queue.
    let current = queue().current.ok_or("nothing is playing")?;
    let target = match direction {
        Skip::Previous => current.checked_sub(1),
        Skip::Next => current.checked_add(1),
    };
    play_queue_item(target.ok_or("this is the first song in the queue")?)
}

fn play_queue_item(at: usize) -> Result<(), String> {
    let row = queue_rows().into_iter().nth(at).ok_or("the queue has no such song")?;
    press(find_in(&row, "ytmusic-play-button-renderer"), "play")
}

fn control_player(method: &str, arguments: &[JsValue]) -> Result<(), String> {
    let player = movie_player().filter(|_| player().track.is_some()).ok_or("nothing is playing")?;
    call(&player, method, arguments).map(drop).ok_or_else(|| "YouTube Music's player did not respond".into())
}

async fn resume() -> Result<Reply, String> {
    control_player("playVideo", &[])?;
    wait_until(3_000, || player().playing).await.ok_or("YouTube Music did not start playing")?;
    Ok(Reply::Done)
}

async fn pause() -> Result<(), String> {
    control_player("pauseVideo", &[])?;
    let stopped = wait_until(1_500, || !player().playing).await;
    stopped.ok_or_else(|| {
        let reason = if player().ad { "an advert can't be paused" } else { "YouTube Music did not pause" };
        reason.to_owned()
    })
}

fn seek(seconds: f64) -> Result<(), String> {
    let state = player();
    if state.ad {
        return Err("an advert can't be skipped through".into());
    }
    // Landing exactly on the end would skip the song.
    let seconds = seconds.clamp(0.0, (state.duration - 1.0).max(0.0));
    control_player("seekTo", &[seconds.into(), true.into()])
}

fn set_volume(volume: u8) -> Result<(), String> {
    control_player("setVolume", &[volume.min(100).into()])?;
    control_player(if volume == 0 { "mute" } else { "unMute" }, &[])
}

// ---- Moving around the page ----

fn quote(text: &str) -> String {
    ytmcli_protocol::encode(&text)
}

/// Asks the page to open something, exactly as one of its own links would. The
/// music keeps playing, because the page never reloads.
fn navigate(endpoint: &str) -> Result<(), String> {
    let failed = |_| "YouTube Music did not accept the request".to_owned();
    let detail = js_sys::Object::new();
    js_sys::Reflect::set(&detail, &"endpoint".into(), &JSON::parse(endpoint).map_err(failed)?).map_err(failed)?;
    let options = CustomEventInit::new();
    options.set_bubbles(true);
    options.set_composed(true);
    options.set_detail(&detail);
    let event = CustomEvent::new_with_event_init_dict("yt-navigate", &options).map_err(failed)?;
    find("ytmusic-app").ok_or("YouTube Music is not ready yet")?.dispatch_event(&event).map(drop).map_err(failed)
}

async fn wait_until(timeout: i32, mut ready: impl FnMut() -> bool) -> Option<()> {
    for _ in 0..timeout / POLL_MILLISECONDS {
        if ready() {
            return Some(());
        }
        dom::sleep(POLL_MILLISECONDS).await;
    }
    None
}

async fn play(endpoint: &str) -> Result<(), String> {
    let before = player().track.map(|track| track.id);
    navigate(endpoint)?;
    // Choosing the current song again restarts it without changing its ID.
    let restarted = |state: &Player| state.playing && state.position < 3.0;
    let started = wait_until(TIMEOUT_MILLISECONDS, || {
        let state = player();
        let changed = state.track.as_ref().map(|track| &track.id) != before.as_ref();
        state.track.is_some() && (changed || restarted(&state))
    });
    started.await.ok_or_else(|| "YouTube Music did not start this. It may need Premium or a sign-in.".into())
}

/// Opens a page and returns its items once the new ones have settled.
async fn open<T: PartialEq>(endpoint: &str, read: impl Fn() -> Vec<T>) -> Result<Vec<T>, String> {
    let before = read();
    navigate(endpoint)?;
    let mut last = Vec::new();
    let mut polls = 0;
    let settled = wait_until(TIMEOUT_MILLISECONDS, || {
        polls += 1;
        let items = read();
        // The same page may be opened twice, so old items count after a while.
        let fresh = items != before || polls > 2_000 / POLL_MILLISECONDS;
        let settled = !items.is_empty() && fresh && items == last;
        last = items;
        settled
    });
    settled.await.ok_or("YouTube Music showed nothing here")?;
    Ok(last)
}

fn row_track(row: &Element) -> Option<Track> {
    let title = find_in(row, ".title-column .title, .title")?;
    let link = find_in(&title, "a").and_then(|link| link.get_attribute("href")).unwrap_or_default();
    let details = find_all_in(
        row,
        ".secondary-flex-columns yt-formatted-string, .fixed-columns yt-formatted-string, .fixed-column",
    );
    let details: Vec<_> = details.iter().map(text).collect();
    // Songs that can't be played have no link.
    let id = parse::query_param(&link, "v")?;
    Some(parse::track(id, &text(&title), &details))
}

fn tracks(selector: &str) -> Vec<Track> {
    find_all(selector).iter().filter(|row| is_visible(row)).filter_map(row_track).collect()
}

async fn search(query: &str) -> Result<Reply, String> {
    let endpoint = format!(r#"{{"searchEndpoint":{{"query":{},"params":"{SONGS_ONLY}"}}}}"#, quote(query));
    let tracks = open(&endpoint, || tracks(SONG_ROWS)).await.map_err(|_| "no songs found")?;
    Ok(Reply::Tracks { title: query.into(), tracks })
}

fn playlist_tiles() -> Vec<Playlist> {
    let read = |tile: &Element| {
        let link = find_in(tile, "a[href*='list=']")?.get_attribute("href")?;
        let id = parse::query_param(&link, "list")?.to_owned();
        Some(Playlist { id, title: text_in(tile, ".title"), detail: text_in(tile, ".subtitle") })
    };
    find_all(PLAYLIST_TILES).iter().filter(|tile| is_visible(tile)).filter_map(read).collect()
}

async fn playlists() -> Result<Reply, String> {
    if !is_signed_in() {
        return Err("sign in to see your playlists".into());
    }
    let endpoint = format!(r#"{{"browseEndpoint":{{"browseId":"{LIBRARY_PLAYLISTS}"}}}}"#);
    open(&endpoint, playlist_tiles).await.map(Reply::Playlists)
}

async fn open_playlist(id: &str) -> Result<Reply, String> {
    let endpoint = format!(r#"{{"browseEndpoint":{{"browseId":{}}}}}"#, quote(&format!("VL{id}")));
    let tracks = open(&endpoint, || tracks(PLAYLIST_ROWS)).await?;
    let headers = find_all("ytmusic-responsive-header-renderer h1");
    let title = headers.iter().find(|header| is_visible(header)).map(text).unwrap_or_default();
    Ok(Reply::Tracks { title, tracks })
}

// ---- Lyrics ----

/// Loads data the way the page does when someone opens one of its tabs.
async fn fetch(path: &str, name: &str, value: &str) -> Result<String, String> {
    let failed = || "YouTube Music did not answer".to_owned();
    let app = find("ytmusic-app").ok_or_else(failed)?;
    let network = get(&app, "networkManager").ok_or_else(failed)?;
    let body = js_sys::Object::new();
    js_sys::Reflect::set(&body, &name.into(), &value.into()).map_err(|_| failed())?;
    let promise = call(&network, "fetch", &[path.into(), body.into()]).ok_or_else(failed)?;
    let answer = JsFuture::from(js_sys::Promise::resolve(&promise)).await.map_err(|_| failed())?;
    JSON::stringify(&answer).ok().and_then(|text| text.as_string()).ok_or_else(failed)
}

async fn lyrics(id: &str) -> Result<Reply, String> {
    const NONE: &str = "YouTube Music has no lyrics for this song";
    let song = fetch("/next", "videoId", id).await?;
    let page = parse::lyrics_page(&song).ok_or(NONE)?;
    let answer = fetch("/browse", "browseId", &page).await?;
    parse::lyrics(&answer).map(Reply::Lyrics).ok_or_else(|| NONE.into())
}
