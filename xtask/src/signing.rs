//! Signs a release and publishes it.
//!
//! GitHub builds releases, but only as drafts. The key that signs them stays on
//! the author's computer, so nobody can replace a release with access to GitHub
//! alone: installed copies only take updates that this key has signed.

use crate::{hex, run};
use anyhow::{Context, Result, bail, ensure};
use aws_lc_rs::{
    encoding::{AsBigEndian, Curve25519SeedBin},
    signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey},
};
use std::{
    env, fs,
    io::{Write, stdin, stdout},
    path::{Path, PathBuf},
    process::Command,
};
use ytmcli_protocol::{paths, system};

/// Makes the secret key easy to recognize, for people and for the secret scanner.
const MARK: &str = "ytmcli-secret-key-";
const ABOUT: &str = "\
# This key signs the releases of ytmcli. Keep a copy of the last line in your
# password manager. Without it, installed copies can never be updated again, and
# whoever has it can give them any update.
";
/// The ones called chromium are nearly empty: `package.rs` says why.
const ARCHIVES: [&str; 11] = [
    "chromium-linux-arm64.tar.xz",
    "chromium-linux-x64.tar.xz",
    "chromium-macos-arm64.tar.xz",
    "ytmcli-linux-arm64.tar.gz",
    "ytmcli-linux-arm64.tar.xz",
    "ytmcli-linux-x64.tar.gz",
    "ytmcli-linux-x64.tar.xz",
    "ytmcli-macos-arm64.tar.gz",
    "ytmcli-macos-arm64.tar.xz",
    "ytmcli-windows-x64.tar.gz",
    "ytmcli-windows-x64.tar.xz",
];

/// The public half, which every copy of ytmcli carries.
fn public_file(root: &Path) -> PathBuf {
    root.join("crates/ytmcli/release-key.pub")
}

/// Outside of the repository and of everything that `ytm uninstall` removes.
fn secret_file() -> Result<PathBuf> {
    if let Some(path) = env::var_os("YTMCLI_SIGNING_KEY").filter(|path| !path.is_empty()) {
        return Ok(path.into());
    }
    Ok(paths::user()?.join(".config/ytmcli-release/signing-key"))
}

/// Makes the key. There is only ever one.
pub fn create_key(root: &Path) -> Result<()> {
    let (secret, public) = (secret_file()?, public_file(root));
    ensure!(!secret.exists(), "there already is a key in {}", secret.display());
    let known = fs::read_to_string(&public)?;
    ensure!(
        public_keys(&known).next().is_none(),
        "{} already has a key. Installed copies only trust that one, so a new one helps nobody who has ytmcli. \
         If the old one is really lost, remove its line first",
        public.display()
    );
    let key = Ed25519KeyPair::generate().ok().context("cannot make a key")?;
    let seed: Option<Curve25519SeedBin> = key.seed().ok().and_then(|seed| seed.as_be_bytes().ok());
    let seed = seed.context("cannot read the key")?;
    system::private_folder().recursive(true).create(secret.parent().context("the key needs a folder")?)?;
    let mut file = system::private_file().open(&secret)?;
    writeln!(file, "{ABOUT}{MARK}{}", hex(seed.as_ref()))?;
    fs::write(&public, format!("{}\n{}\n", known.trim_end(), hex(key.public_key().as_ref())))?;
    println!("The secret key is in {}.", secret.display());
    println!("Put a copy of its last line into your password manager, and show it to nobody.");
    println!("The public key is in {}. Commit that file.", public.display());
    Ok(())
}

/// The key of this computer, if it is the one that this ytmcli trusts.
fn own_key(root: &Path) -> Result<Ed25519KeyPair> {
    let secret = secret_file()?;
    let secret = fs::read_to_string(&secret)
        .with_context(|| format!("the key that signs releases is not in {}", secret.display()))?;
    let key = read_key(&secret)?;
    let own = hex(key.public_key().as_ref());
    ensure!(
        public_keys(&fs::read_to_string(public_file(root))?).any(|known| known == own),
        "this key is not the one that ytmcli trusts"
    );
    Ok(key)
}

/// Signs a release of this version in a folder, for tests. `publish` does it for real ones.
pub fn sign_folder(root: &Path, folder: &Path) -> Result<()> {
    let sums = fs::read_to_string(folder.join("SHA256SUMS"))?;
    Ok(fs::write(folder.join("SHA256SUMS.sig"), sign(&own_key(root)?, env!("CARGO_PKG_VERSION"), &sums))?)
}

