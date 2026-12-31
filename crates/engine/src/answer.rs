//! Reads what YouTube Music's servers answer.
//!
//! An answer can have more than a megabyte, most of it for buttons, menus and
//! statistics. Nobody here looks at those, so they are left out while reading.
//! Otherwise a queue of 50 songs would need several megabytes for a moment.

use serde::de::{DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::{
    fmt,
    io::{BufReader, Read},
};

/// No answer is larger than this.
const LIMIT: u64 = 10 << 20;
/// Of no use in any answer.
const NOISE: [&str; 10] = [
    "accessibility",
    "accessibilityData",
    "clickTrackingParams",
    "commandMetadata",
    "frameworkUpdates",
    "loggingContext",
    "loggingDirectives",
    "microformat",
    "serviceTrackingParams",
    "trackingParams",
];
/// Of no use in the answers about what to play. In other ones, the menus say what
/// the user may do with a playlist, and the buttons why something went wrong.
const EXTRAS: [&str; 14] = [
    "attestation",
    "button",
    "buttonRenderer",
    "colorInfo",
    "hamplayerConfig",
    "mediaCommonConfig",
    "menuNavigationItemRenderer",
    "menuServiceItemRenderer",
    "modalEndpoint",
    "overlay",
    "playerOverlays",
    "playerStoryboardSpecRenderer",
    "queueAddEndpoint",
    "storyboards",
];

/// Reads the answer to a question about `what`.
pub fn read(body: &mut ureq::Body, what: &str) -> Result<Value, ureq::Error> {
    let has_extras = !matches!(what, "next" | "player" | "search");
    parse(body.with_config().limit(LIMIT).reader(), has_extras).map_err(ureq::Error::Json)
}

fn parse(text: impl Read, has_extras: bool) -> serde_json::Result<Value> {
    let mut json = serde_json::Deserializer::from_reader(BufReader::with_capacity(16 << 10, text));
    let answer = Useful { has_extras }.deserialize(&mut json)?;
    // Only a connection whose answer was read to its end can be used again.
    json.end()?;
    Ok(answer)
}

/// The part of a value that is of use.
#[derive(Clone, Copy)]
struct Useful {
    has_extras: bool,
}

impl Useful {
    fn skips(self, name: &str) -> bool {
        NOISE.contains(&name) || (!self.has_extras && EXTRAS.contains(&name))
    }
}

impl<'de> DeserializeSeed<'de> for Useful {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, json: D) -> Result<Value, D::Error> {
        json.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Useful {
    type Value = Value;

    fn expecting(&self, text: &mut fmt::Formatter) -> fmt::Result {
        text.write_str("an answer")
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E>(self, value: bool) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_i64<E>(self, value: i64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_u64<E>(self, value: u64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_f64<E>(self, value: f64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_str<E>(self, value: &str) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Value, A::Error> {
        let mut list = Vec::new();
        while let Some(item) = items.next_element_seed(self)? {
            list.push(item);
        }
        Ok(list.into())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<Value, A::Error> {
        let mut map = Map::new();
        while let Some(name) = fields.next_key::<String>()? {
            if self.skips(&name) {
                fields.next_value::<IgnoredAny>()?;
            } else {
                map.insert(name, fields.next_value_seed(self)?);
            }
        }
        Ok(map.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(answer: &Value, has_extras: bool) -> Value {
        parse(answer.to_string().as_bytes(), has_extras).unwrap()
    }

    #[test]
    fn everything_else_stays_as_it_is() {
        let answer = json!({ "a": [null, true, -1, 2, 0.5, "\"ü\n", {}, []], "b": { "c": { "d": u64::MAX } } });
        assert_eq!(read(&answer, false), answer);
    }

    #[test]
    fn what_nobody_needs_is_left_out() {
        let answer = json!({ "trackingParams": "x", "rows": [{ "id": 1, "overlay": { "id": 2 } }] });
        assert_eq!(read(&answer, false), json!({ "rows": [{ "id": 1 }] }));
        assert_eq!(read(&answer, true), json!({ "rows": [{ "id": 1, "overlay": { "id": 2 } }] }));
    }

    #[test]
    fn broken_answers_are_an_error() {
        for text in ["", "<html>", "{\"a\":1", "{\"overlay\":[}", "{} x", &"[".repeat(1 << 20)] {
            assert!(parse(text.as_bytes(), false).is_err());
        }
    }
}
