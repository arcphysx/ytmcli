//! Makes the archives that a release offers for this kind of computer.
//!
//! Chromium has one of its own, because it is fifty times as big as ytmcli and
//! rarely changes. `chromium.txt` in ytmcli's folder says which one belongs to it:
//! the first line identifies it, and the others are its files and folders.
//! `install.sh` and the updater download it only if no installed version has it.

use crate::{chromium::Chromium, hex, licenses, run};
use anyhow::{Context, Result, bail};
use aws_lc_rs::digest;
use download_cef::DEFAULT_TARGET;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const CHROMIUM_LICENSES: &str = "chromium-licenses";

/// Packs the folder. The names are the ones that `install.sh` and the updater ask for.
pub fn package(root: &Path, target: &Path, folder: &Path, chromium: &Chromium) -> Result<()> {
    let processor = match env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        other => bail!("there are no releases for {other} processors"),
    };
    let platform = format!("{}-{processor}", env::consts::OS);
    fs::copy(root.join("LICENSE"), folder.join("LICENSE"))?;
    // The engine contains some of CEF's own code, so its license goes with both.
    let libraries = folder.join("library-licenses");
    fs::create_dir_all(&libraries)?;
    fs::write(libraries.join("LIBRARIES.txt"), licenses::notices(root, DEFAULT_TARGET)?)?;
    fs::copy(licenses::of_rust(root)?, libraries.join("RUST-LICENSES.html"))?;
    fs::copy(&chromium.license, libraries.join("CEF-LICENSE.txt"))?;
    let licenses = folder.join(CHROMIUM_LICENSES);
    fs::create_dir_all(&licenses)?;
    fs::copy(&chromium.license, licenses.join("CEF-LICENSE.txt"))?;
    fs::copy(chromium.folder.join("CREDITS.html"), licenses.join("CREDITS.html"))?;
    fs::write(licenses.join("README.txt"), about(&chromium.version)?)?;

    let mut parts = browser_parts(folder)?;
    parts.push(CHROMIUM_LICENSES.into());
    let (browser, own): (Vec<_>, Vec<_>) =
        contents(folder)?.into_iter().partition(|path| parts.iter().any(|part| path.starts_with(part)));
    let list = format!("{} {}\n{}\n", chromium.version, fingerprint(folder, &browser)?, parts.join("\n"));
    fs::write(folder.join("chromium.txt"), list)?;
    let own = [own, vec!["chromium.txt".into()]].concat();

    pack(target, &format!("ytmcli-{platform}.tar.xz"), &own)?;
    pack(target, &format!("chromium-{platform}.tar.xz"), &browser)?;
    // Everything in one, for version 0.1.1 and older and for a Linux without xz.
    pack(target, &format!("ytmcli-{platform}.tar.gz"), &[own, browser].concat())
}

/// What is Chromium's in the folder. The list decides what the updater takes over.
fn browser_parts(folder: &Path) -> Result<Vec<String>> {
    if cfg!(target_os = "macos") {
        return Ok(vec!["ytmcli-engine.app/Contents/Frameworks/Chromium Embedded Framework.framework".into()]);
    }
    let mut parts = Vec::new();
    for entry in fs::read_dir(folder.join("engine"))? {
        let name = entry?.file_name().into_string().ok().context("a file has a strange name")?;
        if name != "ytmcli-engine" {
            parts.push(format!("engine/{name}"));
        }
    }
    parts.sort();
    Ok(parts)
}

