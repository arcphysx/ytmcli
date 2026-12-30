//! What works differently on Windows than on macOS and Linux, for both programs.

use std::{
    fs::{DirBuilder, OpenOptions},
    process::Command,
};

/// The socket between the terminals and the engine. Windows has the same kind of
/// socket, but Rust's own library does not offer it there yet.
#[cfg(unix)]
pub use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(windows)]
pub use uds_windows::{UnixListener, UnixStream};

/// How to create a folder that only the current user can read. On Windows, everything
/// in the user's own folders is like that anyway.
pub fn private_folder() -> DirBuilder {
    #[allow(unused_mut)]
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
}

/// How to create a new file that only the current user can read.
pub fn private_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.write(true).create_new(true);
    options
}

/// Lets a program go on when this terminal closes, and ignore its Ctrl+C.
#[cfg(unix)]
pub fn detach(command: &mut Command) -> &mut Command {
    std::os::unix::process::CommandExt::process_group(command, 0)
}

/// The same for Windows, where the program also gets no window of its own.
#[cfg(windows)]
pub fn detach(command: &mut Command) -> &mut Command {
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    keep_streams();
    std::os::windows::process::CommandExt::creation_flags(command, CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW)
}

/// A new program gets whatever this one got from the shell. If that was a pipe, the
/// shell would wait for its other end until the engine quits.
#[cfg(windows)]
fn keep_streams() {
    use std::io::{stderr, stdin, stdout};
    // One that is closed can't be kept, and needs not be.
    let _ = set_inherited(&stdin(), false);
    let _ = set_inherited(&stdout(), false);
    let _ = set_inherited(&stderr(), false);
}

/// Whether the programs that this one starts get this handle as well.
#[cfg(windows)]
pub fn set_inherited(handle: &impl std::os::windows::io::AsRawHandle, is_inherited: bool) -> std::io::Result<()> {
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    let flag = if is_inherited { HANDLE_FLAG_INHERIT } else { 0 };
    // SAFETY: Its owner is still there, and only a mark on it changes.
    match unsafe { SetHandleInformation(handle.as_raw_handle(), HANDLE_FLAG_INHERIT, flag) } {
        0 => Err(std::io::Error::last_os_error()),
        _ => Ok(()),
    }
}
