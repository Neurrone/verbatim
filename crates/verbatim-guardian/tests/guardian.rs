//! The guardian over real processes (ADR 0010, "The guardian"): a real `verbatim-guardian.exe` and the rewrite's real Core,
//! each test on an instance pipe and a control pipe of its own, its Core
//! silent and with no keyboard hook, which a suspended or dumped Core would
//! stall for every key on the desktop, and the screen reader flag left alone. Each waits only for the
//! guardian's and Core's own log lines and process exits, up to a bound.
//! The programs its manifest declares under `runs` must be built first, as
//! `cargo xtask ci` and `check` build them.

// One test calls Windows directly to end Core's GUI loop from outside.
// Test code may panic, index, cast and compute freely.
#![allow(
    unsafe_code,
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::string_slice,
    clippy::unwrap_used,
    clippy::wildcard_enum_match_arm
)]

use std::io::Read as _;
use std::os::windows::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use verbatim_control::client::Client;
use verbatim_control::protocol::{Frame, InjectedFault, Request};
use verbatim_log::VERBATIM_LOG;
use verbatim_process::ExitRead;
use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_process::guardian::pipe::{self, Opened, instance_name};
use verbatim_process::guardian::window::{GuardianWindow, Waitable, Woken};
use verbatim_protocol::peer::end::ENDED_BY_GUARDIAN;
use verbatim_recording::dump::KEPT;
use verbatim_test_temp::TempFolder;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;

/// The launch's logs, and the ends that write them.
#[path = "guardian/logs.rs"]
mod logs;

/// A process held still.
#[path = "guardian/held.rs"]
mod held;

/// A process at Low integrity trying to stop Verbatim.
#[path = "guardian/low.rs"]
mod low;

/// A native crash in each reader.
#[path = "guardian/readers.rs"]
mod readers;

/// A crash of Core's in a recorded run.
#[path = "guardian/recorded.rs"]
mod recorded;

/// Whether Windows Error Reporting handles each process's crashes.
#[path = "guardian/error_mode.rs"]
mod error_mode;

/// Dumps of the trace.
#[path = "guardian/traces.rs"]
mod traces;

/// Core replayed from its checkpoints in a dump.
#[path = "guardian/checkpoints.rs"]
mod checkpoints;

/// Core replayed from a dump cut in the middle of one of its turns.
#[path = "guardian/cut_turns.rs"]
mod cut_turns;

/// The dumps those checks and the readers' run over.
#[path = "guardian/dumps.rs"]
mod dumps;

/// The readers' checkpoints in a traced run.
#[path = "guardian/reader_checkpoints.rs"]
mod reader_checkpoints;

/// The longest any one awaited line or exit may take: a Core's start or a
/// generation's end, with every test's Core starting at once.
const BOUND: Duration = Duration::from_secs(10);

/// The guardian's executable, which cargo builds for this test.
const GUARDIAN: &str = env!("CARGO_BIN_EXE_verbatim-guardian");

/// Core's executable beside the guardian's, with every other program the
/// guardian's manifest declares that it runs there too.
fn core() -> PathBuf {
    let manifest = include_str!("../Cargo.toml");
    let runs = manifest.lines().find(|line| line.starts_with("runs = "));
    // The names are what the quotes enclose.
    let programs = runs.expect("the programs it runs").split('"');
    for program in programs.skip(1).step_by(2) {
        let path = Path::new(GUARDIAN).with_file_name(format!("{program}.exe"));
        assert!(
            path.is_file(),
            "no {}: run `cargo build --workspace --tests --bin {program}` first, as `cargo xtask ci` does",
            path.display()
        );
    }
    Path::new(GUARDIAN).with_file_name("verbatim-core-rewrite.exe")
}

/// One test's names: its instance suffix, its control pipe and its dumps'
/// folder, which is in a folder of its own. It is declared before the test's
/// guardians, so that the folder is removed once they have ended.
struct Names {
    instance: String,
    control: String,
    folder: TempFolder,
    /// The dumps' folder, which the first dump makes.
    dumps: PathBuf,
    /// The size of each traced process's ring, in bytes.
    ring: &'static str,
}

impl Names {
    fn new(test: &str) -> Self {
        let instance = format!("test-{}-{test}", std::process::id());
        let folder = TempFolder::new(&format!("guardian-{test}"));
        Self {
            control: format!(r"\\.\pipe\verbatim-guardian-{instance}"),
            instance,
            dumps: folder.join("dumps"),
            folder,
            // Rings of 4 MiB, so that each dump writes little.
            ring: "4194304",
        }
    }

    /// The instance pipe's full name, as the guardian makes it.
    fn instance_pipe(&self) -> String {
        format!("{}-{}", instance_name().expect("the name"), self.instance)
    }

