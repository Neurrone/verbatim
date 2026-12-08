//! Verbatim replayed over recordings of real programs.

// Test code may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

use std::cell::RefCell;
use std::sync::mpsc::{Receiver, channel};

use verbatim_core_rewrite::commands::{Refused, Resolved};
use verbatim_core_rewrite::probe::Focused;
use verbatim_core_rewrite::{Clipboard, Cx, Decision, Outcome, Span, Speech, Verdict, probe};
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Filters, Sealed, Subject, WindowOf};
use verbatim_model::peer::{
    NodeWindow, NotRead, ProgramOf, ServedBy, Tell, property_set, props, step,
};
use verbatim_model::property::{Number, PropertyId, PropertyValue};
use verbatim_model::request::FollowGroup;
use verbatim_model::tell::Payload;
use verbatim_model::{Backend, FocusTextKind, KeySeq, WindowHandle};
use verbatim_scenario_replay::report::{Run, token};
use verbatim_scenario_replay::{Replay, SpeechMiss};
use verbatim_world::{Deed, Miss, Missed, SimTime, What, Why};

macro_rules! recording {
    ($file:literal) => {
        include_str!(concat!(
            "../../verbatim-core-rewrite/src/features/",
            $file,
            ".jsonl"
        ))
    };
}

const SWITCHING: &str = recording!("focus/scenarios/switching_windows/world-1");
const SWITCHING_AGAIN: &str = recording!("focus/scenarios/switching_windows/world-2");
const CARET: &str = recording!("editable_text/scenarios/notepad_caret/world-1");
const CARET_AGAIN: &str = recording!("editable_text/scenarios/notepad_caret/world-2");
const EXPLORER: &str = recording!("focus/scenarios/explorer_focus/world-1");
const EXPLORER_AGAIN: &str = recording!("focus/scenarios/explorer_focus/world-2");

property_set! {
    /// What a test reads of the focus.
    struct Named, NamedFields { name: props::Name }
}

thread_local! {
    /// Notepad's window in the recording replayed last, as the job of a key
    /// can be given nothing.
    static NOTEPAD: RefCell<Option<NodeWindow>> = const { RefCell::new(None) };
}

/// A replay in which Verbatim's own commands take no key, so that a test's
/// speech is the only speech after a key.
fn replay(world: &str) -> Replay {
    let mut replay = Replay::new(world).expect("the recording loads");
    replay.keyboard.focus_text = |_| FocusTextKind::None;
    replay.keyboard.command = |_, _| Resolved::Refused(Refused::Unbound);
    // Notepad is in front in each recording's setup.
    NOTEPAD.set(Some(in_front(&replay, 20_000_000)));
    replay
}

/// The window in front at a time.
fn in_front(replay: &Replay, at: u64) -> NodeWindow {
    let at = SimTime(at);
    let mut server = replay.server.borrow_mut();
    let front = server.foreground_window(at);
    let front = front.expect("it was recorded").expect("a window");
    let facts = server.window(at, front).expect("it was recorded");
    let process = server.process(at, facts.pid).expect("it was recorded");
    let program = verbatim_reader_rules_rewrite::world::program(&process);
    let handle = WindowHandle(front.0);
    NodeWindow {
        handle,
        top_level: handle,
        root_owner: handle,
        process: ServedBy::Process(program.key),
        program: ProgramOf::Owner(program),
        thread: verbatim_model::peer::ThreadId::new(facts.tid)
            .expect("a recorded window names its thread"),
        desktop: false,
    }
}

fn notepad() -> NodeWindow {
    NOTEPAD
        .with_borrow(Option::clone)
        .expect("a replay was made")
}

/// Replays up to a time.
fn until(replay: &mut Replay, at: u64) {
    while replay.release().is_some_and(|due| due.at.0 < at) {}
}

/// Has Core ask Notepad's reader, at `at`, which element has the focus. Gives
/// the element's name.
fn ask_focus(replay: &mut Replay, at: u64) -> Receiver<Result<Option<String>, NotRead>> {
    let (tell, told) = channel();
    let job = probe::Job::new("asks", move |mut cx: Cx| async move {
        let read = step::Read::<Named>::of(Subject::Focus(Sealed::fixture()));
        let read = cx.ask(&notepad(), read).await;
        let name = read.map(|read| read.name().cloned());
        tell.send(name).expect("the test waits for it");
        Ok(())
    });
    replay.probe(SimTime(at), job);
    told
}

/// An event of a watch: when, its kind and what it brings.
type Watched = (u64, EventKind, Payload);

/// Has Core watch `subject`, of `window`'s program, from `at` on. The record
/// keeps the watch. Only the machinery watches in the product, through the
/// `sim` feature here.
fn watch(replay: &mut Replay, at: u64, window: NodeWindow, subject: Subject) -> Receiver<Watched> {
    let (tell, told) = channel();
    let job = probe::Job::new("watches", move |mut cx: Cx| async move {
        let read = step::Read::<Named>::of(subject).with_node();
        let found = cx.ask(&window, read).await.expect("it is there");
        let each = move |event: Tell| {
            let watched = (event.at.0, event.kind, event.payload.clone());
            tell.send(watched).expect("the test waits for it");
            probe::watched(event)
        };
        cx.watch(&found.node, FollowGroup::Base, each)
            .keep(|core, watch| core.features.probe.keep_follow(Some(watch)));
        Ok(())
    });
    replay.probe(SimTime(at), job);
    told
}

/// How many events of this kind Core was told.
fn told(replay: &Replay, kind: EventKind) -> usize {
    let event = format!("Event(Tell {{ kind: {kind:?},");
    replay
        .trace
        .iter()
        .filter(|line| line.contains(&event))
        .count()
}

