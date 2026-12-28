//! The launch's logs: its folder, the launches that make none, the filter,
//! and the lines the guardian's ends write
//! (ADR 0011, "Logging and latency").

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use verbatim_log::VERBATIM_LOG;
use verbatim_process::ExitRead;
use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::Kind;
use verbatim_recording::load::{FramesLog, load_recorded};

use super::copies::{copied_alone, copied_without_readers, synthesizer_host};
use super::held::{self, Held};
use super::recorded::recording;
use super::{
    GUARDIAN, Guardian, Names, bound, core, end, find_window, given_to, judged, pid_of, quit,
    started, window_of,
};

/// The launch's folder holds the guardian's and Core's lines in one file,
/// which others may read and copy while Verbatim runs but none may delete,
/// and beside it each child's; a quit leaves every process that ended
/// deliberately a closing line.
#[test]
fn a_launch_s_folder_holds_every_log() {
    on_own_desktop!();
    let names = Names::new("logs");
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    // A start held for seconds says whether Windows held it, loading the
    // guardian, or the launch did.
    let starting = guardian.expect_once("Verbatim's guardian starting");
    let took = [" loaded=Some(", " logging=Some("].map(|field| starting.find(field));
    assert!(took[0].is_some() && took[0] < took[1], "{starting}");
    // Its listener is launched, so Core's quit waits for the listener's exit.
    guardian.expect_once("Core is ready");
    let log = guardian.logs.join(VERBATIM_LOG);
    let copy = names.copies();
    std::fs::create_dir_all(&copy).expect("a folder for the copy");
    std::fs::copy(&log, copy.join(VERBATIM_LOG)).expect("the log is copied while it is written");
    assert!(std::fs::remove_file(&log).is_err(), "the log is deleted");
    // Opened before the quit: another test's launch may remove an ended
    // launch's folder, past the ten it keeps.
    let mut reading =
        std::fs::File::open(guardian.logs.join("listener.log")).expect("the listener's log");
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    let whole = guardian.whole_log().join("\n");
    for process in ["guardian", "core-1"] {
        let closing = format!(" {process} info general [-] the log ends dropped=0");
        assert!(whole.contains(&closing), "{process}: {whole}");
    }
    let mut listener = String::new();
    reading.read_to_string(&mut listener).expect("it is read");
    assert!(
        listener.contains("the log ends dropped=0"),
        "the listener's: {listener}"
    );
    for ended in ["core-1", "listener"] {
        let line = format!("{} process={ended}", verbatim_log::ENDED);
        assert!(whole.contains(&line), "{ended}: {whole}");
    }
}

