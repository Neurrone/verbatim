//! A folder of one test's own under the system temp folder, for every test
//! and test tool that writes files.
//!
//! A test that fails leaves its folder for inspection, and a later run can
//! have the same process id, so a folder is never named by the process
//! alone: it is `verbatim-<name>-<process>-<number>`, its number from one
//! counter of the process's, so that no name is used twice in a process: a
//! removed folder's name can stay taken until Windows finishes the removal.
//! Creating a folder fails when one is there, so no two tests or runs ever
//! share one, and a folder a failed run left is passed over and kept, until
//! `cargo xtask clean-targets` removes it by [`clean`] after [`KEPT`]. A test
//! may have it in another folder ([`TempFolder::new_in`]).
//!
//! Tier: tool. A dev-dependency of tests, and a dependency of the test tools `verbatim-e2e` and `xtask`. It runs in the test's own process and threads.
//!
//! The folder is removed when the value is dropped, and a failure to remove it fails the test unless the test is already failing, when the folder stays and its path is printed. A test whose processes write in the folder declares it before them, so that they have ended when it is removed. Code that returns its errors rather than failing a test uses `TempFolder::create` and `TempFolder::remove`, which return theirs. On Windows either failure names each path that is kept and the processes that have it open (`held.rs`).
//!
//! On Windows a removal waits, for at most [`OUTSIDE_LIMIT`], while a program from outside the tests holds a file in the folder: one that ran before the test and is not in this checkout, as what looks at each new process is. Nothing says when such a program lets go, so what is looked at again and again is who has the file, and the removal is tried again only once none from outside keeps it. A holder of the tests' or of Verbatim's fails the test at once, and so does one that let go before it could be named.
//!
//! It also holds what the tests of a denied access share, [`deny_all_access`] and
//! [`give_up_debugging`], and how a test says that it did not run, [`not_run`].

#![cfg_attr(test, allow(clippy::wildcard_enum_match_arm))]
// A test-only crate, which may panic as test code does.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::map_err_ignore,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

use std::fs;
use std::io;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
#[cfg(windows)]
use std::time::{Duration, Instant, SystemTime};

// It asks Windows who has a file open.
#[cfg(windows)]
#[allow(unsafe_code)]
mod held;
pub mod not_run;
// It asks Windows to change a process's access list and this one's token.
#[cfg(windows)]
#[allow(unsafe_code)]
mod privilege;

#[cfg(windows)]
pub use privilege::{deny_all_access, give_up_debugging};

/// The number the process's next folder is tried with.
static NEXT: AtomicU32 = AtomicU32::new(0);

/// How long after its last change [`clean`] keeps a folder.
#[cfg(windows)]
pub const KEPT: Duration = Duration::from_hours(48);

/// How long in all a removal waits for programs from outside the tests. The
/// guardian's tests take up to 7 of their 10 seconds.
#[cfg(windows)]
const OUTSIDE_LIMIT: Duration = Duration::from_secs(2);

/// The name of `process`'s folder for `name`, its `number`th.
fn named(name: &str, process: u32, number: u32) -> String {
    format!("verbatim-{name}-{process}-{number}")
}

/// Whether [`named`] made `folder`'s name.
#[cfg(windows)]
fn is_named(folder: &str) -> bool {
    let mut parts = folder.rsplitn(3, '-');
    let mut number = || parts.next()?.parse().ok();
    let (Some(number), Some(process)) = (number(), number()) else {
        return false;
    };
    let name = parts.next().and_then(|rest| rest.strip_prefix("verbatim-"));
    name.is_some_and(|name| !name.is_empty() && named(name, process, number) == folder)
}

