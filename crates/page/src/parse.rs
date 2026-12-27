//! Turns text and links from the page into track details.

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use serde_json::Value;
use ytmcli_protocol::{Lyrics, Repeat, Track};

/// Reads one query parameter, such as `v` in `watch?v=abc&list=def`.
pub fn query_param<'a>(link: &'a str, name: &str) -> Option<&'a str> {
    let (_, query) = link.split_once('?')?;
    let pairs = query.split('#').next()?.split('&');
    pairs.filter_map(|pair| pair.split_once('=')).find(|(key, _)| *key == name).map(|(_, value)| value)
}

/// Whether the text is a track length such as `3:34` or `1:02:03`.
pub fn is_length(text: &str) -> bool {
    let parts: Vec<_> = text.split(':').collect();
    (2..=3).contains(&parts.len())
        && (1..=2).contains(&parts[0].len())
        && parts[1..].iter().all(|part| part.len() == 2)
        && parts.iter().all(|part| part.bytes().all(|b| b.is_ascii_digit()))
}

/// Builds a track from a list row. `details` holds the texts beside the title.
///
/// Search rows put everything in one text (`Artist • Album • 3:34`), while
/// playlist rows use one text for the artist and another for the album.
pub fn track(id: &str, title: &str, details: &[String]) -> Track {
    let mut parts: Vec<&str> =
        details.iter().flat_map(|text| text.split('•')).map(str::trim).filter(|part| !part.is_empty()).collect();
    let length = parts.iter().position(|part| is_length(part)).map(|at| parts.remove(at));
    parts.retain(|part| !is_play_count(part));
    let mut parts = parts.into_iter();
    Track {
        id: id.into(),
        title: title.into(),
        artist: parts.next().unwrap_or_default().into(),
        album: parts.next().unwrap_or_default().into(),
        length: length.unwrap_or_default().into(),
    }
}

/// Matches `1.9B plays`: a number, an optional unit and one more word.
fn is_play_count(text: &str) -> bool {
    let mut words = text.split_whitespace();
    let (Some(count), Some(noun), None) = (words.next(), words.next(), words.next()) else { return false };
    let digits = count.trim_end_matches(|c: char| c.is_ascii_uppercase());
    count.len() - digits.len() <= 1
        && digits.starts_with(|c: char| c.is_ascii_digit())
        && digits.bytes().all(|b| b.is_ascii_digit() || b == b'.' || b == b',')
        && matches!(noun, "play" | "plays" | "view" | "views")
}

/// Reads the repeat button's label. The engine asks for the English page.
pub fn repeat(label: &str) -> Option<Repeat> {
    let label = label.to_ascii_lowercase();
    let has = |word| label.split_whitespace().any(|part| part == word);
    match () {
        _ if has("off") || has("none") => Some(Repeat::Off),
        _ if has("all") => Some(Repeat::All),
        _ if has("one") => Some(Repeat::One),
        _ => None,
    }
}

/// Finds the ID of the lyrics page in the data about a song.
pub fn lyrics_page(song: &str) -> Option<String> {
    let song: Value = serde_json::from_str(song).ok()?;
    let tabs = song.pointer(
        "/contents/singleColumnMusicWatchNextResultsRenderer/tabbedRenderer/watchNextTabbedResultsRenderer/tabs",
    )?;
    let ids = tabs.as_array()?.iter().filter_map(|tab| tab.pointer("/tabRenderer/endpoint/browseEndpoint/browseId"));
    ids.filter_map(Value::as_str).find(|id| id.starts_with("MPLY")).map(Into::into)
}