/// A launch refused before its folder is made says why on the standard
/// error it was given, and makes no folder.
#[test]
fn a_refused_launch_says_why_on_its_own_standard_error() {
    let mut command = Command::new(GUARDIAN);
    command
        .args(["--record", "loud", "--record-folder", r"C:\verbatim-none"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = started("the guardian", command);
    let process = ProcessHandle::open(child.id(), Access::Watch).expect("it opens");
    let logs = Path::new(GUARDIAN)
        .with_file_name("logs")
        .join(child.id().to_string());
    let _ = std::fs::remove_dir_all(&logs);
    let given = given_to(&mut child);
    held::exits("the launch", &process);
    assert!(!child.wait().expect("its exit").success());
    assert!(given.contains("Verbatim cannot start"), "{given}");
    assert!(!logs.exists(), "{}", logs.display());
}

/// A launch that shows a message box, ended at the test's end whatever the
/// box does. Its process is opened as it starts, before a test may refuse
/// it to others.
struct Boxed(Child, ProcessHandle);

impl Boxed {
    /// Launches the guardian on `instance`.
    fn launch(instance: &str) -> Self {
        Self::started(Command::new(GUARDIAN), instance)
    }

    /// [`Self::launch`], its logs' folder made in `parent`.
    fn launch_logging(parent: &Path, instance: &str) -> Self {
        let mut command = Command::new(GUARDIAN);
        command.env("VERBATIM_GUARDIAN_TEST_LOGS", parent);
        Self::started(command, instance)
    }

    /// `command`, a guardian's, started on `instance`.
    fn started(mut command: Command, instance: &str) -> Self {
        command
            .env("VERBATIM_GUARDIAN_LEAVE_FLAG", "1")
            .env("VERBATIM_GUARDIAN_TEST_INSTANCE", instance)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let child = started("the guardian", command);
        let process = ProcessHandle::open(child.id(), Access::Watch).expect("it opens");
        Self(child, process)
    }

    /// Waits for its box, closes it as its user would, and waits for its
    /// exit: the box's text and what it wrote to its standard error.
    fn told(&mut self) -> (String, String) {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            GetDlgItem, PostMessageW, SMTO_NORMAL, SendMessageTimeoutW, WM_CLOSE, WM_GETTEXT,
        };
        /// The id a message box gives its text.
        const TEXT: i32 = 0xFFFF;
        let process = &self.1;
        let until = Instant::now() + bound();
        let (shown, label) = loop {
            // SAFETY: a window just found.
            let label = find_window(self.0.id(), "Error")
                .and_then(|shown| Some((shown, unsafe { GetDlgItem(Some(shown), TEXT) }.ok()?)));
            if let Some(found) = label {
                break found;
            }
            let exited = process.wait_exit(Duration::from_millis(5));
            assert!(!exited.expect("the wait"), "it exited and showed no box");
            assert!(Instant::now() < until, "no box within the bound");
        };
        let mut text = [0u16; 2048];
        let room = WPARAM(text.len());
        let into = LPARAM(text.as_mut_ptr().expose_provenance().cast_signed());
        let mut length = 0;
        let limit = u32::try_from(bound().as_millis()).expect("the bound in milliseconds");
        // SAFETY: the text's window, a buffer of the size given and a local.
        let answered = unsafe {
            SendMessageTimeoutW(
                label,
                WM_GETTEXT,
                room,
                into,
                SMTO_NORMAL,
                limit,
                Some(&raw mut length),
            )
        };
        assert_ne!(answered.0, 0, "its box gave no text within the bound");
        let text = String::from_utf16_lossy(&text[..length]);
        // SAFETY: a message with no pointer to the box.
        unsafe { PostMessageW(Some(shown), WM_CLOSE, WPARAM(0), LPARAM(0)) }.expect("it is closed");
        held::exits("the launch", process);
        (text, given_to(&mut self.0))
    }
}

impl Drop for Boxed {
    fn drop(&mut self) {
        end(&mut self.0);
    }
}

/// A launch the running Verbatim cannot check is declined: it shows so in
/// its message box, writes the same to the standard error and exits with a
/// failure, and the running Verbatim goes on. Here the launch's process lets
/// no other open it, which it is told while the running guardian is held
/// still, so before that guardian reads its request. The running guardian's
/// recording says that it declined the launch, and why.
#[test]
fn a_launch_the_running_verbatim_declines_shows_why() {
    on_own_desktop!();
    let names = Names::new("declined");
    give_up_debugging();
    let (mut old, recorder, folder) = recording(&names, None);
    let core = old.core_started();
    let guardian = Held::hold(old.child.id());
    let mut launch = Boxed::launch(&names.instance);
    let_no_one_open(&launch.0);
    drop(guardian);
    let (shown, given) = launch.told();
    let (plain, detail) = shown.split_once('\n').expect("two lines");
    assert_eq!(
        plain,
        "Couldn't replace the running Verbatim, which is still running. Abandoning start."
    );
    assert_eq!(given.trim_end(), format!("{plain} {detail}"));
    assert!(matches!(launch.1.exit(), ExitRead::Exited(1)));
    old.expect("the replacing launch could not be checked; declined");
    let lines = judged::quits(&names, &mut old, (&recorder, &folder));
    let declined = r#"launch {"answered":{"declined":"it cannot be opened: "#;
    assert!(lines[0].starts_with(declined), "{lines:#?}");
    let leaves = r#"leaves "core_ended""#;
    assert_eq!(lines[1..], [&judged::quit_line(1), leaves, "stopped"]);
    let starts = old.whole_log().iter();
    let starts: Vec<u32> = (starts.filter(|line| line.contains("Core started")))
        .map(|line| pid_of(line))
        .collect();
    assert_eq!(starts, [core], "the running Core was replaced");
}

/// Turns off this process's right to open any process, which it and the
/// guardians it starts may have from an elevated shell.
fn give_up_debugging() {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_DEBUG_NAME,
        TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut off = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES::default()],
    };
    let mut token = HANDLE::default();
    // SAFETY: a local for the privilege's id.
    unsafe { LookupPrivilegeValueW(None, SE_DEBUG_NAME, &raw mut off.Privileges[0].Luid) }
        .expect("the privilege is known");
    // SAFETY: this process's pseudo handle.
    let this = unsafe { GetCurrentProcess() };
    // SAFETY: a local for the token, closed below.
    unsafe { OpenProcessToken(this, TOKEN_ADJUST_PRIVILEGES, &raw mut token) }
        .expect("its token opens");
    // SAFETY: the token opened to adjust, and one privilege with no
    // attributes, which turns it off; a token without it is left alone.
    unsafe { AdjustTokenPrivileges(token, false, Some(&raw const off), 0, None, None) }
        .expect("it is turned off");
    // SAFETY: the token opened above, closed once.
    unsafe { CloseHandle(token) }.expect("it closes");
}