    /// The folder of the test's copies, which the test makes.
    fn copies(&self) -> PathBuf {
        self.folder.join("copies")
    }

    /// The dumps written so far.
    fn dumps(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(&self.dumps) else {
            return Vec::new();
        };
        let mut dumps: Vec<String> = entries
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        dumps.sort();
        dumps
    }
}

/// The launch's log, read as it is written: each line of the
/// [`VERBATIM_LOG`] of `folder` sent to `lines`, until `process`, the
/// guardian, has exited and the file is read to its end. A file an earlier
/// process of the same id left, which the guardian replaces, was made before
/// `launched` and is passed over.
fn follow(
    folder: &Path,
    launched: u64,
    process: &ProcessHandle,
    lines: &std::sync::mpsc::Sender<String>,
) {
    let path = folder.join(VERBATIM_LOG);
    let mut file = None;
    let mut unread = Vec::new();
    loop {
        // Before the read, so that the read after the exit is whole; a file
        // gives nothing to wait for its next line on.
        let exited = process
            .wait_exit(Duration::from_millis(5))
            .expect("the wait");
        if file.is_none() {
            file = std::fs::File::open(&path)
                .ok()
                .filter(|file| made_since(file, launched));
        }
        if let Some(file) = &mut file {
            file.read_to_end(&mut unread).expect("the log is read");
        }
        while let Some(end) = unread.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = unread.drain(..=end).collect();
            let line = String::from_utf8(line).expect("a line of text");
            if lines.send(line.trim_end().to_owned()).is_err() {
                return;
            }
        }
        if exited {
            return;
        }
    }
}

/// The time now on the clock a file's creation is stamped with: the system
/// time as of the last clock tick, which can be a whole tick behind the
/// precise time `SystemTime::now` reads. A file made after this reading is
/// stamped no earlier than it; against the precise time, a file the
/// guardian made within the same tick looked older than its launch and was
/// passed over (run 50255315619).
fn file_clock() -> u64 {
    // SAFETY: no arguments; reads the system's clock.
    let now = unsafe { GetSystemTimeAsFileTime() };
    (u64::from(now.dwHighDateTime) << 32) | u64::from(now.dwLowDateTime)
}

/// Whether `file` was made at or after `since`, a [`file_clock`] reading.
fn made_since(file: &std::fs::File, since: u64) -> bool {
    file.metadata()
        .is_ok_and(|metadata| metadata.creation_time() >= since)
}

/// A file made just after a launch's reading of the clock is taken as made
/// since the launch, however soon in the clock's tick it is made.
#[test]
fn a_log_made_just_after_the_launch_is_followed() {
    let parent = TempFolder::new("guardian-file-clock");
    // Each file is in a new folder, as the guardian makes its own: a file
    // made again under a name just removed from the same folder would take
    // the removed file's creation time.
    for n in 0..100 {
        let folder = parent.join(n.to_string());
        let launched = file_clock();
        std::fs::create_dir(&folder).expect("the folder");
        let file = std::fs::File::create(folder.join(VERBATIM_LOG)).expect("the file");
        assert!(made_since(&file, launched));
    }
}

/// A running guardian, its launch's log followed on a thread.
struct Guardian {
    child: Child,
    /// The launch's log folder.
    logs: PathBuf,
    lines: Receiver<String>,
    log: Vec<String>,
}

impl Guardian {
    /// Starts `exe` with `arguments` for `names`, its run given the start
    /// fault `fault`, its
    /// log filtered by `info`.
    fn start_at(exe: &Path, names: &Names, arguments: &[&str], fault: Option<&str>) -> Self {
        Self::filtered(exe, names, (arguments, fault), "info")
    }

    /// Starts `exe` as [`Self::start_at`] does, its `RUST_LOG` `filter`.
    fn filtered(
        exe: &Path,
        names: &Names,
        (arguments, fault): (&[&str], Option<&str>),
        filter: &str,
    ) -> Self {
        let mut command = Command::new(exe);
        command
            .args(arguments)
            .env("VERBATIM_GUARDIAN_LEAVE_FLAG", "1")
            .env("VERBATIM_GUARDIAN_TEST_INSTANCE", &names.instance)
            .env("VERBATIM_GUARDIAN_TEST_DUMPS", &names.dumps)
            .env("VERBATIM_CONTROL_PIPE", &names.control)
            .env("VERBATIM_TEST_AUDIO", "null")
            .env("VERBATIM_TEST_HOOK", "none")
            .env("VERBATIM_TEST_RING_BYTES", names.ring)
            .env("RUST_LOG", filter)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        match fault {
            Some(fault) => command.env("VERBATIM_TEST_FAULT", fault),
            None => command.env_remove("VERBATIM_TEST_FAULT"),
        };
        let launched = file_clock();
        let child = command.spawn().expect("the guardian starts");
        let logs = exe.with_file_name("logs").join(child.id().to_string());
        let process = ProcessHandle::open(child.id(), Access::Watch).expect("the guardian opens");
        let (send, lines) = channel();
        let folder = logs.clone();
        std::thread::spawn(move || follow(&folder, launched, &process, &send));
        Self {
            child,
            logs,
            lines,
            log: Vec::new(),
        }
    }

