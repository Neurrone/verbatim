//! Whether a `target` is in use, which each deletion of `clean-targets` asks
//! before it deletes anything there.
//!
//! It is in use while a cargo build or an end-to-end run holds one of its locks
//! ([`main_tree::lock`]), or while a process runs from a program inside it, this
//! command's own apart: a Verbatim started from it, a test, another xtask
//! command. Such a process holds no lock, and reads files beside its program.
//! The locks are held for as long as the answer is, so that no build starts
//! there meanwhile. Limits: a program started there after the question is not
//! seen, nor is one of another account that this command may not ask about.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::os::windows::ffi::OsStringExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_NO_MORE_FILES, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::PWSTR;

use super::main_tree;

/// The answer for one `target`.
#[derive(Debug)]
pub(super) enum Use {
    /// Nothing uses it, and no build can until these locks are dropped.
    Free(Vec<File>),
    /// It is in use, by what this names.
    InUse(String),
}

/// Whether the folder `target` is in use, without waiting.
///
/// # Errors
///
/// When the folder, one of its locks or the processes cannot be read.
pub(super) fn ask(target: &Path) -> Result<Use, String> {
    // The locks first, so that what a build starts is not missed.
    let locks = match main_tree::lock(target)? {
        Use::Free(locks) => locks,
        held @ Use::InUse(_) => return Ok(held),
    };
    let programs =
        programs_in(target).map_err(|error| format!("could not read the processes: {error}"))?;
    Ok(if programs.is_empty() {
        Use::Free(locks)
    } else {
        Use::InUse(format!(
            "in use, by programs that run from it: {}",
            crate::check::shortened(&programs)
        ))
    })
}

/// The programs inside `target` that processes other than this one run, each
/// with its process id.
fn programs_in(target: &Path) -> io::Result<Vec<String>> {
    let target = fs::canonicalize(target)?;
    let mut programs = Vec::new();
    for pid in processes()? {
        if pid == std::process::id() {
            continue;
        }
        let Some(program) = program(pid) else {
            continue;
        };
        // Without the file, as when it was renamed since, the path as it was.
        let canonical = fs::canonicalize(&program)
            .unwrap_or_else(|_| Path::new(r"\\?\").join(program.as_path()));
        if canonical.starts_with(&target) {
            programs.push(format!("{} (process {pid})", program.display()));
        }
    }
    Ok(programs)
}

/// The id of every process.
fn processes() -> io::Result<Vec<u32>> {
    // SAFETY: snapshots every process; the handle is owned below.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }?;
    // SAFETY: `snapshot` was just returned open, and nothing else owns it.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot.0) };
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).map_err(io::Error::other)?,
        ..Default::default()
    };
    let mut pids = Vec::new();
    // SAFETY: the snapshot is open, and `entry` has its size set.
    let mut next = unsafe { Process32FirstW(HANDLE(snapshot.as_raw_handle()), &raw mut entry) };
    loop {
        match next {
            Ok(()) => pids.push(entry.th32ProcessID),
            Err(error) if error.code() == ERROR_NO_MORE_FILES.to_hresult() => return Ok(pids),
            Err(error) => return Err(error.into()),
        }
        // SAFETY: as above.
        next = unsafe { Process32NextW(HANDLE(snapshot.as_raw_handle()), &raw mut entry) };
    }
}

/// The program that the process `pid` runs: `None` when it has ended, or this
/// command may not ask, as about another account's.
fn program(pid: u32) -> Option<PathBuf> {
    // SAFETY: fails safely on any id.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    // SAFETY: `process` was just returned open, and nothing else owns it.
    let process = unsafe { OwnedHandle::from_raw_handle(process.0) };
    // The longest path Windows takes.
    let mut path = vec![0_u16; 32_768];
    let mut length = u32::try_from(path.len()).ok()?;
    // SAFETY: the handle is open with the right to query; the buffer outlives
    // the call, which writes at most `length` units and updates it.
    unsafe {
        QueryFullProcessImageNameW(
            HANDLE(process.as_raw_handle()),
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &raw mut length,
        )
    }
    .ok()?;
    let path = path.get(..usize::try_from(length).ok()?)?;
    Some(OsString::from_wide(path).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This process, a program of the folder asked about as `cargo xtask` is,
    /// does not count as its user. Other tests may run beside it.
    #[test]
    fn the_command_itself_uses_nothing() {
        let own = std::env::current_exe().expect("this test's own program");
        let folder = own.parent().expect("a program is in a folder");
        let programs = programs_in(folder).expect("the processes are read");
        let itself = format!("(process {})", std::process::id());
        assert!(
            !programs.iter().any(|program| program.ends_with(&itself)),
            "{programs:?}"
        );
    }
}
