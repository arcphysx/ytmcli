//! Gets Chromium, and makes sure that it is the one this version was made with.
//!
//! `chromium.sums` names the archive for every kind of computer and its SHA-256
//! hash. Nothing in an archive is unpacked, let alone run, before its hash is
//! right. Cargo would download Chromium by itself too, but only checks it against
//! a hash from the same server, so `.cargo/config.toml` takes that way away.

use anyhow::{Context, Result, bail, ensure};
use aws_lc_rs::digest;
use bzip2::read::BzDecoder;
use download_cef::{CefFile, CefIndex, DEFAULT_CDN_URL, DEFAULT_TARGET, OsAndArch};
use std::{
    env,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};

/// Every kind of computer that can build ytmcli, as Rust and as the archives call it.
/// Intel Macs have no releases, but their owners can still build it themselves.
const PLATFORMS: [(&str, &str); 4] = [
    ("aarch64-apple-darwin", "macosarm64"),
    ("x86_64-apple-darwin", "macosx64"),
    ("x86_64-unknown-linux-gnu", "linux64"),
    ("aarch64-unknown-linux-gnu", "linuxarm64"),
];
const HEADER: &str = "\
# The Chromium that ytmcli is built with, and the SHA-256 hash of every archive.
# `cargo xtask chromium` writes this file after the version in Cargo.toml has changed.
";

/// Chromium, unpacked.
pub struct Chromium {
    pub folder: PathBuf,
    /// CEF's own license.
    pub license: PathBuf,
    /// The versions of CEF and Chromium, such as `158.0.7+g8900448+chromium-158.0.8127.108`.
    pub version: String,
}

fn list(root: &Path) -> PathBuf {
    root.join("xtask/chromium.sums")
}

/// Where `cef-dll-sys` looks for Chromium. Cargo sets this from `.cargo/config.toml`.
fn store(root: &Path) -> PathBuf {
    env::var_os("CEF_PATH").map_or_else(|| root.join("target/chromium"), PathBuf::from)
}

/// Downloads and unpacks Chromium for this computer, unless that is done already.
pub fn prepare(root: &Path) -> Result<Chromium> {
    let version = locked_version(&fs::read_to_string(root.join("Cargo.lock"))?)?;
    let (name, hash) = expected(&fs::read_to_string(list(root))?, &version, DEFAULT_TARGET)?;
    let folder = store(root).join(&version);
    let chromium = folder.join(OsAndArch::try_from(DEFAULT_TARGET)?.to_string());
    let license = folder.join("LICENSE.txt");
    // Says which archive the folder comes from, once it is complete.
    let mark = chromium.with_extension("sha256");
    let is_complete = chromium.exists() && license.exists();
    let result = Chromium {
        folder: chromium.clone(),
        license: license.clone(),
        version: name.split('_').nth(2).context("chromium.sums has a strange name in it")?.into(),
    };
    if is_complete && fs::read_to_string(&mark).is_ok_and(|known| known == hash) {
        return Ok(result);
    }

    fs::create_dir_all(&folder)?;
    let archive = folder.join(&name);
    if !archive.exists() || hashes(&mut File::open(&archive)?, io::sink())?.sha256 != hash {
        let draft = folder.join("download");
        let found = download(&name, File::create(&draft)?)?.sha256;
        if found != hash {
            fs::remove_file(draft)?;
            bail!("this is not the Chromium that ytmcli was made with: {name} has the hash {found} instead of {hash}");
        }
        fs::rename(draft, &archive)?;
    }
    println!("Unpacking Chromium {version}…");
    let _ = fs::remove_file(&mark);
    download_cef::extract_target_archive(DEFAULT_TARGET, &archive, &folder, false)?;
    CefFile::try_from(archive.as_path())?.write_archive_json(&chromium)?;
    fs::write(license, read_license(&archive)?)?;
    fs::write(mark, hash)?;
    Ok(result)
}

/// CEF's license has to come with every copy of it, but unpacking leaves it out.
fn read_license(archive: &Path) -> Result<String> {
    let mut archive = tar::Archive::new(BzDecoder::new(File::open(archive)?));
    for entry in archive.entries()? {
        let mut entry = entry?;
        if entry.path()?.components().skip(1).eq([Component::Normal("LICENSE.txt".as_ref())]) {
            let mut text = String::new();
            entry.read_to_string(&mut text)?;
            return Ok(text);
        }
    }
    bail!("Chromium comes without its license")
}

