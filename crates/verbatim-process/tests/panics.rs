//! The one panic hook (`verbatim_process::panics`), in a child process:
//! each test runs this executable again as a child, which installs the hook
//! and panics, and judges the child's exit and standard error.
//!
//! A panic on a thread that does not catch ends the process, or releases
//! it in Core, before anything on that thread unwinds; a panic inside
//! `catching` unwinds to it and the process goes on. The hook writes the
//! recording's `panic` line after logging's direct line, waiting for the
//! recorder's lock another thread holds and skipping the line only on a
//! thread inside the recorder's locked section, and a debug build's failed
//! lock check aborts in the hook before anything unwinds, or at its catch
//! with no hook.

// Tests may panic and expect freely.
#![allow(clippy::expect_used, clippy::panic)]

use std::io::{Read as _, Write as _};
use std::num::{NonZeroU32, NonZeroU64};
use std::os::windows::io::AsRawHandle as _;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use verbatim_recording::recorder::testing::TestLines as _;

use verbatim_process::child::end_without_detach;
use verbatim_process::panics::{KeyHookThread, Policy, catching, install};
use verbatim_protocol::peer::end::{CoreEnd, ReaderEnd};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{
    Apartment, Header, ProcessStart, Profile, ThreadRole, ThreadStart, VERSION, VideoStart, Windows,
};
use verbatim_recording::recorder::{
    self, Appended, NumberedLine, Offered, Placed, Recorder, Sink, Store,
};
use verbatim_recording::start::Start;
use verbatim_recording::utf16::Utf16;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::WaitForSingleObject;

/// Set in a child, which runs the case instead of judging it.
const CHILD: &str = "VERBATIM_PANICS_TEST_CHILD";

/// What a value on the panicking thread writes as it is dropped, which an
/// unwind would do.
const DROPPED: &str = "a value on the panicking thread was dropped";

/// The exit code of Core's release in these tests, apart from every end's.
const RELEASED: u32 = 0x5245;

/// A value whose drop is told on standard error.
struct Told;

impl Drop for Told {
    fn drop(&mut self) {
        eprintln!("{DROPPED}");
    }
}

/// Whether this process is a case's child.
fn is_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

/// How long a child may take before it is taken as hung: a hook that
/// waited for the recorder's lock its own thread holds would never end.
const HUNG_MS: u32 = 10_000;

/// Runs the test `name` of this executable again as a child, ending it as
/// hung, and failing, when it has not ended within [`HUNG_MS`].
fn child(name: &str) -> Output {
    let mut child = Command::new(std::env::current_exe().expect("this test's executable"))
        .args([name, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD, "1")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the child runs");
    // Read on a thread of its own, so a child writing more than the pipe
    // holds is never stopped by it.
    let mut stderr = child.stderr.take().expect("the child's standard error");
    let read = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        bytes
    });
    #[expect(unsafe_code, reason = "a bounded wait on the child's process")]
    // SAFETY: the handle is the child's, open while `child` lives.
    let waited = unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), HUNG_MS) };
    let hung = waited != WAIT_OBJECT_0;
    if hung {
        let _ = child.kill();
    }
    let status = child.wait().expect("the child's exit");
    let stderr = read.join().expect("the child's standard error is read");
    assert!(
        !hung,
        "the child did not end within {HUNG_MS} ms: {}",
        String::from_utf8_lossy(&stderr)
    );
    Output {
        status,
        stdout: Vec::new(),
        stderr,
    }
}

/// The child's exit code and its standard error.
fn ended(output: &Output) -> (Option<u32>, String) {
    let code = output.status.code().map(i32::cast_unsigned);
    (code, String::from_utf8_lossy(&output.stderr).into_owned())
}

/// Panics on a new thread that does not catch, holding a [`Told`], and
/// waits for it; reached past the join only when the thread unwound.
fn panic_outside_a_catch() {
    let joined = std::thread::Builder::new()
        .name("verbatim-test-panics".to_owned())
        .spawn(|| {
            let _told = Told;
            panic!("a panic outside a catch, on purpose");
        })
        .expect("the thread starts")
        .join();
    eprintln!("the panicking thread unwound: {}", joined.is_err());
}

