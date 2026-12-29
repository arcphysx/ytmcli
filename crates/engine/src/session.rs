//! The user's Google session: the cookies of a browser that has signed in.

use crate::vault::Vault;
use aws_lc_rs::digest;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant, SystemTime},
};

/// The cookies that prove who the user is, in the order in which YouTube wants
/// to see them, and what it calls each proof.
const PROOFS: [(&str, &str); 3] =
    [("SAPISIDHASH", "SAPISID"), ("SAPISID1PHASH", "__Secure-1PAPISID"), ("SAPISID3PHASH", SUBSTITUTE)];
/// Browsers don't always have the first one. Then, this one takes its place.
const SUBSTITUTE: &str = "__Secure-3PAPISID";
/// How long small changes of the cookies wait before they are kept.
const SAVE_EVERY: Duration = Duration::from_secs(10 * 60);

/// Never shown anywhere: whoever has these is signed in.
#[derive(Clone, Default, PartialEq)]
pub struct Cookies(BTreeMap<String, String>);

impl Cookies {
    /// Finds YouTube's cookies in what the user copied from a browser: the value
    /// of the `Cookie` header, a request copied "as cURL", or a `cookies.txt`.
    pub fn read(text: &str) -> Option<Self> {
        let mut cookies = Self::default();
        let table: Vec<Vec<_>> = text.lines().map(|line| line.split('\t').collect()).collect();
        for row in table.iter().filter(|row| row.len() == 7) {
            let domain = row[0].trim_start_matches("#HttpOnly_").trim_start_matches('.');
            if domain == "youtube.com" || domain.ends_with(".youtube.com") {
                cookies.insert(row[5], row[6]);
            }
        }
        if cookies.0.is_empty() {
            for pair in header(text).split(';') {
                if let Some((name, value)) = pair.split_once('=') {
                    cookies.insert(name, value);
                }
            }
        }
        cookies.is_complete().then_some(cookies)
    }

    fn insert(&mut self, name: &str, value: &str) {
        let (name, value) = (name.trim(), value.trim());
        let is_clean =
            |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_graphic() && byte != b';');
        if is_clean(name) && is_clean(value) {
            self.0.insert(name.into(), value.into());
        }
    }

    /// Whether someone is signed in with these.
    fn is_complete(&self) -> bool {
        self.0.contains_key("LOGIN_INFO") && self.secret(PROOFS[0].1).is_some()
    }

    fn secret(&self, name: &str) -> Option<&String> {
        self.0.get(name).or_else(|| self.0.get(SUBSTITUTE).filter(|_| name == PROOFS[0].1))
    }

    pub fn header(&self) -> String {
        self.0.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join("; ")
    }

    /// The proof that a request comes from someone who can read the cookies.
    pub fn authorization(&self, origin: &str, user: &str, now: u64) -> String {
        let proof = |(name, cookie): &(&str, &str)| {
            let secret = self.secret(cookie)?;
            let (before, after) = if user.is_empty() { ("".into(), "") } else { (format!("{user} "), "_u") };
            let text = format!("{before}{now} {secret} {origin}");
            let hash = digest::digest(&digest::SHA1_FOR_LEGACY_USE_ONLY, text.as_bytes());
            let hash: String = hash.as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
            Some(format!("{name} {now}_{hash}{after}"))
        };
        PROOFS.iter().filter_map(proof).collect::<Vec<_>>().join(" ")
    }

    /// Takes over what an answer says about a cookie. Returns whether that is new.
    fn update(&mut self, set_cookie: &str) -> bool {
        let Some((name, value)) = set_cookie.split(';').next().and_then(|pair| pair.split_once('=')) else {
            return false;
        };
        let before = self.0.get(name.trim()).cloned();
        if value.trim().is_empty() {
            self.0.remove(name.trim());
        } else {
            self.insert(name, value);
        }
        self.0.get(name.trim()) != before.as_ref()
    }
}

/// Finds the value of the `Cookie` header in a copied request.
fn header(text: &str) -> &str {
    let lower = text.to_ascii_lowercase();
    let starts = ["cookie:", "-b $'", "-b '", "-b \"", "--cookie '", "--cookie \""];
    let Some(start) = starts.iter().find_map(|start| lower.find(start).map(|at| at + start.len())) else {
        return text;
    };
    let value = &text[start..];
    value.split(['\'', '"', '\n']).next().unwrap_or(value)
}

/// The cookies in use, and where they are kept.
pub struct Session {
    cookies: Option<Cookies>,
    has_loaded: bool,
    vault: Vault,
    saved_at: Instant,
}

impl Session {
    pub fn new(vault: Vault) -> Self {
        Self { cookies: None, has_loaded: false, vault, saved_at: Instant::now() }
    }

    /// The first time, this loads the cookies from last time. On macOS, that may
    /// take as long as the user needs to allow it.
    pub fn cookies(&mut self) -> Option<&Cookies> {
        if !std::mem::replace(&mut self.has_loaded, true) {
            let text = self.vault.load().unwrap_or_else(|error| {
                eprintln!("cannot read the saved sign-in: {error:#}");
                None
            });
            self.cookies = text.and_then(|text| Cookies::read(&text));
        }
        self.cookies.as_ref()
    }