/// Gives `child`'s process an access list that lets no one open it.
fn let_no_one_open(child: &Child) {
    use std::os::windows::io::AsRawHandle as _;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Security::Authorization::{SE_KERNEL_OBJECT, SetSecurityInfo};
    use windows::Win32::Security::{ACL, ACL_REVISION, DACL_SECURITY_INFORMATION, InitializeAcl};
    let mut none = ACL::default();
    let size = u32::try_from(size_of::<ACL>()).expect("a small struct");
    // SAFETY: a list of the size given, with no entries.
    unsafe { InitializeAcl(&raw mut none, size, ACL_REVISION) }.expect("an empty list");
    // SAFETY: the handle the launch gave, which has every right to its
    // process, and the list made above.
    unsafe {
        SetSecurityInfo(
            HANDLE(child.as_raw_handle()),
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&raw const none),
            None,
        )
    }
    .ok()
    .expect("it is set");
    let refused = ProcessHandle::open(child.id(), Access::Watch);
    assert!(refused.is_err(), "its process still opens");
}

/// A launch another Verbatim's instance pipe refuses, as one at a higher
/// integrity level does, here by a pipe that no client may write to, shows
/// why in its message box and writes the same to the standard error.
#[test]
fn a_launch_refused_by_the_running_verbatim_shows_why() {
    use windows::Win32::Storage::FileSystem::PIPE_ACCESS_OUTBOUND;
    use windows::Win32::System::Pipes::{CreateNamedPipeW, PIPE_TYPE_MESSAGE};
    let names = Names::new("refused");
    let name = windows::core::HSTRING::from(names.instance_pipe());
    // SAFETY: a name that outlives the call, and no security attributes.
    let pipe = unsafe {
        CreateNamedPipeW(
            &name,
            PIPE_ACCESS_OUTBOUND,
            PIPE_TYPE_MESSAGE,
            // With one, Windows answers the launch's create that every
            // instance is busy, not that the name is held.
            2,
            16,
            16,
            0,
            None,
        )
    };
    assert!(!pipe.is_invalid(), "{}", std::io::Error::last_os_error());
    let (shown, given) = Boxed::launch(&names.instance).told();
    // SAFETY: the pipe made above, closed once.
    unsafe { windows::Win32::Foundation::CloseHandle(pipe) }.expect("it closes");
    let (plain, detail) = shown.split_once('\n').expect("two lines");
    assert!(
        plain.starts_with("Couldn't replace the running Verbatim"),
        "{shown}"
    );
    assert!(detail.contains("(os error 5)"), "{shown}");
    assert_eq!(given.trim_end(), format!("{plain} {detail}"));
}

