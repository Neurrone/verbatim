//! The guardian over real processes (ADR 0010, "The guardian"): a real `verbatim-guardian.exe` and the rewrite's real Core,
//! each test on an instance pipe and a control pipe of its own, its Core
//! silent and with no keyboard hook, which a suspended or dumped Core would
//! stall for every key on the desktop, and the screen reader flag left alone. Each waits only for the
//! guardian's and Core's own log lines and process exits, up to a bound.
//! The programs its manifest declares under `runs` must be built first, as
//! `cargo xtask ci` and `check` build them.
//! They run with `cargo nextest run`, whose settings (`.config/nextest.toml`) start
//! half as many at once as `cargo test`; those on the desktop that is shown run
//! alone.

// One test calls Windows directly to end Core's GUI loop from outside.
// Test code may panic, index, cast and compute freely, and reach files and
// processes.
#![allow(
    unsafe_code,
    clippy::arithmetic_side_effects,
    clippy::disallowed_methods,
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

/// Waits given a limit.
#[path = "guardian/bounded.rs"]
mod bounded;
use bounded::{connected, end, started, within};

/// A launch that meets another process on its instance pipe.
#[path = "guardian/launches.rs"]
mod launches;

/// A process held still.
#[path = "guardian/held.rs"]
mod held;

/// A process at Low integrity trying to stop Verbatim.
#[path = "guardian/low.rs"]
mod low;

/// A native crash in an outpost, and a fast fail in the listener.
#[path = "guardian/readers.rs"]
mod readers;

/// A crash of Core's in a recorded run.
#[path = "guardian/recorded.rs"]
mod recorded;

/// The settings file over a run.
#[path = "guardian/settings_file.rs"]
mod settings_file;

/// What the guardian records of its judging.
#[path = "guardian/judged.rs"]
mod judged;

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

/// Many replays at once, on a third of the processors.
#[path = "guardian/at_once.rs"]
mod at_once;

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

/// The folder each test's own is made in, on the build's drive, where the
/// build's programs can be linked into it ([`copies`]).
const TEMP: &str = env!("CARGO_TARGET_TMPDIR");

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
    Path::new(GUARDIAN).with_file_name("verbatim-core.exe")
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
        let folder = TempFolder::new_in(Path::new(TEMP), &format!("guardian-{test}"));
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
        // A copy a test made itself has its logs beside it.
        let parent = if exe.starts_with(names.copies()) {
            exe.parent().expect("the copy's folder")
        } else {
            command.env("VERBATIM_GUARDIAN_TEST_LOGS", &names.logs);
            names.logs.as_path()
        };
        match fault {
            Some(fault) => command.env("VERBATIM_TEST_FAULT", fault),
            None => command.env_remove("VERBATIM_TEST_FAULT"),
        };
        let launched = file_clock();
        let child = started("the guardian", command);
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
        Self::start_at(&copies::guardian(names), names, arguments, fault)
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
    #[track_caller]
    fn exited(&mut self) -> u32 {
        let process =
            ProcessHandle::open(self.child.id(), Access::Watch).expect("the guardian opens");
        held::exits_or("the guardian", &process, || {
            self.log.extend(self.lines.try_iter());
            format!("; the log:\n{}", self.log.join("\n"))
        });
        match process.exit() {
            ExitRead::Exited(code) => code,
            other => panic!("the guardian's exit: {other:?}"),
        }
    }

    /// Waits for the exit of `recorder`, this launch's recording process over
    /// `folder`. A failure's log says how far it was: with no line that it is
    /// ready, it never began to record; with none that the recording is finished,
    /// it had not seen the stop or the guardian's end; with one, it was waiting for
    /// the run's processes to end or sealing the folder, whose last file is
    /// `recorder.jsonl`. One that was killed writes neither line.
    #[track_caller]
    fn recorder_exited(&self, recorder: &ProcessHandle, folder: &Path) {
        held::exits_or("the recording process", recorder, || {
            let account = match folder.join("recorder.jsonl").try_exists() {
                Ok(true) => "is there".to_owned(),
                Ok(false) => "is not there".to_owned(),
                Err(error) => format!("could not be looked for ({error})"),
            };
            format!(
                "; its recorder.jsonl {account}; the log:\n{}",
                self.log_now()
            )
        });
    }

    /// The launch's log as its file is now, for a failure to say: what the
    /// recording process writes after the guardian's exit is only there.
    fn log_now(&self) -> String {
        std::fs::read_to_string(self.logs.join(VERBATIM_LOG))
            .unwrap_or_else(|error| format!("it could not be read: {error}"))
    }
}