/// What a replay of `world` missed, its setup's included, but for the
/// held-step limit of switching windows' recordings ([`held_step_limit`]):
/// that scenario's held step misses only what [`HELD_STEP_MISSES`] pins,
/// and every other recording's misses count, its held steps' included.
fn missed(replay: &Replay, world: &str) -> Vec<Miss> {
    let mut misses = replay.misses();
    if world == SWITCHING || world == SWITCHING_AGAIN {
        let server = replay.server.borrow();
        let held = server.world().steps().filter(|step| step.reads_nothing());
        let held: Vec<_> = held.map(|step| step.n).collect();
        let limit =
            |miss: &Miss| miss.step.is_some_and(|n| held.contains(&n)) && held_step_limit(miss);
        misses.retain(|miss| !limit(miss));
    }
    misses
}

/// Whether a miss is of the held-step limit of switching windows'
/// recordings ([`HELD_STEP_MISSES`]): one of Windows' facts of a window, the
/// foreground or its thread, or a walk, stale, or a runtime id or a window
/// not yet recorded.
fn held_step_limit(miss: &Miss) -> bool {
    use verbatim_world::Read;
    let Missed::Read(read) = &miss.what else {
        return false;
    };
    match miss.why {
        Why::Stale => matches!(
            read,
            Read::window { .. }
                | Read::foreground_window {}
                | Read::gui_thread { .. }
                | Read::window_ancestor { .. }
                | Read::walk { .. }
        ),
        Why::NotYetRecorded => matches!(read, Read::runtime_id { .. } | Read::window { .. }),
        Why::NeverRecorded
        | Why::PropertyNotRecorded
        | Why::PatternNotRecorded
        | Why::AttributeNotRecorded
        | Why::UnitNotRecorded
        | Why::LinkNotRecorded
        | Why::ListIncomplete
        | Why::NotCached
        | Why::Ambiguous
        | Why::NotInParent
        | Why::TextChanged
        | Why::OtherText
        | Why::ProviderDecides
        | Why::SplitsCharacter
        | Why::NotExpected(_)
        | Why::TooLate
        | Why::NotDone => false,
    }
}

/// A miss as [`HELD_STEP_MISSES`] pins it.
fn pinned(miss: &Miss) -> (u64, String) {
    (miss.now.0, format!("{:?} {:?}", miss.what, miss.why))
}

/// The misses of switching windows' two recordings in their held step,
/// `hold downarrow 3`, the first recording's then the second's, as a replay
/// with no probe meets them. The recorder reads nothing in a held step until
/// it resumes at the step's end, so a world judges what raised an event in
/// the step stale until then: File Explorer's list window (`DirectUIHWND`),
/// the foreground and its thread, and the walk from the item the step left,
/// and an item or window first met in the step is not yet recorded. They are
/// pinned, and filtered from these two recordings alone ([`missed`]), rather
/// than fixed in Verbatim, since nothing Verbatim does causes them.
const HELD_STEP_MISSES: [(u64, &str); 30] = [
    (83_130_723, "Read(window { hwnd: Hwnd(56951694) }) Stale"),
    (83_130_723, "Read(foreground_window) Stale"),
    (83_130_723, "Read(gui_thread { tid: 0 }) Stale"),
    (83_130_723, "Read(window { hwnd: Hwnd(56951694) }) Stale"),
    (
        83_159_706,
        "Read(walk { element: ElementId(\"7740.457461440.0\"), to: Normalize, view: Not(Property { name: \"NativeWindowHandle\", value: I4(0) }) }) Stale",
    ),
    (83_632_395, "Read(window { hwnd: Hwnd(56951694) }) Stale"),
    (83_632_395, "Read(foreground_window) Stale"),
    (83_632_395, "Read(gui_thread { tid: 0 }) Stale"),
    (83_632_395, "Read(window { hwnd: Hwnd(56951694) }) Stale"),
    (
        83_638_994,
        "Read(runtime_id { element: ElementId(\"7740.466757856.0\") }) NotYetRecorded",
    ),
    (83_664_617, "Read(window { hwnd: Hwnd(56951694) }) Stale"),
    (83_664_617, "Read(foreground_window) Stale"),
    (83_664_617, "Read(gui_thread { tid: 0 }) Stale"),
    (83_664_617, "Read(window { hwnd: Hwnd(56951694) }) Stale"),
    (
        83_669_943,
        "Read(runtime_id { element: ElementId(\"7740.466761664.0\") }) NotYetRecorded",
    ),
    (78_692_613, "Read(window { hwnd: Hwnd(65799474) }) Stale"),
    (78_692_613, "Read(foreground_window) Stale"),
    (78_692_613, "Read(gui_thread { tid: 0 }) Stale"),
    (78_692_613, "Read(window { hwnd: Hwnd(65799474) }) Stale"),
    (
        78_714_729,
        "Read(walk { element: ElementId(\"7740.472013008.0\"), to: Normalize, view: Not(Property { name: \"NativeWindowHandle\", value: I4(0) }) }) Stale",
    ),
    (79_193_190, "Read(window { hwnd: Hwnd(65799474) }) Stale"),
    (79_193_190, "Read(foreground_window) Stale"),
    (79_193_190, "Read(gui_thread { tid: 0 }) Stale"),
    (79_193_190, "Read(window { hwnd: Hwnd(65799474) }) Stale"),
    (
        79_240_811,
        "Read(runtime_id { element: ElementId(\"7740.457479120.0\") }) NotYetRecorded",
    ),
    (79_246_998, "Read(window { hwnd: Hwnd(65799474) }) Stale"),
    (79_246_998, "Read(foreground_window) Stale"),
    (79_246_998, "Read(gui_thread { tid: 0 }) Stale"),
    (79_246_998, "Read(window { hwnd: Hwnd(65799474) }) Stale"),
    (
        79_252_445,
        "Read(runtime_id { element: ElementId(\"7740.457475584.0\") }) NotYetRecorded",
    ),
];