/// Writes down the hashes of the version that Cargo.lock asks for.
pub fn update(root: &Path) -> Result<()> {
    let version = locked_version(&fs::read_to_string(root.join("Cargo.lock"))?)?;
    let index = CefIndex::download_from(DEFAULT_CDN_URL).context("the list of Chromium versions can't be read")?;
    let folder = store(root).join(&version);
    let mut lines = HEADER.to_owned();
    for (target, _) in PLATFORMS {
        let CefFile { name, sha1, .. } = index.platform(target)?.version(&version)?.minimal()?;
        let known = folder.join(name);
        let found = match known.exists() {
            true => hashes(&mut File::open(known)?, io::sink())?,
            false => download(name, io::sink())?,
        };
        ensure!(found.sha1 == *sha1, "{name} is damaged");
        lines += &format!("{}  {name}\n", found.sha256);
    }
    fs::write(list(root), lines)?;
    println!(
        "Chromium {version} is written down in {}. Look at the change before you commit it.",
        list(root).display()
    );
    Ok(())
}

/// The version of Chromium that the `cef` crate is made for, such as `158.0.7`.
fn locked_version(lock: &str) -> Result<String> {
    let entry = lock.split("[[package]]").find(|entry| entry.contains("\nname = \"cef-dll-sys\"\n"));
    let version = entry.and_then(|entry| entry.split_once("\nversion = \"")?.1.split('"').next()?.split_once('+'));
    Ok(version.context("Cargo.lock does not name Chromium's version")?.1.to_owned())
}

/// The name and the hash of the archive for one kind of computer.
fn expected(sums: &str, version: &str, target: &str) -> Result<(String, String)> {
    let platform = PLATFORMS.iter().find(|(triple, _)| *triple == target);
    let (_, platform) = platform.with_context(|| format!("there is no Chromium for {target}"))?;
    let (start, end) = (format!("cef_binary_{version}+"), format!("_{platform}_minimal.tar.bz2"));
    let mut lines = sums.lines().filter(|line| !line.starts_with('#')).filter_map(|line| line.split_once("  "));
    let line = lines.find(|(hash, name)| hash.len() == 64 && name.starts_with(&start) && name.ends_with(&end));
    let (hash, name) = line.with_context(|| {
        format!("nobody has written down the hashes of Chromium {version} yet. `cargo xtask chromium` does that")
    })?;
    ensure!(!name.contains('/'), "chromium.sums has a strange name in it: {name}");
    Ok((name.into(), hash.into()))
}

struct Hashes {
    sha1: String,
    sha256: String,
}

fn download(name: &str, to: impl Write) -> Result<Hashes> {
    println!("Downloading {name}…");
    let answer = ureq::get(format!("{DEFAULT_CDN_URL}/{name}")).call().context("Chromium can't be downloaded")?;
    hashes(&mut answer.into_body().into_reader(), to).context("the download broke off")
}

/// Copies everything and returns its hashes.
fn hashes(from: &mut impl Read, mut to: impl Write) -> Result<Hashes> {
    let mut sha1 = digest::Context::new(&digest::SHA1_FOR_LEGACY_USE_ONLY);
    let mut sha256 = digest::Context::new(&digest::SHA256);
    let mut part = vec![0; 128 << 10];
    loop {
        let length = match from.read(&mut part) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            length => length?,
        };
        if length == 0 {
            to.flush()?;
            return Ok(Hashes {
                sha1: crate::hex(sha1.finish().as_ref()),
                sha256: crate::hex(sha256.finish().as_ref()),
            });
        }
        sha1.update(&part[..length]);
        sha256.update(&part[..length]);
        to.write_all(&part[..length])?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_computer_has_its_hash() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let version = locked_version(&fs::read_to_string(root.join("Cargo.lock")).unwrap()).unwrap();
        let sums = fs::read_to_string(list(root)).unwrap();
        for (target, _) in PLATFORMS {
            expected(&sums, &version, target).unwrap();
        }
        // The hashes of one version say nothing about another.
        assert!(expected(&sums, "1.2.3", DEFAULT_TARGET).is_err());
        assert!(expected(&sums, &version, "riscv64gc-unknown-linux-gnu").is_err());
    }

    #[test]
    fn hashes_are_right() {
        let mut copy = Vec::new();
        let Hashes { sha1, sha256 } = hashes(&mut &b"abc"[..], &mut copy).unwrap();
        assert_eq!(copy, b"abc");
        assert_eq!(sha1, "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(sha256, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
