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
use verbatim_process::guardian::pipe::instance_name;
use verbatim_recording::dump::KEPT;
use verbatim_test_temp::TempFolder;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;

/// A test run again on a desktop of its own; first, for its macro.
#[macro_use]
#[path = "guardian/desktop.rs"]
mod desktop;

/// The launch's logs, and the ends that write them.
#[path = "guardian/logs.rs"]
mod logs;

/// Verbatim copied to a test's own folder.
#[path = "guardian/copies.rs"]
mod copies;

/// A launch that meets another process on its instance pipe.
#[path = "guardian/launches.rs"]
mod launches;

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

/// That each line of a real run is missed once it is gone.
#[path = "guardian/removed.rs"]
mod removed;

/// Recordings of a run that begin in the middle of it.
#[path = "guardian/mid_run.rs"]
mod mid_run;

/// Recordings that start and stop while Verbatim runs.
#[path = "guardian/asked.rs"]
mod asked;

/// Whether a recorded run is kept as its scenario's recording.
#[path = "guardian/kept.rs"]
mod kept;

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

/// The bound of a wait that begins now: [`BOUND`], or what is left of it
/// before the deadline of a test run on a desktop of its own
/// ([`desktop::deadline`]), so that its waits add up to less than the limit
/// of the whole test.
fn bound() -> Duration {
    let left =
        desktop::deadline().map(|deadline| deadline.saturating_duration_since(Instant::now()));
    left.map_or(BOUND, |left| left.min(BOUND))
}

/// The guardian's executable, which cargo builds for this test.
const GUARDIAN: &str = env!("CARGO_BIN_EXE_verbatim-guardian");