#[test]
fn the_held_step_of_switching_windows_misses_only_what_it_pins() {
    let mut all = Vec::new();
    for world in [SWITCHING, SWITCHING_AGAIN] {
        let mut replay = replay(world);
        while replay.release().is_some() {}
        let misses = replay
            .misses()
            .into_iter()
            .filter(|miss| miss.step.is_some());
        all.extend(misses.map(|miss| pinned(&miss)));
    }
    let pinned = HELD_STEP_MISSES.map(|(now, what)| (now, what.to_owned()));
    assert_eq!(all, pinned);
}

/// Replays `world` to the end, and checks that its setup told Core of its
/// UI Automation focuses and missed nothing, that each of its steps ended, and
/// that none missed anything ([`missed`]).
fn every_step_replays(replay: &mut Replay, world: &str, steps: u32) {
    let mut ended = Vec::new();
    let mut setup = None;
    while let Some(due) = replay.release() {
        match due.what {
            What::Step(_) if setup.is_none() => {
                setup = Some((replay.misses(), told(replay, EventKind::UiaFocus)));
            }
            What::End(end) => ended.push(end.n),
            What::Event(..) | What::Key(_) | What::Step(_) | What::Reader(_) => {}
        }
    }
    // The UI Automation focuses each scenario's setup tells Core.
    let focuses = if world == SWITCHING || world == SWITCHING_AGAIN {
        12
    } else {
        7
    };
    assert_eq!(setup, Some((Vec::new(), focuses)), "the setup");
    assert_eq!(ended, Vec::from_iter(1..=steps));
    assert_eq!(missed(replay, world), []);
}

/// A recording replayed twice does the same: the same trace, line for line,
/// and the same speech.
#[test]
fn each_recording_replays_the_same_twice() {
    let worlds = [
        SWITCHING,
        SWITCHING_AGAIN,
        CARET,
        CARET_AGAIN,
        EXPLORER,
        EXPLORER_AGAIN,
    ];
    for world in worlds {
        let [first, second] = [(); 2].map(|()| {
            let mut replay = replay(world);
            while replay.release().is_some() {}
            (
                std::mem::take(&mut replay.trace),
                format!("{:?}", replay.said),
            )
        });
        let differs = first.0.iter().zip(&second.0).position(|(a, b)| a != b);
        assert_eq!(first.0.len(), second.0.len(), "the trace's length");
        assert_eq!(differs, None, "the first line that differs");
        assert_eq!(first.1, second.1, "the speech");
    }
}

#[test]
fn every_step_of_switching_windows_replays() {
    every_step_replays(&mut replay(SWITCHING), SWITCHING, 3);
    every_step_replays(&mut replay(SWITCHING_AGAIN), SWITCHING_AGAIN, 3);
}

#[test]
fn every_step_of_notepad_caret_replays() {
    every_step_replays(&mut replay(CARET), CARET, 4);
    every_step_replays(&mut replay(CARET_AGAIN), CARET_AGAIN, 4);
}

/// Where the caret is.
async fn caret(cx: &mut Cx) -> Result<u32, NotRead> {
    let caret = step::Caret {
        subject: Subject::Focus(Sealed::fixture()),
        adopt: None,
        char_offset: true,
    };
    let caret = cx.ask(&notepad(), caret).await?;
    Ok(caret.char_offset.expect("it was asked for"))
}

/// A replay whose hook holds each caret key for a job, which says where the
/// caret is before it sends the key, straight after, and 20 ms later.
fn holding(world: &str) -> Replay {
    let mut replay = replay(world);
    replay.keyboard.focus_text = |_| FocusTextKind::Field;
    replay.keyboard.command = |_, _| {
        let job = probe::Job::new("caret", |mut cx: Cx| async move {
            let before = caret(&mut cx).await?;
            cx.send_key()?;
            let straight_after = caret(&mut cx).await?;
            // A job waits only for answers, and each takes 5 ms.
            for _ in 0..3 {
                caret(&mut cx).await?;
            }
            let later = caret(&mut cx).await?;
            cx.say(format!("{before} {straight_after} {later}"));
            Ok(())
        });
        Resolved::Runs(job.into())
    };
    replay
}

#[test]
fn a_held_caret_key_moves_the_caret_once_it_is_sent() {
    for world in [CARET, CARET_AGAIN] {
        let mut replay = holding(world);
        every_step_replays(&mut replay, world, 4);
        let said = replay.said.iter().filter(|said| said.step.is_some());
        let said = said.map(|said| said.speech.clone());
        let carets = ["0 0 1", "1 1 6", "6 6 23", "23 23 17"];
        assert_eq!(Vec::from_iter(said), carets.map(Speech::from));
    }
}

/// Control is released while Right Arrow is held.
#[test]
fn a_key_behind_a_held_one_follows_it() {
    let mut replay = holding(CARET);
    until(&mut replay, 42_461_825);
    let deferred = |line: &&String| line.contains("Core takes Deferred");
    assert_eq!(replay.trace.iter().filter(deferred).count(), 1);
    let mut passed = Vec::from_iter(replay.trace);
    passed.retain(|line| line.contains(" passed ") && line.as_str() > "42393633");
    let expected = [
        "42394919 passed Pass { vk: 162, extended: false, released: false }: Ok(())",
        "42401507 passed Pass { vk: 39, extended: true, released: false }: Ok(())",
        "42401507 passed Pass { vk: 39, extended: true, released: true }: Ok(())",
        "42401507 passed Pass { vk: 162, extended: false, released: true }: Ok(())",
    ];
    assert_eq!(passed, expected);
}

