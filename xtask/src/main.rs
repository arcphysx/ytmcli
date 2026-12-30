//! Builds ytmcli and puts everything it needs into one folder.
//!
//! `cargo xtask build` does it with optimizations, `cargo xtask build --debug` without.
//! `cargo xtask package` also makes the archives that a release offers for this
//! kind of computer. `cargo xtask version minor` prepares the next one, and
//! `cargo xtask publish` signs and publishes it with the key from `cargo xtask key`.
//! `cargo xtask stats` shows how many people came.

mod licenses;
mod package;
mod signing;
mod stats;
mod version;

use anyhow::{Context, Result, bail, ensure};
use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

const NO_GH: &str = "cannot run gh. It is GitHub's own tool: https://cli.github.com";

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().context("xtask is inside the workspace")?;
    let arguments: Vec<String> = env::args().skip(1).collect();
    let (release, archive) = match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["build"] => (true, false),
        ["build", "--debug"] => (false, false),
        ["package"] => (true, true),
        ["version", wanted] => return version::set(root, wanted),
        ["publish"] => return signing::publish(root),
        ["sign", folder] => return signing::sign_folder(root, Path::new(folder)),
        ["key"] => return signing::create_key(root),
        ["stats"] => return stats::show(),
        _ => bail!(
            "usage: cargo xtask build [--debug] | package | version <major|minor|patch|1.2.3> | publish | key | stats"
        ),
    };
    let target = env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let profile = target.join(if release { "release" } else { "debug" });

    let mut build = cargo(root);
    build.arg("build").args(package::PROGRAMS.iter().flat_map(|name| ["--package", name]));
    if release {
        build.arg("--release");
    }
    if let Some(source) = source(root) {
        build.env("YTMCLI_BUILD", source);
    }
    run(&mut build)?;

    let output = target.join("ytmcli");
    package::assemble(&profile, &output)?;
    if archive { package::package(root, &target, &output) } else { Ok(()) }
}

/// Which commit this is, for `ytm --version`. Unknown without Git.
fn source(root: &Path) -> Option<String> {
    let git = |arguments: &[&str]| {
        let output = Command::new("git").current_dir(root).args(arguments).output().ok()?;
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    let commit = git(&["log", "-1", "--format=%h, %cs"])?;
    let is_changed = !git(&["status", "--porcelain"])?.is_empty();
    Some(if is_changed { format!("{commit}, with changes") } else { commit })
}

fn cargo(root: &Path) -> Command {
    let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.current_dir(root);
    command
}

fn run(command: &mut Command) -> Result<()> {
    let status = command.status().with_context(|| format!("cannot run {command:?}"))?;
    ensure!(status.success(), "{command:?} failed");
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let is_plain = text.len().is_multiple_of(2) && text.bytes().all(|byte| byte.is_ascii_hexdigit());
    is_plain
        .then(|| (0..text.len()).step_by(2).filter_map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok()).collect())
}