/// The folder beside the guardian that holds each test's logs, which
/// `.github/workflows/ci.yml` keeps of a failed run.
const TEST_LOGS: &str = "guardian-test-logs";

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
    /// Where the build's guardian makes `logs` for the test's launches, which
    /// keeps the newest ten of them, and those of the test's earlier runs. It is
    /// not in `folder`: a killed guardian's children may still have their logs
    /// open as that is removed.
    logs: PathBuf,
    /// The size of each traced process's ring, in bytes, or Core's and then,
    /// after a comma, each reader's.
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
            logs: Path::new(GUARDIAN).with_file_name(TEST_LOGS).join(test),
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
        // A copy's logs are beside it, in the test's own folder.
        let parent = if exe == Path::new(GUARDIAN) {
            command.env("VERBATIM_GUARDIAN_TEST_LOGS", &names.logs);
            names.logs.as_path()
        } else {
            exe.parent().expect("the copy's folder")
        };
        match fault {
            Some(fault) => command.env("VERBATIM_TEST_FAULT", fault),
            None => command.env_remove("VERBATIM_TEST_FAULT"),
        };
        let launched = file_clock();
        let child = command.spawn().expect("the guardian starts");
        let logs = parent.join("logs").join(child.id().to_string());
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
        let until = Instant::now() + bound();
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
        let until = Instant::now() + bound();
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
        self.expect_count("Verbatim's frame and menu are up", cores);
    }

    /// Waits until `count` lines holding `needle` have been read, those read
    /// before among them.
    fn expect_count(&mut self, needle: &str, count: usize) {
        while self.log.iter().filter(|line| line.contains(needle)).count() < count {
            self.expect(needle);
        }
    }

    /// Waits for the guardian's exit, giving its code.
    fn exited(&mut self) -> u32 {
        let process =
            ProcessHandle::open(self.child.id(), Access::Watch).expect("the guardian opens");
        if !process.wait_exit(bound()).expect("the wait") {
            self.log.extend(self.lines.try_iter());
            panic!(
                "the guardian did not exit within the bound; {}; its threads: {:?}; the log:\n{}",
                held::ending(self.child.id()),
                held::thread_names(self.child.id()),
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
    /// tests of its own ([`a_quit_ends_core_and_its_gui`]). In a build
    /// instrumented for coverage it quits, since no job kills its processes
    /// there and each writes its counts only as it exits
    /// (`books/dev/src/how-to/coverage.md`).
    fn end(mut self, names: &Names) {
        if cfg!(coverage) {
            quit(names);
            assert_eq!(self.exited(), 0);
        }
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
        .recv_timeout(bound())
        .expect("a sound within the bound")
}

/// Every sound played until Core's pipe closes, which must be within the
/// bound.
fn sounds_to_the_end(sounds: &Receiver<String>) -> Vec<String> {
    let until = Instant::now() + bound();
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
    first_window(title, |_, owner| owner == pid)
}

/// The first top-level window titled `title` that `is` takes, by itself and its
/// process, if one is open. It looks through a list Windows makes at once: a
/// search from one window to the next ends where that window has closed.
fn first_window(
    title: &str,
    mut is: impl FnMut(windows::Win32::Foundation::HWND, u32) -> bool,
) -> Option<windows::Win32::Foundation::HWND> {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, GetWindowThreadProcessId,
    };
    unsafe extern "system" fn listed(window: HWND, list: LPARAM) -> windows::core::BOOL {
        // SAFETY: the list `EnumWindows` was given below, which nothing else
        // reaches until it returns.
        let list = unsafe {
            &mut *std::ptr::with_exposed_provenance_mut::<Vec<HWND>>(list.0.cast_unsigned())
        };
        list.push(window);
        true.into()
    }
    let mut windows: Vec<HWND> = Vec::new();
    let list = LPARAM((&raw mut windows).expose_provenance().cast_signed());
    // SAFETY: `listed` takes the list, which outlives the call.
    unsafe { EnumWindows(Some(listed), list) }.expect("the top-level windows");
    windows.into_iter().find(|&window| {
        let mut text = [0u16; 256];
        // SAFETY: a window that may have closed, which reads as no text.
        let length = unsafe { GetWindowTextW(window, &mut text) };
        let length = usize::try_from(length).expect("a length");
        let mut owner = 0;
        // SAFETY: as above, and `owner` is a local.
        unsafe { GetWindowThreadProcessId(window, Some(&raw mut owner)) };
        String::from_utf16_lossy(&text[..length]) == title && is(window, owner)
    })
}

/// A window is found though one of its title, looked at before it, closes
/// during the search, as the hidden frames of other tests' Cores do.
#[test]
fn a_window_is_found_though_one_before_it_closes_during_the_search() {
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_OVERLAPPED,
    };
    use windows::core::{HSTRING, w};
    let title = format!("verbatim-find-window-{}", std::process::id());
    let window = || {
        // SAFETY: a system class, a title that outlives the call, and no
        // parent, menu or module. The window is hidden, and this thread
        // destroys it.
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                &HSTRING::from(title.as_str()),
                WS_OVERLAPPED,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        }
        .expect("a window")
    };
    let destroy = |window| {
        // SAFETY: a window this thread made.
        unsafe { DestroyWindow(window) }.expect("it closes");
    };
    // Whichever of the two the search reaches first closes there.
    let windows = [window(), window()];
    let mut closed = None;
    let found = first_window(&title, |window, _| {
        if closed.is_some() {
            return true;
        }
        destroy(window);
        closed = Some(window);
        false
    });
    let left = windows.into_iter().find(|window| Some(*window) != closed);
    destroy(left.expect("one of the two is left"));
    assert_eq!(found, left);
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
    let ends = ["a panic caught by Core's thread", "Stopped(Panicked)"];
    traces::assert_core_ends(&folders, &ends);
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
    let folders = traces::assert_newest_core_traces(&names, "crash", true);
    traces::assert_core_ends(&folders, &["Stopped(ThreadLost)"]);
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
    guardian.end(&names);
    traces::assert_core_traces(&names, 1, "hang", true);
    let dumps = names.dmps();
    let [dump] = dumps.as_slice() else {
        panic!("one minidump: {dumps:?}");
    };
    assert!(dump.ends_with("-hang.dmp"), "{dump}");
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
