//! [`crate::protocol::Request::ReadFile`] and
//! [`crate::protocol::Request::ListFiles`]: pulling small files (logs, crash
//! dumps) off the agent's machine for a host-side test to inspect. Also the requests
//! that lay out a test's own files and folders and remove them again.

use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification,
    FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::core::HSTRING;

/// Files larger than this are refused outright: this request is for logs
/// and small dumps a test wants to assert on, not bulk transfer.
pub const MAX_READ_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// The changes Windows reports in a folder: a file created, renamed, or
/// written (`FindFirstChangeNotificationW`). An append to a file its writer
/// keeps open is not among them until it is closed.
struct Changes(HANDLE);

impl Changes {
    /// Those of the folder `path` is in, from now on.
    fn beside(path: &Path) -> io::Result<Self> {
        let folder = path.parent().ok_or_else(|| {
            io::Error::other(format!("{} has no folder to watch", path.display()))
        })?;
        // SAFETY: a change notification on a folder path; closed on drop.
        let change = unsafe {
            FindFirstChangeNotificationW(
                &HSTRING::from(folder.as_os_str()),
                false,
                FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE,
            )
        };
        change.map(Self).map_err(io::Error::other)
    }

    /// Waits for the next one: whether it came by `deadline`. It asks for
    /// those after it before it returns, so a change to what is then looked at
    /// ends the next wait.
    fn next(&self, deadline: Instant) -> io::Result<bool> {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let milliseconds = u32::try_from(remaining.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: an open notification handle.
        if unsafe { WaitForSingleObject(self.0, milliseconds) } != WAIT_OBJECT_0 {
            return Ok(false);
        }
        // SAFETY: as above; re-arms the notification.
        unsafe { FindNextChangeNotification(self.0) }.map_err(io::Error::other)?;
        Ok(true)
    }
}

impl Drop for Changes {
    fn drop(&mut self) {
        // SAFETY: closes the handle this owns, once.
        let _ = unsafe { FindCloseChangeNotification(self.0) };
    }
}

/// Has `look` look at `path` until it finds what it looks for or `timeout`
/// has passed: once the changes in its folder are reported, and again at each
/// of them. So a change after a look brings another: evidence, never a poll.
fn at_each_change(
    path: &Path,
    timeout: Duration,
    mut look: impl FnMut() -> io::Result<bool>,
) -> io::Result<bool> {
    let changes = Changes::beside(path)?;
    let deadline = Instant::now() + timeout;
    loop {
        if look()? {
            return Ok(true);
        }
        if !changes.next(deadline)? {
            return Ok(false);
        }
    }
}

/// Waits up to `timeout` for `path` to exist ([`at_each_change`]): whether it
/// does.
///
/// # Errors
///
/// Returns an error if `path` has no folder, or the folder cannot be
/// watched.
pub fn wait_for(path: &str, timeout: Duration) -> io::Result<bool> {
    let file = Path::new(path);
    if file.exists() {
        return Ok(true);
    }
    at_each_change(file, timeout, || Ok(file.exists()))
}

/// Waits up to `timeout` for the contents of `path`, base64 encoded, to be
/// others than `than`, which is none for no file ([`at_each_change`]), and
/// returns what they are then: `than` itself where the time ran out.
///
/// A file replaced by a rename over it is read as the old one or the new one.
/// While the rename runs, Windows may deny a read, the old file being deleted;
/// that is no answer, and the rename's own report, which comes after it,
/// brings the next look. A file written in place may be read half written, and
/// its writer's close is reported.
///
/// # Errors
///
/// Returns an error if the folder cannot be watched, if a read is still denied
/// when the time runs out, or at once if the file cannot be read for any other
/// reason, as where another program keeps it to itself, whose letting go
/// Windows reports to nobody.
pub fn wait_for_other(
    path: &str,
    than: Option<&str>,
    timeout: Duration,
) -> io::Result<Option<String>> {
    let mut now = Ok(None);
    at_each_change(Path::new(path), timeout, || {
        now = match read_base64(path) {
            Ok(contents) => Ok(Some(contents)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) if error.raw_os_error() == Some(DENIED) => Err(error),
            Err(error) => return Err(error),
        };
        Ok(now.as_ref().is_ok_and(|now| now.as_deref() != than))
    })?;
    now
}

/// `ERROR_ACCESS_DENIED`, as [`io::Error::raw_os_error`] gives it.
const DENIED: i32 = ERROR_ACCESS_DENIED.0.cast_signed();

/// Reads `path` and returns its contents, base64 encoded.
///
/// # Errors
///
/// Returns an error if the file cannot be opened or read, or if it is
/// larger than [`MAX_READ_FILE_BYTES`].
pub fn read_base64(path: &str) -> io::Result<String> {
    let metadata = std::fs::metadata(path)?;
    if metadata.len() > MAX_READ_FILE_BYTES {
        return Err(io::Error::other(format!(
            "{path} is {} bytes, over the {MAX_READ_FILE_BYTES}-byte ReadFile limit",
            metadata.len()
        )));
    }
    let bytes = std::fs::read(path)?;
    Ok(STANDARD.encode(bytes))
}

/// Reads at most [`MAX_READ_FILE_BYTES`] of `path` from `offset`, base64
/// encoded; empty at or past the end.
///
/// # Errors
///
/// Returns an error if the file cannot be opened or read.
pub fn read_chunk_base64(path: &str, offset: u64) -> io::Result<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(MAX_READ_FILE_BYTES).read_to_end(&mut bytes)?;
    Ok(STANDARD.encode(bytes))
}