/// The release of these tests' Core: told, then the process ends.
fn release() -> ! {
    eprintln!("released");
    end_without_detach(RELEASED)
}

/// A reader's policy ends the process with `ReaderEnd::Panicked`'s code at
/// a panic on a thread that does not catch, and the thread drops nothing.
#[test]
fn a_panic_outside_a_catch_ends_the_process_before_it_unwinds() {
    if is_child() {
        install(Policy::Ends);
        panic_outside_a_catch();
        return;
    }
    let (code, error) = ended(&child(
        "a_panic_outside_a_catch_ends_the_process_before_it_unwinds",
    ));
    assert_eq!(code, Some(ReaderEnd::Panicked.code()), "{error}");
    assert!(
        error.contains("thread 'verbatim-test-panics' panicked at "),
        "{error}"
    );
    assert!(!error.contains(DROPPED), "{error}");
}

/// A panic inside `catching` unwinds to it, dropping what the thread
/// held, and the process goes on.
#[test]
fn a_panic_inside_a_catch_unwinds_to_it() {
    if is_child() {
        install(Policy::Ends);
        let caught = std::thread::spawn(|| {
            catching("the test's edge", || {
                let _told = Told;
                panic!("a panic inside a catch, on purpose");
            })
            .map_err(|panicked| panicked.edge)
        })
        .join()
        .expect("the thread returns");
        eprintln!("caught at {caught:?}");
        return;
    }
    let output = child("a_panic_inside_a_catch_unwinds_to_it");
    let (code, error) = ended(&output);
    assert_eq!(code, Some(0), "{error}");
    assert!(error.contains(DROPPED), "{error}");
    assert!(
        error.contains("caught at Err(\"the test's edge\")"),
        "{error}"
    );
}

/// Core's policy releases at a panic on a thread that does not catch,
/// before the thread unwinds.
#[test]
fn core_s_policy_releases_at_a_panic_outside_a_catch() {
    if is_child() {
        install(Policy::Core { release });
        panic_outside_a_catch();
        return;
    }
    let (code, error) = ended(&child("core_s_policy_releases_at_a_panic_outside_a_catch"));
    assert_eq!(code, Some(RELEASED), "{error}");
    assert!(error.contains("released"), "{error}");
    assert!(!error.contains(DROPPED), "{error}");
}

/// On the keyboard hook's thread, Core's policy ends the process at once
/// at a panic outside a catch, with no release.
#[test]
fn core_s_policy_ends_at_once_on_the_key_hook_thread() {
    if is_child() {
        install(Policy::Core { release });
        let joined = KeyHookThread::spawn("verbatim-test-hook", |_marked| {
            let _told = Told;
            panic!("a panic on the hook's thread, on purpose");
        })
        .expect("the thread starts")
        .join();
        eprintln!("the hook's thread unwound: {}", joined.is_err());
        return;
    }
    let (code, error) = ended(&child("core_s_policy_ends_at_once_on_the_key_hook_thread"));
    assert_eq!(code, Some(CoreEnd::Panicked.code()), "{error}");
    assert!(!error.contains("released"), "{error}");
    assert!(!error.contains(DROPPED), "{error}");
}

/// What the test's sink writes before each recorded line on standard
/// error.
const RECORDED: &str = "recorded: ";

/// The test's recorder's sink: each line is written to standard error
/// after [`RECORDED`], so its order beside the hook's direct line shows.
/// Once `hold` is set, the next append tells `entered` and holds the
/// recorder's lock until a line comes on standard input; once `panics` is
/// set, the next append panics, inside the recorder's locked section.
struct Stderr {
    hold: Arc<AtomicBool>,
    panics: Arc<AtomicBool>,
    entered: mpsc::Sender<()>,
}

