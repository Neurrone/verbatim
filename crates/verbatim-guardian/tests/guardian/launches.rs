//! A launch that meets another process on its instance pipe: a Verbatim it
//! replaces, another launch, or a program that is not Verbatim.

use verbatim_process::ExitRead;
use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_process::guardian::pipe::{self, Opened};
use verbatim_process::guardian::window::{GuardianWindow, Waitable, Woken, unbiased_now};
use verbatim_protocol::peer::end::ENDED_BY_GUARDIAN;

use super::copies::{copied_without_readers, synthesizer_host};
use super::recorded::recording;
use super::{
    Guardian, Names, bound, given_to, held, judged, never_ends, next_sound, quit, sounds,
    sounds_to_the_end, traces, window_of,
};

/// The guardian's line of a launch it told that it replaces Verbatim.
const ANSWERED: &str = r#"launch {"answered":"replacing"}"#;

/// The highest base priority a thread of a normal process has without the
/// Multimedia Class Scheduler Service, `THREAD_PRIORITY_TIME_CRITICAL`'s.
const HIGHEST_ORDINARY: i32 = 15;

/// Core's audio thread is scheduled ahead of ordinary work with the silent
/// device of the tests too, whose time is real: at normal priority on a busy
/// machine it waited for its turn so long that the exit sound's end came
/// after a quit's bound.
#[test]
fn cores_audio_thread_runs_ahead_of_ordinary_work_whichever_device_plays() {
    on_own_desktop!();
    let names = Names::new("audio-thread");
    let mut guardian = Guardian::start(&names, &[], None);
    let core = guardian.core_started();
    // The thread itself takes its priority, before it opens a device for the
    // start sound; Core does not wait for either, so the line may come before the
    // guardian says that Core started.
    guardian.expect_once("the audio device opened");
    let priority = held::base_priority(core, "verbatim-audio");
    assert!(priority > HIGHEST_ORDINARY, "{priority}");
    guardian.end(&names);
}