    fn start(names: &Names, arguments: &[&str], fault: Option<&str>) -> Self {
        let _ = core();
        Self::start_at(Path::new(GUARDIAN), names, arguments, fault)
    }

    /// Waits for a line holding `needle`, giving it.
    fn expect(&mut self, needle: &str) -> String {
        let until = Instant::now() + BOUND;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) => {
                    self.log.push(line.clone());
                    if line.contains(needle) {
                        return line;
                    }
                }
                Err(RecvTimeoutError::Timeout) => panic!(
                    "no line holding {needle:?} within the bound; the log:\n{}",
                    self.log.join("\n")
                ),
                // The guardian has exited: its standard error is whole.
                Err(RecvTimeoutError::Disconnected) => panic!(
                    "the guardian exited ({:?}) with no line holding {needle:?}; its standard error:\n{}\nthe log:\n{}",
                    self.child.try_wait(),
                    given_to(&mut self.child),
                    self.log.join("\n")
                ),
            }
        }
    }

    /// Gives the line holding `needle` if one was already read, or waits
    /// for it: for a line that comes once, in no fixed order with the
    /// lines other waits read.
    fn expect_once(&mut self, needle: &str) -> String {
        match self.log.iter().find(|line| line.contains(needle)) {
            Some(line) => line.clone(),
            None => self.expect(needle),
        }
    }

    /// Every line of its launch's log, read after its exit.
    fn whole_log(&mut self) -> &[String] {
        let until = Instant::now() + BOUND;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) => self.log.push(line),
                Err(RecvTimeoutError::Disconnected) => return &self.log,
                Err(RecvTimeoutError::Timeout) => panic!("the guardian's log did not close"),
            }
        }
    }

    /// Waits for Core's start, giving its pid.
    fn core_started(&mut self) -> u32 {
        let line = self.expect("Core started");
        pid_of(&line)
    }

    /// Waits until the GUIs of the launch's first `cores` Cores are up.
    fn gui_up(&mut self, cores: usize) {
        const UP: &str = "Verbatim's frame and menu are up";
        while self.log.iter().filter(|line| line.contains(UP)).count() < cores {
            self.expect(UP);
        }
    }

    /// Waits for the guardian's exit, giving its code.
    fn exited(&mut self) -> u32 {
        let process =
            ProcessHandle::open(self.child.id(), Access::Watch).expect("the guardian opens");
        if !process.wait_exit(BOUND).expect("the wait") {
            self.log.extend(self.lines.try_iter());
            panic!(
                "the guardian did not exit within the bound; the log:\n{}",
                self.log.join("\n")
            );
        }
        match process.exit() {
            ExitRead::Exited(code) => code,
            other => panic!("the guardian's exit: {other:?}"),
        }
    }
}

impl Guardian {
    /// Ends Verbatim at once, its dumps taken, for a test that is about
    /// what they hold: a quit plays the exit sound, over a second, and has
    /// tests of its own ([`a_quit_ends_core_and_its_gui`]).
    fn end(self) {
        drop(self);
    }
}