/// The loop never sees the release, which the test takes first.
#[test]
fn a_release_that_is_never_passed_fails_its_step() {
    const RELEASED: SimTime = SimTime(32_688_988);
    let mut replay = replay(CARET);
    while let Some(due) = replay.release()
        && !matches!(due.what, What::Key(_))
    {}
    let mut taken = std::iter::from_fn(|| replay.server.borrow_mut().next(RELEASED));
    assert!(taken.any(|due| matches!(due.what, What::Key(_))));
    while replay.release().is_some() {}
    let release = Deed::Pass {
        vk: 39,
        extended: true,
        released: true,
    };
    let missed = missed(&replay, CARET).into_iter();
    let missed = missed.map(|miss| (miss.step, miss.what, miss.why));
    let expected = (Some(1), Missed::Deed(release), Why::NotDone);
    assert_eq!(Vec::from_iter(missed), [expected]);
}

#[test]
fn each_press_cancels_speech_as_it_comes() {
    let mut replay = replay(CARET);
    while replay.release().is_some() {}
    let presses = [32_000_931, 42_394_919, 42_396_507, 52_815_870, 63_720_541];
    let cancels = presses.map(SimTime).into_iter().zip((1..).map(KeySeq::new));
    assert_eq!(replay.cancels, Vec::from_iter(cancels));
}

/// The focus's announcement keeps its subject until its `Ended`, and the
/// replay stops if one is left once no speech is held at its end. It says
/// Notepad's title, which NVDA said in the recording, so that it has a
/// length.
#[test]
fn a_focus_announcement_ends_with_its_subject() {
    const TITLE: &str = "verbatim-e2e-notepad_caret-mxdl8tvd.txt - Notepad";
    let mut replay = replay(CARET);
    let job = probe::Job::new("announces", |mut cx: Cx| async move {
        let focus = cx.read(|core| core.focus().focus_handle());
        cx.say_about(&focus.expect("Notepad is focused"), TITLE);
        Ok(())
    });
    replay.probe(SimTime(25_000_000), job);
    while replay.release().is_some() {}
    let said = replay.said.iter().find(|said| said.words == TITLE);
    assert!(!said.expect("it was said").cut, "heard in full");
    assert_eq!(replay.reducer().dump().subjects(), 0);
}

/// Core hears of the kinds it asks for, from `WinEvent`s too.
#[test]
fn what_a_focus_is_told_by_replays() {
    let wanted = [EventKind::MsaaFocus, EventKind::Foreground];
    for world in [SWITCHING, SWITCHING_AGAIN] {
        let mut replay = replay(world);
        let asks = probe::Job::new("asks", move |mut cx: Cx| async move {
            let others = [
                EventKind::MenuStart,
                EventKind::MenuEnd,
                EventKind::PopupStart,
                EventKind::PopupEnd,
                EventKind::SwitchEnd,
                EventKind::Show,
                EventKind::Destroy,
                EventKind::UiaMenuOpened,
            ];
            cx.change(move |core| {
                core.features.probe.set_filters(Filters {
                    kinds: wanted.into_iter().chain(others).collect(),
                });
            });
            Ok(())
        });
        replay.probe(SimTime(0), asks);
        every_step_replays(&mut replay, world, 3);
        assert_eq!(wanted.map(|kind| told(&replay, kind)), [15, 5]);
    }
}

#[test]
fn a_recordings_token_is_found_if_it_has_one() {
    for (world, scenario, expected) in [
        (SWITCHING, "switching_windows", "mxdn9yy5"),
        (SWITCHING_AGAIN, "switching_windows", "mxdnfbej"),
        (CARET, "notepad_caret", "mxdl8tvd"),
        (CARET_AGAIN, "notepad_caret", "mxdlcl57"),
    ] {
        assert_eq!(token(world, scenario), Ok(expected.to_owned()));
    }
    let both = format!("{CARET}{CARET_AGAIN}");
    for (world, tokens) in [(SWITCHING, "[]"), (&both, "[\"mxdl8tvd\", \"mxdlcl57\"]")] {
        let error = token(world, "notepad_caret").expect_err("not one");
        let expected = format!("the recording has not one run's token, but {tokens}");
        assert_eq!(error, expected);
    }
}

const NVDA: &str = include_str!(
    "../../verbatim-core-rewrite/src/features/editable_text/scenarios/notepad_caret/nvda.txt"
);

#[test]
fn nvdas_steps_are_the_recordings() {
    let (cut, _) = NVDA.split_once("step 4").expect("the last step");
    let other = NVDA.replace("press home", "press end");
    for nvda in ["", cut, &other] {
        let error = Run::new("notepad_caret", 1, CARET, nvda).expect_err("it fails");
        assert_eq!(
            error,
            "nvda.txt: its headings are not the recording's steps"
        );
    }
}

#[test]
fn a_line_that_waits_for_a_piece_of_verbatim_is_printed_as_not_judged() {
    const NVDA: &str = include_str!(
        "../../verbatim-core-rewrite/src/features/focus/scenarios/switching_windows/nvda.txt"
    );
    let run = Run::new("switching_windows", 1, SWITCHING, NVDA).expect("a run");
    let report = run.judge(&replay(SWITCHING).replayed(), None);
    let report = report.expect_err("it fails");
    // The line is printed once, before the steps it is not judged in; the
    // replay's commands are refused, so Verbatim says nothing in them.
    let trace = "trace: target/scenario-replay/switching_windows/world-1.log";
    let expected = [
        "not judged: switching_windows, world 1, step 1: press downarrow, then close: \
         cut This line goes on for long enough to be playing when another window \
         comes forward",
        "FAILED switching_windows, world 1, step 1: press downarrow, then close",
        "NVDA, run 1:",
        "  say verbatim-e2e-switching_windows-explorer-folder-{run} - File Explorer",
        "  say Items View list",
        "  say Inner not selected 1 of 4",
        "Verbatim:",
        "  nothing",
        trace,
        "FAILED switching_windows, world 1, step 2: hold downarrow 3",
        "NVDA, run 1:",
        "  cut alpha 2 of 4",
        "  say gamma 4 of 4",
        "Verbatim:",
        "  nothing",
        trace,
        "FAILED switching_windows, world 1, step 3: front notepad",
        "NVDA, run 1:",
        "  say verbatim-e2e-switching_windows-{run}.txt - Notepad",
        "  say Text editor document alpha beta",
        "Verbatim:",
        "  nothing",
        trace,
    ];
    assert_eq!(Vec::from_iter(report.lines()), expected);
    assert!(report.ends_with('\n'));
}

