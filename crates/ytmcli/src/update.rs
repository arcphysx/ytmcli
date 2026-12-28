//! Replaces an installed copy by a newer one.
//!
//! Every version has a folder of its own, so a running copy stays complete:
//!
//! ```text
//! ~/.local/lib/ytmcli/0.1.0/ytm
//! ~/.local/lib/ytmcli/current -> 0.1.0
//! ~/.local/bin/ytm -> ../lib/ytmcli/current/ytm
//! ```
//!
//! `install.sh` creates the same folders. Chromium is most of a version, but rarely
//! changes, so versions with the same one share its files.

use crate::web;
use anyhow::{Context, Result, bail, ensure};
use aws_lc_rs::{
    digest,
    signature::{ED25519, UnparsedPublicKey},
};
use lzma_rust2::XzReader;
use std::{
    env,
    fmt::{self, Display},
    fs::{self, File},
    io::{self, BufReader, Read, Write},
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Command,
    str::FromStr,
    time::Duration,
};

const RELEASES: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases");
/// The public keys of the author. Only they decide what an update is, so that
/// access to the releases is not enough to give anybody a wrong one.
const KEYS: &str = include_str!("../release-key.pub");
const OWN_VERSION: &str = env!("CARGO_PKG_VERSION");
const LARGEST_DOWNLOAD: u64 = 2 << 30;
/// Says which Chromium a version has, and then which files that is.
const CHROMIUM: &str = "chromium.txt";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);

impl FromStr for Version {
    type Err = anyhow::Error;

    /// Reads exactly `1.2.3`. It becomes a folder name, so nothing else will do.
    fn from_str(text: &str) -> Result<Self> {
        let is_plain = text.chars().all(|c| c.is_ascii_digit() || c == '.');
        let parts: Option<Vec<u32>> = text.split('.').map(|part| part.parse().ok()).collect();
        let parts = parts.filter(|_| is_plain).and_then(|parts| parts.try_into().ok());
        parts.map(Self).context("the release has an unknown version")
    }
}

impl Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(formatter, "{major}.{minor}.{patch}")
    }
}

/// The newest release, if it is newer than this copy.
pub fn newest() -> Result<Option<Version>> {
    let version: Version = text("latest/download/VERSION")?.trim().parse()?;
    Ok(Some(version).filter(|version| *version > OWN_VERSION.parse().expect("Cargo checks this version")))
}

fn text(file: &str) -> Result<String> {
    let mut answer = get(file, Duration::from_secs(20))?;
    Ok(answer.body_mut().with_config().limit(64 << 10).read_to_string()?)
}

fn get(file: &str, limit: Duration) -> Result<ureq::http::Response<ureq::Body>> {
    let server = web::server("YTMCLI_RELEASES", RELEASES);
    match web::agent(limit, &server).get(format!("{server}/{file}")).call() {
        Err(ureq::Error::StatusCode(404)) if file.starts_with("latest/") => bail!("no release was found"),
        Err(ureq::Error::StatusCode(404)) => bail!("{file} is missing"),
        answer => answer.context("the releases can't be reached"),
    }
}

/// What the downloads for this kind of computer are called.
fn platform() -> String {
    let system = env::consts::OS;
    let processor = match env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        other => other,
    };
    format!("{system}-{processor}")
}

/// Where the installer has put ytmcli.
#[derive(Clone, Debug)]
pub struct Installation {
    pub folder: PathBuf,
}

impl Installation {
    /// `None` for a copy that was built from source. Only right at the start:
    /// later, an update may have changed the links.
    pub fn find() -> Option<Self> {
        Self::around(&env::current_exe().ok()?.canonicalize().ok()?)
    }

    fn around(program: &Path) -> Option<Self> {
        let version = program.parent()?;
        let folder = version.parent()?.to_owned();
        let is_installed = version.file_name()? == OWN_VERSION && folder.join("current").is_symlink();
        is_installed.then_some(Self { folder })
    }