/// Removes the folders this crate named in `parent` that had not changed for
/// [`KEPT`] at `now`, and gives how many; with `dry_run` it only counts them.
/// One in use is kept: each is first moved, which Windows refuses while
/// anything in it is open, so none is removed in part.
///
/// # Errors
///
/// When `parent` cannot be listed, or a folder moved cannot be removed; it is
/// then left in a folder of this process's, for a later call.
#[cfg(windows)]
pub fn clean(parent: &Path, now: SystemTime, dry_run: bool) -> io::Result<usize> {
    let mut old = Vec::new();
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        // One that went meanwhile is no longer there to remove. A link is no
        // folder here.
        let Ok(data) = entry.metadata() else { continue };
        let age = data.modified().map(|changed| now.duration_since(changed));
        let is_old = matches!(age, Ok(Ok(age)) if age > KEPT);
        if data.is_dir() && is_old && entry.file_name().to_str().is_some_and(is_named) {
            old.push(entry);
        }
    }
    if dry_run || old.is_empty() {
        return Ok(old.len());
    }
    let going = TempFolder::under(parent, "going", &NEXT)?;
    old.retain(|entry| fs::rename(entry.path(), going.join(entry.file_name())).is_ok());
    going.remove()?;
    Ok(old.len())
}

/// Removes `folder` with what it holds; the error says what keeps it.
#[cfg(not(windows))]
fn remove_whole(folder: &Path) -> io::Result<()> {
    fs::remove_dir_all(folder).map_err(|error| not_removed(folder, &error, ""))
}

/// Removes `folder` with what it holds, once no program from outside the tests
/// keeps it; the error says what does.
#[cfg(windows)]
#[expect(
    clippy::disallowed_methods,
    reason = "it paces looks at who has a file open, whose closing Windows tells no one of"
)]
fn remove_whole(folder: &Path) -> io::Result<()> {
    remove_since(folder, held::own_created()?, OUTSIDE_LIMIT, || {
        std::thread::sleep(Duration::from_millis(5));
    })
}

/// [`remove_whole`], for a test whose process was created at `since`, calling `wait`
/// between two looks at what keeps it, for at most `limit`.
#[cfg(windows)]
fn remove_since(
    folder: &Path,
    since: u64,
    limit: Duration,
    mut wait: impl FnMut(),
) -> io::Result<()> {
    let until = Instant::now() + limit;
    'removal: while let Err(error) = fs::remove_dir_all(folder) {
        let mut waited = false;
        loop {
            match held::look(folder, since) {
                held::Kept::Outside(_) if Instant::now() < until => {
                    waited = true;
                    wait();
                }
                held::Kept::Otherwise(_) if waited => continue 'removal,
                held::Kept::Outside(said) | held::Kept::Otherwise(said) => {
                    return Err(not_removed(folder, &error, &said));
                }
            }
        }
    }
    Ok(())
}

/// The failure to remove `folder`: `error`, then what keeps it.
fn not_removed(folder: &Path, error: &io::Error, kept: &str) -> io::Error {
    let said = format!("remove {}: {error}{kept}", folder.display());
    io::Error::new(error.kind(), said)
}

/// Makes `link` a directory junction to `folder`, for a test of what is done
/// with a link: it needs no privilege, as a symbolic link does. A test removes
/// it by `std::fs::remove_dir`, which leaves the folder.
///
/// # Panics
///
/// When it cannot be made.
#[cfg(windows)]
pub fn junction(link: &Path, folder: &Path) {
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([link, folder])
        .stdout(std::process::Stdio::null())
        .status()
        .expect("run mklink");
    assert!(status.success(), "mklink /J {}", link.display());
}

/// A folder of one test's own, created empty and removed when it is dropped.
/// A failure to remove it panics, failing the test, unless the thread is
/// already panicking, when the folder is left for inspection and its path
/// printed.
#[derive(Debug)]
pub struct TempFolder(PathBuf);