/// Each time from `from` on that the trace has a line with `what`.
fn when(replay: &Replay, from: u64, what: &str) -> Vec<u64> {
    let lines = replay.trace.iter().filter(|line| line.contains(what));
    let times = lines.map(|line| {
        let (at, _) = line.split_once(' ').expect("a time");
        at.parse().expect("a time")
    });
    times.filter(|at| *at >= from).collect()
}

#[test]
fn an_answer_comes_5_ms_after_its_request() {
    const ASKED: u64 = 20_000_000;
    let mut replay = replay(SWITCHING);
    let told = ask_focus(&mut replay, ASKED);
    until(&mut replay, 25_000_000);
    assert_eq!(told.recv(), Ok(Ok(Some("Text editor".to_owned()))));
    assert_eq!(when(&replay, ASKED, "subject: Focus"), [ASKED]);
    assert_eq!(when(&replay, ASKED, "Done(Read("), [ASKED + 5_000]);
}

/// The reader lets go of what the first answer brought before it makes the
/// third question's calls.
#[test]
fn letting_go_of_an_answers_objects_takes_no_time() {
    const ASKED: u64 = 20_000_000;
    let mut replay = replay(CARET);
    let job = probe::Job::new("asks", |mut cx: Cx| async move {
        for _ in 0..3 {
            caret(&mut cx).await?;
        }
        Ok(())
    });
    replay.probe(SimTime(ASKED), job);
    until(&mut replay, 25_000_000);
    let answered = when(&replay, ASKED, "Done(Caret(");
    assert_eq!(answered, [5_000, 10_000, 15_000].map(|after| ASKED + after));
}

/// The items of the committed focus's watch from `from` on: when, its kind
/// and what it brought.
fn focus_watched(replay: &Replay, from: u64) -> Vec<Watched> {
    let core = replay.records();
    let watched = core.features.probe.watched().iter();
    let watched = watched.map(|item| (item.at().0, item.kind(), item.payload().clone()));
    watched.filter(|(at, ..)| *at >= from).collect()
}

/// Each caret's event comes through the watch of the focus Core committed,
/// as long after its key as Notepad took: 5 to 13 ms, but 27 ms for the
/// second run's second key. The clock's name changes meanwhile too, which
/// is not the text's.
#[test]
fn a_watched_text_tells_each_move_of_its_caret_and_nothing_else() {
    for (world, delays) in [
        (CARET, [9_588, 12_556, 5_130, 4_754]),
        (CARET_AGAIN, [9_689, 26_735, 9_448, 8_244]),
    ] {
        let mut replay = replay(world);
        every_step_replays(&mut replay, world, 4);
        let pressed = "extended: true, released: false }: Ok(())";
        let keys = when(&replay, 25_000_000, pressed);
        let events = focus_watched(&replay, 25_000_000);
        assert_eq!((keys.len(), events.len()), (4, 4), "{events:?}");
        let mut after = Vec::new();
        for (key, (at, kind, payload)) in keys.into_iter().zip(events) {
            after.push(at - key);
            assert_eq!(kind, EventKind::UiaTextSelectionChanged);
            assert_eq!(payload, Payload::None);
        }
        assert_eq!(after, delays);
    }
}

/// The caret moves twice before the focus moves, and twice after, when a
/// commit no reader read replaces it.
#[test]
fn a_dropped_watch_tells_nothing_more() {
    const ENDS: u64 = 50_000_000;
    let mut replay = replay(CARET);
    let ends = probe::Job::new("ends", |mut cx: Cx| async move {
        cx.change(|core| core.commit_focus_fixture(None, notepad()));
        Ok(())
    });
    replay.probe(SimTime(ENDS), ends);
    every_step_replays(&mut replay, CARET, 4);
    let events = focus_watched(&replay, 25_000_000);
    assert!(events.iter().all(|(at, ..)| *at < ENDS));
    assert_eq!(events.len(), 2, "{events:?}");
}

/// Core commits File Explorer's item in the first step, found, and watches it
/// through the rest.
#[test]
fn a_watch_on_file_explorers_item_replays() {
    for world in [SWITCHING, SWITCHING_AGAIN] {
        let mut replay = replay(world);
        while let Some(due) = replay.release()
            && !matches!(due.what, What::End(_))
        {}
        {
            let core = replay.records();
            let focus = core.focus();
            // The item, found by the reader's fourteenth object, and watched
            // from the fourth commit.
            let node = "Some(FocusNode { node: Id { keeper: Worker(WorkerId(0)), number: 13 } \
                        of PeerGeneration(RequestNumber(8)), of: FocusGeneration(4) })";
            assert_eq!(format!("{:?}", focus.node()), node);
            let reads = focus.reads();
            let name = reads.first().and_then(|read| read.name());
            assert_eq!(name.map(String::as_str), Some("Inner"));
        }
        while replay.release().is_some() {}
        assert_eq!(missed(&replay, world), []);
    }
}

