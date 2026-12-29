//! What the user can change in their account: playlists and likes.

use super::{Failure, YouTube, lock, refused};
use crate::{parse, session};
use serde_json::{Value, json};
use std::sync::atomic::Ordering;
use ytmcli_protocol::{Change, Choice, Reply, Visibility};

/// How old a visit may be, in seconds. An older one may have expired.
const FRESH: u64 = 60 * 60;
/// How many characters YouTube allows in the name of a playlist.
const LONGEST_NAME: usize = 150;

impl YouTube {
    pub fn change(&self, change: &Change) -> Result<Reply, Failure> {
        match change {
            Change::Like { song, on } => {
                self.tell_to(
                    if *on { "like/like" } else { "like/removelike" },
                    json!({ "target": { "videoId": song } }),
                )?;
                if let Some(song) = lock(&self.known).get_mut(song) {
                    song.track.liked = Some(*on);
                }
            }
            Change::Add { playlist, song } => {
                let answer = self.edit(playlist, json!({ "action": "ACTION_ADD_VIDEO", "addedVideoId": song }))?;
                return Ok(added(&answer));
            }
            Change::Remove { playlist, song, entry } => {
                let action = json!({ "action": "ACTION_REMOVE_VIDEO", "setVideoId": entry, "removedVideoId": song });
                self.edit(playlist, action)?;
            }
            Change::PutBack { playlist, song, before } => {
                // The playlist may have the same song a second time.
                let action =
                    json!({ "action": "ACTION_ADD_VIDEO", "addedVideoId": song, "dedupeOption": "DEDUPE_OPTION_SKIP" });
                let answer = self.edit(playlist, action)?;
                if let (Some(entry), Some(_)) = (parse::new_entry(&answer), before) {
                    self.edit(playlist, move_before(&entry, before.as_deref()))?;
                }
                return Ok(added(&answer));
            }
            Change::Move { playlist, entry, before } => {
                self.edit(playlist, move_before(entry, before.as_deref()))?;
            }
            Change::Create { title, song } => {
                let songs: Vec<_> = song.iter().collect();
                let playlist = json!({ "title": name(title)?, "privacyStatus": "PRIVATE", "videoIds": songs });
                let answer = self.tell_to("playlist/create", playlist)?;
                let id = answer.get("playlistId").and_then(Value::as_str);
                let id = id.ok_or_else(|| refused("YouTube Music did not make this playlist"))?;
                return Ok(Reply::Created(id.into()));
            }
            Change::Rename { playlist, title } => {
                self.edit(playlist, json!({ "action": "ACTION_SET_PLAYLIST_NAME", "playlistName": name(title)? }))?;
            }
            Change::ShowTo { playlist, visibility } => {
                let privacy = match visibility {
                    Visibility::Private => "PRIVATE",
                    Visibility::Unlisted => "UNLISTED",
                    Visibility::Public => "PUBLIC",
                };
                self.edit(playlist, json!({ "action": "ACTION_SET_PLAYLIST_PRIVACY", "playlistPrivacy": privacy }))?;
            }
            Change::Delete { playlist } => {
                self.tell_to("playlist/delete", json!({ "playlistId": playlist }))?;
            }
            Change::Leave { playlist } => {
                self.tell_to("like/removelike", json!({ "target": { "playlistId": playlist } }))?;
            }
        }
        Ok(Reply::Done)
    }

    /// The playlists that a song can go into.
    pub fn choices(&self, song: &str) -> Result<Vec<Choice>, Failure> {
        self.check_member()?;
        let answer = self.ask("playlist/get_add_to_playlist", json!({ "videoIds": [song] }));
        let choices = match answer.map(|answer| parse::choices(&answer)) {
            Err(Failure::Offline) => return Err(Failure::Offline),
            Err(failure) => {
                eprintln!("cannot ask where songs can go: {failure}");
                Vec::new()
            }
            Ok(choices) => choices,
        };
        if !choices.is_empty() {
            return Ok(choices);
        }
        // The library also has playlists of others, but at least the user's own.
        let playlists = self.playlists()?.into_iter().filter(|playlist| playlist.id.starts_with("PL"));
        Ok(playlists.map(|playlist| Choice { playlist, has_song: false }).collect())
    }

    fn check_member(&self) -> Result<(), Failure> {
        let member = self.visitor()?.member;
        member.map(drop).ok_or_else(|| refused("sign in first. Playlists and likes need an account"))
    }

    fn edit(&self, playlist: &str, action: Value) -> Result<Value, Failure> {
        self.tell_to("browse/edit_playlist", json!({ "playlistId": playlist, "actions": [action] }))
    }

    /// Asks for a change. Unlike a question, it is never sent twice.
    fn tell_to(&self, what: &str, change: Value) -> Result<Value, Failure> {
        if session::now().saturating_sub(self.visited_at.load(Ordering::Relaxed)) > FRESH {
            *lock(&self.visitor) = None;
        }
        self.check_member()?;
        let answer = self.ask_once(what, change).inspect_err(|_| *lock(&self.visitor) = None)?;
        parse::objection(&answer).map_or(Ok(answer), |reason| Err(Failure::Refused(reason)))
    }
}

fn added(answer: &Value) -> Reply {
    parse::new_entry(answer).map_or(Reply::Done, Reply::Created)
}

fn move_before(entry: &str, next: Option<&str>) -> Value {
    let mut action = json!({ "action": "ACTION_MOVE_VIDEO_BEFORE", "setVideoId": entry });
    if let Some(next) = next {
        action["movedSetVideoIdSuccessor"] = next.into();
    }
    action
}

/// Checks the name of a playlist before YouTube Music does, which says less about it.
fn name(title: &str) -> Result<&str, Failure> {
    match title.trim() {
        "" => Err(refused("a playlist needs a name")),
        name if name.contains(['<', '>']) => Err(refused("YouTube Music allows no < or > in a name")),
        name if name.chars().count() > LONGEST_NAME => {
            Err(refused(&format!("this name is too long. YouTube Music allows {LONGEST_NAME} characters")))
        }
        name => Ok(name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_youtube_music_would_refuse() {
        assert_eq!(name(" Road trip "), Ok("Road trip"));
        for wrong in ["", "  ", "a <b>", &"x".repeat(151)] {
            assert!(name(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_end_of_a_playlist_has_no_next_entry() {
        assert_eq!(move_before("a", Some("b"))["movedSetVideoIdSuccessor"], "b");
        assert!(move_before("a", None).get("movedSetVideoIdSuccessor").is_none());
    }
}