impl Drop for Guardian {
    fn drop(&mut self) {
        // Its kill-on-close job ends its Core with it.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The end of the session, which no test's window is told.
fn never_ends() -> ! {
    panic!("a test's window was told the session ends")
}

/// The `pid=` field of a log line.
fn pid_of(line: &str) -> u32 {
    let at = line.find("pid=").expect("a pid") + 4;
    line[at..]
        .split(|character: char| !character.is_ascii_digit())
        .next()
        .and_then(|digits| digits.parse().ok())
        .expect("a pid's digits")
}

/// Asks Core on `names`' control pipe to quit.
fn quit(names: &Names) {
    let mut client = Client::connect_pipe_named(&names.control).expect("Core's control pipe");
    client.send(Request::Quit).expect("the quit is sent");
}

/// What a speech subscriber on `names`' control pipe reads from its
/// subscription on, each frame as it comes, a sound as `sound: ` and the
/// indication's id and any other frame as its debug form, those `keep`
/// takes; the channel closes as Core's pipe does. The first subscriber is
/// given what was played before it.
fn subscribe(names: &Names, keep: fn(&str) -> bool) -> Receiver<String> {
    let mut client = Client::connect_pipe_named(&names.control).expect("Core's control pipe");
    let asked = client.send(Request::SubscribeSpeech).expect("subscribed");
    let (send, frames) = channel();
    std::thread::spawn(move || {
        while let Ok(frame) = client.next_frame() {
            let line = match frame {
                Frame::Sound { indication, .. } => format!("sound: {indication}"),
                Frame::Reply { to, .. } if to == asked => continue,
                other => format!("{other:?}"),
            };
            if keep(&line) && send.send(line).is_err() {
                return;
            }
        }
    });
    frames
}

/// Every frame a speech subscriber reads, of any kind.
fn frames(names: &Names) -> Receiver<String> {
    subscribe(names, |_| true)
}

/// The sounds Core played, as a speech subscriber reads them.
fn sounds(names: &Names) -> Receiver<String> {
    subscribe(names, |line| line.starts_with("sound: "))
}

/// The sounds among `frames`, as they come.
fn sounds_of(frames: Receiver<String>) -> Receiver<String> {
    let (send, sounds) = channel();
    std::thread::spawn(move || {
        for line in frames {
            if line.starts_with("sound: ") && send.send(line).is_err() {
                return;
            }
        }
    });
    sounds
}

/// The next sound played, which must come within the bound.
fn next_sound(sounds: &Receiver<String>) -> String {
    sounds
        .recv_timeout(BOUND)
        .expect("a sound within the bound")
}

/// Every sound played until Core's pipe closes, which must be within the
/// bound.
fn sounds_to_the_end(sounds: &Receiver<String>) -> Vec<String> {
    let until = Instant::now() + BOUND;
    let mut played = Vec::new();
    loop {
        let left = until.saturating_duration_since(Instant::now());
        match sounds.recv_timeout(left) {
            Ok(sound) => played.push(sound),
            Err(RecvTimeoutError::Disconnected) => return played,
            Err(RecvTimeoutError::Timeout) => panic!("Core's pipe did not close: {played:?}"),
        }
    }
}

/// Core's quit from the control plane, sent once Core's start sound is
/// heard, ends Core within the guardian's exiting limit, its GUI ended by
/// its exit, and the guardian, cleanly: a GUI that did not end would leave
/// Core's exit at its deadline's warning. Its Core, as every test's,
/// installs no keyboard hook.
#[test]
fn a_quit_ends_core_and_its_gui() {
    let names = Names::new("quit");
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    guardian.expect_once("installs no keyboard hook");
    let sounds = sounds(&names);
    assert_eq!(next_sound(&sounds), "sound: start");
    quit(&names);
    guardian.expect("Core exited");
    assert_eq!(guardian.exited(), 0);
    let log = guardian.whole_log();
    assert!(
        log.iter().all(|line| !line.contains("the GUI did not end")),
        "{log:#?}"
    );
    assert_eq!(names.dumps(), Vec::<String>::new());
}

/// Core plays the start sound before anything else, and, at a quit, the
/// exit sound last; the guardian, judging Core's turns, takes the exit's
/// waits for no hang and exits cleanly.
#[test]
fn a_core_plays_the_start_sound_first_and_the_exit_sound_last() {
    let names = Names::new("sounds");
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    // The first frame of any kind, so nothing said or played comes before
    // the start sound.
    let heard = frames(&names);
    assert_eq!(next_sound(&heard), "sound: start");
    let sounds = sounds_of(heard);
    quit(&names);
    assert_eq!(sounds_to_the_end(&sounds), ["sound: exit"]);
    assert_eq!(guardian.exited(), 0);
    traces::assert_no_core_dump(&names);
}

/// A Core restarted after it was ended from outside plays the start sound
/// again, first.
#[test]
fn a_restarted_core_plays_the_start_sound_again() {
    let names = Names::new("restart-sound");
    let mut guardian = Guardian::start(&names, &[], None);
    let first = guardian.core_started();
    ProcessHandle::open(first, Access::WatchAndEnd)
        .expect("Core opens")
        .terminate(1)
        .expect("Core ends");
    guardian.core_started();
    let sounds = sounds(&names);
    assert_eq!(next_sound(&sounds), "sound: start");
    quit(&names);
    assert_eq!(guardian.exited(), 0);
}

/// Core's hidden frame, of process `pid`.
fn hidden_frame_of(pid: u32) -> windows::Win32::Foundation::HWND {
    window_of(pid, verbatim_model::HIDDEN_FRAME_TITLE)
}

/// The top-level window of process `pid` titled `title`, which is open.
fn window_of(pid: u32, title: &str) -> windows::Win32::Foundation::HWND {
    find_window(pid, title).expect("the window among the top-level windows")
}

/// The top-level window of process `pid` titled `title`, if one is open.
fn find_window(pid: u32, title: &str) -> Option<windows::Win32::Foundation::HWND> {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId};
    use windows::core::{HSTRING, PCWSTR};
    let title = HSTRING::from(title);
    let mut after = None;
    loop {
        // SAFETY: the title outlives the call, and `after` is a window
        // this loop found or none.
        let found = unsafe { FindWindowExW(None, after, PCWSTR::null(), &title) }.ok()?;
        let mut owner = 0;
        // SAFETY: `found` is a window just found, and `owner` is a local.
        unsafe { GetWindowThreadProcessId(found, Some(&raw mut owner)) };
        if owner == pid {
            return Some(found);
        }
        after = Some(found);
    }
}

/// Set by a CI job whose runner's shell refuses every tray icon, the
/// `ci-arm64` job.
const SHELL_REFUSES_TRAY_ICONS: &str = "VERBATIM_SHELL_REFUSES_TRAY_ICONS";

/// Waits for the GUI's readiness and checks the tray icon's outcome: added,
/// or, on a runner that declares its shell refuses tray icons, refused with
/// that shell's error while its taskbar exists, so that a change in either
/// fails the test.
fn expect_tray_outcome(guardian: &mut Guardian) {
    let ready = guardian.expect_once("Verbatim's frame and menu are up");
    if std::env::var_os(SHELL_REFUSES_TRAY_ICONS).is_some() {
        assert!(ready.contains("tray_icon=false"), "{ready}");
        let refusal = guardian.expect_once("the shell refused the tray icon");
        assert!(
            refusal.contains("error=2147500037") && refusal.contains("taskbar=Ok(())"),
            "{refusal}"
        );
    } else {
        assert!(ready.contains("tray_icon=true"), "{ready}");
    }
}

/// A GUI loop that ends without Core asking, here on a `WM_QUIT` another
/// program posted to Core's hidden frame, ends Core with
/// `Panicked`'s code after its defect line is written, and Core restarts.
#[test]
fn a_gui_loop_that_ends_unasked_restarts_core_with_its_line() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_QUIT};
    let names = Names::new("gui-loop-ended");
    let mut guardian = Guardian::start(&names, &[], None);
    let first = guardian.core_started();
    expect_tray_outcome(&mut guardian);
    let frame = hidden_frame_of(first);
    // SAFETY: a message with no pointers, posted to a window of Core's.
    unsafe { PostMessageW(Some(frame), WM_QUIT, WPARAM(0), LPARAM(0)) }.expect("posted");
    guardian.expect("the GUI's loop ended without being asked; the process ends");
    let line = guardian.expect("Core exited abnormally");
    assert!(line.contains("Panicked"), "{line}");
    let second = guardian.core_started();
    assert_ne!(first, second);
    quit(&names);
    assert_eq!(guardian.exited(), 0);
}