/// File Explorer's vertical scroll bar, its own window, tells each value it
/// scrolls to as the arrows move through the folder in `explorer_focus`;
/// `switching_windows`' recordings scroll nothing.
#[test]
fn a_changed_property_is_told_with_its_value() {
    const FROM: u64 = 34_000_000;
    for (world, bar, told) in [
        (
            EXPLORER,
            60_687_896,
            [34_323_626, 45_442_532, 56_526_304, 67_634_532],
        ),
        (
            EXPLORER_AGAIN,
            45_220_124,
            [34_699_805, 45_792_059, 56_885_785, 67_997_417],
        ),
    ] {
        let mut replay = Replay::new(world).expect("the recording loads");
        let explorer = in_front(&replay, FROM);
        let subject = Subject::Window {
            which: WindowOf::Handle(WindowHandle(bar)),
            backend: Backend::Uia,
            visible: false,
        };
        let watched = watch(&mut replay, FROM, explorer, subject);
        until(&mut replay, 75_000_000);
        let told = told
            .into_iter()
            .zip([61.0, 150.0, 97.0, 0.0])
            .map(|(at, value)| {
                let payload = Payload::PropertyChanged {
                    property: PropertyId::RangeValue,
                    value: Some(PropertyValue::Number(Number(value))),
                };
                (at, EventKind::UiaPropertyChanged, payload)
            });
        assert_eq!(Vec::from_iter(watched.try_iter()), Vec::from_iter(told));
    }
}

/// What Core's focus job lent the reactions.
fn focused(replay: &Replay) -> Vec<Focused> {
    replay.records().features.probe.focused().to_vec()
}

fn entered(name: &str) -> Focused {
    Focused::Entered(Some(name.to_owned()))
}

fn gained(name: &str, found: bool) -> Focused {
    Focused::Gained(Some(name.to_owned()), found)
}

/// The steps of the cuts Core made.
fn cuts(replay: &Replay) -> Vec<Option<u32>> {
    replay.cuts.iter().map(|(_, step)| *step).collect()
}

/// NVDA says the presentable part of what is entered and gained (`nvda.txt`):
/// the walk meets nothing below the desktop as File Explorer comes forward, so
/// Core cuts and enters its window; Notepad in front is cut and entered
/// again. The step that holds Down Arrow commits no focus: the recorder
/// reads nothing in it until its end, so Core's reads in the step miss
/// ([`HELD_STEP_MISSES`]), and the step is not judged.
#[test]
fn switching_windows_commits_each_focus_and_enters_what_it_did_not_meet() {
    for world in [SWITCHING, SWITCHING_AGAIN] {
        let mut replay = replay(world);
        every_step_replays(&mut replay, world, 3);
        let run = token(world, "switching_windows").expect("a token");
        let notepad = format!("verbatim-e2e-switching_windows-{run}.txt - Notepad");
        let folder = format!("verbatim-e2e-switching_windows-explorer-folder-{run}");
        // Each MSAA window gives its client and its window object, as
        // NVDA's ancestors do: File Explorer's frame, its folder's window,
        // and the crossing at its view's `DUIViewWndClassName` window.
        let explorer = [
            entered(&format!("{folder} - File Explorer")),
            entered(&format!("{folder} - File Explorer")),
            entered(&folder),
            entered(&folder),
            Focused::Entered(None),
            Focused::Entered(None),
            entered("Explorer Pane"),
            entered("Folder Layout Pane"),
            entered("Shell Folder View"),
            entered("Items View"),
            gained("Inner", true),
        ];
        let text_box = format!("verbatim-e2e-switching_windows-text-box-{run}");
        // The listener's walk ends at the `NotepadTextBox` window, and
        // Notepad's outpost goes on through its client and window object,
        // then Notepad's. NVDA meets its foreground line above the text
        // box's window object, which Core holds no entry for yet.
        let in_notepad = [
            entered(&notepad),
            entered(&notepad),
            Focused::Entered(None),
            Focused::Entered(None),
            gained("Text editor", true),
        ];
        // The Windows Forms box's MSAA focus, its proxy's dropped: the
        // form's client and window object, the edit's window object, and
        // the edit's client, found.
        let setup = [
            in_notepad.to_vec(),
            explorer.to_vec(),
            vec![
                entered(&text_box),
                entered(&text_box),
                entered("Text"),
                gained("Text", true),
            ],
        ];
        let steps = [
            explorer.to_vec(),
            // The held step: its foci are read only from its end, which
            // these recordings did not read again (the held-step limit).
            vec![],
            in_notepad.to_vec(),
        ];
        let all = setup.into_iter().chain(steps).flatten();
        assert_eq!(focused(&replay), Vec::from_iter(all));
        assert_eq!(cuts(&replay), [None, None, None, Some(1), Some(3)]);
    }
}

/// Notepad's text is committed in the setup, and its caret keys move no focus.
#[test]
fn notepad_caret_commits_notepads_text_once() {
    for world in [CARET, CARET_AGAIN] {
        let mut replay = replay(world);
        every_step_replays(&mut replay, world, 4);
        let run = token(world, "notepad_caret").expect("a token");
        let notepad = format!("verbatim-e2e-notepad_caret-{run}.txt - Notepad");
        let committed = [
            entered(&notepad),
            entered(&notepad),
            Focused::Entered(None),
            Focused::Entered(None),
            gained("Text editor", true),
        ];
        assert_eq!(focused(&replay), committed);
        assert_eq!(cuts(&replay), [None]);
    }
}

/// The focus goes from Notepad to a folder's window 3 ms after the question.
#[test]
fn calls_are_made_as_they_are_asked_for() {
    const MOVED: u64 = 32_312_981;
    let mut replay = replay(SWITCHING);
    let told = ask_focus(&mut replay, MOVED - 3_000);
    let later = ask_focus(&mut replay, MOVED + 3_000);
    until(&mut replay, 37_000_000);
    assert_eq!(told.recv(), Ok(Ok(Some("Text editor".to_owned()))));
    assert_ne!(later.recv(), Ok(Ok(Some("Text editor".to_owned()))));
}

#[test]
#[should_panic(expected = "stopped at 20000000 in setup: ReadClipboard")]
fn what_is_not_supported_stops_the_run_by_name() {
    let mut replay = replay(SWITCHING);
    let job = probe::Job::new("reads the clipboard", |mut cx: Cx| async move {
        cx.blocking(Clipboard::read()).await?;
        Ok(())
    });
    replay.probe(SimTime(20_000_000), job);
    until(&mut replay, 25_000_000);
}

