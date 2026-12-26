//! What keeps a folder that could not be removed, for the failure to say.
//!
//! The processes come from the file system's own list of a file's users
//! (`FileProcessIdsUsingFileInformation`), not from Windows' Restart Manager:
//! `RmGetList` refuses a folder, which a process may hold as its working one, and
//! took 19 ms for a file where the list took 7, while a holder may be gone in
//! a few (Claude, 2026-12-26).

use std::ffi::{OsString, c_void};
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStringExt as _;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::{Path, PathBuf};

use windows::Wdk::Storage::FileSystem::{
    FileProcessIdsUsingFileInformation, NtQueryInformationFile,
};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    DELETE, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    FILE_WRITE_DATA,
};
use windows::Win32::System::IO::IO_STATUS_BLOCK;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::PWSTR;

/// How many processes a file's list has room for.
const ROOM: usize = 1024;

/// Each path left in `folder`, itself included, that Windows does not let be
/// opened at this moment for both removing and writing, with why and the
/// processes that have it open, in words that follow the removal's own error.
/// It removes nothing. So it also names what a removal would take: a read-only
/// file, and one whose holder shares its removal but not its writing.
pub fn kept_by(folder: &Path) -> String {
    let mut said = String::new();
    for path in left(folder) {
        // Opened for what a holder may refuse: removing, and writing, which
        // Windows refuses of a program that runs.
        let Err(refusal) = open(&path, DELETE.0 | FILE_WRITE_DATA.0) else {
            continue;
        };
        let users = match users(&path) {
            Ok(users) if users.is_empty() => "no process".to_owned(),
            Ok(users) => users.join(", "),
            Err(error) => format!("processes that could not be listed ({error})"),
        };
        let _ = write!(
            said,
            "\n{} is kept ({refusal}), open in {users}",
            path.display()
        );
    }
    if said.is_empty() {
        said.push_str("\nlooked at just after, nothing left in it was kept by any process");
    }
    said
}

/// `folder` and all that is in it, what a folder holds before the folder.
/// What cannot be listed is passed over.
fn left(folder: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        // A link is no folder here.
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            paths.extend(left(&entry.path()));
        } else {
            paths.push(entry.path());
        }
    }
    paths.push(folder.to_owned());
    paths
}

/// Opens the file or folder at `path` for `access`, sharing all.
fn open(path: &Path, access: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
}

/// The processes that have the file or folder at `path` open, or run it, each
/// by its program and id.
fn users(path: &Path) -> io::Result<Vec<String>> {
    // Reading attributes alone is refused by no one's sharing.
    let file = open(path, FILE_READ_ATTRIBUTES.0)?;
    // A count, padded to a pointer's size, then that many ids of that size.
    let mut list = vec![0usize; ROOM + 1];
    let mut status = IO_STATUS_BLOCK::default();
    // SAFETY: an open handle; `status` and `list` are writable, the list for
    // the size given and aligned for its ids, and both outlive the call.
    unsafe {
        NtQueryInformationFile(
            HANDLE(file.as_raw_handle()),
            &raw mut status,
            list.as_mut_ptr().cast::<c_void>(),
            u32::try_from(size_of_val(list.as_slice())).expect("its size"),
            FileProcessIdsUsingFileInformation,
        )
    }
    .ok()?;
    // The count is the first 32 bits, and the padding is not set.
    let count = list[0] & 0xFFFF_FFFF;
    Ok(list[1..=count].iter().map(|&pid| named(pid)).collect())
}

/// Process `pid`'s program and id.
fn named(pid: usize) -> String {
    match program(u32::try_from(pid).expect("a process id")) {
        Ok(program) => format!("{program} (process {pid})"),
        Err(error) => format!("process {pid} (its program could not be read: {error})"),
    }
}

/// The file name of the program process `pid` runs.
fn program(pid: u32) -> io::Result<String> {
    // SAFETY: no preconditions; the handle is owned just below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }?;
    // SAFETY: just returned, owned by nothing else.
    let process = unsafe { OwnedHandle::from_raw_handle(process.0) };
    let mut image = vec![0u16; 32_768];
    let mut length = u32::try_from(image.len()).expect("its length");
    // SAFETY: an open handle, and a buffer writable for the length given.
    unsafe {
        QueryFullProcessImageNameW(
            HANDLE(process.as_raw_handle()),
            PROCESS_NAME_WIN32,
            PWSTR(image.as_mut_ptr()),
            &raw mut length,
        )
    }?;
    let length = usize::try_from(length).expect("a length");
    let image = PathBuf::from(OsString::from_wide(&image[..length]));
    let Some(name) = image.file_name() else {
        return Err(io::Error::other(format!(
            "Windows names it '{}'",
            image.display()
        )));
    };
    Ok(name.to_string_lossy().into_owned())
}