/// Every file and folder inside, always in the same order.
fn contents(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut open = vec![folder.to_owned()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(next)? {
            let entry = entry?;
            found.push(entry.path().strip_prefix(folder)?.to_owned());
            if entry.file_type()?.is_dir() {
                open.push(entry.path());
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Tells one Chromium from another, even if both have the same version.
fn fingerprint(folder: &Path, paths: &[PathBuf]) -> Result<String> {
    let mut all = digest::Context::new(&digest::SHA256);
    for path in paths.iter().filter(|path| folder.join(path).is_file()) {
        let contents = digest::digest(&digest::SHA256, &fs::read(folder.join(path))?);
        all.update(format!("{}  {}\n", hex(contents.as_ref()), path.display()).as_bytes());
    }
    Ok(hex(&all.finish().as_ref()[..8]))
}

/// Packs some of the paths in `target/ytmcli`.
fn pack(target: &Path, name: &str, paths: &[PathBuf]) -> Result<()> {
    let (archive, list) = (target.join(name), target.join("package.list"));
    let lines: Vec<_> = paths.iter().map(|path| format!("ytmcli/{}\n", path.display())).collect();
    fs::write(&list, lines.concat())?;
    let is_xz = name.ends_with("xz");
    let mut tar = Command::new("tar");
    // Without the first one, macOS adds a hidden file for every other one.
    tar.env("COPYFILE_DISABLE", "1").env("XZ_OPT", "-9");
    if cfg!(target_os = "macos") && is_xz {
        tar.args(["--options", "xz:compression-level=9"]);
    }
    tar.arg(if is_xz { "-cJf" } else { "-czf" }).arg(&archive).arg("-C").arg(target);
    run(tar.args(["--no-recursion", "-T"]).arg(&list))?;
    fs::remove_file(list)?;
    println!("Packed {}, {:.1} MB", archive.display(), fs::metadata(&archive)?.len() as f64 / 1e6);
    Ok(())
}

/// What the licenses want people to know who get this Chromium: whose it is, what
/// is different, and where its source code is.
fn about(version: &str) -> Result<String> {
    // Such as 158.0.7+g8900448+chromium-158.0.8127.108.
    let mut parts = version.split('+');
    let (Some(cef), Some(commit), Some(chromium)) = (
        parts.next(),
        parts.next().and_then(|part| part.strip_prefix('g')),
        parts.next().and_then(|part| part.strip_prefix("chromium-")),
    ) else {
        bail!("Chromium has an unknown version: {version}")
    };
    let changes = match cfg!(target_os = "macos") {
        true => "- the translations into other languages than English",
        false => {
            "- the translations into other languages than English\n\
             - the debugging information in the libraries (strip --strip-unneeded)"
        }
    };
    Ok(format!(
        "\
THE BROWSER IN YTMCLI

ytmcli comes with the Chromium Embedded Framework (CEF) {cef}, which is made of
Chromium {chromium}. It is the build that the CEF project offers at
https://cef-builds.spotifycdn.com. None of its code was changed. These parts were
left out:

{changes}

ytmcli is not made or endorsed by Google, the Chromium project or the CEF project.


LICENSES

CEF-LICENSE.txt   CEF itself
CREDITS.html      Chromium and the other projects in it, such as FFmpeg and WebKit

They belong to this browser and have to stay with every copy of it. ytmcli's own
license does not apply to it.


SOURCE CODE

CEF       https://github.com/chromiumembedded/cef/tree/{commit}
Chromium  https://commondatastorage.googleapis.com/chromium-browser-official/chromium-{chromium}.tar.xz
          https://chromium.googlesource.com/chromium/src/+/refs/tags/{chromium}

The second one includes the source code of the other projects. This is how to build
all of it:

          https://chromiumembedded.github.io/cef/branches_and_building

Some of the projects, such as FFmpeg and parts of WebKit, have the GNU Lesser
General Public License. You may change them, build the browser again and put it in
the place of this one, and take it apart to find mistakes in your changes.
"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_learn_where_the_source_code_is() {
        let text = about("158.0.7+g8900448+chromium-158.0.8127.108").unwrap();
        assert!(text.contains("/cef/tree/8900448\n") && text.contains("/chromium-158.0.8127.108.tar.xz\n"));
        assert!(about("158.0.7").is_err());
    }

    #[test]
    fn a_fingerprint_belongs_to_names_and_contents() {
        let folder = env::temp_dir().join(format!("ytmcli-package-{}", std::process::id()));
        fs::create_dir_all(folder.join("a")).unwrap();
        let mark = |name: &str, text: &str| {
            fs::write(folder.join(name), text).unwrap();
            let mark = fingerprint(&folder, &contents(&folder).unwrap()).unwrap();
            fs::remove_file(folder.join(name)).unwrap();
            mark
        };
        let first = mark("a/one", "1");
        assert_eq!((first.len(), &first), (16, &mark("a/one", "1")));
        assert!(first != mark("a/two", "1") && first != mark("a/one", "2"));
        fs::remove_dir_all(folder).unwrap();
    }
}
