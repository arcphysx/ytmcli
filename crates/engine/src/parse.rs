//! Reads what YouTube Music's servers answer. When Google changes the answers,
//! this is the file to fix.

use crate::{codes::Codes, parts::Format};
use serde_json::Value;
use ytmcli_protocol::{Choice, Lyrics, Playlist, Track, Visibility};

/// A song, with what only the engine needs to know about it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    pub track: Track,
    /// The address of its picture.
    pub cover: String,
}

/// Part of a queue, as YouTube Music puts it together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    pub songs: Vec<Song>,
    pub current: usize,
    /// What to ask for to get the songs after these.
    pub more: Option<String>,
    /// It goes on for ever, unlike a playlist.
    pub is_endless: bool,
}

/// Songs with a heading, such as a playlist.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shelf {
    pub title: String,
    /// `None` unless the playlist is the user's own.
    pub visibility: Option<Visibility>,
    pub songs: Vec<Song>,
    pub more: Option<String>,
}

/// A song that YouTube Music agrees to play.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playable {
    /// Makes loud songs as quiet as the others, the way YouTube does it.
    pub gain: f32,
    pub track: Track,
}

/// Where the best sound of a song is: one large file.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    /// Lacks the codes.
    pub address: String,
    /// The codes as YouTube sent them, still to be solved.
    pub codes: Codes,
    /// What the address calls the signature.
    pub signature: String,
    /// The first and the last byte of the index.
    pub index: (u64, u64),
    pub size: u64,
    pub format: Format,
    pub bitrate: u64,
}

/// Who YouTube Music takes this engine for, for as long as it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Visitor {
    pub id: String,
    /// The version of the web page that goes with it.
    pub version: String,
    /// `None` unless the user is signed in.
    pub member: Option<Member>,
}

/// The account that the user has signed in with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    pub is_premium: bool,
    /// Which one, if the browser knew several.
    pub account: String,
    pub user: String,
    /// Another channel of the same account, if that was chosen.
    pub channel: String,
    /// Where YouTube's own web player is.
    pub player: String,
}

