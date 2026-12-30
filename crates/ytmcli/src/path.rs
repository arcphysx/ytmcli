//! The user's part of PATH on Windows, which is in the registry. `install.ps1` adds
//! ytmcli's folder to it. On other systems, the shell's startup file does that.

use anyhow::Result;
use std::path::Path;

/// Whether the installer has added the folder with all versions.
#[cfg(windows)]
pub fn has(versions: &Path) -> bool {
    let key = windows_registry::CURRENT_USER.open("Environment");
    let path = key.and_then(|key| key.get_string("Path"));
    path.is_ok_and(|path| without(&path, versions) != path)
}

/// Takes the folder out again.
#[cfg(windows)]
pub fn clean(versions: &Path) -> Result<()> {
    let key = windows_registry::CURRENT_USER.options().read().write().open("Environment")?;
    let new = without(&key.get_string("Path")?, versions);
    // Other entries may contain variables, which only this kind of value allows.
    match key.get_type("Path")? {
        windows_registry::Type::ExpandString => key.set_expand_string("Path", new)?,
        _ => key.set_string("Path", new)?,
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn has(_: &Path) -> bool {
    false
}

#[cfg(not(windows))]
pub fn clean(_: &Path) -> Result<()> {
    Ok(())
}

/// The same folder can be written in several ways, so this asks the system. Everything
/// else stays exactly as it was.
#[cfg(any(windows, test))]
fn without(path: &str, versions: &Path) -> String {
    let real = versions.canonicalize().ok();
    let is_ours = |entry: &&str| {
        let entry = Path::new(entry);
        let is_in = |folder: &Path| folder == versions || real.is_some() && folder.canonicalize().ok() == real;
        entry.ends_with("current") && entry.parent().is_some_and(is_in)
    };
    path.split(';').filter(|entry| !is_ours(entry)).collect::<Vec<_>>().join(";")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs};

    #[test]
    fn only_our_folder_leaves_the_path() {
        let versions = env::temp_dir().join(format!("ytmcli-path-{}", std::process::id()));
        fs::create_dir_all(versions.join("current")).unwrap();
        let (own, others) = (versions.join("current"), [r"%USERPROFILE%\bin", "", "/other/current", "current"]);
        let other_way = versions.join("..").join(versions.file_name().unwrap()).join("current");
        for own in [&own, &other_way] {
            let path = [others[0], others[1], own.to_str().unwrap(), others[2], others[3]].join(";");
            assert_eq!(without(&path, &versions), others.join(";"));
        }
        // Neither what is inside, nor the folder itself.
        for other in [versions.join("current/engine"), versions.clone()] {
            assert_eq!(without(other.to_str().unwrap(), &versions), other.to_str().unwrap());
        }
        fs::remove_dir_all(&versions).unwrap();
        // Somebody may have deleted the folder by hand.
        assert_eq!(without(&format!("a;{}", own.display()), &versions), "a");
        assert_eq!(without("a;/gone/current", &versions), "a;/gone/current");
    }
}