/// Writes `data_base64`, decoded, to `path`, creating or replacing it, and
/// creating any missing parent directories, so a test can lay out a folder
/// of files.
///
/// # Errors
///
/// Returns an error if the data is not valid base64, is larger than
/// [`MAX_READ_FILE_BYTES`], or the file cannot be written.
pub fn write_base64(path: &str, data_base64: &str) -> io::Result<()> {
    let bytes = decoded(data_base64)?;
    if let Some(parent) = std::path::Path::new(path).parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, bytes)
}

/// Adds `data_base64`, decoded, to the end of `path` in one write, creating
/// the file but no folder.
///
/// # Errors
///
/// Returns an error if the data is not valid base64, is larger than
/// [`MAX_READ_FILE_BYTES`], or the file cannot be written, as when its
/// folder does not exist.
pub fn append_base64(path: &str, data_base64: &str) -> io::Result<()> {
    use std::io::Write as _;
    let bytes = decoded(data_base64)?;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(&bytes)
}

/// What a request writes, decoded and within the limit of one request.
fn decoded(data_base64: &str) -> io::Result<Vec<u8>> {
    let bytes = STANDARD
        .decode(data_base64)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_READ_FILE_BYTES {
        return Err(io::Error::other(format!(
            "{} bytes is over the {MAX_READ_FILE_BYTES}-byte limit of one write",
            bytes.len()
        )));
    }
    Ok(bytes)
}

/// Deletes the file at `path`; a file that is already gone is not an
/// error.
///
/// # Errors
///
/// Returns an error if the file exists and cannot be deleted.
pub fn delete(path: &str) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// Deletes the folder at `path` and everything in it; a folder that is
/// already gone is not an error.
///
/// # Errors
///
/// Returns an error if the folder exists and cannot be deleted, for
/// example because a process still has it open.
pub fn delete_folder(path: &str) -> io::Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// The names of the folders directly inside `path`, sorted.
///
/// # Errors
///
/// Returns an error if the directory cannot be read.
pub fn list_folders(path: &str) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    Ok(names)
}