/// A Core a new launch replaces plays no exit sound: its sounds end with
/// its start sound, and the new Core plays its own.
#[test]
fn a_replaced_core_plays_no_exit_sound() {
    let names = Names::new("replaced-sound");
    let mut old = Guardian::start(&names, &[], None);
    old.core_started();
    let old_sounds = sounds(&names);
    assert_eq!(next_sound(&old_sounds), "sound: start");
    let mut new = Guardian::start(&names, &[], None);
    assert_eq!(sounds_to_the_end(&old_sounds), Vec::<String>::new());
    assert_eq!(old.exited(), 0);
    traces::assert_no_core_dump(&names);
    new.core_started();
    let new_sounds = sounds(&names);
    assert_eq!(next_sound(&new_sounds), "sound: start");
    quit(&names);
    assert_eq!(new.exited(), 0);
}

/// A Core ended from outside, as from Task Manager, is counted and
/// restarted in a new process.
#[test]
fn a_killed_core_is_restarted() {
    let names = Names::new("killed");
    let mut guardian = Guardian::start(&names, &[], None);
    let first = guardian.core_started();
    ProcessHandle::open(first, Access::WatchAndEnd)
        .expect("Core opens")
        .terminate(1)
        .expect("Core ends");
    let line = guardian.expect("Core exited abnormally");
    assert!(line.contains("Unknown(1)"), "{line}");
    let second = guardian.core_started();
    assert_ne!(first, second);
    quit(&names);
    assert_eq!(guardian.exited(), 0);
}

/// Asks Core on `names`' control pipe to raise `fault`, which has no reply:
/// the connection's end as Core ends answers it.
fn inject(names: &Names, fault: InjectedFault) {
    let mut client = Client::connect_pipe_named(&names.control).expect("Core's control pipe");
    client
        .send(Request::InjectFault { fault })
        .expect("the fault is sent");
}

