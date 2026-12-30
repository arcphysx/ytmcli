//! Collects the licenses of the Rust libraries that end up in the programs.
//!
//! Nearly all of them ask for their notice to come with every copy. Most libraries
//! bring it along. `xtask/licenses` has the notices of projects that only keep it in
//! their repository, under the last part of the repository's address.

use crate::{cargo, package::PROGRAMS};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// JavaScript that is inside the engine. Its licenses are at the top.
const SOLVER: &str = include_str!("../../crates/engine/solver/yt.solver.lib.min.js");
const SOLVER_HOME: &str = "https://github.com/yt-dlp/ejs";
const NAMES: [&str; 6] = ["license", "licence", "copying", "copyright", "notice", "unlicense"];
const ABOUT: &str = "\
THE LIBRARIES IN YTMCLI

ytmcli is made with these libraries. The list has their licenses, as their authors
state them, and where they and their source code come from. All texts are below it.
None of them was changed.

RUST-LICENSES.html belongs to Rust's own standard library.

";

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Library {
    name: String,
    license: String,
    home: String,
    texts: Vec<String>,
}

/// The notices of everything in the programs for one kind of computer.
pub fn notices(root: &Path, target: &str) -> Result<String> {
    let mut libraries = libraries(root, &PROGRAMS, target)?;
    libraries.insert(solver()?);
    let mut all = ABOUT.to_owned();
    // Many have the same text, which is there only once.
    let mut texts: Vec<(&str, Vec<&str>)> = Vec::new();
    for Library { name, license, home, texts: own } in &libraries {
        all += &format!("{name}: {license}, {home}\n");
        for text in own {
            match texts.iter_mut().find(|(known, _)| known.split_whitespace().eq(text.split_whitespace())) {
                Some((_, users)) if users.last() == Some(&name.as_str()) => {}
                Some((_, users)) => users.push(name),
                None => texts.push((text, vec![name])),
            }
        }
    }
    for (text, users) in texts {
        all += &format!("\n{}\n{}\n\n{}\n", "=".repeat(80), users.join(", "), text.trim_matches('\n'));
    }
    Ok(all)
}

/// The program that finds the recipe for YouTube's codes, with what is in it.
fn solver() -> Result<Library> {
    let (text, _) = SOLVER.split_once("*/").context("the solver comes without its licenses")?;
    let text: Vec<_> = text.lines().skip(1).map(|line| line.trim_start_matches(" *").trim_start()).collect();
    Ok(Library {
        name: "yt-dlp-ejs, with astring and meriyah".into(),
        license: "Unlicense, MIT and ISC".into(),
        home: SOLVER_HOME.into(),
        texts: vec![text.join("\n")],
    })
}

/// What Cargo calls this kind of computer.
pub fn host() -> Result<String> {
    let answer = output(Command::new("rustc").arg("-vV"))?;
    let host = answer.lines().find_map(|line| line.strip_prefix("host: "));
    host.map(Into::into).context("rustc does not say what it runs on")
}

/// The notices of Rust's standard library, which come with the compiler.
pub fn of_rust(root: &Path) -> Result<PathBuf> {
    let answer = output(Command::new("rustc").current_dir(root).args(["--print", "sysroot"]))?;
    let file = Path::new(answer.trim()).join("share/doc/rust/COPYRIGHT-library.html");
    ensure!(file.exists(), "this Rust comes without {}; the one from rustup has it", file.display());
    Ok(file)
}

/// What Cargo puts into some packages. Libraries that only help to build them don't count.
fn libraries(root: &Path, packages: &[&str], target: &str) -> Result<BTreeSet<Library>> {
    let mut tree = cargo(root);
    tree.args(["tree", "--locked", "--edges", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}"]);
    tree.args(["--target", target]).args(packages.iter().flat_map(|name| ["--package", name]));
    let tree = output(&mut tree)?;
    // Such as "serde v1.0.0", followed by other remarks.
    let used: BTreeSet<_> = tree.lines().filter_map(|line| line.split_once(" v")).collect();
    let used: BTreeSet<_> =
        used.into_iter().map(|(name, rest)| (name, rest.split(' ').next().unwrap_or_default())).collect();

    let metadata = ["metadata", "--locked", "--format-version", "1", "--filter-platform", target];
    let metadata: Value = serde_json::from_str(&output(cargo(root).args(metadata))?)?;
    let packages = metadata["packages"].as_array().context("Cargo's answer has no packages")?;
    let mut found = BTreeSet::new();
    for package in packages {
        let text = |key: &str| package[key].as_str().unwrap_or_default();
        // The ones without a source are ytmcli's own.
        if package["source"].is_null() || !used.contains(&(text("name"), text("version"))) {
            continue;
        }
        let name = format!("{} {}", text("name"), text("version"));
        let folder = Path::new(text("manifest_path")).parent().context("a library has no folder")?;
        let mut texts = Vec::new();
        find_texts(folder, &mut texts)?;
        if texts.is_empty() {
            let project = text("repository").trim_end_matches('/').rsplit('/').next().unwrap_or_default();
            let file = root.join(format!("xtask/licenses/{}.txt", project.trim_end_matches(".git")));
            texts.push(fs::read_to_string(&file).with_context(|| {
                format!(
                    "{name} comes without its license. Look for it in {} and put it into {}",
                    text("repository"),
                    file.display()
                )
            })?);
        }
        found.insert(Library { name, license: text("license").into(), home: text("repository").into(), texts });
    }
    ensure!(!found.is_empty(), "Cargo names no libraries for {target}");
    Ok(found)
}

/// Also looks into the folders, which may have code of other people.
fn find_texts(folder: &Path, texts: &mut Vec<String>) -> Result<()> {
    let mut paths = fs::read_dir(folder)?.map(|entry| Ok(entry?.path())).collect::<Result<Vec<_>>>()?;
    paths.sort();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        if path.is_dir() {
            find_texts(&path, texts)?;
        } else if NAMES.iter().any(|start| name.starts_with(start)) && !name.ends_with(".rs") {
            texts.push(String::from_utf8_lossy(&fs::read(path)?).replace('\r', ""));
        }
    }
    Ok(())
}

fn output(command: &mut Command) -> Result<String> {
    let output = command.output().with_context(|| format!("cannot run {command:?}"))?;
    ensure!(output.status.success(), "{command:?} failed: {}", String::from_utf8_lossy(&output.stderr).trim());
    Ok(String::from_utf8(output.stdout)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Better found now than when GitHub builds a release.
    #[test]
    fn every_library_has_its_license() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let targets =
            ["aarch64-apple-darwin", "aarch64-unknown-linux-gnu", "x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"];
        for target in targets {
            let all = notices(root, target).unwrap();
            // A usual one, C code in folders, the decoder, and JavaScript.
            let texts =
                ["\nserde 1.", "the fiat-crypto authors", "Fabrice Bellard", "Mozilla Public License", "David Bonnet"];
            for text in texts {
                assert!(all.contains(text), "{target} has no {text}");
            }
            assert!(!all.contains("\nxtask") && !all.contains("\nclap_derive "), "these are only for building");
            // Some libraries have the same text in several folders.
            for users in all.split(&format!("\n{}\n", "=".repeat(80))).skip(1).filter_map(|part| part.lines().next()) {
                let users: Vec<_> = users.split(", ").collect();
                assert!(users.windows(2).all(|pair| pair[0] != pair[1]), "twice in {users:?}");
            }
        }
        assert!(of_rust(root).is_ok());
    }
}