/// A launch that does not become the guardian says why in its message box
/// and on the standard error it was given, and neither makes a folder nor
/// removes an older launch's: here one whose instance pipe's name is no name.
/// It is no copy: Explorer opens the program of a window on the desktop that is
/// shown, for some milliseconds past the program's exit too, and a copy could
/// then not be removed.
#[test]
fn a_launch_that_fails_prunes_no_older_launch() {
    let names = Names::new("failed-launch");
    let logs = names.folder.join("logs");
    let older: Vec<PathBuf> = (0..12).map(|n| logs.join(format!("older-{n}"))).collect();
    for folder in &older {
        std::fs::create_dir_all(folder).expect("an older launch's folder");
    }
    let mut launch = Boxed::launch_logging(&names.folder, &"x".repeat(300));
    let (shown, given) = launch.told();
    assert!(!launch.0.wait().expect("its exit").success());
    for told in [shown, given] {
        assert!(
            told.starts_with("Couldn't start Verbatim.") && told.contains("could not be created"),
            "{told}"
        );
    }
    let left = std::fs::read_dir(&logs).expect("the logs' folder").count();
    assert_eq!(left, older.len());
}

/// A panic of the guardian's is written in the form the end-to-end harness's
/// defect check matches, which the runtime's own line, with the thread's id
/// after its name, is not.
#[test]
fn a_panic_of_the_guardian_is_a_line_the_harness_judges() {
    on_own_desktop!();
    let names = Names::new("panic");
    let mut guardian = Guardian::start(&names, &[], Some("guardian:panic"));
    assert_ne!(guardian.exited(), 0);
    let log = guardian.whole_log().join("\n");
    assert!(log.contains("thread 'main' panicked at "), "{log}");
}

/// The end of the Windows session, told to the guardian's window as Windows
/// tells it, ends the guardian with its last lines and its closing line. It is
/// a copy with no recording process beside it, so its recording stays as it
/// wrote it: what its copier copied, since nobody saves its rest as the session
/// ends, and it says so. It holds that the session may end and no reason for
/// leaving, by which such an end is known.
///
/// Left out of a coverage build, whose jobs do not kill on close: nothing
/// would end Core after the guardian's own exit
/// (`books/dev/src/how-to/coverage.md`).
#[test]
#[cfg_attr(
    coverage,
    ignore = "a coverage build's job does not end Core at the guardian's exit"
)]
fn the_end_of_the_session_writes_the_guardian_s_last_lines() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        ENDSESSION_LOGOFF, SendMessageW, WM_ENDSESSION, WM_QUERYENDSESSION,
    };
    on_own_desktop!();
    let names = Names::new("session-end");
    let exe = copied_without_readers(&names);
    let recording = names.copies().join("recording");
    let folder = recording.to_str().expect("a path of text");
    let mut guardian = Guardian::start_at(
        &exe,
        &names,
        &["--record", "detailed", "--record-folder", folder],
        None,
    );
    let core = ProcessHandle::open(guardian.core_started(), Access::Watch).expect("Core opens");
    let host = synthesizer_host(&mut guardian, &core);
    let window = window_of(guardian.child.id(), "Verbatim guardian");
    let logging_off = LPARAM(isize::try_from(ENDSESSION_LOGOFF).expect("it fits"));
    // SAFETY: messages with no pointers, sent to the guardian's window.
    let may_end = unsafe { SendMessageW(window, WM_QUERYENDSESSION, None, Some(logging_off)) };
    assert_eq!(may_end.0, 1);
    let told = Instant::now();
    // SAFETY: as above; it returns as the guardian ends.
    unsafe { SendMessageW(window, WM_ENDSESSION, Some(WPARAM(1)), Some(logging_off)) };
    assert_eq!(guardian.exited(), 0);
    let took = told.elapsed();
    assert!(took < Duration::from_secs(5), "{took:?}");
    // The guardian's job ends Core and its host after the guardian's own
    // exit, and their copies cannot be removed while they run.
    held::exits("Core", &core);
    held::exits("the synthesizer's host", &host);
    let log = guardian.whole_log();
    // Core may write on until the guardian's job ends it.
    let guardians = |line: &&String| line.contains(" guardian ");
    let last = log.iter().rfind(guardians).expect("a line");
    assert!(
        last.ends_with(" guardian info general [-] the log ends dropped=0"),
        "{log:#?}"
    );
    assert!(
        log.iter()
            .any(|line| line.contains("the session is ending")),
        "{log:#?}"
    );
    let logs = recording.join(verbatim_recording::copying::LOGS);
    let (recorded, _) = load_recorded(&logs, LogId::Guardian).expect("its recording loads");
    let FramesLog::Loaded { log, short } = recorded else {
        panic!("its log: {recorded:?}");
    };
    // Every other way out says why it leaves, before that line.
    let judged = judged::of(&log);
    let left = judged.iter().any(|line| line.starts_with("leaves"));
    assert!(!left, "{judged:#?}");
    // The process may stay long enough for its copier to copy its last line.
    let last = log.lines.last().expect("a line");
    let quit = matches!(last.line.kind, Kind::Stopped(_));
    assert_eq!(short.is_none(), quit, "{short:?}: {last:?}");
}