/// Raises `fault` in every Core, once each has started and its GUI, whose
/// start replaces the process's error mode, is up: each of the three ends
/// unseen by Windows Error Reporting and is counted, the last starts without
/// extensions, and the breaker's third ends the guardian.
fn breaker_trips(test: &str, fault: InjectedFault, exit: &str) -> Names {
    let names = Names::new(test);
    let mut guardian = Guardian::start(&names, &[], None);
    for cores in 1..=2 {
        let core = error_mode::unreported_core(&mut guardian, cores);
        inject(&names, fault);
        let line = guardian.expect("Core exited abnormally");
        error_mode::assert_ended_unreported(&core);
        assert!(line.contains(exit), "{line}");
        assert!(line.contains("then=Restart"), "{line}");
    }
    guardian.expect("extensions=Off");
    let core = error_mode::unreported_core(&mut guardian, 3);
    // Core's own line, in no fixed order with the guardian's.
    guardian.expect_once("started without extensions");
    inject(&names, fault);
    let line = guardian.expect("Core exited abnormally");
    error_mode::assert_ended_unreported(&core);
    assert!(line.contains(exit), "{line}");
    assert!(line.contains("then=Exit"), "{line}");
    guardian.expect("Verbatim stops");
    assert_eq!(guardian.exited(), 0);
    names
}

/// A panic on Core's thread unwinds to Core's end, which ends with
/// `Panicked`, snapshotted and dumped from outside.
#[test]
fn a_panic_on_cores_thread_is_restarted_and_dumped() {
    let names = breaker_trips("panic-core", InjectedFault::PanicCore, "Ended(Panicked)");
    let dumps = names.dmps();
    assert_eq!(dumps.len(), KEPT, "{dumps:?}");
    assert!(
        dumps.iter().all(|dump| dump.ends_with("-crash.dmp")),
        "{dumps:?}"
    );
    let folders = traces::assert_newest_core_traces(&names, "crash", true);
    traces::assert_the_panicking_request(&names, &folders);
}

/// A panic on another thread of Core's asks Core's thread to end, which
/// ends with `Panicked`.
#[test]
fn a_panic_on_another_thread_is_restarted_and_dumped() {
    let names = breaker_trips(
        "panic-thread",
        InjectedFault::PanicThread,
        "Ended(Panicked)",
    );
    assert_eq!(names.dmps().len(), KEPT, "{:?}", names.dumps());
    traces::assert_newest_core_traces(&names, "crash", true);
}

/// A native exception ends Core with its own code, after the snapshot.
#[test]
fn a_crash_is_restarted_and_dumped() {
    let names = breaker_trips("crash", InjectedFault::Crash, "Crashed(3221225477)");
    assert_eq!(names.dmps().len(), KEPT, "{:?}", names.dumps());
    traces::assert_newest_core_traces(&names, "crash", true);
}

/// A fast-fail runs no handler: no snapshot and no minidump, its trace
/// alone dumped, and Core restarts from its exit code.
#[test]
fn a_fast_fail_is_restarted() {
    let names = breaker_trips("fast-fail", InjectedFault::FastFail, "Crashed(3221226505)");
    assert_eq!(names.dmps(), Vec::<String>::new());
    traces::assert_newest_core_traces(&names, "fast-fail", false);
}

/// A Core stuck in the turn that takes the fault is judged after four
/// reads, a Core activity limit apart, snapshotted, ended with the
/// guardian's code and restarted. One hang, since judging each takes those
/// reads: that the breaker counts an end by the guardian as it does any
/// other is `logic`'s `an_exit_is_judged_by_what_was_asked_and_its_code`,
/// and that its third ends Verbatim, the other faults' tests.
#[test]
fn a_hung_core_is_judged_ended_and_dumped() {
    let names = Names::new("hang");
    let mut guardian = Guardian::start(&names, &[], None);
    let core = error_mode::unreported_core(&mut guardian, 1);
    inject(&names, InjectedFault::Hang);
    let line = guardian.expect("Core exited abnormally");
    error_mode::assert_ended_unreported(&core);
    assert!(line.contains("EndedByGuardian"), "{line}");
    assert!(line.contains("then=Restart"), "{line}");
    guardian.core_started();
    // The trace's line, which follows the minidump's, in no fixed order with
    // the new Core's.
    guardian.expect_once("a dump was written");
    guardian.end();
    traces::assert_core_traces(&names, 1, "hang", true);
    let dumps = names.dmps();
    let [dump] = dumps.as_slice() else {
        panic!("one minidump: {dumps:?}");
    };
    assert!(dump.ends_with("-hang.dmp"), "{dump}");
}

