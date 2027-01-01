//! What keeps a folder that could not be removed: for the removal to wait for a
//! program from outside the tests, and for its failure to say.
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
use windows::Win32::Foundation::{FILETIME, HANDLE};
use windows::Win32::Storage::FileSystem::{
    DELETE, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    FILE_WRITE_DATA,
};
use windows::Win32::System::IO::IO_STATUS_BLOCK;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::PWSTR;

/// How many processes a file's list has room for.
const ROOM: usize = 1024;

/// What keeps a folder, with the failure's words for it, which follow the
/// removal's own error.
///
/// The words name each path left in the folder, itself included, that Windows
/// does not let be opened at this moment for both removing and writing, with why
/// and the processes that have it open. So they also name what a removal would
/// take: a read-only file, and one whose holder shares its removal but not its
/// writing, as every program that runs does.
pub enum Kept {
    /// Something in it cannot be removed, and a program from outside the tests
    /// has each such path open.
    Outside(String),
    /// A path that cannot be removed is open in none from outside; or nothing
    /// is kept any more.
    Otherwise(String),
}

/// Looks at what keeps `folder`, for a test whose process was created at
/// `since`. It removes nothing.
pub fn look(folder: &Path, since: u64) -> Kept {
    let mut said = String::new();
    // Of the paths that cannot be removed, whether one from outside has each.
    let mut outside = Vec::new();
    for path in left(folder) {
        // Before the list, which a holder may leave meanwhile.
        let refuses_removal = open(&path, DELETE.0).is_err();
        // Opened for what a holder may refuse: removing, and writing, which
        // Windows refuses of a program that runs.
        let Err(refusal) = open(&path, DELETE.0 | FILE_WRITE_DATA.0) else {
            continue;
        };
        let users = users(&path, since);
        if refuses_removal {
            let mut users = users.iter().flatten();
            outside.push(users.any(|user| matches!(user, User::Outside(_))));
        }
        let users = match users {
            Ok(users) if users.is_empty() => "no process".to_owned(),
            Ok(users) => {
                let users: Vec<_> = users.iter().map(User::said).collect();
                users.join(", ")
            }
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
    if !outside.is_empty() && outside.iter().all(|outside| *outside) {
        Kept::Outside(said)
    } else {
        Kept::Otherwise(said)
    }
}

/// `folder` and all that is in it: its files, then its folders with theirs, and
/// itself last. A removal takes files before folders too, so what refused one is
/// reached early, before its holder may let go: in a guardian test's folder, the
/// hundreds of files of eSpeak NG's data come after Core's program. What cannot
/// be listed is passed over.
fn left(folder: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut folders = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        // A link is no folder here.
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            folders.push(entry.path());
        } else {
            paths.push(entry.path());
        }
    }
    paths.extend(folders.iter().flat_map(|folder| left(folder)));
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

/// A process that has a file open, by its program and id.
enum User {
    /// One known to be from outside the tests ([`is_outside`]).
    Outside(String),
    /// Any other.
    Other(String),
}

impl User {
    /// It, for the failure.
    fn said(&self) -> String {
        match self {
            Self::Outside(named) => format!("{named} from outside the tests"),
            Self::Other(named) => named.clone(),
        }
    }
}

/// The processes that have the file or folder at `path` open, or run it.
fn users(path: &Path, since: u64) -> io::Result<Vec<User>> {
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
    Ok(list[1..=count]
        .iter()
        .map(|&pid| user(pid, since))
        .collect())
}

/// Process `pid`, which has a file open. One that Windows does not let be looked
/// at is not known to be from outside.
fn user(pid: usize, since: u64) -> User {
    let (image, created) = match program(u32::try_from(pid).expect("a process id")) {
        Ok(program) => program,
        Err(error) => {
            return User::Other(format!(
                "process {pid} (its program could not be read: {error})"
            ));
        }
    };
    let name = image.file_name().unwrap_or(image.as_os_str());
    let named = format!("{} (process {pid})", name.to_string_lossy());
    if is_outside(&image, created, since) {
        User::Outside(named)
    } else {
        User::Other(named)
    }
}

/// Whether the process created at `created` that runs `image` is from outside
/// the tests, for a test whose process was created at `since`. What a test
/// starts, a program of Windows' too, was created after the test. A program in
/// this checkout may be another test's: Windows lists the users of a file by
/// any link to it, and refuses a removal only for those of the link removed.
fn is_outside(image: &Path, created: u64, since: u64) -> bool {
    // Windows' paths differ in case by who gives them.
    let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent();
    let checkout = crates.and_then(Path::parent).expect("the checkout");
    created < since && !lower(image).starts_with(lower(checkout))
}

/// The path of the program process `pid` runs, and when the process was created.
fn program(pid: u32) -> io::Result<(PathBuf, u64)> {
    // SAFETY: no preconditions; the handle is owned just below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }?;
    // SAFETY: just returned, owned by nothing else.
    let owned = unsafe { OwnedHandle::from_raw_handle(process.0) };
    let process = HANDLE(owned.as_raw_handle());
    let mut image = vec![0u16; 32_768];
    let mut length = u32::try_from(image.len()).expect("its length");
    // SAFETY: an open handle, and a buffer writable for the length given.
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(image.as_mut_ptr()),
            &raw mut length,
        )
    }?;
    let length = usize::try_from(length).expect("a length");
    let image = PathBuf::from(OsString::from_wide(&image[..length]));
    Ok((image, created(process)?))
}

/// When `process` was created, in Windows' units of 100 ns.
fn created(process: HANDLE) -> io::Result<u64> {
    let mut times = [FILETIME::default(); 4];
    let [created, ended, kernel, user] = &mut times;
    // SAFETY: an open process handle and local out values.
    unsafe { GetProcessTimes(process, created, ended, kernel, user) }?;
    Ok((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

/// When this process was created.
pub fn own_created() -> io::Result<u64> {
    // SAFETY: no preconditions; it is not closed.
    created(unsafe { GetCurrentProcess() })
}