    pub fn replace(&mut self, cookies: Cookies) {
        (self.cookies, self.has_loaded) = (Some(cookies), true);
        self.save();
    }

    /// Google renews some cookies now and then.
    pub fn update<'a>(&mut self, set_cookies: impl Iterator<Item = &'a str>) {
        let Some(cookies) = &mut self.cookies else { return };
        let renewed = set_cookies.filter(|cookie| cookies.update(cookie)).count();
        if renewed > 0 && self.saved_at.elapsed() > SAVE_EVERY {
            self.save();
        }
    }

    fn save(&mut self) {
        self.saved_at = Instant::now();
        if let Some(Err(error)) = self.cookies.as_ref().map(|cookies| self.vault.save(&cookies.header())) {
            eprintln!("cannot keep the sign-in: {error:#}");
        }
    }
}

/// Seconds since 1970.
pub fn now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const HEADER: &str = "LOGIN_INFO=AFm:Q==; SAPISID=secret/one; __Secure-1PAPISID=two; __Secure-3PAPISID=three";

    fn read(text: &str) -> Option<String> {
        Cookies::read(text).map(|cookies| cookies.header())
    }

    #[test]
    fn cookies_are_found_in_whatever_was_copied() {
        let expected = Some(HEADER.to_owned());
        assert_eq!(read(HEADER), expected);
        assert_eq!(read(&format!("Cookie: {HEADER}\n")), expected);
        let curl = |before: &str, after: &str| {
            format!(
                "curl 'https://music.youtube.com/x' \\\n  -H 'accept: */*' \\\n  {before}{HEADER}{after} \\\n  -d '{{}}'"
            )
        };
        assert_eq!(read(&curl("-H 'cookie: ", "'")), expected);
        assert_eq!(read(&curl("-b '", "'")), expected);
        assert_eq!(read(&curl("-b \"", "\"")), expected);

        let row = |domain: &str, name: &str, value: &str| format!("{domain}\tTRUE\t/\tTRUE\t0\t{name}\t{value}\n");
        let table = [
            "# Netscape HTTP Cookie File\n\n".into(),
            row("#HttpOnly_.youtube.com", "LOGIN_INFO", "AFm:Q=="),
            row(".youtube.com", "SAPISID", "secret/one"),
            row(".youtube.com", "__Secure-1PAPISID", "two"),
            row(".youtube.com", "__Secure-3PAPISID", "three"),
            row(".google.com", "SAPISID", "of Google"),
            row(".notyoutube.com", "OTHER", "x"),
        ];
        assert_eq!(read(&table.concat()), expected);
    }

    #[test]
    fn incomplete_cookies_are_no_sign_in() {
        assert_eq!(read(""), None);
        assert_eq!(read("hello"), None);
        assert_eq!(read("SAPISID=x; VISITOR_INFO1_LIVE=y"), None);
        assert_eq!(read("LOGIN_INFO=x; VISITOR_INFO1_LIVE=y"), None);
        assert!(read("LOGIN_INFO=x; __Secure-3PAPISID=y").is_some());
        // Nothing may sneak another line into a request.
        assert_eq!(read("LOGIN_INFO=x; SAPISID=y; A=b\r\nHost: evil"), Some("LOGIN_INFO=x; SAPISID=y".into()));
    }

    #[test]
    fn requests_carry_a_proof() {
        // Checked with `printf '1700000000 y https://music.youtube.com' | shasum`.
        let cookies = Cookies::read("LOGIN_INFO=x; SAPISID=y").unwrap();
        let origin = "https://music.youtube.com";
        let proof = |user| cookies.authorization(origin, user, 1_700_000_000).split_once(' ').unwrap().1.to_owned();
        assert_eq!(proof(""), "1700000000_16caf25203b30259455eaf7ed02d4a8c7a721b7d");
        assert_eq!(proof("77"), "1700000000_41607453320ae695325b85f9fe6bbcae154257bd_u");
        let cookies = Cookies::read(HEADER).unwrap();
        let names: Vec<_> = PROOFS.iter().map(|(name, _)| *name).collect();
        let proofs = cookies.authorization(origin, "", 5);
        assert_eq!(proofs.split(' ').step_by(2).collect::<Vec<_>>(), names);
    }

    #[test]
    fn google_renews_cookies() {
        let mut cookies = Cookies::read(HEADER).unwrap();
        assert!(cookies.update("SIDCC=new; expires=Tue, 28-Dec-2027 00:00:00 GMT; path=/; domain=.youtube.com"));
        assert!(!cookies.update("SIDCC=new; path=/"));
        assert!(cookies.header().contains("SIDCC=new"));
        assert!(cookies.update("LOGIN_INFO=; Domain=.youtube.com; Expires=Tue, 02-Apr-2024 00:00:00 GMT"));
        assert!(!cookies.is_complete());
        assert!(!cookies.update("nonsense"));
    }
}