/// The entries of the focus's two lists in the replay, as `features/events.rs`
/// places them: no rule or hook is loaded, so each entry passes.
const FOCUS_ENTERED: [&str; 3] = ["hooks", "default::focus_entered", "super::probe::entered"];
const GAIN_FOCUS: [&str; 3] = ["hooks", "default::gain_focus", "super::probe::gained"];

/// The focus jobs of either recording of switching windows, in order: the
/// step each ran in, `None` for the setup, and how many ancestors it ran
/// `focusEntered` for before its `gainFocus`, each numbered from one in its
/// job. The held step runs none: the recorder reads nothing in it until its
/// end, so its foci's reads miss (the held-step limit).
const FOCUS_JOBS: [(Option<u32>, u32); 5] = [
    (None, 4),
    (None, 10),
    (None, 3),
    (Some(1), 10),
    (Some(3), 4),
];

#[test]
fn each_event_of_switching_windows_runs_its_whole_list_and_each_step_ends_in_a_focus() {
    for world in [SWITCHING, SWITCHING_AGAIN] {
        let mut replay = replay(world);
        every_step_replays(&mut replay, world, 3);
        // Each event's entries, in the order they ran, with its step.
        let mut events: Vec<(Option<u32>, u32, Vec<&str>)> = Vec::new();
        for (step, decision) in &replay.ran {
            let Decision::Entry {
                event,
                entry,
                outcome,
            } = decision
            else {
                panic!("nothing nests in this recording: {decision:?}");
            };
            assert_eq!(*outcome, Outcome::Verdict(Verdict::Pass), "{entry}");
            match events.last_mut() {
                Some((at, number, entries))
                    if at == step && number == event && *entry != "hooks" =>
                {
                    entries.push(entry);
                }
                _ => events.push((*step, *event, vec![entry])),
            }
        }
        let mut expected = Vec::new();
        for (step, entered) in FOCUS_JOBS {
            let job = (1..=entered).map(|event| (step, event, FOCUS_ENTERED.to_vec()));
            expected.extend(job);
            expected.push((step, entered + 1, GAIN_FOCUS.to_vec()));
        }
        assert_eq!(events, expected);
    }
}

/// What text the focus has as each step ends, by its behaviours: an edit
/// field's while Notepad's document is the focus.
fn texts_at_each_end(world: &str) -> Vec<FocusTextKind> {
    let mut replay = replay(world);
    let mut texts = Vec::new();
    while let Some(due) = replay.release() {
        if let What::End(_) = due.what {
            texts.push(verbatim_core_rewrite::features::focus_text(
                &replay.records(),
            ));
        }
    }
    assert_eq!(missed(&replay, world), []);
    texts
}

#[test]
fn the_focus_has_an_edit_fields_text_only_in_notepads_document() {
    use FocusTextKind::{Field, None};
    // Explorer's list items, then Notepad's document.
    for world in [SWITCHING, SWITCHING_AGAIN] {
        assert_eq!(texts_at_each_end(world), [None, None, Field]);
    }
    for world in [CARET, CARET_AGAIN] {
        assert_eq!(texts_at_each_end(world), [Field; 4]);
    }
}

/// The listener's walk from Notepad's document ends at the MSAA window of
/// its `NotepadTextBox` (ADR 0003, "A UI Automation focus read"), which its
/// outpost goes on from.
#[test]
fn the_listeners_walk_from_notepads_document_ends_at_its_msaa_window() {
    let mut replay = replay(SWITCHING);
    every_step_replays(&mut replay, SWITCHING, 3);
    let ended = |line: &&String| {
        line.contains("Core takes") && line.contains("end: Msaa(WindowHandle(63898892))")
    };
    assert_eq!(replay.trace.iter().filter(ended).count(), 2);
}

/// The Windows Forms box the setup focuses is taken from its MSAA focus, as
/// NVDA takes it (`IAccessibleHandler/__init__.py` 692 to 787): its client
/// object is found, in the box's window, with an edit field's text; the
/// focus its UI Automation proxy raised is dropped, so it is the setup's
/// last focus (`switching_windows_commits_each_focus_and_enters_what_it_did_not_meet`).
#[test]
fn the_setups_windows_forms_box_is_its_msaa_client_with_editable_text() {
    for (world, box_window, request) in [
        (SWITCHING, 54_068_670, 29),
        (SWITCHING_AGAIN, 51_774_894, 29),
    ] {
        let mut replay = replay(world);
        while let Some(due) = replay.release()
            && !matches!(due.what, What::Step(_))
        {}
        assert_eq!(missed(&replay, world), []);
        assert_eq!(told(&replay, EventKind::MsaaFocus), 12);
        let core = replay.records();
        let focus = core.focus();
        let window = focus.window().map(|window| window.handle);
        assert_eq!(window, Some(verbatim_model::WindowHandle(box_window)));
        // The client object, the reader's first, found by Core's request
        // of the third commit.
        let node = format!(
            "Some(FocusNode {{ node: Id {{ keeper: Worker(WorkerId(0)), number: 0 }} \
             of PeerGeneration(RequestNumber({request})), of: FocusGeneration(3) }})"
        );
        assert_eq!(format!("{:?}", focus.node()), node);
        let text = verbatim_core_rewrite::features::focus_text(&core);
        assert_eq!(text, FocusTextKind::Field);
    }
}