impl Sink for Stderr {
    fn append(&mut self, line: Offered<'_>) -> Appended {
        let mut stderr = std::io::stderr().lock();
        let _ = stderr.write_all(RECORDED.as_bytes());
        let _ = stderr.write_all(line.text());
        drop(stderr);
        assert!(
            !self.panics.swap(false, Ordering::SeqCst),
            "a panic outside a catch, on purpose, inside the recorder"
        );
        if self.hold.swap(false, Ordering::SeqCst) {
            let _ = self.entered.send(());
            let mut released = String::new();
            let _ = std::io::stdin().read_line(&mut released);
        }
        Appended::Written {
            at: Placed::NotInRing,
            took: 0,
        }
    }

    fn append_last(&mut self, lines: &[NumberedLine<'_>]) -> Appended {
        for line in lines {
            self.append(Offered::Line(*line));
        }
        Appended::Written {
            at: Placed::NotInRing,
            took: 0,
        }
    }

    fn abandon(&mut self) {}

    fn window(&self) -> verbatim_recording::recorder::Window {
        verbatim_recording::recorder::Window::Whole
    }

    fn losses(&self) -> verbatim_recording::recorder::Losses {
        verbatim_recording::recorder::Losses::Counted
    }
}

/// A store that keeps nothing: the test writes no blob.
struct NoStore;

impl Store for NoStore {
    fn put(&self, _: verbatim_recording::blob::Hash, _: &str, _: &[u8]) -> Result<u64, String> {
        Ok(0)
    }
}

/// The test's recorder, installed, with the flags that make its next
/// append hold the lock or panic, and where a held append tells it holds.
struct Installed {
    recorder: &'static Recorder,
    hold: Arc<AtomicBool>,
    panics: Arc<AtomicBool>,
    entering: mpsc::Receiver<()>,
}

/// Installs a recorder writing to [`Stderr`].
fn install_recorder() -> Installed {
    let hold = Arc::new(AtomicBool::new(false));
    let panics = Arc::new(AtomicBool::new(false));
    let (entered, entering) = mpsc::channel();
    let header = Header {
        version: VERSION,
        commit: "test".to_owned(),
        profile: Profile::Debug,
        windows: Windows {
            build: 1,
            revision: 0,
            display_version: Utf16::from("test"),
            uia_core: Utf16::from("test"),
        },
        frequency: NonZeroU64::MIN,
        offset: 0,
        video: VideoStart::None,
    };
    let started = Recorder::start(
        Box::new(Stderr {
            hold: Arc::clone(&hold),
            panics: Arc::clone(&panics),
            entered,
        }),
        Box::new(NoStore),
        LogId::Guardian,
        &header,
        ProcessStart {
            pid: NonZeroU32::MIN,
            image: Utf16::from("test.exe"),
            created: 1,
            start: Start::Unreplayed,
        },
        ThreadStart {
            name: Some("test".to_owned()),
            role: ThreadRole::Named("test".to_owned()),
            apartment: Apartment::None,
        },
        Box::new(|| 1),
    )
    .expect("the test's recorder starts");
    let Ok(installed) = recorder::install(started) else {
        panic!("a recorder was installed before");
    };
    Installed {
        recorder: installed,
        hold,
        panics,
        entering,
    }
}

/// The index in `error` of logging's direct line for the test's panic.
fn direct_line(error: &str) -> usize {
    error
        .find("thread 'verbatim-test-panics' panicked at ")
        .unwrap_or_else(|| panic!("no direct line: {error}"))
}

/// The recorded `panic` lines (kind `pn`) of the test's panic in `error`,
/// each with its index.
fn recorded_panics(error: &str) -> Vec<(usize, &str)> {
    error
        .match_indices(RECORDED)
        .filter_map(|(at, _)| Some((at, error.get(at..)?.lines().next()?)))
        .filter(|(_, line)| {
            line.contains("\"pn\":") && line.contains("a panic outside a catch, on purpose")
        })
        .collect()
}

/// Runs the test `name` as [`child`] does, with its standard input a pipe
/// that is given one line once logging's direct line of the test's panic is
/// on its standard error: the child's holding thread lets the recorder's
/// lock go only once the hook has reached its `panic` line.
fn child_released_after_the_direct_line(name: &str) -> Output {
    use std::io::BufRead as _;
    let mut child = Command::new(std::env::current_exe().expect("this test's executable"))
        .args([name, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the child runs");
    let mut stdin = child.stdin.take().expect("the child's standard input");
    let stderr = child.stderr.take().expect("the child's standard error");
    let read = std::thread::spawn(move || {
        let mut text = String::new();
        let mut released = false;
        for line in std::io::BufReader::new(stderr).lines() {
            let Ok(line) = line else { break };
            if !released && line.contains("thread 'verbatim-test-panics' panicked at ") {
                released = true;
                let _ = stdin.write_all(b"released\n");
                let _ = stdin.flush();
            }
            text.push_str(&line);
            text.push('\n');
        }
        text
    });
    #[expect(unsafe_code, reason = "a bounded wait on the child's process")]
    // SAFETY: the handle is the child's, open while `child` lives.
    let waited = unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), HUNG_MS) };
    let hung = waited != WAIT_OBJECT_0;
    if hung {
        let _ = child.kill();
    }
    let status = child.wait().expect("the child's exit");
    let stderr = read.join().expect("the child's standard error is read");
    assert!(!hung, "the child did not end within {HUNG_MS} ms: {stderr}");
    Output {
        status,
        stdout: Vec::new(),
        stderr: stderr.into_bytes(),
    }
}