/// Signs the draft that GitHub has built for this version, and publishes it.
pub fn publish(root: &Path) -> Result<()> {
    let version = env!("CARGO_PKG_VERSION");
    let tag = format!("v{version}");
    let key = own_key(root)?;
    let release = |action: &str| {
        let mut gh = Command::new("gh");
        gh.current_dir(root).args(["release", action, &tag, "--repo", env!("CARGO_PKG_REPOSITORY")]);
        gh
    };
    let state = release("view").args(["--json", "isDraft", "--jq", ".isDraft"]).output();
    let state = state.context(crate::NO_GH)?;
    match String::from_utf8_lossy(&state.stdout).trim() {
        "true" => {}
        "false" => bail!("{tag} is published already"),
        _ => bail!("there is no draft of {tag} yet: {}", String::from_utf8_lossy(&state.stderr).trim()),
    }

    let folder = env::temp_dir().join(format!("ytmcli-publish-{}", std::process::id()));
    system::private_folder().create(&folder)?;
    let result = (|| {
        run(release("download").args(["--pattern", "SHA256SUMS", "--pattern", "VERSION", "--dir"]).arg(&folder))?;
        ensure!(fs::read_to_string(folder.join("VERSION"))?.trim() == version, "the draft is another version");
        let sums = fs::read_to_string(folder.join("SHA256SUMS"))?;
        check(&sums)?;
        println!("ytmcli {version}, built by GitHub:\n\n{sums}");
        if !confirm("Sign this and publish it for everybody?")? {
            println!("Nothing has changed.");
            return Ok(());
        }
        let file = folder.join("SHA256SUMS.sig");
        fs::write(&file, sign(&key, version, &sums))?;
        run(release("upload").arg(file).arg("--clobber"))?;
        run(release("edit").args(["--draft=false", "--latest"]))?;
        println!("ytmcli {version} is published.");
        Ok(())
    })();
    let _ = fs::remove_dir_all(folder);
    result
}

fn confirm(question: &str) -> Result<bool> {
    print!("{question} [y/N] ");
    stdout().flush()?;
    let mut answer = String::new();
    stdin().read_line(&mut answer)?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes"))
}

/// The list has to name exactly what a release offers.
fn check(sums: &str) -> Result<()> {
    let mut names = Vec::new();
    for line in sums.lines() {
        let (hash, name) = line.split_once("  ").context("SHA256SUMS is damaged")?;
        ensure!(hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()), "{name} has no hash");
        names.push(name);
    }
    names.sort_unstable();
    ensure!(names == ARCHIVES, "the release should have {ARCHIVES:?}, but it has {names:?}");
    Ok(())
}

/// `check_signature` in ytmcli's `update.rs` is the other side of this. The
/// version is part of the text, so nobody can pass off an old release as a new one.
fn sign(key: &Ed25519KeyPair, version: &str, sums: &str) -> String {
    let text = format!("ytmcli {version}\n{sums}");
    let signature = key.sign(text.as_bytes());
    let public = UnparsedPublicKey::new(&ED25519, key.public_key().as_ref());
    public.verify(text.as_bytes(), signature.as_ref()).expect("a new signature is right");
    format!("{}\n", hex(signature.as_ref()))
}

fn read_key(text: &str) -> Result<Ed25519KeyPair> {
    let secret = text.lines().find_map(|line| line.trim().strip_prefix(MARK));
    let seed = secret.and_then(crate::unhex).filter(|seed| seed.len() == 32);
    let key = seed.and_then(|seed| Ed25519KeyPair::from_seed_unchecked(&seed).ok());
    key.context("the key that signs releases is damaged")
}

fn public_keys(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#'))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ytmcli's `update.rs` checks the same signature.
    #[test]
    fn signatures_are_the_ones_that_ytmcli_expects() {
        let key = read_key(&format!("{ABOUT}{MARK}{}\n", "07".repeat(32))).unwrap();
        assert_eq!(hex(key.public_key().as_ref()), "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c");
        assert_eq!(
            sign(&key, "1.2.3", "abc  file\n"),
            "be1b22b8027eceb16b0588d7daabece8b20f4a984d8913a8fa4946aae65b984cb8484bff83b2feec5ca1ed25adc367cd02191f9274e05703a25e083cea9f750f\n"
        );
        for damaged in ["", "07", &"07".repeat(33), &"xy".repeat(32)] {
            assert!(read_key(&format!("{MARK}{damaged}")).is_err());
        }
    }

    #[test]
    fn only_complete_releases_are_signed() {
        let line = |name: &str| format!("{}  {name}\n", "a".repeat(64));
        let all: String = ARCHIVES.into_iter().map(line).collect();
        assert!(check(&all).is_ok());
        assert!(check(&all.replace(&line(ARCHIVES[2]), "")).is_err());
        assert!(check(&(all.clone() + &line("extra.tar.gz"))).is_err());
        assert!(check(&all.replacen('a', "?", 1)).is_err());
    }
}