/// The caret commands, bound at the press with Verbatim's own keyboard, say
/// in each run what NVDA said, step by step.
#[test]
fn notepad_carets_steps_say_nvdas_speech_with_verbatims_own_commands() {
    for (number, world) in [(1, CARET), (2, CARET_AGAIN)] {
        let run = Run::new("notepad_caret", number, world, NVDA).expect("a run");
        let mut replay = Replay::new(world).expect("the recording loads");
        while replay.release().is_some() {}
        let said = replay.said.iter().filter(|said| said.step.is_some());
        let said = said.map(|said| said.speech.clone());
        // NVDA's "l", "beta", "delta epsilon" and "d": a character is spelt,
        // and the judge ignores the white space a unit ends with.
        let spoken = [
            Span::character("l"),
            Span::text("beta "),
            Span::text("delta epsilon\r"),
            Span::character("d"),
        ];
        let spoken = spoken.map(|span| Speech::from([span]));
        assert_eq!(Vec::from_iter(said), spoken, "world {number}");
        let passed = format!("passed notepad_caret, world {number}\n");
        assert_eq!(run.judge(&replay.replayed(), None), Ok(passed));
    }
}

/// Core asks the provider probe of Notepad's document window at its MSAA
/// focus event, and the readers read it from the window alone, as NVDA's
/// `isUIAWindow` does: Core takes a probe's answer, the recording holds no
/// MSAA object of a window with a provider, and the replay misses nothing.
#[test]
fn notepad_carets_provider_probe_reads_no_msaa_object() {
    for world in [CARET, CARET_AGAIN] {
        let mut replay = replay(world);
        while replay.release().is_some() {}
        let probed = replay
            .trace
            .iter()
            .any(|line| line.contains("Core takes") && line.contains("Probe(Probe {"));
        assert!(probed, "Core took no probe's answer");
        let misses = replay.misses();
        assert!(misses.is_empty(), "{misses:?}");
    }
}

/// What a replay of a recording gives in its steps, as `cargo xtask scenario
/// replay` runs it, with Verbatim's own keyboard: the steps that ended, the
/// misses of the steps and the message the run stopped with, if it stopped.
/// What it says is the judge's, against NVDA's speech.
type Gave = (Vec<u32>, Vec<(u64, String)>, Option<String>);

fn gave(world: &str) -> Gave {
    let mut replay = Replay::new(world).expect("the recording loads");
    let mut ended = Vec::new();
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        while let Some(due) = replay.release() {
            if let What::End(end) = due.what {
                ended.push(end.n);
            }
        }
    }));
    let stopped = ran.err().map(|panic| match panic.downcast::<String>() {
        Ok(text) => *text,
        Err(panic) => (*panic.downcast::<&str>().expect("a message")).to_owned(),
    });
    let misses = replay.misses().into_iter();
    let misses = misses.filter(|miss| miss.step.is_some());
    let misses = Vec::from_iter(misses.map(|miss| pinned(&miss)));
    (ended, misses, stopped)
}

/// The recordings whose replays do not yet say NVDA's speech, a known
/// failure of `cargo xtask scenario replay` (`docs/flaky-tests.md`,
/// "Replays that do not yet say NVDA's speech"), replay every step with no
/// miss, but for the dialog's, which stops in its second step, Shift+Tab, at
/// the speech pause that its Shift asks for, which a replay cannot give, and
/// say-all's, whose recorded moves of the caret Verbatim never makes.
#[test]
fn the_recordings_verbatim_does_not_yet_speak_replay_as_pinned() {
    let every = |steps: u32| (Vec::from_iter(1..=steps), vec![], None);
    let stops = |text: &str| (vec![1], vec![], Some(text.to_owned()));
    // NVDA's two moves of the caret as it reads, at the line's start and
    // end, which the recording holds and a reader with no say-all never does.
    let not_done = |at: u64, element: &str, end: u32| {
        let select = |offset: u32| {
            let deed = format!(
                "Deed(Act(SelectText {{ element: ElementId(\"{element}\"), \
                 span: Span({offset}, {offset}) }})) NotDone"
            );
            (at, deed)
        };
        (vec![1], vec![select(0), select(end)], None)
    };
    for (world, expected) in [
        (
            recording!("focus/scenarios/explorer_focus/world-1"),
            every(6),
        ),
        (
            recording!("focus/scenarios/explorer_focus/world-2"),
            every(6),
        ),
        (
            recording!("terminal/scenarios/terminal_output/world-1"),
            every(2),
        ),
        (
            recording!("terminal/scenarios/terminal_output/world-2"),
            every(2),
        ),
        (
            recording!("focus/scenarios/mockapp_dialog/world-1"),
            stops("stopped at 41866124 in step 2: TogglePause"),
        ),
        (
            recording!("focus/scenarios/mockapp_dialog/world-2"),
            stops("stopped at 41145678 in step 2: TogglePause"),
        ),
        (recording!("review/scenarios/review_word/world-1"), every(3)),
        (recording!("review/scenarios/review_word/world-2"), every(3)),
        (
            recording!("say_all/scenarios/say_all_in_notepad/world-1"),
            not_done(59_024_824, "42.49677814", 29),
        ),
        (
            recording!("say_all/scenarios/say_all_in_notepad/world-2"),
            not_done(59_168_253, "42.30148264", 29),
        ),
    ] {
        assert_eq!(gave(world), expected);
    }
}

/// Words NVDA never said are kept with the step they were said in, or with
/// none before the first step, for the judge to fail.
#[test]
fn speech_the_recording_cannot_time_is_kept_with_its_step() {
    let mut replay = replay(CARET);
    for (at, said) in [(31_000_000, "early"), (32_767_000, "unheard")] {
        let job = probe::Job::new("says", move |mut cx: Cx| async move {
            cx.say(said);
            Ok(())
        });
        replay.probe(SimTime(at), job);
    }
    while replay.release().is_some() {}
    let unrecorded = |words: &str| SpeechMiss::Unrecorded(words.to_owned());
    let expected = [
        (None, unrecorded("early")),
        (Some(1), unrecorded("unheard")),
    ];
    assert_eq!(replay.speech_misses, expected);
}