/// A guardian that cannot make its launch's folder, here as a file has the
/// name of the folder it goes in, warns on the standard error it was given
/// and writes its whole log there. It is a copy with no Core beside it, so
/// it ends once it fails to start one, which its recording says, with why.
#[test]
fn a_launch_with_no_folder_logs_to_its_own_standard_error() {
    on_own_desktop!();
    let names = Names::new("unmade");
    let copies = names.copies();
    let exe = copied_alone(&names);
    std::fs::write(copies.join("logs"), "a file").expect("a file named logs");
    let recording = copies.join("recording");
    let output = Command::new(&exe)
        .args(["--record", "detailed", "--record-folder"])
        .arg(&recording)
        .env("VERBATIM_GUARDIAN_LEAVE_FLAG", "1")
        .env("VERBATIM_GUARDIAN_TEST_INSTANCE", &names.instance)
        .env("RUST_LOG", "info")
        .stdin(Stdio::null())
        .output()
        .expect("the guardian runs");
    let given = String::from_utf8_lossy(&output.stderr);
    for wanted in [
        "the launch's log folder could not be made",
        "the log ends dropped=0",
    ] {
        assert!(given.contains(wanted), "{wanted}: {given}");
    }
    let logs = recording.join(verbatim_recording::copying::LOGS);
    let (recorded, _) = load_recorded(&logs, LogId::Guardian)
        .unwrap_or_else(|error| panic!("its recording: {error}: {given}"));
    let FramesLog::Loaded { log, .. } = recorded else {
        panic!("its log: {recorded:?}: {given}");
    };
    let judged = judged::of(&log);
    let [leaves, stopped] = judged.as_slice() else {
        panic!("why it leaves alone: {judged:#?}: {given}");
    };
    let why = r#"leaves {"core_not_started":""#;
    assert!(
        leaves.starts_with(why) && leaves.contains("0x80070002"),
        "{leaves}"
    );
    assert_eq!(stopped, "stopped");
}

/// A malformed `RUST_LOG` is passed over and warned of once, in the
/// guardian's log as in Core's.
#[test]
fn a_malformed_filter_is_warned_of() {
    on_own_desktop!();
    let names = Names::new("filter");
    let _ = core();
    let exe = Path::new(GUARDIAN);
    let mut guardian = Guardian::filtered(exe, &names, (&[], None), "verbatim=loud");
    let warned = guardian.expect("RUST_LOG is no log filter");
    assert!(warned.contains("verbatim=loud"), "{warned}");
    guardian.core_started();
    quit(&names);
    assert_eq!(guardian.exited(), 0);
}
