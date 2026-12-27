//! Gives ytmcli a new version, everywhere it is written down.

use crate::{cargo, run};
use anyhow::{Context, Result, ensure};
use semver::Version;
use std::{fs, path::Path, process::Command};

const NEWS: &str = "## Unreleased\n";

/// `wanted` is a version, or the part of the current one that goes up.
pub fn set(root: &Path, wanted: &str) -> Result<()> {
    let old = Version::parse(env!("CARGO_PKG_VERSION"))?;
    let new = next(&old, wanted)?;
    let (manifest, changelog) = (root.join("Cargo.toml"), root.join("CHANGELOG.md"));
    let today = String::from_utf8(Command::new("date").arg("+%Y-%m-%d").output()?.stdout)?;
    let news = release(&fs::read_to_string(&changelog)?, &old, &new, today.trim())?;
    let settings = fs::read_to_string(&manifest)?;
    let (before, after) =
        settings.split_once(&format!("\nversion = \"{old}\"\n")).context("Cargo.toml has no version")?;

    fs::write(&manifest, format!("{before}\nversion = \"{new}\"\n{after}"))?;
    fs::write(&changelog, news)?;
    // Writes the new number into Cargo.lock and changes nothing else in it.
    run(cargo(root).args(["update", "--workspace", "--offline", "--quiet"]))?;
    println!("This is ytmcli {new} now. Look at the changes, then publish them:\n");
    println!("  git commit -am \"Release {new}\"");
    println!("  git tag v{new}");
    println!("  git push origin HEAD v{new}");
    println!("\nGitHub then builds a draft, which takes a while. Sign and publish it with:\n");
    println!("  cargo xtask publish");
    Ok(())
}

fn next(old: &Version, wanted: &str) -> Result<Version> {
    let Version { major, minor, patch, .. } = *old;
    let new = match wanted {
        "major" => Version::new(major + 1, 0, 0),
        "minor" => Version::new(major, minor + 1, 0),
        "patch" => Version::new(major, minor, patch + 1),
        _ => Version::parse(wanted).with_context(|| format!("{wanted} is not a version like 1.2.3"))?,
    };
    // The installer and the updater only know plain numbers.
    ensure!(new.pre.is_empty() && new.build.is_empty(), "{new} should consist of three numbers");
    Ok(new)
}

/// Moves the news of the changelog under the new version.
fn release(changelog: &str, old: &Version, new: &Version, date: &str) -> Result<String> {
    // The very first release keeps the number that is already there.
    let is_first = new == old && !changelog.contains(&format!("\n## {old} "));
    ensure!(new > old || is_first, "the version has to be higher than {old}");
    let (before, after) = changelog.split_once(NEWS).context("CHANGELOG.md has no part called Unreleased")?;
    let news = after.split("\n## ").next().unwrap_or_default();
    ensure!(!news.trim().is_empty(), "write into CHANGELOG.md what is new, below \"Unreleased\"");
    Ok(format!("{before}{NEWS}\n## {new} ({date})\n{after}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_go_up() {
        let old = Version::new(1, 2, 3);
        let next = |wanted| next(&old, wanted).map(|new| new.to_string()).ok();
        assert_eq!(next("major").as_deref(), Some("2.0.0"));
        assert_eq!(next("minor").as_deref(), Some("1.3.0"));
        assert_eq!(next("patch").as_deref(), Some("1.2.4"));
        assert_eq!(next("4.5.6").as_deref(), Some("4.5.6"));
        assert_eq!((next("1.3"), next("v1.3.0"), next("1.3.0-beta")), (None, None, None));
    }

    #[test]
    fn news_get_the_new_version() {
        let (first, second) = (Version::new(0, 1, 0), Version::new(0, 2, 0));
        let start = "# Changelog\n\n## Unreleased\n\n- One\n";
        let one = release(start, &first, &first, "2030-01-02").unwrap();
        assert_eq!(one, "# Changelog\n\n## Unreleased\n\n## 0.1.0 (2030-01-02)\n\n- One\n");
        // Nothing is new yet, and a version is only released once.
        assert!(release(&one, &first, &second, "2030-01-03").is_err());
        let more = one.replace("Unreleased\n", "Unreleased\n\n- Two\n");
        assert!(release(&more, &first, &first, "2030-01-03").is_err());
        let two = release(&more, &first, &second, "2030-01-03").unwrap();
        assert!(two.contains("## Unreleased\n\n## 0.2.0 (2030-01-03)\n\n- Two\n\n## 0.1.0 (2030-01-02)\n\n- One\n"));
    }
}
