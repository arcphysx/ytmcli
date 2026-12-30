//! Puts the programs together, and makes the archives that a release offers for
//! this kind of computer.
//!
//! macOS wants the engine and its sign-in window in an app, whose name it shows. Then
//! the folder has these files, and the same without the app on Linux. On Windows, there
//! is no such window.
//!
//! ```text
//! ytm
//! ytmcli-engine.app/Contents/MacOS/ytmcli-engine    engine/ytmcli-engine
//! ytmcli-engine.app/Contents/MacOS/ytmcli-signin    engine/ytmcli-signin
//! ```

use crate::{licenses, run};
use anyhow::{Result, bail};
use flate2::{Compression, write::GzEncoder};
use lzma_rust2::{XzOptions, XzWriter};
use std::{
    env,
    env::consts::EXE_SUFFIX,
    fs,
    fs::File,
    io::{BufWriter, Write},
    path::Path,
    process::Command,
};

pub const PROGRAMS: [&str; 3] = ["ytmcli", "ytmcli-engine", "ytmcli-signin"];
/// The ones that belong together in the background.
const INNER: &[&str] = if cfg!(windows) { &["ytmcli-engine"] } else { &["ytmcli-engine", "ytmcli-signin"] };
const APP: &str = "ytmcli-engine.app";
const ABOUT_APP: &str = include_str!("Info.plist");

/// Fills the folder with the programs that Cargo has made.
pub fn assemble(profile: &Path, folder: &Path) -> Result<()> {
    // From scratch, so that nothing old is left in it. Replacing a program in
    // place would also crash a running copy.
    if folder.exists() {
        fs::remove_dir_all(folder)?;
    }
    let is_mac = cfg!(target_os = "macos");
    let app = folder.join(APP);
    let engine = if is_mac { app.join("Contents/MacOS") } else { folder.join("engine") };
    fs::create_dir_all(&engine)?;
    let ytm = format!("ytm{EXE_SUFFIX}");
    fs::copy(profile.join(&ytm), folder.join(&ytm))?;
    for name in INNER.iter().map(|name| format!("{name}{EXE_SUFFIX}")) {
        fs::copy(profile.join(&name), engine.join(&name))?;
    }
    if is_mac {
        fs::write(app.join("Contents/Info.plist"), ABOUT_APP.replace("VERSION", env!("CARGO_PKG_VERSION")))?;
        // Without an identity. It only ties the files of the app together, and gives
        // both programs the same name, which macOS uses for their temporary files.
        for part in [&engine.join("ytmcli-signin"), &app] {
            run(Command::new("codesign").args(["--force", "--sign", "-", "--identifier", "ytmcli.engine"]).arg(part))?;
        }
    }
    println!("Built {}", folder.join(ytm).display());
    Ok(())
}

/// Packs the folder. The names are the ones that the installers and the updater ask for.
pub fn package(root: &Path, target: &Path, folder: &Path) -> Result<()> {
    let processor = match env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        other => bail!("there are no releases for {other} processors"),
    };
    let platform = format!("{}-{processor}", env::consts::OS);
    fs::copy(root.join("LICENSE"), folder.join("LICENSE"))?;
    let libraries = folder.join("library-licenses");
    fs::create_dir_all(&libraries)?;
    fs::write(libraries.join("LIBRARIES.txt"), licenses::notices(root, &licenses::host()?)?)?;
    fs::copy(licenses::of_rust(root)?, libraries.join("RUST-LICENSES.html"))?;

    // For the installer, because every system can unpack it.
    pack(target, &format!("ytmcli-{platform}.tar.gz"), "ytmcli")?;
    // For the updater.
    pack(target, &format!("ytmcli-{platform}.tar.xz"), "ytmcli")?;
    // Version 0.2 can't update without a second archive, which used to have its
    // browser. This one only has the license that is there anyway. That version never
    // ran on Windows.
    if cfg!(windows) { Ok(()) } else { pack(target, &format!("chromium-{platform}.tar.xz"), "ytmcli/LICENSE") }
}

/// Packs something in `target`.
fn pack(target: &Path, name: &str, what: &str) -> Result<()> {
    let archive = target.join(name);
    let file = BufWriter::new(File::create(&archive)?);
    let mut file = if name.ends_with("xz") {
        collect(target, what, XzWriter::new(file, XzOptions::with_preset(9))?)?.finish()?
    } else {
        collect(target, what, GzEncoder::new(file, Compression::best()))?.finish()?
    };
    file.flush()?;
    println!("Packed {}, {:.1} MB", archive.display(), fs::metadata(&archive)?.len() as f64 / 1e6);
    Ok(())
}

/// Writes a file or folder in `target` in tar's format.
fn collect<W: Write>(target: &Path, what: &str, output: W) -> Result<W> {
    let mut archive = tar::Builder::new(output);
    // Neither who has built this, nor when. Programs stay programs.
    archive.mode(tar::HeaderMode::Deterministic);
    let path = target.join(what);
    if path.is_dir() {
        archive.append_dir_all(what, path)?
    } else {
        archive.append_path_with_name(path, what)?
    }
    Ok(archive.into_inner()?)
}