    pub fn program(&self) -> PathBuf {
        self.folder.join("current/ytm")
    }

    /// Downloads a version and makes it the current one. `in_use` is the version
    /// of a running engine, whose files have to stay. Reports the progress in percent.
    pub fn install(&self, version: Version, in_use: &str, progress: impl FnMut(u8)) -> Result<()> {
        let lock = File::create(self.folder.join(".lock"))?;
        ensure!(lock.try_lock().is_ok(), "another ytmcli is already installing it");
        let work = self.folder.join(".new");
        let target = self.folder.join(version.to_string());
        if !target.join("ytm").exists() {
            let _ = fs::remove_dir_all(&work);
            let result = self
                .fetch(version, &work, progress)
                .and_then(|new| Ok(fs::rename(new, &target)?))
                .with_context(|| format!("version {version} can't be installed"));
            let _ = fs::remove_dir_all(&work);
            result?;
        }
        let link = self.folder.join(".link");
        let _ = fs::remove_file(&link);
        symlink(version.to_string(), &link)?;
        fs::rename(link, self.folder.join("current"))?;
        self.tidy(&[version.to_string().as_str(), OWN_VERSION, in_use]);
        Ok(())
    }

    /// Downloads and unpacks a version, and returns its folder.
    fn fetch(&self, version: Version, work: &Path, mut progress: impl FnMut(u8)) -> Result<PathBuf> {
        /// The share of ytmcli itself. The rest is Chromium, which is much bigger.
        const OWN: u64 = 5;
        fs::create_dir_all(work)?;
        let sums = text(&format!("download/v{version}/SHA256SUMS"))?;
        let signature =
            text(&format!("download/v{version}/SHA256SUMS.sig")).context("its signature can't be checked")?;
        check_signature(version, &sums, &signature, KEYS)?;

        let mut reported = 0;
        let mut report = |percent: u64| {
            if percent != reported {
                reported = percent;
                progress(percent as u8);
            }
        };
        let platform = platform();
        let new = work.join("ytmcli");
        unpack(version, &format!("ytmcli-{platform}.tar.xz"), &sums, work, |percent| report(percent * OWN / 100))?;
        if !self.versions().any(|(_, old)| share_chromium(&old, &new).is_ok()) {
            let rest = |percent| report(OWN + percent * (99 - OWN) / 100);
            unpack(version, &format!("chromium-{platform}.tar.xz"), &sums, work, rest)?;
        }
        report(100);

        let answer = Command::new(new.join("ytm")).arg("-V").output().context("it does not run on this computer")?;
        let expected = format!("ytmcli {version}");
        ensure!(String::from_utf8_lossy(&answer.stdout).trim() == expected, "it does not run on this computer");
        Ok(new)
    }

    /// Every version that is here, and its folder.
    fn versions(&self) -> impl Iterator<Item = (Version, PathBuf)> {
        let entries = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        entries.filter_map(|entry| Some((entry.file_name().to_str()?.parse().ok()?, entry.path())))
    }

    /// Removes the versions that nobody uses any more.
    fn tidy(&self, keep: &[&str]) {
        for (version, folder) in self.versions() {
            if !keep.contains(&version.to_string().as_str()) {
                let _ = fs::remove_dir_all(folder);
            }
        }
    }
}