/// Everything called `name`, however deep inside.
fn find_all<'a>(value: &'a Value, name: &str) -> Vec<&'a Value> {
    fn walk<'a>(value: &'a Value, name: &str, found: &mut Vec<&'a Value>) {
        match value {
            Value::Object(fields) => {
                for (key, value) in fields {
                    if key == name { found.push(value) } else { walk(value, name, found) }
                }
            }
            Value::Array(items) => items.iter().for_each(|item| walk(item, name, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    walk(value, name, &mut found);
    found
}

fn list(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

fn text(value: Option<&Value>) -> String {
    if let Some(text) = value.and_then(|value| value.get("simpleText")?.as_str()) {
        return text.into();
    }
    let runs = list(value.and_then(|value| value.get("runs")));
    runs.iter().filter_map(|run| run.get("text")?.as_str()).collect()
}

fn string(value: &Value, path: &str) -> String {
    value.pointer(path).and_then(Value::as_str).unwrap_or_default().into()
}

/// Whether the text is a track length such as `3:34` or `1:02:03`.
fn is_length(text: &str) -> bool {
    let parts: Vec<_> = text.split(':').collect();
    (2..=3).contains(&parts.len())
        && (1..=2).contains(&parts[0].len())
        && parts[1..].iter().all(|part| part.len() == 2)
        && parts.iter().all(|part| part.bytes().all(|b| b.is_ascii_digit()))
}

/// The seconds in a text such as `3:34`.
pub fn seconds(length: &str) -> f64 {
    let part = |total: f64, part: &str| total * 60.0 + part.parse::<f64>().unwrap_or_default();
    if is_length(length) { length.split(':').fold(0.0, part) } else { 0.0 }
}

fn length(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

/// Reads the first answer of a visit, which starts with a line against misuse.
pub fn visitor(answer: &str) -> Option<Visitor> {
    let (_, answer) = answer.split_once('\n')?;
    let answer: Value = serde_json::from_str(answer).ok()?;
    let client = answer.pointer("/0/2/0/0")?;
    let part = |at: usize| Some(client.get(at)?.as_str()?.to_owned());
    Some(Visitor { id: part(13)?, version: part(16)?, member: None })
}

/// Reads YouTube Music's own page, which knows who has signed in.
pub fn home(page: &str) -> Option<Visitor> {
    let settings = page.split("ytcfg.set(").skip(1);
    let settings = settings.filter_map(|text| serde_json::Deserializer::from_str(text).into_iter().next()?.ok());
    let settings: Value = settings.into_iter().find(|settings: &Value| settings.get("VISITOR_DATA").is_some())?;
    let is_set = |name: &str| settings.get(name).and_then(Value::as_bool).unwrap_or_default();
    let text = |name: &str| match settings.get(name) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    };
    // Either `user||`, or `channel||user`.
    let ids = text("DATASYNC_ID");
    let (channel, user) = match ids.split_once("||") {
        Some((channel, user)) if !user.is_empty() => (channel, user),
        Some((user, _)) => ("", user),
        None => ("", ""),
    };
    let or = |text: String, other: &str| if text.is_empty() { other.into() } else { text };
    let players = find_all(&settings, "jsUrl").into_iter().filter_map(Value::as_str);
    let member = is_set("LOGGED_IN").then(|| Member {
        is_premium: is_set("IS_SUBSCRIBER"),
        account: or(text("SESSION_INDEX"), "0"),
        user: or(text("USER_SESSION_ID"), user),
        channel: or(text("DELEGATED_SESSION_ID"), channel),
        player: players.into_iter().next().unwrap_or_default().into(),
    });
    Some(Visitor { id: text("VISITOR_DATA"), version: text("INNERTUBE_CLIENT_VERSION"), member })
}

// ---- Songs ----

/// The texts beside a title: `Artist & Artist • Album • 3:34`. Only the album
/// can be told apart by its link; what else is there depends on the list.
fn details(id: String, title: String, runs: &[&Value], picture: Option<&Value>) -> Song {
    let word = |run: &&Value| run.get("text").and_then(Value::as_str).unwrap_or_default().to_owned();
    let artist = runs.iter().map(word).take_while(|text| text.trim() != "•").collect();
    let is_album = |run: &&&Value| {
        let page = run.pointer("/navigationEndpoint/browseEndpoint/browseId").and_then(Value::as_str);
        page.is_some_and(|page| page.starts_with("MPREb"))
    };
    let length = runs.iter().map(word).find(|text| is_length(text)).unwrap_or_default();
    let album = runs.iter().find(is_album).map(word).unwrap_or_default();
    let pictures = picture.map(|picture| find_all(picture, "thumbnails")).unwrap_or_default();
    let cover = pictures.first().and_then(|sizes| Some(string(sizes.as_array()?.last()?, "/url"))).unwrap_or_default();
    Song { track: Track { id, title, artist, album, length, ..Track::default() }, cover }
}

/// Whether the user likes the song in this row, if it says so.
fn liked(row: &Value) -> Option<bool> {
    let menu = row.get("menu")?;
    if let Some(status) = find_all(menu, "likeStatus").first() {
        return Some(*status == "LIKE");
    }
    // The menu of a queue only offers to change it.
    let mut offers = find_all(menu, "defaultServiceEndpoint").into_iter();
    offers.find_map(|offer| offer.pointer("/likeEndpoint/status")).map(|offer| offer == "INDIFFERENT")
}

/// A row of a queue.
fn queue_song(row: &Value) -> Option<(Song, bool)> {
    // A song with a video version comes wrapped together with it.
    let wrapped = "/playlistPanelVideoWrapperRenderer/primaryRenderer/playlistPanelVideoRenderer";
    let row = row.get("playlistPanelVideoRenderer").or_else(|| row.pointer(wrapped))?;
    if row.get("unplayableText").is_some() {
        return None;
    }
    let id = string(row, "/videoId");
    let runs: Vec<_> =
        ["/longBylineText/runs", "/lengthText/runs"].iter().flat_map(|at| list(row.pointer(at))).collect();
    let mut song = details(id, text(row.get("title")), &runs, row.get("thumbnail"));
    song.track.liked = liked(row);
    let is_current = row.get("selected").and_then(Value::as_bool).unwrap_or_default();
    (!song.track.id.is_empty()).then_some((song, is_current))
}

/// Reads a queue, or the next part of one. `None` if YouTube Music made none.
pub fn listing(answer: &Value) -> Option<Listing> {
    let find = |name| find_all(answer, name).into_iter().next();
    let panel = find("playlistPanelRenderer").or_else(|| find("playlistPanelContinuation"))?;
    let rows: Vec<_> = list(panel.get("contents")).iter().filter_map(queue_song).collect();
    let more = list(panel.get("continuations")).iter().flat_map(|more| find_all(more, "continuation"));
    let listing = Listing {
        current: rows.iter().position(|(_, is_current)| *is_current).unwrap_or_default(),
        more: more.filter_map(Value::as_str).map(Into::into).next(),
        is_endless: panel.get("isInfinite").and_then(Value::as_bool).unwrap_or_default(),
        songs: rows.into_iter().map(|(song, _)| song).collect(),
    };
    (!listing.songs.is_empty()).then_some(listing)
}

/// Which entry of a playlist this row is, if the user may take it out.
fn entry(row: &Value, is_own: bool) -> String {
    let edits = row.get("menu").map(|menu| find_all(menu, "playlistEditEndpoint")).unwrap_or_default();
    let mut actions = edits.iter().flat_map(|edit| list(edit.get("actions")));
    let removal = actions.find(|action| action.get("action").is_some_and(|name| name == "ACTION_REMOVE_VIDEO"));
    match removal {
        Some(removal) => string(removal, "/setVideoId"),
        None if is_own => string(row, "/playlistItemData/playlistSetVideoId"),
        None => String::new(),
    }
}

/// A row of a search or playlist.
fn row_song(row: &Value, is_own: bool) -> Option<Song> {
    let row = row.get("musicResponsiveListItemRenderer")?;
    // Songs that can't be played have no ID.
    let id = row.pointer("/playlistItemData/videoId")?.as_str()?;
    let columns = list(row.get("flexColumns")).iter().chain(list(row.get("fixedColumns")));
    let mut columns = columns.map(|column| find_all(column, "runs").into_iter().next());
    let title = columns.next()??;
    let title = list(Some(title)).iter().filter_map(|run| run.get("text")?.as_str()).collect();
    let end = Value::from_iter([("text", "•")]);
    let mut runs = Vec::new();
    for column in columns.flatten() {
        runs.extend(list(Some(column)));
        runs.push(&end);
    }
    let mut song = details(id.into(), title, &runs, row.get("thumbnail"));
    (song.track.liked, song.track.entry) = (liked(row), entry(row, is_own));
    Some(song)
}

fn shelf_songs(rows: &[Value], is_own: bool) -> (Vec<Song>, Option<String>) {
    let more = rows.iter().filter_map(|row| row.get("continuationItemRenderer"));
    let more = more.flat_map(|row| find_all(row, "token")).filter_map(Value::as_str).map(Into::into).next();
    (rows.iter().filter_map(|row| row_song(row, is_own)).collect(), more)
}

pub fn search(answer: &Value) -> Vec<Song> {
    let shelves = find_all(answer, "musicShelfRenderer");
    shelves.iter().flat_map(|shelf| shelf_songs(list(shelf.get("contents")), false).0).collect()
}

/// Reads a playlist's page.
pub fn playlist(answer: &Value) -> Option<Shelf> {
    let find = |name| find_all(answer, name).into_iter().next();
    let (shelf, header) = (find("musicPlaylistShelfRenderer"), find("musicResponsiveHeaderRenderer"));
    // A new playlist has no songs yet.
    shelf.or(header)?;
    let visibility = find("musicEditablePlaylistDetailHeaderRenderer")
        .map(|own| visibility(find_all(own, "privacy").into_iter().find_map(Value::as_str).unwrap_or_default()));
    let (songs, more) = shelf_songs(list(shelf.and_then(|shelf| shelf.get("contents"))), visibility.is_some());
    Some(Shelf { title: text(header.and_then(|header| header.get("title"))), visibility, songs, more })
}

fn visibility(name: &str) -> Visibility {
    match name {
        "PUBLIC" => Visibility::Public,
        "UNLISTED" => Visibility::Unlisted,
        _ => Visibility::Private,
    }
}

/// Reads more songs of a long playlist, and what to ask for to get those after them.
pub fn more_playlist(answer: &Value, is_own: bool) -> (Vec<Song>, Option<String>) {
    shelf_songs(list(find_all(answer, "continuationItems").into_iter().next()), is_own)
}

/// Reads the user's playlists, and what to ask for to get the others.
pub fn playlists(answer: &Value) -> (Vec<Playlist>, Option<String>) {
    let playlist = |tile: &&Value| {
        // The first tile makes a new playlist.
        let pages = find_all(tile.get("title")?, "browseId")
            .into_iter()
            .chain(tile.pointer("/navigationEndpoint/browseEndpoint/browseId"));
        let id = pages.filter_map(Value::as_str).find_map(|page| page.strip_prefix("VL"))?;
        Some(Playlist { id: id.into(), title: text(tile.get("title")), detail: text(tile.get("subtitle")) })
    };
    let tiles = find_all(answer, "musicTwoRowItemRenderer");
    let more = find_all(answer, "nextContinuationData").into_iter().filter_map(|more| more.get("continuation"));
    let more =
        more.chain(find_all(answer, "continuationItemRenderer").into_iter().flat_map(|more| find_all(more, "token")));
    let more = more.filter_map(Value::as_str).map(Into::into).next();
    (tiles.iter().filter_map(playlist).collect(), more)
}

// ---- Changes ----

/// Reads the playlists that a song can go into.
pub fn choices(answer: &Value) -> Vec<Choice> {
    const HAS_SONG: &str = "containsSelectedVideos";
    fn walk<'a>(value: &'a Value, options: &mut Vec<&'a Value>) {
        match value {
            Value::Object(fields) if fields.contains_key(HAS_SONG) => options.push(value),
            Value::Object(fields) => fields.values().for_each(|value| walk(value, options)),
            Value::Array(items) => items.iter().for_each(|item| walk(item, options)),
            _ => {}
        }
    }
    let choice = |option: &&Value| {
        let id = string(option, "/playlistId");
        let detail = match string(option, "/privacy").as_str() {
            "" => String::new(),
            name => format!("{:?}", visibility(name)),
        };
        let playlist = Playlist { id, title: text(option.get("title")), detail };
        (!playlist.id.is_empty())
            .then(|| Choice { playlist, has_song: option.get(HAS_SONG).is_some_and(|all| all == "ALL") })
    };
    let mut options = Vec::new();
    walk(answer, &mut options);
    options.iter().filter_map(choice).collect()
}

/// Why YouTube Music has not made a change, or `None` if it has.
pub fn objection(answer: &Value) -> Option<String> {
    let status = string(answer, "/status");
    let has = |name| !find_all(answer, name).is_empty();
    let asks_back = has("confirmDialogRenderer") || has("showEngagementPanelEndpoint");
    if status.contains("SUCCEEDED") || (status.is_empty() && !asks_back) {
        return None;
    }
    // Its question has a button to add the song anyway.
    if has("dedupeOption") {
        return Some("this song is already in there".into());
    }
    let texts = ["dialogMessages", "responseText", "title"].into_iter().flat_map(|name| find_all(answer, name));
    let mut texts = texts.map(|found| list(Some(found)).first().unwrap_or(found)).map(|found| text(Some(found)));
    let reason = texts.find(|text| !text.is_empty()).map(|text| format!(": {}", text.trim_end_matches('.')));
    Some(format!("YouTube Music did not do this{}", reason.unwrap_or_default()))
}

/// Finds out which entry a song has become in a playlist.
pub fn new_entry(answer: &Value) -> Option<String> {
    let added = find_all(answer, "playlistEditVideoAddedResultData").into_iter().next()?;
    Some(string(added, "/setVideoId")).filter(|entry| !entry.is_empty())
}

// ---- Sound ----

/// Reads what a song sounds like, or why it doesn't play.
pub fn playable(answer: &Value) -> Result<Playable, String> {
    let status = string(answer, "/playabilityStatus/status");
    if status != "OK" {
        let reason = string(answer, "/playabilityStatus/reason");
        let reason = if reason.is_empty() { status } else { reason };
        return Err(format!("YouTube Music does not play this here: {}", reason.trim_end_matches('.')));
    }
    let number = |path| answer.pointer(path).and_then(Value::as_f64);
    let loudness = number("/playerConfig/audioConfig/trackAbsoluteLoudnessLkfs");
    let target = number("/playerConfig/audioConfig/loudnessTargetLkfs").unwrap_or(-14.0);
    let too_loud = loudness.map_or(0.0, |loudness| (loudness - target).max(0.0));
    let total = string(answer, "/videoDetails/lengthSeconds").parse().unwrap_or_default();
    Ok(Playable {
        gain: 10f64.powf(-too_loud / 20.0) as f32,
        track: Track {
            id: string(answer, "/videoDetails/videoId"),
            title: string(answer, "/videoDetails/title"),
            artist: string(answer, "/videoDetails/author").trim_end_matches(" - Topic").into(),
            length: length(total),
            ..Track::default()
        },
    })
}

/// Finds the list of the song's formats with short parts.
pub fn manifest(answer: &Value) -> Option<&str> {
    answer.pointer("/streamingData/hlsManifestUrl")?.as_str()
}

/// Finds the address that hears about plays. It gets to see the user's cookies.
pub fn history(answer: &Value) -> Option<&str> {
    let address = answer.pointer("/playbackTracking/videostatsPlaybackUrl/baseUrl")?.as_str()?;
    let (host, _) = address.strip_prefix("https://")?.split_once('/')?;
    host.ends_with(".youtube.com").then_some(address)
}

/// Finds the best AAC sound that is one large file: 256 kbit/s, or else 128.
pub fn sound(answer: &Value) -> Option<Sound> {
    let formats = list(answer.pointer("/streamingData/adaptiveFormats"));
    // Some videos also have dubbed versions, and some a quieter one for the night.
    let is_original = |format: &&Value| {
        format.pointer("/audioTrack/audioIsDefault").is_none_or(|is_default| is_default == true)
            && format.get("isDrc").is_none_or(|is_drc| is_drc == false)
    };
    let find = |kind| formats.iter().filter(is_original).find(|format| format.get("itag") == Some(&Value::from(kind)));
    let format = find(141).or_else(|| find(140))?;
    let number =
        |path| format.pointer(path).and_then(|number| number.as_u64().or_else(|| number.as_str()?.parse().ok()));

    let (mut address, mut codes, mut signature) = (string(format, "/url"), Codes::default(), String::new());
    if address.is_empty() {
        for (name, value) in format.get("signatureCipher")?.as_str()?.split('&').filter_map(|pair| pair.split_once('='))
        {
            match name {
                "url" => address = decoded(value)?,
                "s" => codes.signature = decoded(value)?,
                "sp" => signature = decoded(value)?,
                _ => {}
            }
        }
    }
    let (path, query) = address.split_once('?')?;
    let is_n = |pair: &&str| pair.starts_with("n=");
    codes.n = query.split('&').find(is_n).and_then(|pair| decoded(&pair[2..])).unwrap_or_default();
    let query: Vec<_> = query.split('&').filter(|pair| !is_n(pair)).collect();
    Some(Sound {
        address: format!("{path}?{}", query.join("&")),
        codes,
        signature,
        index: (number("/indexRange/start")?, number("/indexRange/end")?),
        size: number("/contentLength")?,
        format: Format {
            rate: number("/audioSampleRate")?.try_into().ok()?,
            channels: number("/audioChannels")?.try_into().ok()?,
        },
        bitrate: number("/averageBitrate").or_else(|| number("/bitrate"))?,
    })
}

impl Sound {
    /// The address with the codes that YouTube wants to see.
    pub fn address(&self, codes: &Codes) -> String {
        let mut address = self.address.clone();
        for (name, code) in [("n", &codes.n), (&*self.signature, &codes.signature)] {
            if !code.is_empty() {
                address += &format!("&{name}={}", encoded(code));
            }
        }
        address
    }
}

/// Undoes what addresses do with special characters.
fn decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut parts = text.split('%');
    bytes.extend(parts.next()?.bytes());
    for part in parts {
        bytes.push(u8::from_str_radix(part.get(..2)?, 16).ok()?);
        bytes.extend(part[2..].bytes());
    }
    String::from_utf8(bytes).ok()
}

fn encoded(text: &str) -> String {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte);
    text.bytes().map(|byte| if is_plain(byte) { char::from(byte).into() } else { format!("%{byte:02X}") }).collect()
}