/// The hook writes the recording's `panic` line, after logging's direct
/// line, before the policy ends the process.
#[test]
fn the_hook_records_the_panic_after_the_direct_line() {
    if is_child() {
        let _installed = install_recorder();
        install(Policy::Ends);
        panic_outside_a_catch();
        return;
    }
    let (code, error) = ended(&child("the_hook_records_the_panic_after_the_direct_line"));
    assert_eq!(code, Some(ReaderEnd::Panicked.code()), "{error}");
    let direct = direct_line(&error);
    let recorded = recorded_panics(&error);
    assert_eq!(recorded.len(), 1, "{error}");
    assert!(recorded[0].0 > direct, "{error}");
}

/// While another thread holds the recorder's lock, the hook waits for it
/// and writes the `panic` line, after logging's direct line, then the
/// policy ends the process: the holder lets the lock go only once the
/// direct line is out. The hook captures its backtrace before it takes the
/// lock, so no recording thread waits on symbolization, and the capture
/// can outlast the holder's release: this proves the line is written with
/// the lock held elsewhere when the hook began, and that the hook ends the
/// process only after it, not that the hook found the lock still held
/// (Claude, 2026-12-20).
#[test]
fn the_hook_waits_for_the_recorder_another_thread_holds() {
    if is_child() {
        let installed = install_recorder();
        install(Policy::Ends);
        installed.hold.store(true, Ordering::SeqCst);
        let recorder = installed.recorder;
        std::thread::Builder::new()
            .name("verbatim-test-holder".to_owned())
            .spawn(move || recorder.clock(1))
            .expect("the holding thread starts");
        installed
            .entering
            .recv()
            .expect("the holding thread holds the lock");
        panic_outside_a_catch();
        return;
    }
    let (code, error) = ended(&child_released_after_the_direct_line(
        "the_hook_waits_for_the_recorder_another_thread_holds",
    ));
    assert_eq!(code, Some(ReaderEnd::Panicked.code()), "{error}");
    let direct = direct_line(&error);
    let recorded = recorded_panics(&error);
    assert_eq!(recorded.len(), 1, "{error}");
    assert!(recorded[0].0 > direct, "{error}");
}