impl TempFolder {
    /// Creates the test's folder under the system temp folder, named for
    /// `name`.
    ///
    /// # Panics
    ///
    /// Panics when the folder cannot be created for any reason but one being
    /// there already.
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self::create(name)
            .unwrap_or_else(|error| panic!("create the test's own temp folder: {error}"))
    }

    /// [`TempFolder::new`], for code that returns its errors rather than
    /// failing a test.
    ///
    /// # Errors
    ///
    /// When the folder cannot be created for any reason but one being there
    /// already.
    pub fn create(name: &str) -> io::Result<Self> {
        Self::under(&std::env::temp_dir(), name, &NEXT)
    }

    /// [`TempFolder::new`], in `parent` in place of the system temp folder: for
    /// tests that write programs or much else, `CARGO_TARGET_TMPDIR`, which is on
    /// the build's own drive, where Windows Defender may look at new files later
    /// than it does on the system's.
    ///
    /// # Panics
    ///
    /// As [`TempFolder::new`] does.
    #[must_use]
    pub fn new_in(parent: &Path, name: &str) -> Self {
        Self::under(parent, name, &NEXT)
            .unwrap_or_else(|error| panic!("create the test's own temp folder: {error}"))
    }

    /// Removes the folder with what it holds, returning a failure rather
    /// than panicking as dropping it does.
    ///
    /// # Errors
    ///
    /// When the folder or something in it cannot be removed; the folder is
    /// then left.
    pub fn remove(mut self) -> io::Result<()> {
        let path = std::mem::take(&mut self.0);
        // Dropping it would remove the folder again.
        std::mem::forget(self);
        remove_whole(&path)
    }

    /// `name`'s folder under `parent`, at the first number `next` gives that
    /// no folder there has.
    fn under(parent: &Path, name: &str, next: &AtomicU32) -> io::Result<Self> {
        loop {
            let number = next.fetch_add(1, Ordering::Relaxed);
            let folder = parent.join(named(name, std::process::id(), number));
            match fs::create_dir(&folder) {
                Ok(()) => return Ok(Self(folder)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
    }

    /// Writes the file `path` with `text`, with the folders above it, and gives
    /// its whole path.
    ///
    /// # Panics
    ///
    /// When it cannot be written.
    pub fn write(&self, path: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let file = self.0.join(path);
        let folder = file.parent().expect("a file in the folder");
        fs::create_dir_all(folder)
            .and_then(|()| fs::write(&file, text))
            .unwrap_or_else(|error| panic!("write {}: {error}", file.display()));
        file
    }

    /// The folder's path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Deref for TempFolder {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TempFolder {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("the failed test's folder is kept: {}", self.0.display());
        } else {
            remove_whole(&self.0).unwrap_or_else(|error| panic!("{error}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder a failed run left, whose process had this one's number, is
    /// passed over and kept.
    #[test]
    fn a_folder_a_failed_run_left_is_passed_over_and_kept() {
        let parent = TempFolder::new("test-temp-left-behind");
        let run = || TempFolder::under(&parent, "left", &AtomicU32::new(0)).expect("creates");
        let left = run();
        let next = run();
        assert_ne!(left.path(), next.path());
        assert!(left.is_dir() && next.is_dir());
    }

    /// Of the folders in a folder, only those this crate named, unchanged for
    /// two days and with nothing open in them, are removed, with what they
    /// hold; a dry run counts them and removes none.
    #[cfg(windows)]
    #[test]
    fn only_old_folders_of_this_crates_naming_not_in_use_are_removed() {
        let parent = TempFolder::new("test-temp-cleaned");
        let names = ["verbatim-a-b-12-0", "verbatim-a-12-1", "verbatim-used-12-2"];
        let others = [
            "verbatim-a-12",
            "verbatim-a-b-1",
            "verbatim-a-12-01",
            "a-12-1",
            "verbatim-12-1",
        ];
        for name in names.iter().chain(&others) {
            fs::create_dir(parent.join(name)).expect("creates a folder");
            fs::write(parent.join(name).join("file"), b"x").expect("writes in it");
        }
        fs::write(parent.join("verbatim-file-12-3"), b"x").expect("writes a loose file");
        let used = fs::File::open(parent.join(names[2]).join("file")).expect("opens it");
        let there = || {
            let entries = fs::read_dir(&parent).expect("lists");
            let entries = entries.map(|entry| entry.expect("an entry").file_name());
            entries.collect::<std::collections::BTreeSet<_>>()
        };
        let all = there();
        let now = SystemTime::now();
        assert_eq!(clean(&parent, now, false).expect("cleans"), 0);
        let later = now + KEPT + Duration::from_mins(1);
        assert_eq!(clean(&parent, later, true).expect("counts"), 3);
        assert_eq!(there(), all);
        assert_eq!(clean(&parent, later, false).expect("cleans"), 2);
        let mut left = all;
        left.retain(|name| name != names[0] && name != names[1]);
        assert_eq!(there(), left);
        assert!(parent.join(names[2]).join("file").exists());
        drop(used);
    }

    /// Threads that create and remove folders of one name at once each get a
    /// folder: none is given a name whose removal Windows has not finished,
    /// which creating answers with access denied.
    #[test]
    fn threads_creating_and_removing_at_once_each_get_a_folder() {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                std::thread::spawn(|| {
                    for _ in 0..500 {
                        drop(TempFolder::create("test-temp-at-once").expect("creates"));
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().expect("every folder was created and removed");
        }
    }

    #[test]
    fn a_folder_is_created_empty_and_removed_with_what_it_holds() {
        let folder = TempFolder::new("test-temp-removed");
        let path = folder.to_path_buf();
        assert_eq!(fs::read_dir(&path).expect("lists").count(), 0);
        fs::create_dir(path.join("inner")).expect("creates a folder in it");
        fs::write(path.join("inner").join("file"), b"x").expect("writes in it");
        drop(folder);
        assert!(!path.exists());
    }

    #[test]
    fn a_folder_is_kept_when_its_test_panics() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let failed = std::thread::spawn(move || {
            let folder = TempFolder::new("test-temp-kept");
            sender.send(folder.to_path_buf()).expect("sends");
            panic!("the test fails");
        })
        .join();
        assert!(failed.is_err());
        let path = receiver.recv().expect("the folder's path");
        assert!(path.is_dir(), "{} is kept", path.display());
        fs::remove_dir_all(&path).expect("removes it");
    }

    #[test]
    fn a_folder_removed_by_hand_returns_its_failure() {
        let folder = TempFolder::create("test-temp-by-hand").expect("creates");
        let path = folder.to_path_buf();
        fs::write(path.join("file"), b"x").expect("writes in it");
        folder.remove().expect("removes it");
        assert!(!path.exists());
        let folder = TempFolder::create("test-temp-gone").expect("creates");
        fs::remove_dir(folder.path()).expect("removes it first");
        assert_eq!(
            folder.remove().expect_err("nothing to remove").kind(),
            io::ErrorKind::NotFound
        );
    }

    /// A folder that cannot be removed says which file in it is kept and by
    /// whom: a log that this process has open and lets no one remove, and then a
    /// program that runs.
    #[cfg(windows)]
    #[test]
    fn a_folder_kept_says_which_file_and_by_which_process() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let own = std::env::current_exe().expect("this test's program");
        let own = own.file_name().expect("its name").to_string_lossy();
        let refused = |folder: TempFolder| {
            let error = folder.remove().expect_err("it is kept").to_string();
            println!("{error}");
            error
        };
        let folder = TempFolder::create("test-temp-held").expect("creates");
        fs::create_dir(folder.join("logs")).expect("creates a folder in it");
        fs::write(folder.join("free"), b"x").expect("writes in it");
        let log = folder.join("logs").join("verbatim.log");
        let mut options = fs::OpenOptions::new();
        // Read and written by others, and not removed, as Verbatim's logs are.
        let options = options.append(true).create(true).share_mode(1 | 2);
        let open = options.open(&log).expect("opens the log");
        let path = folder.to_path_buf();
        let error = refused(folder);
        let who = format!("{own} (process {})", std::process::id());
        let kept: Vec<_> = error.lines().skip(1).collect();
        assert_eq!(kept.len(), 1, "{error}");
        assert!(kept[0].starts_with(&log.display().to_string()), "{error}");
        assert!(kept[0].ends_with(&format!("open in {who}")), "{error}");
        drop(open);
        fs::remove_dir_all(&path).expect("removes it once the log is closed");

        let folder = TempFolder::create("test-temp-run").expect("creates");
        let path = folder.to_path_buf();
        let system = std::env::var_os("SystemRoot").expect("Windows' folder");
        let program = path.join("held-sort.exe");
        fs::copy(Path::new(&system).join("System32/sort.exe"), &program).expect("copies");
        // It reads its standard input to the end, so it runs until killed.
        let mut child = std::process::Command::new(&program)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .expect("the copy runs");
        let error = refused(folder);
        child.kill().expect("ends it");
        child.wait().expect("its end");
        let who = format!("held-sort.exe (process {})", child.id());
        assert!(error.contains(&program.display().to_string()), "{error}");
        assert!(error.contains(&who), "{error}");
        fs::remove_dir_all(&path).expect("removes it once the program has ended");
    }

    /// A program that has a linked file open, and lets no one remove it, fails the
    /// removal at once where the test started it, or where it is a program of this
    /// checkout. One from outside is waited for until it lets go, or the limit
    /// ends, when the failure names it.
    #[cfg(windows)]
    #[test]
    fn a_program_from_outside_is_waited_for_until_it_lets_a_file_go() {
        use std::io::{BufRead as _, Write as _};
        use std::os::windows::fs::OpenOptionsExt as _;
        use std::os::windows::process::CommandExt as _;
        use std::process::{Command, Stdio};
        // No process was created after this: each that runs was there before.
        const LATER: u64 = u64::MAX;
        const LONG: Duration = Duration::from_secs(10);

        let build = TempFolder::new("test-temp-build");
        let original = build.write("program.exe", "x");
        let folder = TempFolder::new("test-temp-outside");
        let link = folder.join("program.exe");
        fs::hard_link(&original, &link).expect("links");

        let mut options = fs::OpenOptions::new();
        let at_once = || panic!("it waited");
        let own = options.read(true).share_mode(1).open(&link);
        let own = own.expect("opens the link");
        let error = remove_since(&folder, LATER, LONG, at_once).expect_err("this test has it");
        let error = error.to_string();
        assert!(!error.contains("from outside"), "{error}");
        drop(own);

        // It has the file open until it reads a line, and then runs on.
        let script = format!(
            "/d /c \"(echo held& set /p line=) 3<\"{}\"& set /p line=\"",
            link.display()
        );
        let mut holder = Command::new("cmd")
            .raw_arg(script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the holder runs");
        let mut input = holder.stdin.take().expect("its input");
        let output = holder.stdout.take().expect("its output");
        let mut line = String::new();
        let mut output = std::io::BufReader::new(output);
        output.read_line(&mut line).expect("it has the file");
        assert_eq!(line.trim_end(), "held");

        let started = held::own_created().expect("this process's start");
        let error = remove_since(&folder, started, LONG, at_once).expect_err("the test's has it");
        let error = error.to_string();
        let who = format!("open in cmd.exe (process {})", holder.id());
        assert!(error.ends_with(&who), "{error}");
        let error = remove_since(&folder, LATER, Duration::ZERO, at_once).expect_err("still held");
        let error = error.to_string();
        let who = format!("open in cmd.exe (process {}) from outside", holder.id());
        assert!(error.contains(&who), "{error}");

        let mut lets_go = Some(b"\r\n");
        let removed = remove_since(&folder, LATER, LONG, || {
            if let Some(line) = lets_go.take() {
                input.write_all(line).expect("it reads the line");
            }
        });
        removed.expect("removed once the program let go");
        assert!(lets_go.is_none(), "it was waited for");
        assert!(holder.try_wait().expect("its state").is_none());
        assert!(original.exists() && !link.exists());
        fs::create_dir(folder.path()).expect("the folder the test's end removes");
        drop(input);
        holder.wait().expect("its end");
    }

    #[test]
    fn a_failure_other_than_a_folder_there_is_returned() {
        let folder = TempFolder::new("test-temp-parent");
        let missing = folder.join("missing");
        let error = TempFolder::under(&missing, "child", &NEXT).expect_err("no parent");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