/// Reads the lyrics page. Songs without lyrics have a page that says so.
pub fn lyrics(page: &str) -> Option<Lyrics> {
    let page: Value = serde_json::from_str(page).ok()?;
    let shelves = page.pointer("/contents/sectionListRenderer/contents")?.as_array()?;
    let shelf = shelves.iter().find_map(|shelf| shelf.get("musicDescriptionShelfRenderer"))?;
    let text = |name: &str| -> String {
        let runs = shelf.pointer(&format!("/{name}/runs")).and_then(Value::as_array);
        runs.into_iter().flatten().filter_map(|run| run.get("text")?.as_str()).collect()
    };
    let words = text("description");
    let lines: Vec<String> = words.trim().lines().map(|line| line.trim().to_owned()).collect();
    (!words.trim().is_empty()).then(|| Lyrics { lines, source: text("footer") })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn details(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|text| text.to_string()).collect()
    }

    #[test]
    fn search_rows() {
        let track = track(
            "4D7u5KF7SP8",
            "Get Lucky",
            &details(&["Daft Punk & Nile Rodgers • Random Access Memories • 6:10", "1.9B plays"]),
        );
        assert_eq!(track.artist, "Daft Punk & Nile Rodgers");
        assert_eq!(track.album, "Random Access Memories");
        assert_eq!(track.length, "6:10");
    }

    #[test]
    fn playlist_rows() {
        let track = track(
            "BLhIcQMaaTI",
            "Shape of My Heart",
            &details(&["Backstreet Boys • 803M plays", "Black & Blue", "3:50"]),
        );
        assert_eq!(
            (track.artist.as_str(), track.album.as_str(), track.length.as_str()),
            ("Backstreet Boys", "Black & Blue", "3:50")
        );
    }

    #[test]
    fn rows_with_missing_details() {
        assert_eq!(track("", "Title", &[]), Track { title: "Title".into(), ..Track::default() });
        // An album that merely looks like a count must survive.
        assert_eq!(track("", "T", &details(&["Artist", "1989 Deluxe"])).album, "1989 Deluxe");
    }

    #[test]
    fn lengths() {
        assert!(is_length("3:34") && is_length("1:02:03") && is_length("12:00"));
        assert!(!is_length("3") && !is_length("3:4") && !is_length("a:bc") && !is_length("1:2:3:4"));
    }

    #[test]
    fn links() {
        assert_eq!(query_param("watch?v=abc&list=def", "list"), Some("def"));
        assert_eq!(query_param("playlist?list=LM#top", "list"), Some("LM"));
        assert_eq!(query_param("channel/xyz", "v"), None);
    }

    #[test]
    fn repeat_labels() {
        assert_eq!(repeat("Repeat off"), Some(Repeat::Off));
        assert_eq!(repeat("Repeat one"), Some(Repeat::One));
        assert_eq!(repeat("ALL"), Some(Repeat::All));
        assert_eq!(repeat("Repeat disabled"), None);
    }

    #[test]
    fn lyrics_pages() {
        let song = r#"{"contents":{"singleColumnMusicWatchNextResultsRenderer":{"tabbedRenderer":{"watchNextTabbedResultsRenderer":{"tabs":[
            {"tabRenderer":{"title":"Up next"}},
            {"tabRenderer":{"title":"Lyrics","endpoint":{"browseEndpoint":{"browseId":"MPLYt_abc"}}}}]}}}}}"#;
        assert_eq!(lyrics_page(song).as_deref(), Some("MPLYt_abc"));
        assert_eq!(lyrics_page("{}"), None);
        let page = r#"{"contents":{"sectionListRenderer":{"contents":[{"musicDescriptionShelfRenderer":{
            "description":{"runs":[{"text":"One\r\nTwo\r\n\r\nThree"}]},"footer":{"runs":[{"text":"Source: Someone"}]}}}]}}}"#;
        let lyrics = super::lyrics(page).unwrap();
        assert_eq!((lyrics.lines.join("/").as_str(), lyrics.source.as_str()), ("One/Two//Three", "Source: Someone"));
        assert_eq!(
            super::lyrics(r#"{"contents":{"messageRenderer":{"text":{"runs":[{"text":"Lyrics not available"}]}}}}"#),
            None
        );
    }
}