/// Downloads a file, and unpacks it if it is the one that the author has signed.
fn unpack(version: Version, name: &str, sums: &str, work: &Path, mut progress: impl FnMut(u64)) -> Result<()> {
    let expected = checksum(sums, name).with_context(|| format!("it is not available as {name}"))?;
    let mut answer = get(&format!("download/v{version}/{name}"), Duration::from_secs(60 * 60))?;
    let size = answer.body().content_length().unwrap_or(0).max(1);
    let mut source = answer.body_mut().with_config().limit(LARGEST_DOWNLOAD).reader();
    let path = work.join(name);
    let mut file = File::create(&path)?;
    let mut hash = digest::Context::new(&digest::SHA256);
    let mut done = 0;
    let mut part = vec![0; 128 << 10];
    loop {
        let length = match source.read(&mut part) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            length => length.context("the download broke off")?,
        };
        if length == 0 {
            break;
        }
        hash.update(&part[..length]);
        file.write_all(&part[..length])?;
        done += length as u64;
        progress((done * 100 / size).min(100));
    }
    drop(file);
    ensure!(unhex(&expected).is_some_and(|expected| hash.finish().as_ref() == expected), "the download is damaged");

    let mut archive = tar::Archive::new(XzReader::new(BufReader::new(File::open(&path)?), false));
    archive.set_preserve_permissions(true);
    archive.unpack(work).context("the download can't be unpacked")
}

/// Lets a new version share the Chromium of an old one, if that is the right one.
/// Fails without harm: unpacking the download then replaces what is there.
fn share_chromium(old: &Path, new: &Path) -> Result<()> {
    let wanted = fs::read_to_string(new.join(CHROMIUM))?;
    ensure!(fs::read_to_string(old.join(CHROMIUM))? == wanted, "this is another one");
    wanted.lines().skip(1).try_for_each(|part| link(&old.join(part), &new.join(part)))
}

/// Makes the same file or folder appear in a second place, without a copy.
fn link(from: &Path, to: &Path) -> Result<()> {
    if !from.is_dir() {
        return Ok(fs::hard_link(from, to)?);
    }
    fs::create_dir_all(to)?;
    fs::read_dir(from)?.try_for_each(|entry| {
        let name = entry?.file_name();
        link(&from.join(&name), &to.join(&name))
    })
}

/// Fails unless one of the keys has signed this list of hashes for this version.
/// `sign` in xtask's `signing.rs` is the other side of this.
fn check_signature(version: Version, sums: &str, signature: &str, keys: &str) -> Result<()> {
    let text = format!("ytmcli {version}\n{sums}");
    let signature = unhex(signature.trim()).unwrap_or_default();
    let is_signed = |key| UnparsedPublicKey::new(&ED25519, key).verify(text.as_bytes(), &signature).is_ok();
    let keys = keys.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#'));
    ensure!(keys.filter_map(unhex).any(is_signed), "ytmcli's author has not signed it, so it could be a fake");
    Ok(())
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let is_plain = text.len().is_multiple_of(2) && text.bytes().all(|byte| byte.is_ascii_hexdigit());
    is_plain
        .then(|| (0..text.len()).step_by(2).filter_map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok()).collect())
}