/// A launch while Verbatim runs replaces it: the old guardian stops its
/// Core and exits, and the launch starts a new Core. The old Core plays no
/// exit sound: its sounds end with its start sound, and the new Core plays its
/// own. The old guardian's recording says that the launch was answered, and that
/// it left for it.
#[test]
fn a_launch_replaces_a_running_verbatim_with_no_exit_sound() {
    on_own_desktop!();
    let names = Names::new("replace");
    let (mut old, recorder, folder) = recording(&names, None);
    let first = old.core_started();
    let old_sounds = sounds(&names);
    assert_eq!(next_sound(&old_sounds), "sound: start");
    let mut new = Guardian::start(&names, &[], None);
    old.expect("a launch replaces Verbatim");
    assert_eq!(sounds_to_the_end(&old_sounds), Vec::<String>::new());
    assert_eq!(old.exited(), 0);
    let replaced = judged::quit_line(1)
        .replace(r#"{"stop":"exit"}"#, r#"{"stop":"restart"}"#)
        .replace(r#""then":"exit""#, r#""then":"restart""#);
    let leaves = r#"leaves "launch_takes_over""#;
    let lines = judged::sealed(&old, &recorder, &folder);
    assert_eq!(lines, [ANSWERED, &replaced, leaves, "stopped"]);
    let second = new.core_started();
    assert_ne!(first, second);
    let new_sounds = sounds(&names);
    assert_eq!(next_sound(&new_sounds), "sound: start");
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

/// A Verbatim stuck as it starts is replaced by a launch at once, not
/// declined until its start is judged hung: its Core, which never reports
/// its start, is ended with no dump, and the launch's Core runs.
#[test]
fn a_launch_replaces_a_verbatim_stuck_as_it_starts() {
    on_own_desktop!();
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
    on_own_desktop!();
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
        let due = unbiased_now().expect("the clock") + bound();
        match window.wait(&waited, Some(due)).expect("the wait") {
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
/// one that closes unasked or asks for nothing known is dropped at once: none keeps a
/// later launch from replacing Verbatim, and the recording says why each was let go.
#[test]
fn a_launch_that_never_asks_does_not_hold_the_instance() {
    on_own_desktop!();
    let names = Names::new("silent");
    let (mut old, recorder, folder) = recording(&names, None);
    old.core_started();
    let Opened::Connected(closed) = pipe::open(&names.instance_pipe()) else {
        panic!("the instance pipe opens");
    };
    drop(closed);
    old.expect("a launch's request was not read");
    let Opened::Connected(odd) = pipe::open(&names.instance_pipe()) else {
        panic!("the instance pipe opens");
    };
    let _gone = odd.ask(b'?', bound());
    old.expect("a launch's request was not read");
    drop(odd);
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
    let lines = judged::sealed(&old, &recorder, &folder);
    let launches = lines.iter().filter(|line| line.starts_with("launch "));
    assert_eq!(
        launches.collect::<Vec<_>>(),
        [
            r#"launch {"let_go":"closed"}"#,
            r#"launch {"let_go":{"unknown":63}}"#,
            r#"launch {"let_go":"out_of_time"}"#,
            ANSWERED,
        ]
    );
    new.core_started();
    quit(&names);
    assert_eq!(new.exited(), 0);
}

/// A launch that has connected and asked for nothing as the guardian exits is recorded as
/// let go of. Core is held and then ended, so that the guardian exits well before the
/// launch's deadline, and only once it has read that the launch connected.
#[test]
fn a_launch_unanswered_as_the_guardian_exits_is_recorded() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        ENDSESSION_CLOSEAPP, SendMessageW, WM_ENDSESSION,
    };
    on_own_desktop!();
    let names = Names::new("unanswered");
    let (mut guardian, recorder, folder) = recording(&names, None);
    let core = guardian.core_started();
    let process = ProcessHandle::open(core, Access::WatchAndEnd).expect("Core opens");
    let _held = held::Held::hold(core);
    let window = window_of(guardian.child.id(), "Verbatim guardian");
    let closes = LPARAM(isize::try_from(ENDSESSION_CLOSEAPP).expect("it fits"));
    // SAFETY: a message with no pointers, sent to the guardian's window.
    unsafe { SendMessageW(window, WM_ENDSESSION, Some(WPARAM(1)), Some(closes)) };
    guardian.expect("Restart Manager closes Verbatim");
    let Opened::Connected(_silent) = pipe::open(&names.instance_pipe()) else {
        panic!("the instance pipe opens");
    };
    process.terminate(ENDED_BY_GUARDIAN).expect("Core ends");
    assert_eq!(guardian.exited(), 0);
    let lines = judged::sealed(&guardian, &recorder, &folder);
    let launches = lines.iter().filter(|line| line.starts_with("launch "));
    let left = r#"launch {"let_go":"guardian_left"}"#;
    assert_eq!(launches.collect::<Vec<_>>(), [left], "{lines:#?}");
}

/// A launch killed after it was answered `Replacing` leaves the old
/// guardian listening again, with no defect, and its Core restarted, as
/// no launch took over. The old Core is held still until the launch is
/// seen to have exited: one that quit first would let the old guardian exit
/// too, its handover done, which is the other order and right as well. The
/// recording says that the launch was answered, and that it went away.
#[test]
fn a_replacing_launch_that_dies_leaves_verbatim_running() {
    on_own_desktop!();
    let names = Names::new("launch-dies");
    let (mut old, recorder, folder) = recording(&names, None);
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
    let lines = judged::quits(&names, &mut old, (&recorder, &folder));
    assert_eq!(lines[..2], [ANSWERED, r#"launch "gone""#]);
    assert!(lines[2].ends_with(r#""then":"restart"}"#), "{lines:#?}");
    let leaves = r#"leaves "core_ended""#;
    assert_eq!(lines[3..], [&judged::quit_line(2), leaves, "stopped"]);
}

/// A process that is not Verbatim holding the instance pipe is ended, and
/// the launch takes the name: here a guardian copied to another folder,
/// whose image differs, with a Core of its own serving the test's control
/// pipe. Its kill-on-close job ends that Core only as its handles close,
/// a few milliseconds after its own exit, so the launch waits for the
/// processes it started: the old Core has exited before the new one is
/// created, by the kernel's own times, and the new one serves the pipe.
///
/// Left out of a coverage build, whose jobs do not kill on close: the ended
/// squatter's Core would run on, and the launch wait for it
/// (`books/dev/src/how-to/coverage.md`).
#[test]
#[cfg_attr(
    coverage,
    ignore = "a coverage build's job does not end the squatter's Core"
)]
fn a_squatter_on_the_instance_pipe_is_ended() {
    on_own_desktop!();
    let names = Names::new("squatter");
    let squatter_exe = copied_without_readers(&names);
    let mut squatter = Guardian::start_at(&squatter_exe, &names, &[], None);
    let squatters_core =
        ProcessHandle::open(squatter.core_started(), Access::Watch).expect("its Core opens");
    let squatters_host = synthesizer_host(&mut squatter, &squatters_core);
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
    // Its job ended it with its Core, and its copy cannot be removed while
    // it runs.
    held::exits("the squatter's synthesizer host", &squatters_host);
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