/// The names of the files directly inside `path`, sorted.
///
/// # Errors
///
/// Returns an error if the directory cannot be read.
pub fn list(path: &str) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use verbatim_test_temp::TempFolder;

    use super::*;

    #[test]
    fn reads_a_small_file_as_base64() {
        let mut file = tempfile();
        file.1.write_all(b"hello, agent").expect("writes");
        drop(file.1);

        let encoded = read_base64(file.0.to_str().expect("utf8 path")).expect("reads");
        let decoded = STANDARD.decode(encoded).expect("valid base64");
        assert_eq!(decoded, b"hello, agent");
    }

    #[test]
    fn reads_a_file_over_the_size_limit_in_chunks() {
        let file = tempfile();
        let size = usize::try_from(MAX_READ_FILE_BYTES).unwrap() + 3;
        std::fs::write(&file.0, vec![7u8; size]).expect("writes a large file");
        let path = file.0.to_str().expect("utf8 path");

        let chunk = |offset| {
            STANDARD
                .decode(read_chunk_base64(path, offset).expect("reads"))
                .expect("base64")
        };
        assert_eq!(chunk(0).len(), size - 3);
        assert_eq!(chunk(MAX_READ_FILE_BYTES), vec![7u8; 3]);
        assert!(
            chunk(MAX_READ_FILE_BYTES + 3).is_empty(),
            "empty at the end"
        );
    }

    #[test]
    fn refuses_a_file_over_the_size_limit() {
        let file = tempfile();
        let oversized = vec![0u8; usize::try_from(MAX_READ_FILE_BYTES).unwrap() + 1];
        std::fs::write(&file.0, oversized).expect("writes an oversized file");

        let path = file.0.to_str().expect("utf8 path");
        let error = read_base64(path).expect_err("refuses a file over the limit");
        let expected = format!("{path} is 8388609 bytes, over the 8388608-byte ReadFile limit");
        assert_eq!(error.to_string(), expected);
    }

    #[test]
    fn appends_to_a_file_it_makes_but_makes_no_folder() {
        let dir = TempFolder::new("agent-append");
        let path = dir.join("markers.jsonl");
        let path = path.to_str().expect("utf8 path");
        for line in ["one\n", "two\n"] {
            append_base64(path, &STANDARD.encode(line)).expect("appends");
        }
        assert_eq!(std::fs::read(path).expect("reads"), b"one\ntwo\n");

        let gone = dir.join("gone");
        let within = gone.join("markers.jsonl");
        append_base64(
            within.to_str().expect("utf8 path"),
            &STANDARD.encode("one\n"),
        )
        .expect_err("its folder does not exist");
        assert!(!gone.exists());
    }

    #[test]
    fn lists_the_files_in_a_directory_but_not_its_subdirectories() {
        let dir = TempFolder::new("agent-list");
        std::fs::create_dir(dir.join("nested")).expect("creates the directory");
        std::fs::write(dir.join("b.log"), b"b").expect("writes");
        std::fs::write(dir.join("a.log"), b"a").expect("writes");

        let names = list(dir.to_str().expect("utf8 path")).expect("lists");
        assert_eq!(names, ["a.log", "b.log"]);
    }

    #[test]
    fn lists_and_deletes_a_folder_with_its_contents() {
        let dir = TempFolder::new("agent-folder");
        let nested = dir.join("nested");
        std::fs::create_dir_all(nested.join("deeper")).expect("creates the directories");
        std::fs::write(dir.join("a.log"), b"a").expect("writes");
        std::fs::write(nested.join("b.log"), b"b").expect("writes");
        let dir_path = dir.to_str().expect("utf8 path");

        assert_eq!(list_folders(dir_path).expect("lists"), ["nested"]);
        let nested_path = nested.to_str().expect("utf8 path");
        delete_folder(nested_path).expect("deletes the folder");
        assert!(!nested.exists(), "the folder and its contents are gone");
        delete_folder(nested_path).expect("a folder already gone is not an error");
    }

    /// A limit no test reaches unless what it tests is broken.
    const LONG: Duration = Duration::from_secs(10);
    /// The limit of a wait that nothing ends.
    const SHORT: Duration = Duration::from_millis(50);

    /// Replaces `path` as Verbatim saves its settings: a temporary file,
    /// written and closed, renamed over it.
    fn replace(path: &Path, contents: &str) {
        let temporary = path.with_extension("tmp");
        std::fs::write(&temporary, contents).expect("writes");
        std::fs::rename(&temporary, path).expect("renames");
    }

    /// The folder is watched before the first look, so a change just after a
    /// look brings another.
    #[test]
    fn a_change_just_after_a_look_brings_another() {
        let dir = TempFolder::new("agent-change");
        let path = dir.join("settings.toml");
        std::fs::write(&path, "old").expect("writes");
        let mut looks = 0;
        let found = at_each_change(&path, LONG, || {
            let new = std::fs::read(&path)? == b"new";
            looks += 1;
            if looks == 1 {
                replace(&path, "new");
            }
            Ok(new)
        });
        assert!(found.expect("waits"), "after {looks} looks");
    }

    /// Each replacement by another thread is seen, whole, the next made only
    /// once the last was.
    #[test]
    fn every_replacement_of_a_file_is_seen_whole() {
        let dir = TempFolder::new("agent-replaced");
        let path = dir.join("settings.toml");
        let name = path.to_str().expect("utf8 path");
        let (asks, asked) = std::sync::mpsc::channel::<u32>();
        std::thread::scope(|scope| {
            let path = &path;
            scope.spawn(move || {
                for number in asked {
                    replace(path, &number.to_string());
                }
            });
            let mut seen = None;
            for number in 0..200_u32 {
                asks.send(number).expect("the thread writes");
                seen = wait_for_other(name, seen.as_deref(), LONG).expect("waits");
                assert_eq!(seen, Some(STANDARD.encode(number.to_string())));
            }
            drop(asks);
        });
    }

    /// A file not there is none, one gone is told of, and where nothing
    /// changes the limit gives back what it was.
    #[test]
    fn a_file_that_comes_and_goes_is_told_of() {
        let dir = TempFolder::new("agent-none");
        let path = dir.join("settings.toml");
        let name = path.to_str().expect("utf8 path");
        assert_eq!(wait_for_other(name, None, SHORT).expect("waits"), None);
        std::fs::write(&path, "one").expect("writes");
        let one = wait_for_other(name, None, LONG).expect("waits");
        assert_eq!(one, Some(STANDARD.encode("one")));
        let still = wait_for_other(name, one.as_deref(), SHORT).expect("waits");
        assert_eq!(still, one);
        std::fs::remove_file(&path).expect("removes");
        let gone = wait_for_other(name, one.as_deref(), LONG).expect("waits");
        assert_eq!(gone, None);
    }

    /// A file another program lets nobody open is an error at once, since
    /// Windows reports to nobody that it has let go.
    #[test]
    fn a_file_another_program_keeps_to_itself_is_an_error() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let dir = TempFolder::new("agent-kept");
        let path = dir.join("settings.toml");
        let mut alone = std::fs::OpenOptions::new();
        alone.write(true).create_new(true).share_mode(0);
        let _held = alone.open(&path).expect("opens");
        let started = Instant::now();
        wait_for_other(path.to_str().expect("utf8 path"), None, LONG)
            .expect_err("it cannot be read");
        assert!(started.elapsed() < LONG, "waited for its release");
    }

    /// A file in a folder of the test's own, with an open handle to write
    /// through, and the folder, removed with the file once the handle is
    /// closed.
    fn tempfile() -> (std::path::PathBuf, std::fs::File, TempFolder) {
        let folder = TempFolder::new("agent-file");
        let path = folder.join("file");
        let file = std::fs::File::create(&path).expect("creates a temp file");
        (path, file, folder)
    }
}