/// A launch while Verbatim runs replaces it: the old guardian stops its
/// Core and exits, and the launch starts a new Core.
#[test]
fn a_launch_replaces_a_running_verbatim() {
    let names = Names::new("replace");
    let mut old = Guardian::start(&names, &[], None);
    let first = old.core_started();
    let mut new = Guardian::start(&names, &[], None);
    old.expect("a launch replaces Verbatim");
    assert_eq!(old.exited(), 0);
    let second = new.core_started();
    assert_ne!(first, second);
    for met in ["handed over and exited", "Verbatim's guardian starting"] {
        assert!(new.log.iter().any(|line| line.contains(met)), "{met}");
    }
    quit(&names);
    assert_eq!(new.exited(), 0);
    traces::assert_no_core_dump(&names);
    // Written as it happened, before the launch had a log.
    let given = given_to(&mut new.child);
    assert!(given.contains("handed over and exited"), "{given}");
}

/// What the ended process `child` wrote to the standard error it was given.
fn given_to(child: &mut Child) -> String {
    let mut given = String::new();
    let mut error = child.stderr.take().expect("its standard error");
    error.read_to_string(&mut given).expect("it is read");
    given
}

/// A Core that crashes after it told its guardian it is exiting ended as
/// asked: it is dumped, and Verbatim stops rather than restarting.
#[test]
fn a_crash_as_core_exits_stops_verbatim() {
    let names = Names::new("crash-at-exit");
    let mut guardian = Guardian::start(&names, &[], Some("core:crash-at-exit"));
    guardian.core_started();
    quit(&names);
    let line = guardian.expect("Core exited abnormally");
    assert!(line.contains("then=Exit"), "{line}");
    assert_eq!(guardian.exited(), 0);
    assert_eq!(names.dmps().len(), 1, "{:?}", names.dumps());
    traces::assert_core_traces(&names, 1, "crash", true);
}

/// A Core that fails fast after it told its guardian it is exiting ended
/// as asked, whichever of its exit and `exiting` woke the guardian first:
/// Verbatim stops rather than restarting, and a fast fail leaves no
/// minidump, its trace alone dumped, and nothing of Windows Error
/// Reporting's.
#[test]
fn a_fast_fail_as_core_exits_stops_verbatim() {
    let names = Names::new("fast-fail-at-exit");
    let mut guardian = Guardian::start(&names, &[], Some("core:fast-fail-at-exit"));
    let core = error_mode::unreported_core(&mut guardian, 1);
    quit(&names);
    let line = guardian.expect("Core exited abnormally");
    error_mode::assert_ended_unreported(&core);
    assert!(line.contains("Crashed(3221226505)"), "{line}");
    assert!(line.contains("then=Exit"), "{line}");
    assert_eq!(guardian.exited(), 0);
    assert_eq!(names.dmps(), Vec::<String>::new());
    traces::assert_core_traces(&names, 1, "fast-fail", false);
}

/// A Verbatim stuck as it starts is replaced by a launch at once, not
/// declined until its start is judged hung: its Core, which never reports
/// its start, is ended with no dump, and the launch's Core runs.
#[test]
fn a_launch_replaces_a_verbatim_stuck_as_it_starts() {
    let names = Names::new("stuck-start");
    let mut old = Guardian::start(&names, &[], Some("core:hang-start"));
    old.expect("Core is starting");
    let mut new = Guardian::start(&names, &[], None);
    old.expect("a starting Core was ended for the launch that replaces it");
    assert_eq!(old.exited(), 0);
    new.core_started();
    quit(&names);
    assert_eq!(new.exited(), 0);
    assert_eq!(names.dumps(), Vec::<String>::new());
}

/// Two launches at once: one guardian is left, with one Core.
#[test]
fn of_two_launches_at_once_one_is_left() {
    let names = Names::new("two");
    let mut one = Guardian::start(&names, &[], None);
    let mut two = Guardian::start(&names, &[], None);
    let process = |pid| ProcessHandle::open(pid, Access::Watch).expect("a launch opens");
    let (one_process, two_process) = (process(one.child.id()), process(two.child.id()));
    // One wait on both launches' exits, as the guardian waits.
    let window = GuardianWindow::create(never_ends).expect("a window to wait with");
    let waited = [
        Waitable::process(&one_process),
        Waitable::process(&two_process),
    ];
    let left = loop {
        match window.wait(&waited, Some(BOUND)).expect("the wait") {
            Woken::Handle(0) => break &mut two,
            Woken::Handle(1) => break &mut one,
            // A message to this thread's window is dispatched and passed
            // over.
            Woken::Message => {
                let _ = window.messages();
            }
            other => panic!("neither launch exited: {other:?}"),
        }
    };
    left.core_started();
    quit(&names);
    assert_eq!(left.exited(), 0);
    assert!(matches!(one_process.exit(), ExitRead::Exited(0)));
    assert!(matches!(two_process.exit(), ExitRead::Exited(0)));
}