impl Guardian {
    /// Ends Verbatim at once, its dumps taken, for a test that is about
    /// what they hold: a quit plays the exit sound, over a second, and has
    /// tests of its own ([`a_quit_ends_core_and_its_gui_after_the_exit_sound`]). In a build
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
        end(&mut self.child);
    }
}

/// The end of the session, which no test's window is told.
fn never_ends() -> ! {
    panic!("a test's window was told the session ends")
}

/// A Verbatim of `names` that is ready, and a connection to it: its listener and its
/// spare outposts run, so that each reader's ring has begun, where one only launched may
/// have an empty one.
fn ready(names: &Names) -> (Guardian, Client) {
    let mut guardian = Guardian::start(names, &[], None);
    guardian.core_started();
    guardian.expect_once("Core is ready");
    (guardian, connected(&names.control))
}

/// The message `id` in Verbatim's embedded English.
fn message(id: &str) -> String {
    verbatim_i18n::message(id).unwrap_or_else(|| panic!("no message {id}"))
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
    let mut client = connected(&names.control);
    client.send(Request::Quit).expect("the quit is sent");
}

/// What a speech subscriber on `names`' control pipe reads from its
/// subscription on, each frame as it comes, a sound as `sound: ` and the
/// indication's id and any other frame as its debug form, those `keep`
/// takes; the channel closes as Core's pipe does. The first subscriber is
/// given what was played before it.
fn subscribe(names: &Names, keep: fn(&str) -> bool) -> Receiver<String> {
    let mut client = connected(&names.control);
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

/// The highest base priority a thread of a normal process has without the
/// Multimedia Class Scheduler Service, `THREAD_PRIORITY_TIME_CRITICAL`'s.
const HIGHEST_ORDINARY: i32 = 15;

/// Core plays the start sound before anything else. Its quit from the control
/// plane plays the exit sound last and ends Core within the guardian's exiting
/// limit, its GUI ended by its exit, and the guardian, cleanly: a GUI that did
/// not end would leave Core's exit at its deadline's warning. The guardian,
/// judging Core's turns, takes the exit's waits for no hang. Its Core, as every
/// test's, installs no keyboard hook. No shell is on the test's desktop, so its
/// tray icon is refused, which is logged with its error and ends nothing.
///
/// Its audio thread is scheduled ahead of ordinary work with the silent device of the
/// tests too, whose time is real: at normal priority on a busy machine it waited for its
/// turn so long that the exit sound's end came after the quit's bound.
#[test]
fn a_quit_ends_core_and_its_gui_after_the_exit_sound() {
    on_own_desktop!();
    let names = Names::new("quit");
    let mut guardian = Guardian::start(&names, &[], None);
    let core = guardian.core_started();
    // The thread itself takes its priority, before it opens a device for the
    // start sound; Core does not wait for either, so the line may come before the
    // guardian says that Core started.
    guardian.expect_once("the audio device opened");
    let priority = held::base_priority(core, "verbatim-audio");
    assert!(priority > HIGHEST_ORDINARY, "{priority}");
    guardian.expect_once("installs no keyboard hook");
    // The first frame of any kind, so nothing said or played comes before
    // the start sound.
    let heard = frames(&names);
    assert_eq!(next_sound(&heard), "sound: start");
    let ready = guardian.expect_once("Verbatim's frame and menu are up");
    assert!(ready.contains("tray_icon=false"), "{ready}");
    let refused = guardian.expect_once("the shell refused the tray icon");
    let error = refused.contains(" error=") && !refused.contains(" error=0 ");
    assert!(error, "{refused}");
    let sounds = sounds_of(heard);
    quit(&names);
    assert_eq!(sounds_to_the_end(&sounds), ["sound: exit"]);
    guardian.expect("Core exited");
    assert_eq!(guardian.exited(), 0);
    let log = guardian.whole_log();
    assert!(
        log.iter().all(|line| !line.contains("the GUI did not end")),
        "{log:#?}"
    );
    assert_eq!(names.dumps(), Vec::<String>::new());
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
    let ready = guardian.expect_once("Verbatim's frame and menu are up");
    assert!(ready.contains("tray_icon=true"), "{ready}");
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

/// Asks Core on `names`' control pipe to raise `fault`, which has no reply:
/// the connection's end as Core ends answers it.
fn inject(names: &Names, fault: InjectedFault) {
    let mut client = connected(&names.control);
    client
        .send(Request::InjectFault { fault })
        .expect("the fault is sent");
}

/// Raises `fault` in `core`, the one running, which ends as `exit` says, unseen
/// by Windows Error Reporting, for the guardian to do `then`.
fn end_by(
    fault: InjectedFault,
    core: &ProcessHandle,
    (guardian, names): (&mut Guardian, &Names),
    [exit, then]: [&str; 2],
) {
    inject(names, fault);
    let line = guardian.expect("Core exited abnormally");
    error_mode::assert_ended_unreported(core);
    assert!(line.contains(exit), "{line}");
    assert!(line.contains(then), "{line}");
}

/// A Core that fails fast is restarted from its exit code: a fast fail runs no
/// handler, so there is no snapshot and no minidump, its trace alone dumped.
/// One ended from outside, as from Task Manager, is counted and restarted in a
/// new process, which plays the start sound again, first.
#[test]
fn a_core_that_fails_fast_or_is_ended_from_outside_is_restarted() {
    on_own_desktop!();
    let names = Names::new("fast-fail-killed");
    let mut guardian = Guardian::start(&names, &[], None);
    let core = error_mode::unreported_core(&mut guardian, 1);
    let ends = ["Crashed(3221226505)", "then=Restart"];
    end_by(
        InjectedFault::FastFail,
        &core,
        (&mut guardian, &names),
        ends,
    );
    let second = guardian.core_started();
    ProcessHandle::open(second, Access::WatchAndEnd)
        .expect("Core opens")
        .terminate(1)
        .expect("Core ends");
    let line = guardian.expect("Core exited abnormally");
    assert!(line.contains("Unknown(1)"), "{line}");
    let third = guardian.core_started();
    assert_ne!(second, third);
    let sounds = sounds(&names);
    assert_eq!(next_sound(&sounds), "sound: start");
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    assert_eq!(names.dmps(), Vec::<String>::new());
    traces::assert_core_traces(&names, &["0-fast-fail", "1-unknown-end"], false);
}

/// A panic on Core's thread unwinds to Core's end, and one on another thread of
/// Core's asks Core's thread to end: each ends with `Panicked`, snapshotted and
/// dumped from outside, the first with the request that panicked, and Core is
/// restarted.
#[test]
fn a_panic_on_cores_thread_or_another_is_restarted_and_dumped() {
    on_own_desktop!();
    let names = Names::new("panics");
    let mut guardian = Guardian::start(&names, &[], None);
    for (cores, fault) in [
        (1, InjectedFault::PanicCore),
        (2, InjectedFault::PanicThread),
    ] {
        let core = error_mode::unreported_core(&mut guardian, cores);
        let ends = ["Ended(Panicked)", "then=Restart"];
        end_by(fault, &core, (&mut guardian, &names), ends);
    }
    guardian.core_started();
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    assert_eq!(names.dmps().len(), 2, "{:?}", names.dumps());
    let folders = traces::assert_core_traces(&names, &["0-crash", "1-crash"], true);
    traces::assert_the_panicking_request(&names, &folders[0]);
    let ends = ["a panic caught by Core's thread", "Stopped(Panicked)"];
    traces::assert_core_ends(&folders[0], &ends);
    traces::assert_core_ends(&folders[1], &["Stopped(ThreadLost)"]);
}

/// A native exception ends Core with its own code, after the snapshot, and it is
/// restarted, the third time without extensions; the breaker's third such end
/// ends the guardian. The newest dumps are kept, each with its minidump.
#[test]
fn a_crash_is_restarted_and_dumped_and_the_third_ends_verbatim() {
    on_own_desktop!();
    let names = Names::new("crash");
    let mut guardian = Guardian::start(&names, &[], None);
    let ended = "Crashed(3221225477)";
    for cores in 1..=2 {
        let core = error_mode::unreported_core(&mut guardian, cores);
        let ends = [ended, "then=Restart"];
        end_by(InjectedFault::Crash, &core, (&mut guardian, &names), ends);
    }
    guardian.expect("extensions=Off");
    let core = error_mode::unreported_core(&mut guardian, 3);
    // Core's own line, in no fixed order with the guardian's.
    guardian.expect_once("started without extensions");
    let ends = [ended, "then=Exit"];
    end_by(InjectedFault::Crash, &core, (&mut guardian, &names), ends);
    guardian.expect("Verbatim stops");
    assert_eq!(guardian.exited(), 0);
    assert_eq!(names.dmps().len(), KEPT, "{:?}", names.dumps());
    traces::assert_core_traces(&names, &["1-crash", "2-crash"], true);
}

/// A Core stuck in the turn that takes the fault is judged after four
/// reads, a Core activity limit apart, snapshotted, ended with the
/// guardian's code and restarted. One hang, since judging each takes those
/// reads: that the breaker counts an end by the guardian as it does any
/// other is `logic`'s `an_exit_is_judged_by_what_was_asked_and_its_code`,
/// and that its third ends Verbatim, the crash's test.
#[test]
fn a_hung_core_is_judged_ended_and_dumped() {
    on_own_desktop!();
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
    traces::assert_core_traces(&names, &["0-hang"], true);
    let dumps = names.dmps();
    let [dump] = dumps.as_slice() else {
        panic!("one minidump: {dumps:?}");
    };
    assert!(dump.ends_with("-hang.dmp"), "{dump}");
}

/// What the ended process `child` wrote to the standard error it was given.
fn given_to(child: &mut Child) -> String {
    let mut error = child.stderr.take().expect("its standard error");
    let read = move || {
        let mut given = String::new();
        error.read_to_string(&mut given).map(|_| given)
    };
    // Its end comes once every process that has it has ended.
    within("the end of its standard error", read).expect("it is read")
}

/// A Core that crashes after it told its guardian it is exiting ended as
/// asked: it is dumped, and Verbatim stops rather than restarting.
#[test]
fn a_crash_as_core_exits_stops_verbatim() {
    on_own_desktop!();
    let names = Names::new("crash-at-exit");
    let mut guardian = Guardian::start(&names, &[], Some("core:crash-at-exit"));
    guardian.core_started();
    quit(&names);
    let line = guardian.expect("Core exited abnormally");
    assert!(line.contains("then=Exit"), "{line}");
    assert_eq!(guardian.exited(), 0);
    assert_eq!(names.dmps().len(), 1, "{:?}", names.dumps());
    traces::assert_core_traces(&names, &["0-crash"], true);
}

/// A Core that fails fast after it told its guardian it is exiting ended
/// as asked, whichever of its exit and `exiting` woke the guardian first:
/// Verbatim stops rather than restarting, and a fast fail leaves no
/// minidump, its trace alone dumped, and nothing of Windows Error
/// Reporting's.
#[test]
fn a_fast_fail_as_core_exits_stops_verbatim() {
    on_own_desktop!();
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
    traces::assert_core_traces(&names, &["0-fast-fail"], false);
}