/// A panic inside the recorder's locked section, on the thread holding the
/// lock, writes no `panic` line, since its wait for the lock would never
/// end, and the policy ends the process.
#[test]
fn a_panic_inside_the_recorder_writes_no_panic_line_and_waits_for_nothing() {
    if is_child() {
        let installed = install_recorder();
        install(Policy::Ends);
        installed.panics.store(true, Ordering::SeqCst);
        let recorder = installed.recorder;
        let joined = std::thread::Builder::new()
            .name("verbatim-test-panics".to_owned())
            .spawn(move || {
                let _told = Told;
                recorder.clock(1);
            })
            .expect("the thread starts")
            .join();
        eprintln!("the panicking thread unwound: {}", joined.is_err());
        return;
    }
    let (code, error) = ended(&child(
        "a_panic_inside_the_recorder_writes_no_panic_line_and_waits_for_nothing",
    ));
    assert_eq!(code, Some(ReaderEnd::Panicked.code()), "{error}");
    let _ = direct_line(&error);
    assert!(!error.contains("\"pn\":"), "{error}");
    assert!(!error.contains(DROPPED), "{error}");
}

/// `std::process::abort`'s exit code on Windows, a fast fail's
/// `STATUS_STACK_BUFFER_OVERRUN`.
#[cfg(debug_assertions)]
const ABORTED: u32 = 0xC000_0409;

/// Panics with a failed lock check's payload inside `catching`, holding a
/// [`Told`]; reached past the catch only when it did not abort.
#[cfg(debug_assertions)]
fn fail_a_lock_check_inside_a_catch() {
    let caught = catching("the test's edge", || {
        let _told = Told;
        std::panic::panic_any(verbatim_win32::held_locks::LockHeldAcrossCall {
            message: "a failed lock check, on purpose".to_owned(),
        })
    });
    eprintln!("caught at {:?}", caught.map_err(|panicked| panicked.edge));
}

/// In a debug build a failed lock check inside a catch aborts the process
/// in the hook, with the hook installed, before anything unwinds: nothing
/// on the thread is dropped, and nothing after the catch runs.
#[cfg(debug_assertions)]
#[test]
fn a_failed_lock_check_inside_a_catch_aborts_in_the_hook_before_any_drop() {
    if is_child() {
        install(Policy::Ends);
        fail_a_lock_check_inside_a_catch();
        return;
    }
    let (code, error) = ended(&child(
        "a_failed_lock_check_inside_a_catch_aborts_in_the_hook_before_any_drop",
    ));
    assert_eq!(code, Some(ABORTED), "{error}");
    assert!(!error.contains(DROPPED), "{error}");
    assert!(!error.contains("caught at"), "{error}");
}

/// With no hook installed, as in the event recorder and the API matrix's
/// tests, which run UI Automation's handlers under `catching` with none, a
/// debug build's failed lock check aborts at the catch, after the unwind.
#[cfg(debug_assertions)]
#[test]
fn a_failed_lock_check_aborts_at_its_catch_with_no_hook() {
    if is_child() {
        fail_a_lock_check_inside_a_catch();
        return;
    }
    let (code, error) = ended(&child(
        "a_failed_lock_check_aborts_at_its_catch_with_no_hook",
    ));
    assert_eq!(code, Some(ABORTED), "{error}");
    assert!(!error.contains("caught at"), "{error}");
}

/// In a debug build a failed lock check on a thread outside any catch
/// aborts in the hook, before the policy ends the process.
#[cfg(debug_assertions)]
#[test]
fn a_failed_lock_check_outside_a_catch_aborts_in_the_hook() {
    if is_child() {
        install(Policy::Ends);
        let joined = std::thread::spawn(|| {
            let _told = Told;
            std::panic::panic_any(verbatim_win32::held_locks::LockHeldAcrossCall {
                message: "a failed lock check, on purpose".to_owned(),
            })
        })
        .join();
        eprintln!("the panicking thread unwound: {}", joined.is_err());
        return;
    }
    let (code, error) = ended(&child(
        "a_failed_lock_check_outside_a_catch_aborts_in_the_hook",
    ));
    assert_eq!(code, Some(ABORTED), "{error}");
    assert!(!error.contains(DROPPED), "{error}");
}