/// Finds a file's hash in the output of `sha256sum`.
fn checksum(sums: &str, name: &str) -> Option<String> {
    let mut lines = sums.lines().filter_map(|line| line.split_once(char::is_whitespace));
    let (hash, _) = lines.find(|(_, file)| file.trim_start().trim_start_matches('*') == name)?;
    (hash.len() == 64).then(|| hash.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_by_number() {
        let version = |text: &str| text.parse::<Version>().unwrap();
        assert!(version("0.10.0") > version("0.9.12"));
        assert_eq!(version("1.2.3").to_string(), "1.2.3");
        for wrong in ["", "1.2", "1.2.3.4", "1.2.x", "+1.2.3", "../../x", "1..3"] {
            assert!(wrong.parse::<Version>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn checksums_belong_to_whole_names() {
        let (a, b) = ("a".repeat(64), "B".repeat(64));
        let sums = format!("{a}  ytmcli-linux-x64.tar.gz\n{b} *ytmcli-macos-arm64.tar.gz\nshort  odd\n");
        assert_eq!(checksum(&sums, "ytmcli-linux-x64.tar.gz"), Some(a));
        assert_eq!(checksum(&sums, "ytmcli-macos-arm64.tar.gz"), Some("b".repeat(64)));
        assert_eq!((checksum(&sums, "x64.tar.gz"), checksum(&sums, "odd")), (None, None));
    }

    /// xtask's `signing.rs` makes the same signature.
    #[test]
    fn only_the_author_can_publish_updates() {
        const KEY: &str = "# A comment\nea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c\n";
        const SIGNATURE: &str = "be1b22b8027eceb16b0588d7daabece8b20f4a984d8913a8fa4946aae65b984cb8484bff83b2feec5ca1ed25adc367cd02191f9274e05703a25e083cea9f750f\n";
        fn check(version: &str, sums: &str, signature: &str, keys: &str) -> bool {
            check_signature(version.parse().unwrap(), sums, signature, keys).is_ok()
        }
        let sums = "abc  file\n";
        assert!(check("1.2.3", sums, SIGNATURE, KEY));
        assert!(check("1.2.3", sums, SIGNATURE, &format!("{}\n{KEY}", "ab".repeat(32))));
        // Neither other files, nor an old release that calls itself a new one.
        assert!(!check("1.2.3", "abd  file\n", SIGNATURE, KEY) && !check("1.2.4", sums, SIGNATURE, KEY));
        assert!(!check("1.2.3", sums, SIGNATURE, "") && !check("1.2.3", sums, SIGNATURE, &"ab".repeat(32)));
        for wrong in ["", "00", "<html>", &"é".repeat(64), &SIGNATURE.replacen('0', "1", 1)] {
            assert!(!check("1.2.3", sums, wrong, KEY), "{wrong}");
        }
    }

    #[test]
    fn this_copy_knows_a_key() {
        let keys = KEYS.lines().filter(|line| !line.starts_with('#')).map(|line| unhex(line).unwrap().len());
        assert_eq!(keys.collect::<Vec<_>>(), [32]);
    }

    #[test]
    fn versions_share_the_same_chromium() {
        use std::os::unix::fs::MetadataExt;
        let folder = env::temp_dir().join(format!("ytmcli-share-{}", std::process::id()));
        let version = |name: &str, chromium: &str| {
            let folder = folder.join(name);
            fs::create_dir_all(folder.join("engine")).unwrap();
            fs::write(folder.join(CHROMIUM), format!("{chromium}\nengine/lib\nengine/data\n")).unwrap();
            folder
        };
        let (old, new, other) = (version("0.1.0", "one"), version("0.2.0", "one"), version("0.3.0", "two"));
        fs::create_dir_all(old.join("engine/data/en")).unwrap();
        fs::write(old.join("engine/data/en/words"), "hello").unwrap();
        assert!(share_chromium(&old, &new).is_err(), "a file is missing");
        fs::write(old.join("engine/lib"), "code").unwrap();
        share_chromium(&old, &new).unwrap();
        let inode = |folder: &Path| fs::metadata(folder.join("engine/lib")).unwrap().ino();
        assert_eq!(inode(&old), inode(&new));
        assert!(share_chromium(&old, &other).is_err() && !other.join("engine/lib").exists());
        // The new version stays complete without the old one.
        fs::remove_dir_all(&old).unwrap();
        assert_eq!(fs::read_to_string(new.join("engine/data/en/words")).unwrap(), "hello");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_installed_copies_can_be_replaced() {
        let folder = env::temp_dir().join(format!("ytmcli-update-{}", std::process::id()));
        let own = folder.join(OWN_VERSION);
        for name in [OWN_VERSION, "0.0.1", "0.0.2", "notes"] {
            fs::create_dir_all(folder.join(name)).unwrap();
        }
        assert!(Installation::around(&own.join("ytm")).is_none());
        symlink(OWN_VERSION, folder.join("current")).unwrap();
        assert!(Installation::around(&folder.join("target/ytm")).is_none());
        let installation = Installation::around(&own.join("ytm")).unwrap();
        installation.tidy(&[OWN_VERSION, "0.0.2"]);
        let exists = |name: &str| folder.join(name).exists();
        assert!(exists(OWN_VERSION) && exists("0.0.2") && exists("notes") && !exists("0.0.1"));
        fs::remove_dir_all(folder).unwrap();
    }
}
