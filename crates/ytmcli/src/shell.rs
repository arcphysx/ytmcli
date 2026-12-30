//! Completes ytm's commands with the tab key, in the shells that can.
//!
//! The shell asks `ytm completions <shell>` for the rules each time it starts,
//! so they always match the installed version. A few lines in the shell's
//! startup file make it ask. They stand between two marks, which is how
//! `ytm uninstall` finds them again.

use anyhow::{Context, Result};
use clap::{Command, ValueEnum};
use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};
use ytmcli_protocol::{paths, system};

const START: &str = "# >>> ytmcli >>>";
const END: &str = "# <<< ytmcli <<<";
const ABOUT: &str = "# Finds ytm and completes its commands with the tab key. `ytm uninstall` removes this.";
/// Every file that [`Shell::startup_file`] may choose, except the one for fish.
const STARTUP_FILES: [&str; 5] = [".zshrc", ".bashrc", ".bash_profile", ".bash_login", ".profile"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Shell {
    Zsh,
    Bash,
    Fish,
    #[value(name = "powershell")]
    Power,
}

impl Shell {
    /// The user's usual shell.
    fn usual() -> Option<Self> {
        let path = PathBuf::from(env::var_os("SHELL")?);
        Self::from_str(path.file_name()?.to_str()?, false).ok()
    }

    /// What the shell has to run to know ytm's commands.
    pub fn rules(self, command: &Command) -> String {
        let kind = match self {
            Self::Zsh => clap_complete::Shell::Zsh,
            Self::Bash => clap_complete::Shell::Bash,
            Self::Fish => clap_complete::Shell::Fish,
            Self::Power => clap_complete::Shell::PowerShell,
        };
        // Options that only ytm itself uses are hidden from the help, but
        // clap_complete would still offer them.
        let mut visible = Command::new("ytmcli")
            .version(env!("CARGO_PKG_VERSION"))
            .subcommands(command.get_subcommands().cloned())
            .disable_help_subcommand(true);
        let mut rules = Vec::new();
        clap_complete::generate(kind, &mut visible, "ytm", &mut rules);
        let rules = String::from_utf8_lossy(&rules).into_owned();
        match self {
            // A plain zsh completes nothing until it is told to.
            Self::Zsh => {
                rules.replacen('\n', "\n(( $+functions[compdef] )) || { autoload -Uz compinit && compinit -i }\n", 1)
            }
            _ => rules,
        }
    }

    /// The file that the shell reads whenever it starts. `None` if only the user can
    /// decide about it: PowerShell complains about such a file until it is allowed.
    fn startup_file(self, user: &Path) -> Option<PathBuf> {
        let set = |name| env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        Some(match self {
            Self::Zsh => set("ZDOTDIR").unwrap_or_else(|| user.into()).join(".zshrc"),
            // On macOS, every new terminal is a login shell. Those read only
            // the first of these files that exists.
            Self::Bash if cfg!(target_os = "macos") => {
                let names = [".bash_profile", ".bash_login", ".profile"];
                user.join(names.into_iter().find(|name| user.join(name).exists()).unwrap_or(names[0]))
            }
            Self::Bash => user.join(".bashrc"),
            Self::Fish => {
                set("XDG_CONFIG_HOME").unwrap_or_else(|| user.join(".config")).join("fish/conf.d/ytmcli.fish")
            }
            Self::Power => return None,
        })
    }

    fn lines(self) -> String {
        let setup = match self {
            Self::Fish => [
                r#"contains "$HOME/.local/bin" $PATH; or set -gx PATH "$HOME/.local/bin" $PATH"#,
                "command -q ytm; and ytm completions fish | source",
            ],
            Self::Zsh | Self::Bash => [
                r#"case ":$PATH:" in *":$HOME/.local/bin:"*) ;; *) export PATH="$HOME/.local/bin:$PATH" ;; esac"#,
                match self {
                    Self::Zsh => r#"if command -v ytm >/dev/null; then eval "$(ytm completions zsh)"; fi"#,
                    // Other shells read some of the same files.
                    _ => {
                        r#"if [ -n "${BASH_VERSION:-}" ] && command -v ytm >/dev/null; then eval "$(ytm completions bash)"; fi"#
                    }
                },
            ],
            Self::Power => return "ytm completions powershell | Out-String | Invoke-Expression".into(),
        };
        format!("{START}\n{ABOUT}\n{}\n{}\n{END}\n", setup[0], setup[1])
    }
}

/// Sets up the user's own shell.
pub fn set_up() -> Result<()> {
    let shell = if cfg!(windows) { Some(Shell::Power) } else { Shell::usual() };
    let shell = shell.context("your shell is not zsh, bash or fish, so ytm can't complete commands in it")?;
    let user = paths::user()?;
    let Some(file) = shell.startup_file(&user) else {
        println!("Put this line into PowerShell's startup file, and the tab key completes ytm's commands:\n");
        println!("  {}\n", shell.lines());
        println!("`notepad $PROFILE` opens that file. PowerShell only reads it if scripts are allowed.");
        return Ok(());
    };
    let old = read(&file).with_context(|| format!("cannot read {}", file.display()))?;
    let shown = shorten(&file, &user);
    if old.contains(&shell.lines()) {
        println!("The tab key already completes ytm's commands, thanks to {shown}.");
    } else {
        let new = join(&without_lines(&old), &shell.lines());
        write(&file, &new).with_context(|| format!("cannot change {}", file.display()))?;
        println!("The tab key now completes ytm's commands in every new terminal. This is set in {shown}.");
        println!("To use it in this terminal as well, run: source {shown}");
    }
    let is_found = env::split_paths(&env::var_os("PATH").unwrap_or_default()).any(|folder| folder.join("ytm").exists());
    if !is_found && !user.join(".local/bin/ytm").exists() {
        let own = env::current_exe()?.canonicalize()?;
        println!("\nYour shell does not find `ytm` yet, because this copy is not installed. Link to it:");
        println!("  mkdir -p ~/.local/bin && ln -s '{}' ~/.local/bin/ytm", own.display());
    }
    Ok(())
}

/// The startup files that mention ytm because of [`set_up`].
pub fn changed_files(user: &Path) -> Vec<PathBuf> {
    let usual = STARTUP_FILES.iter().map(|name| user.join(name));
    let others = [Shell::Zsh, Shell::Fish].into_iter().filter_map(|shell| shell.startup_file(user));
    let mut files: Vec<_> = usual.chain(others).collect();
    files.sort();
    files.dedup();
    files.retain(|file| read(file).is_ok_and(|text| text.contains(START)));
    files
}

/// Takes ytm's lines out of a file, and removes it if nothing else is in it.
pub fn clean(file: &Path) -> io::Result<()> {
    let rest = without_lines(&read(file)?);
    if rest.trim().is_empty() { fs::remove_file(file) } else { write(file, &rest) }
}

/// A path as people write it. On Windows they write all of it, except what the system
/// puts in front.
pub fn shorten(path: &Path, user: &Path) -> String {
    match path.strip_prefix(user) {
        Ok(rest) if cfg!(unix) => format!("~/{}", rest.display()),
        _ => path.display().to_string().trim_start_matches(r"\\?\").into(),
    }
}

/// A missing file is an empty one.
fn read(file: &Path) -> io::Result<String> {
    match fs::read_to_string(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        result => result,
    }
}

/// Replaces the file in one step, so that nothing can cut it in half. Links
/// stay links, because people keep such files elsewhere.
fn write(file: &Path, text: &str) -> io::Result<()> {
    if !file.exists() {
        fs::create_dir_all(file.parent().unwrap_or(file))?;
        return OpenOptions::new().write(true).create_new(true).open(file)?.write_all(text.as_bytes());
    }
    let file = file.canonicalize()?;
    let mut name = file.file_name().unwrap_or_default().to_owned();
    name.push(format!(".ytmcli-{}", std::process::id()));
    let draft = file.with_file_name(name);
    // The file may hold secrets, so nobody else can read the draft at any time.
    let written = system::private_file()
        .open(&draft)
        .and_then(|mut draft| draft.write_all(text.as_bytes()))
        .and_then(|()| fs::set_permissions(&draft, fs::metadata(&file)?.permissions()))
        .and_then(|()| fs::rename(&draft, &file));
    if written.is_err() {
        let _ = fs::remove_file(&draft);
    }
    written
}

fn join(text: &str, lines: &str) -> String {
    let text = text.trim_end_matches('\n');
    if text.is_empty() { lines.into() } else { format!("{text}\n\n{lines}") }
}

/// The text without everything from [`START`] to [`END`], and without the empty
/// line in front of it.
fn without_lines(text: &str) -> String {
    let Some((before, rest)) = text.split_once(START) else { return text.into() };
    // Without an end, somebody has changed it by hand. Better leave that alone.
    let Some((_, after)) = rest.split_once(END) else { return text.into() };
    let before = before.strip_suffix("\n\n").map_or(before.into(), |before| format!("{before}\n"));
    without_lines(&format!("{before}{}", after.strip_prefix('\n').unwrap_or(after)))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_lines_go_in_once_and_come_out_again() {
        let lines = Shell::Zsh.lines();
        for old in ["", "alias a=b\n", "alias a=b\n\nexport C=1\n"] {
            let new = join(old, &lines);
            assert!(new.ends_with(&lines) && new.starts_with(old));
            assert_eq!(without_lines(&new), old);
            // An older version's lines make room for the new ones.
            assert_eq!(join(&without_lines(&new.replace("export PATH", "PATH")), &lines), new);
            // Something that was added later stays.
            assert_eq!(without_lines(&format!("{new}later\n")), format!("{old}later\n"));
        }
        let broken = format!("a\n{START}\nb\n");
        assert_eq!(without_lines(&broken), broken);
    }

    #[test]
    fn startup_files_are_changed_in_place() {
        let folder = env::temp_dir().join(format!("ytmcli-shell-{}", std::process::id()));
        fs::create_dir_all(folder.join("dotfiles")).unwrap();
        let (real, link) = (folder.join("dotfiles/zshrc"), folder.join(".zshrc"));
        fs::write(&real, "alias a=b\n").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write(&link, &join("alias a=b\n", &Shell::Zsh.lines())).unwrap();
        assert!(link.is_symlink() && fs::read_to_string(&real).unwrap().contains(START));
        assert!(changed_files(&folder).contains(&link));
        clean(&link).unwrap();
        assert_eq!(fs::read_to_string(&real).unwrap(), "alias a=b\n");
        assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o640);
        assert_eq!(fs::read_dir(folder.join("dotfiles")).unwrap().count(), 1);

        // A file that only ytm has written goes away as a whole.
        let own = folder.join("fish/conf.d/ytmcli.fish");
        write(&own, &Shell::Fish.lines()).unwrap();
        clean(&own).unwrap();
        assert!(!own.exists());
        fs::remove_dir_all(folder).unwrap();
    }
}