/// A connection that never asks is dropped at its 1-second deadline, and
/// one that closes unasked is dropped at once: neither keeps a later
/// launch from replacing Verbatim.
#[test]
fn a_launch_that_never_asks_does_not_hold_the_instance() {
    let names = Names::new("silent");
    let mut old = Guardian::start(&names, &[], None);
    old.core_started();
    let Opened::Connected(closed) = pipe::open(&names.instance_pipe()) else {
        panic!("the instance pipe opens");
    };
    drop(closed);
    old.expect("a launch's request was not read");
    let Opened::Connected(held) = pipe::open(&names.instance_pipe()) else {
        panic!("the instance pipe opens");
    };
    let mut new = Guardian::start(&names, &[], None);
    old.expect("passed its deadline");
    // A client's handle keeps the instance past its holder's end
    // (a limit ADR 0010, "The guardian", accepts), so this one closes before the old
    // guardian exits.
    drop(held);
    old.expect("a launch replaces Verbatim");
    assert_eq!(old.exited(), 0);
    new.core_started();
    quit(&names);
    assert_eq!(new.exited(), 0);
}

/// A launch killed after it was answered `Replacing` leaves the old
/// guardian listening again, with no defect, and its Core restarted, as
/// no launch took over. The old Core is held still until the launch is
/// seen to have exited: one that quit first would let the old guardian exit
/// too, its handover done, which is the other order and right as well.
#[test]
fn a_replacing_launch_that_dies_leaves_verbatim_running() {
    let names = Names::new("launch-dies");
    let mut old = Guardian::start(&names, &[], None);
    let first = old.core_started();
    let core = held::Held::hold(first);
    let new = Guardian::start(&names, &[], None);
    old.expect("a launch replaces Verbatim");
    drop(new);
    old.expect("the launch that was replacing Verbatim exited");
    drop(core);
    let second = old.core_started();
    assert_ne!(first, second);
    assert!(
        !old.log.iter().any(|line| line.contains(" defect ")),
        "a defect was logged:\n{}",
        old.log.join("\n")
    );
    quit(&names);
    assert_eq!(old.exited(), 0);
}

/// A process that is not Verbatim holding the instance pipe is ended, and
/// the launch takes the name: here a guardian copied to another folder,
/// whose image differs, with a Core of its own serving the test's control
/// pipe. Its kill-on-close job ends that Core only as its handles close,
/// a few milliseconds after its own exit, so the launch waits for the
/// processes it started: the old Core has exited before the new one is
/// created, by the kernel's own times, and the new one serves the pipe.
#[test]
fn a_squatter_on_the_instance_pipe_is_ended() {
    let names = Names::new("squatter");
    let copies = names.copies();
    std::fs::create_dir_all(&copies).expect("a folder for the copies");
    let squatter_exe = copies.join("verbatim-guardian.exe");
    std::fs::copy(GUARDIAN, &squatter_exe).expect("the guardian is copied");
    std::fs::copy(core(), copies.join("verbatim-core-rewrite.exe")).expect("Core is copied");
    let mut squatter = Guardian::start_at(&squatter_exe, &names, &[], None);
    let squatters_core =
        ProcessHandle::open(squatter.core_started(), Access::Watch).expect("its Core opens");
    let mut launch = Guardian::start(&names, &[], None);
    launch.expect("a process that is not Verbatim holds the instance pipe");
    launch.expect("the processes the ended holder started have exited");
    assert_eq!(squatter.exited(), ENDED_BY_GUARDIAN);
    let core = ProcessHandle::open(launch.core_started(), Access::Watch).expect("Core opens");
    let (_, old_exited) = times_of(&squatters_core);
    let (created, _) = times_of(&core);
    assert!(
        old_exited <= created,
        "the squatter's Core exited at {old_exited}, after the launch's Core was created at {created}"
    );
    quit(&names);
    assert_eq!(launch.exited(), 0);
    drop(squatter);
}

/// A process's creation and exit times, as the kernel recorded them.
fn times_of(process: &ProcessHandle) -> (u64, u64) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{FILETIME, HANDLE};
    use windows::Win32::System::Threading::GetProcessTimes;
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: a process handle the test holds, opened to query; each out
    // pointer is a local.
    unsafe {
        GetProcessTimes(
            HANDLE(process.handle().as_raw_handle()),
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
    }
    .expect("its times");
    let count =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    (count(created), count(exited))
}