// ---- Lyrics ----

/// Finds the ID of the lyrics page in the data about a song.
pub fn lyrics_page(song: &Value) -> Option<String> {
    let ids = find_all(song, "browseId").into_iter().filter_map(Value::as_str);
    ids.into_iter().find(|id| id.starts_with("MPLY")).map(Into::into)
}

/// Reads the lyrics page. Songs without lyrics have a page that says so.
pub fn lyrics(page: &Value) -> Option<Lyrics> {
    let shelf = find_all(page, "musicDescriptionShelfRenderer").into_iter().next()?;
    let words = text(shelf.get("description"));
    let lines = words.trim().lines().map(|line| line.trim().to_owned()).collect();
    (!words.trim().is_empty()).then(|| Lyrics { lines, source: text(shelf.get("footer")) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page(id: &str) -> Value {
        json!({ "browseEndpoint": { "browseId": id } })
    }

    fn queue_row(id: &str, title: &str) -> Value {
        json!({ "playlistPanelVideoRenderer": {
            "videoId": id,
            "title": { "runs": [{ "text": title }] },
            "longBylineText": { "runs": [
                { "text": "Elephante", "navigationEndpoint": page("UCa") }, { "text": " & " },
                { "text": "SABAI", "navigationEndpoint": page("UCb") }, { "text": " • " },
                { "text": "Love Again", "navigationEndpoint": page("MPREb_x") }, { "text": " • " }, { "text": "2020" },
            ] },
            "lengthText": { "runs": [{ "text": "3:21" }] },
            "thumbnail": { "thumbnails": [{ "url": "small" }, { "url": "large" }] },
        } })
    }

    #[test]
    fn queues() {
        let mut current = queue_row("b", "Two");
        current["playlistPanelVideoRenderer"]["selected"] = true.into();
        let wrapped = json!({ "playlistPanelVideoWrapperRenderer": {
            "primaryRenderer": queue_row("c", "Three"), "counterpart": [queue_row("video", "Three (Video)")],
        } });
        let answer = json!({ "contents": [{ "playlistPanelRenderer": {
            "contents": [queue_row("a", "One"), current, wrapped, { "automixPreviewVideoRenderer": {} }],
            "continuations": [{ "nextRadioContinuationData": { "continuation": "go on" } }],
            "isInfinite": true,
        } }] });
        let listing = listing(&answer).unwrap();
        assert_eq!(listing.songs.iter().map(|song| song.track.id.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
        assert_eq!((listing.current, listing.more.as_deref(), listing.is_endless), (1, Some("go on"), true));
        let track = Track {
            id: "a".into(),
            title: "One".into(),
            artist: "Elephante & SABAI".into(),
            album: "Love Again".into(),
            length: "3:21".into(),
            ..Track::default()
        };
        assert_eq!(listing.songs[0], Song { track, cover: "large".into() });
        assert_eq!(super::listing(&json!({ "contents": {} })), None);
    }

    #[test]
    fn the_last_part_of_a_queue() {
        let answer =
            json!({ "continuationContents": { "playlistPanelContinuation": { "contents": [queue_row("z", "Z")] } } });
        let listing = listing(&answer).unwrap();
        assert_eq!((listing.songs.len(), listing.current, listing.more, listing.is_endless), (1, 0, None, false));
    }

    fn row(id: Option<&str>, columns: &[Value], fixed: &str) -> Value {
        let column =
            |runs: &Value| json!({ "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": runs } } });
        let mut row = json!({ "musicResponsiveListItemRenderer": {
            "flexColumns": columns.iter().map(column).collect::<Vec<_>>(),
            "fixedColumns": [{ "musicResponsiveListItemFixedColumnRenderer": { "text": { "runs": [{ "text": fixed }] } } }],
        } });
        if let Some(id) = id {
            row["musicResponsiveListItemRenderer"]["playlistItemData"] = json!({ "videoId": id });
        }
        row
    }

    #[test]
    fn search_results_keep_everything_in_one_column() {
        let about = json!([
            { "text": "Daft Punk" }, { "text": " & " }, { "text": "Nile Rodgers" }, { "text": " • " },
            { "text": "Random Access Memories", "navigationEndpoint": page("MPREb_y") }, { "text": " • " }, { "text": "6:10" },
        ]);
        let song = row(Some("a"), &[json!([{ "text": "Get Lucky" }]), about, json!([{ "text": "1.9B plays" }])], "");
        let songs = search(&json!({ "x": [{ "musicShelfRenderer": { "contents": [song] } }] }));
        let track = &songs[0].track;
        assert_eq!((track.title.as_str(), track.artist.as_str()), ("Get Lucky", "Daft Punk & Nile Rodgers"));
        assert_eq!((track.album.as_str(), track.length.as_str()), ("Random Access Memories", "6:10"));
    }

    #[test]
    fn playlists_have_a_column_for_everything() {
        let columns = [
            json!([{ "text": "The Cross" }]),
            json!([{ "text": "Prince" }]),
            json!([{ "text": "Sign o' the Times", "navigationEndpoint": page("MPREb_z") }]),
        ];
        let without_album = [json!([{ "text": "Live" }]), json!([{ "text": "Someone" }]), json!([])];
        let more = json!({ "continuationItemRenderer": { "x": { "continuationCommand": { "token": "rest" } } } });
        let answer = json!({
            "header": { "musicResponsiveHeaderRenderer": { "title": { "runs": [{ "text": "The Hits" }] } } },
            "rows": { "musicPlaylistShelfRenderer": { "contents": [
                row(Some("a"), &columns, "8:42"), row(None, &columns, "1:00"), row(Some("b"), &without_album, "2:00"), more,
            ] } },
        });
        let Shelf { title, visibility, songs, more } = playlist(&answer).unwrap();
        assert_eq!(visibility, None);
        assert_eq!((title.as_str(), songs.len(), more.as_deref()), ("The Hits", 2, Some("rest")));
        let track = &songs[0].track;
        assert_eq!((track.artist.as_str(), track.album.as_str()), ("Prince", "Sign o' the Times"));
        assert_eq!(track.length, "8:42");
        assert_eq!((songs[1].track.artist.as_str(), songs[1].track.album.as_str()), ("Someone", ""));
        let rest = json!({ "onResponseReceivedActions": [{ "appendContinuationItemsAction": {
            "continuationItems": [row(Some("c"), &columns, "3:00")] } }] });
        assert_eq!(more_playlist(&rest, false).0.len(), 1);
    }

    #[test]
    fn own_playlists_can_be_changed() {
        let titled = |id: &str, menu: Value| {
            let mut row = row(Some(id), &[json!([{ "text": id }])], "1:00");
            row["musicResponsiveListItemRenderer"]["playlistItemData"]["playlistSetVideoId"] =
                format!("own {id}").into();
            row["musicResponsiveListItemRenderer"]["menu"] = menu;
            row
        };
        let like = |status: &str| json!({ "topLevelButtons": [{ "likeButtonRenderer": { "likeStatus": status } }] });
        let edit = |action: &str| json!({ "playlistEditEndpoint": { "actions": [{ "action": action, "setVideoId": "menu" }] } });
        let rows = json!([
            titled("a", like("LIKE")),
            titled("b", like("INDIFFERENT")),
            titled("c", edit("ACTION_REMOVE_VIDEO")),
            titled("d", edit("ACTION_ADD_VIDEO"))
        ]);
        let shelf = |header: Value| {
            playlist(&json!({ "a": header, "b": { "musicPlaylistShelfRenderer": { "contents": rows } } }))
        };
        let facts = |shelf: Option<Shelf>| {
            let songs = shelf.unwrap().songs.into_iter();
            songs.map(|song| (song.track.liked, song.track.entry)).collect::<Vec<_>>()
        };

        let title = json!({ "musicResponsiveHeaderRenderer": { "title": { "runs": [{ "text": "Mine" }] } } });
        let own = json!({ "musicEditablePlaylistDetailHeaderRenderer": {
            "header": title, "editHeader": { "musicPlaylistEditHeaderRenderer": { "privacy": "UNLISTED" } },
        } });
        let mine = shelf(own.clone()).unwrap();
        assert_eq!((mine.title.as_str(), mine.visibility), ("Mine", Some(Visibility::Unlisted)));
        let entry = |liked, entry: &str| (liked, entry.to_owned());
        assert_eq!(
            facts(Some(mine)),
            [entry(Some(true), "own a"), entry(Some(false), "own b"), entry(None, "menu"), entry(None, "own d")]
        );
        // In the playlists of others, a menu may still allow it.
        let theirs = facts(shelf(title));
        assert_eq!(theirs.iter().map(|(_, entry)| entry.as_str()).collect::<Vec<_>>(), ["", "", "menu", ""]);

        let empty = playlist(&own).unwrap();
        assert_eq!((empty.title.as_str(), empty.songs.len()), ("Mine", 0));
        assert_eq!(playlist(&json!({ "messageRenderer": {} })), None);
    }

    #[test]
    fn the_menu_of_a_queue_offers_the_opposite() {
        let liked = |status: &str| {
            let mut row = queue_row("a", "One");
            row["playlistPanelVideoRenderer"]["menu"] = json!({ "items": [
                { "toggleMenuServiceItemRenderer": { "defaultServiceEndpoint": { "feedbackEndpoint": {} } } },
                { "toggleMenuServiceItemRenderer": { "defaultServiceEndpoint": { "likeEndpoint": { "status": status } } } },
            ] });
            queue_song(&row).unwrap().0.track.liked
        };
        assert_eq!((liked("LIKE"), liked("INDIFFERENT")), (Some(false), Some(true)));
    }

    #[test]
    fn where_songs_can_go() {
        let option = |id: &str, has: &str| {
            json!({ "playlistAddToOptionRenderer": {
                "playlistId": id, "title": { "simpleText": format!("List {id}") }, "privacy": "PUBLIC", "containsSelectedVideos": has,
            } })
        };
        let answer = json!({ "contents": [{ "addToPlaylistRenderer": { "playlists": [option("a", "NONE"), option("b", "ALL")] } }] });
        let choice = |id: &str, has_song| {
            let playlist = Playlist { id: id.into(), title: format!("List {id}"), detail: "Public".into() };
            Choice { playlist, has_song }
        };
        assert_eq!(choices(&answer), [choice("a", false), choice("b", true)]);
        assert_eq!(choices(&json!({ "contents": [] })), []);
    }

    #[test]
    fn changes_that_did_not_happen_say_why() {
        assert_eq!(objection(&json!({ "status": "STATUS_SUCCEEDED" })), None);
        assert_eq!(objection(&json!({ "responseContext": {} })), None);
        let dialog = |more: Value| {
            let message = json!([{ "runs": [{ "text": "This is the limit." }] }]);
            json!({ "status": "STATUS_FAILED", "actions": [{ "confirmDialogRenderer": { "dialogMessages": message, "x": more } }] })
        };
        assert_eq!(objection(&dialog(json!({}))).unwrap(), "YouTube Music did not do this: This is the limit");
        let duplicate = dialog(json!({ "actions": [{ "dedupeOption": "DEDUPE_OPTION_SKIP" }] }));
        assert_eq!(objection(&duplicate).unwrap(), "this song is already in there");
        assert_eq!(objection(&json!({ "status": "STATUS_FAILED" })).unwrap(), "YouTube Music did not do this");
        assert!(objection(&json!({ "actions": [{ "showEngagementPanelEndpoint": {} }] })).is_some());
        let added = json!({ "playlistEditResults": [{ "playlistEditVideoAddedResultData": { "setVideoId": "x", "videoId": "a" } }] });
        assert_eq!((new_entry(&added).as_deref(), new_entry(&json!({}))), (Some("x"), None));
    }

    #[test]
    fn sound_is_as_loud_as_youtube_plays_it() {
        let answer = |loudness: f64| {
            playable(&json!({
                "playabilityStatus": { "status": "OK" },
                "streamingData": { "hlsManifestUrl": "https://example.com/list" },
                "videoDetails": { "videoId": "a", "title": "T", "author": "Band - Topic", "lengthSeconds": "3754" },
                "playerConfig": { "audioConfig": { "trackAbsoluteLoudnessLkfs": loudness, "loudnessTargetLkfs": -14 } },
            }))
            .unwrap()
        };
        assert!((answer(-8.0).gain - 0.501).abs() < 0.001);
        assert_eq!(answer(-20.0).gain, 1.0);
        let track = answer(-14.0).track;
        assert_eq!((track.artist.as_str(), track.length.as_str()), ("Band", "1:02:34"));
    }

    #[test]
    fn songs_that_do_not_play_say_why() {
        let refused =
            json!({ "playabilityStatus": { "status": "UNPLAYABLE", "reason": "This video is not available." } });
        assert_eq!(
            playable(&refused).unwrap_err(),
            "YouTube Music does not play this here: This video is not available"
        );
        assert!(playable(&json!({})).is_err());
    }

    #[test]
    fn only_youtube_hears_about_plays() {
        let history = |address: &str| {
            let answer = json!({ "playbackTracking": { "videostatsPlaybackUrl": { "baseUrl": address } } });
            history(&answer).is_some()
        };
        assert!(history("https://s.youtube.com/api/stats/playback?docid=a"));
        assert!(!history("http://s.youtube.com/api"));
        assert!(!history("https://example.com/.youtube.com/"));
        assert!(!history("https://notyoutube.com/api"));
    }

    #[test]
    fn lengths() {
        assert_eq!((seconds("3:34"), seconds("1:02:03"), seconds("soon")), (214.0, 3723.0, 0.0));
        assert!(!is_length("3") && !is_length("3:4") && !is_length("a:bc") && !is_length("1:2:3:4"));
        assert_eq!((length(59), length(214)), ("0:59".into(), "3:34".into()));
    }

    #[test]
    fn visitors() {
        let mut client = vec![Value::Null; 17];
        (client[13], client[16]) = ("me".into(), "1.2".into());
        let answer = format!(")]}}'\n{}", json!([[null, null, [[client]]]]));
        assert_eq!(visitor(&answer), Some(Visitor { id: "me".into(), version: "1.2".into(), member: None }));
        assert_eq!(visitor(")]}'\n[]"), None);
        assert_eq!(visitor("<html>"), None);
    }

    #[test]
    fn the_home_page_knows_who_has_signed_in() {
        let page = |settings: Value| {
            format!("<script>ytcfg.set({settings});ytcfg.set({{\"CSI_SERVICE_NAME\": 'x'}});</script>")
        };
        let mut settings = json!({
            "VISITOR_DATA": "me", "INNERTUBE_CLIENT_VERSION": "1.2", "LOGGED_IN": false, "DATASYNC_ID": "V1||",
            "WEB_PLAYER_CONTEXT_CONFIGS": { "MUSIC": { "jsUrl": "/s/player/abc/base.js" } },
        });
        let guest = Visitor { id: "me".into(), version: "1.2".into(), member: None };
        assert_eq!(home(&page(settings.clone())), Some(guest.clone()));

        settings["LOGGED_IN"] = true.into();
        let member = Member {
            account: "0".into(),
            user: "V1".into(),
            player: "/s/player/abc/base.js".into(),
            ..Member::default()
        };
        assert_eq!(home(&page(settings.clone())), Some(Visitor { member: Some(member.clone()), ..guest.clone() }));

        (settings["IS_SUBSCRIBER"], settings["SESSION_INDEX"]) = (true.into(), 2.into());
        settings["DATASYNC_ID"] = "channel||user".into();
        let member =
            Member { is_premium: true, account: "2".into(), user: "user".into(), channel: "channel".into(), ..member };
        assert_eq!(home(&page(settings)), Some(Visitor { member: Some(member), ..guest }));
        assert_eq!(home("<html>ytcfg.set({ oops"), None);
    }

    #[test]
    fn the_library_lists_playlists() {
        let tile = |page_id: Option<&str>, title: &str| {
            let mut run = json!({ "text": title });
            if let Some(id) = page_id {
                run["navigationEndpoint"] = page(id);
            }
            json!({ "musicTwoRowItemRenderer": {
                "title": { "runs": [run] },
                "subtitle": { "runs": [{ "text": "Someone" }, { "text": " • " }, { "text": "23 songs" }] },
            } })
        };
        let mut liked = tile(None, "Liked Music");
        liked["musicTwoRowItemRenderer"]["navigationEndpoint"] = page("VLLM");
        let grid = json!({ "gridRenderer": {
            "items": [tile(None, "New playlist"), liked, tile(Some("VLPL1"), "Road trip")],
            "continuations": [{ "nextContinuationData": { "continuation": "more" } }],
        } });
        let (playlists, more) = playlists(&grid);
        let detail = || "Someone • 23 songs".to_owned();
        assert_eq!(
            playlists,
            [
                Playlist { id: "LM".into(), title: "Liked Music".into(), detail: detail() },
                Playlist { id: "PL1".into(), title: "Road trip".into(), detail: detail() },
            ]
        );
        assert_eq!(more.as_deref(), Some("more"));
        let end = json!({ "continuationItems": [tile(Some("VLPL2"), "Last"), {
            "continuationItemRenderer": { "continuationEndpoint": { "continuationCommand": { "token": "again" } } },
        }] });
        assert_eq!((super::playlists(&end).0.len(), super::playlists(&end).1.as_deref()), (1, Some("again")));
        assert_eq!(super::playlists(&json!({})), (vec![], None));
    }

    #[test]
    fn the_best_original_sound_is_chosen() {
        let format = |kind: u64, extra: Value| {
            let mut format = json!({
                "itag": kind, "indexRange": { "start": "759", "end": "1078" }, "contentLength": "3729820",
                "audioSampleRate": "44100", "audioChannels": 2, "averageBitrate": kind * 1000,
                "signatureCipher": "s=%3DAB%3D&sp=sig&url=https://a/play%3Fexpire%3D5%26n%3Dslow%26c%3DWEB",
            });
            format.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            format
        };
        let answer = |formats: Vec<Value>| json!({ "streamingData": { "adaptiveFormats": formats } });
        let sound = sound(&answer(vec![
            format(251, json!({})),
            format(140, json!({})),
            format(141, json!({ "isDrc": true })),
            format(141, json!({ "audioTrack": { "audioIsDefault": false } })),
            format(141, json!({ "audioTrack": { "audioIsDefault": true } })),
        ]));
        let sound = sound.unwrap();
        assert_eq!(sound.bitrate, 141_000);
        assert_eq!(sound.address, "https://a/play?expire=5&c=WEB");
        assert_eq!(sound.codes, Codes { n: "slow".into(), signature: "=AB=".into() });
        assert_eq!(
            (sound.index, sound.size, sound.format),
            ((759, 1078), 3_729_820, Format { rate: 44_100, channels: 2 })
        );
        let codes = Codes { n: "fast".into(), signature: "BA=/".into() };
        assert_eq!(sound.address(&codes), "https://a/play?expire=5&c=WEB&n=fast&sig=BA%3D%2F");

        let plain = super::sound(&answer(vec![format(140, json!({ "url": "https://b/x?a=1" }))])).unwrap();
        assert_eq!((plain.codes, plain.bitrate), (Codes::default(), 140_000));
        assert_eq!(super::sound(&answer(vec![format(251, json!({}))])), None);
        assert_eq!(decoded("%4"), None);
    }

    #[test]
    fn lyrics_pages() {
        let song = json!({ "tabs": [{ "a": page("MPREb_1") }, { "b": page("MPLYt_abc") }] });
        assert_eq!(lyrics_page(&song).as_deref(), Some("MPLYt_abc"));
        assert_eq!(lyrics_page(&json!({})), None);
        let answer = json!({ "contents": [{ "musicDescriptionShelfRenderer": {
            "description": { "runs": [{ "text": "One\r\nTwo\r\n\r\nThree" }] },
            "footer": { "runs": [{ "text": "Source: Someone" }] },
        } }] });
        let lyrics = super::lyrics(&answer).unwrap();
        assert_eq!((lyrics.lines.join("/").as_str(), lyrics.source.as_str()), ("One/Two//Three", "Source: Someone"));
        assert_eq!(super::lyrics(&json!({ "messageRenderer": {} })), None);
    }
}
