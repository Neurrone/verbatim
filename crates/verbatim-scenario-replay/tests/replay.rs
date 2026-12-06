//! Verbatim replayed over recordings of real programs.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, channel};

use verbatim_core_rewrite::commands::{Refused, Resolved};
use verbatim_core_rewrite::probe::Focused;
use verbatim_core_rewrite::{Clipboard, Cx, Decision, Outcome, Span, Speech, Verdict, probe};
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Filters, Sealed, Subject, WindowOf};
use verbatim_model::peer::{NotRead, Tell, property_set, props, step};
use verbatim_model::property::{Number, PropertyId, PropertyValue};
use verbatim_model::request::{FollowGroup, NodeWindow};
use verbatim_model::tell::Payload;
use verbatim_model::{Backend, FocusTextKind, KeySeq, Pid, WindowHandle};
use verbatim_scenario_replay::Replay;
use verbatim_scenario_replay::report::{Run, token};
use verbatim_world::format::ElementId;
use verbatim_world::{Deed, Miss, Missed, SimTime, What, Why, World};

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

/// The one miss of each `notepad_caret` run: Verbatim reads the MSAA client
/// object of Notepad's document window, which has its own UI Automation
/// provider. NVDA drops every win event of such a window
/// (`nvda/source/IAccessibleHandler/__init__.py`, line 577), so the recorder
/// reads no MSAA object there but the caret's.
const CARET_MISSES: [&str; 2] = [
    "notepad_caret, world 1, before step 1: missing from the recording: at 15.909 s, \
     Read(object { object: ObjectId { hwnd: Hwnd(58851466), object: -4, child: 0 } }): \
     NeverRecorded\n",
    "notepad_caret, world 2, before step 1: missing from the recording: at 15.891 s, \
     Read(object { object: ObjectId { hwnd: Hwnd(41354984), object: -4, child: 0 } }): \
     NeverRecorded\n",
];

property_set! {
    /// What a test reads of the focus.
    struct Named, NamedFields { name: props::Name }
}

thread_local! {
    /// Notepad's window in the recording replayed last, as the job of a key
    /// can be given nothing.
    static NOTEPAD: Cell<Option<NodeWindow>> = const { Cell::new(None) };
}

/// A recording in which NVDA asked for `said` before all else, each request
/// one utterance heard to its end after as long as given, in microseconds, so
/// that a probe's speech has its length. They are numbered from 100,000,
/// past every request of a recording.
fn spoken(world: &str, said: &[(&str, u64)]) -> String {
    let mut world = world.trim_end().to_owned();
    for (n, (text, length)) in (100_000..).zip(said) {
        let say = format!(r#"{{"say":{{"t":0,"n":{n},"text":{text:?}}}}}"#);
        let line = format!(
            r#"{{"speech":{{"t":0,"of":{{"ends":{n}}},"text":{text:?},"heard":{length}}}}}"#
        );
        world = format!(
            "{world}
{say}
{line}"
        );
    }
    world
}

/// A replay in which Verbatim's own commands take no key, so that a test's
/// speech is the only speech after a key.
fn replay(world: &str) -> Replay {
    let mut replay = Replay::new(world).expect("the recording loads");
    let loaded = World::load(world).expect("the recording loads");
    let held = loaded.steps().filter(|step| step.reads_nothing());
    let held: Vec<_> = held.map(|step| step.n).collect();
    HELD_STEPS.set(held);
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
    let handle = WindowHandle(front.0);
    NodeWindow {
        handle,
        top_level: handle,
        root_owner: handle,
        process: Some(Pid(facts.pid)),
        program: verbatim_model::request::ProgramOf::Owner(Pid(facts.pid)),
        thread: facts.tid,
        desktop: false,
    }
}

fn notepad() -> NodeWindow {
    NOTEPAD.get().expect("a replay was made")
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

/// Whether Core was told of an event of this kind.
fn told(replay: &Replay, kind: EventKind) -> bool {
    let event = format!("Event(Tell {{ kind: {kind:?},");
    replay.trace.iter().any(|line| line.contains(&event))
}

fn setup_replays(world: &str) {
    let mut replay = replay(world);
    while let Some(due) = replay.release()
        && !matches!(due.what, What::Step(_))
    {}
    println!("{:?}", replay.misses());
    assert!(told(&replay, EventKind::UiaFocus));
}

#[test]
fn the_setup_of_switching_windows_replays() {
    setup_replays(SWITCHING);
    setup_replays(SWITCHING_AGAIN);
}

#[test]
fn the_setup_of_notepad_caret_replays() {
    setup_replays(CARET);
    setup_replays(CARET_AGAIN);
}

/// What the steps missed, but for the held-step limit ([`held_step_limit`]).
fn missed(replay: &Replay) -> Vec<Miss> {
    let mut misses = replay.misses();
    let held = HELD_STEPS.with_borrow(Clone::clone);
    misses.retain(|miss| {
        miss.step.is_some()
            && !(miss.step.is_some_and(|n| held.contains(&n)) && held_step_limit(miss))
    });
    misses
}

thread_local! {
    /// The steps of the recording replayed last that hold a key.
    static HELD_STEPS: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Whether a miss in a step that holds a key is of the held-step limit
/// (`docs/design/rewrite/design.md`, "World capture"): world format 2 judges
/// what raised an event in such a step stale until the step ends, and
/// switching windows' recordings were made by a recorder that read
/// Windows' facts of a window throughout the step, after events its later
/// reads answered. [`HELD_STEP_MISSES`] pins them as one replay meets them.
/// They are kept until the scenario is recorded again (decision 2 of the
/// light recorder's design, Dickson's).
fn held_step_limit(miss: &Miss) -> bool {
    use verbatim_world::Read;
    miss.why == Why::Stale
        && matches!(
            &miss.what,
            Missed::Read(
                Read::window { .. }
                    | Read::foreground_window {}
                    | Read::gui_thread { .. }
                    | Read::window_ancestor { .. }
            )
        )
}

/// A miss as [`HELD_STEP_MISSES`] pins it.
fn pinned(miss: &Miss) -> (u64, String) {
    (miss.now.0, format!("{:?} {:?}", miss.what, miss.why))
}

/// The misses of switching windows' two recordings in their held step,
/// `hold downarrow 3`, as a replay with no probe meets them: File
/// Explorer's list window (`DirectUIHWND`), the foreground and its thread
/// ([`held_step_limit`]).
const HELD_STEP_MISSES: [(u64, &str); 54] = [
    (83_637_643, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (83_637_643, "Read(foreground_window) Stale"),
    (83_637_643, "Read(gui_thread { tid: 0 }) Stale"),
    (83_637_643, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (83_869_903, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (83_869_903, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (83_869_903, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (83_869_903, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (83_869_903, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (84_140_851, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (84_140_851, "Read(foreground_window) Stale"),
    (84_140_851, "Read(gui_thread { tid: 0 }) Stale"),
    (84_140_851, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (84_333_506, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (84_333_506, "Read(foreground_window) Stale"),
    (84_333_506, "Read(gui_thread { tid: 0 }) Stale"),
    (84_333_506, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (84_368_160, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (84_368_160, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (84_368_160, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (84_368_160, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (84_368_160, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (84_482_437, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (84_482_437, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (84_482_437, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (84_482_437, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (84_482_437, "Read(window { hwnd: Hwnd(17892962) }) Stale"),
    (81_008_244, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_008_244, "Read(foreground_window) Stale"),
    (81_008_244, "Read(gui_thread { tid: 0 }) Stale"),
    (81_008_244, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_189_999, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_189_999, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_189_999, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_189_999, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_189_999, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_508_790, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_508_790, "Read(foreground_window) Stale"),
    (81_508_790, "Read(gui_thread { tid: 0 }) Stale"),
    (81_508_790, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_715_951, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_715_951, "Read(foreground_window) Stale"),
    (81_715_951, "Read(gui_thread { tid: 0 }) Stale"),
    (81_715_951, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_747_251, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_747_251, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_747_251, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_747_251, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_747_251, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_822_749, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_822_749, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_822_749, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_822_749, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
    (81_822_749, "Read(window { hwnd: Hwnd(19530504) }) Stale"),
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

/// Replays to the end, and checks that no step missed anything.
fn every_step_replays(replay: &mut Replay, steps: u32) {
    let mut ended = Vec::new();
    while let Some(due) = replay.release() {
        if let What::End(end) = due.what {
            ended.push(end.n);
        }
    }
    assert_eq!(ended, Vec::from_iter(1..=steps));
    assert_eq!(missed(replay), []);
}

#[test]
fn every_step_of_switching_windows_replays() {
    every_step_replays(&mut replay(SWITCHING), 3);
    every_step_replays(&mut replay(SWITCHING_AGAIN), 3);
}

#[test]
fn every_step_of_notepad_caret_replays() {
    every_step_replays(&mut replay(CARET), 4);
    every_step_replays(&mut replay(CARET_AGAIN), 4);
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
        every_step_replays(&mut replay, 4);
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
    until(&mut replay, 42_728_133);
    let deferred = |line: &&String| line.contains("Core takes Deferred");
    assert_eq!(replay.trace.iter().filter(deferred).count(), 1);
    let mut passed = Vec::from_iter(replay.trace);
    passed.retain(|line| line.contains(" passed ") && line.as_str() > "42659941");
    let expected = [
        "42661202 passed Pass { vk: 162, extended: false, released: false }: Ok(())",
        "42667040 passed Pass { vk: 39, extended: true, released: false }: Ok(())",
        "42667040 passed Pass { vk: 39, extended: true, released: true }: Ok(())",
        "42667040 passed Pass { vk: 162, extended: false, released: true }: Ok(())",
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
    let missed = missed(&replay).into_iter();
    let missed = missed.map(|miss| (miss.step, miss.what, miss.why));
    let expected = (Some(1), Missed::Deed(release), Why::NotDone);
    assert_eq!(Vec::from_iter(missed), [expected]);
}

#[test]
fn each_press_cancels_speech_as_it_comes() {
    let mut replay = replay(CARET);
    while replay.release().is_some() {}
    let presses = [32_295_701, 42_661_202, 42_662_040, 53_095_924, 63_995_304];
    let cancels = presses.map(SimTime).into_iter().zip((1..).map(KeySeq::new));
    assert_eq!(replay.cancels, Vec::from_iter(cancels));
}

/// The focus's announcement keeps its subject until its `Ended`, and the
/// replay stops if one is left once no speech is held at its end.
#[test]
fn a_focus_announcement_ends_with_its_subject() {
    let mut replay = replay(&spoken(CARET, &[("announced", 540_000)]));
    let job = probe::Job::new("announces", |mut cx: Cx| async move {
        let focus = cx.read(|core| core.focus().focus_handle());
        cx.say_about(&focus.expect("Notepad is focused"), "announced");
        Ok(())
    });
    replay.probe(SimTime(33_000_000), job);
    while replay.release().is_some() {}
    let said = replay.said.iter().find(|said| said.words == "announced");
    assert!(!said.expect("it was said").cut, "heard in full");
    assert_eq!(replay.driver().dump().subjects(), 0);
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
                    ignored: BTreeSet::new(),
                });
            });
            Ok(())
        });
        replay.probe(SimTime(0), asks);
        every_step_replays(&mut replay, 3);
        for kind in wanted {
            assert!(told(&replay, kind), "{kind:?}");
        }
    }
}

#[test]
fn a_recordings_token_is_found_if_it_has_one() {
    for (world, scenario, expected) in [
        (SWITCHING, "switching_windows", "mxc2qb8f"),
        (SWITCHING_AGAIN, "switching_windows", "mxc2w7g1"),
        (CARET, "notepad_caret", "mxcd76uf"),
        (CARET_AGAIN, "notepad_caret", "mxcdazbf"),
    ] {
        assert_eq!(token(world, scenario), Ok(expected.to_owned()));
    }
    let both = format!("{CARET}{CARET_AGAIN}");
    for (world, tokens) in [(SWITCHING, "[]"), (&both, "[\"mxcd76uf\", \"mxcdazbf\"]")] {
        let error = token(world, "notepad_caret").expect_err("not one");
        assert!(error.ends_with(tokens), "{error}");
    }
}

const NVDA: &str = include_str!(
    "../../verbatim-core-rewrite/src/features/editable_text/scenarios/notepad_caret/nvda.txt"
);

/// The first run of `notepad_caret`, as if NVDA had said `nvda`.
fn run(nvda: &str) -> Run {
    Run::new("notepad_caret", 1, CARET, nvda).expect("a run")
}

/// The steps that fail in a report.
fn failed(report: &Result<String, String>) -> Vec<&str> {
    let report = report.as_ref().err();
    let lines = report.into_iter().flat_map(|report| report.lines());
    let failed = lines.filter_map(|line| line.strip_prefix("FAILED notepad_caret, world 1, "));
    failed.collect()
}

/// The same steps as NVDA's, in which it said nothing.
fn silent() -> Run {
    let headings = NVDA.lines().filter(|line| line.starts_with("step "));
    let steps = headings.map(|heading| format!("{heading}\nnothing\n"));
    run(&steps.collect::<String>())
}

const STEPS: [&str; 4] = [
    "step 1: press rightarrow",
    "step 2: press control+rightarrow",
    "step 3: press downarrow",
    "step 4: press home",
];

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

/// What is said before the first step is in none, and the second step's key
/// cuts the first's last words.
#[test]
fn a_step_that_says_something_else_fails_with_both_speeches() {
    let title = "verbatim-e2e-notepad_caret-mxcd76uf.txt - Notepad";
    let said = [
        ("setup", 300_000),
        (title, 3_000_000),
        ("l", 60_000),
        ("long", 240_000),
    ];
    let mut replay = replay(&spoken(CARET, &said));
    for (at, said) in [
        (32_000_000, "setup"),
        (33_000_000, title),
        (42_500_000, "l"),
        (42_600_000, "long"),
    ] {
        let job = probe::Job::new("says", move |mut cx: Cx| async move {
            cx.say(said);
            Ok(())
        });
        replay.probe(SimTime(at), job);
    }
    while replay.release().is_some() {}
    let report = run(NVDA).judge(&replay, None);
    assert_eq!(failed(&report), STEPS);
    let expected = CARET_MISSES[0].to_owned()
        + "FAILED notepad_caret, world 1, step 1: press rightarrow
NVDA, run 1:
  say l
Verbatim:
  say verbatim-e2e-notepad_caret-{run}.txt - Notepad
  say l
  cut long
trace: target/scenario-replay/notepad_caret/world-1.log
";
    let report = report.expect_err("it fails");
    assert!(report.starts_with(&expected), "{report}");
    assert_eq!(failed(&silent().judge(&replay, None)), STEPS[..1]);
}

/// What `holding` has Verbatim say in `notepad_caret`'s first run, each with
/// a length.
const CARETS: [(&str, u64); 4] = [
    ("0 0 1", 300_000),
    ("1 1 6", 300_000),
    ("6 6 23", 360_000),
    ("23 23 17", 480_000),
];

#[test]
fn speech_equal_to_nvdas_passes() {
    let mut replay = holding(&spoken(CARET, &CARETS));
    while replay.release().is_some() {}
    let said = ["0 0 1", "1 1 6", "6 6 23", "23 23 17"].into_iter();
    let steps = STEPS.into_iter().zip(said);
    let steps = steps.map(|(heading, said)| format!("{heading}\nsay {said}\n"));
    let nvda: String = steps.collect();
    let report = run(&nvda).judge(&replay, None);
    let passed = CARET_MISSES[0].to_owned() + "passed notepad_caret, world 1\n";
    assert_eq!(report, Ok(passed));
    for other in ["cut 6 6 23", "say 6 6 24"] {
        let nvda = nvda.replace("say 6 6 23", other);
        assert_eq!(failed(&run(&nvda).judge(&replay, None)), [STEPS[2]]);
    }
}

/// Words NVDA never said have no length to be said for, and fail their step
/// however the step's speech compares; before the first step they fail the run.
#[test]
fn speech_the_recording_cannot_time_fails_its_step() {
    let mut replay = replay(CARET);
    for (at, said) in [(31_000_000, "early"), (32_767_000, "unheard")] {
        let job = probe::Job::new("says", move |mut cx: Cx| async move {
            cx.say(said);
            Ok(())
        });
        replay.probe(SimTime(at), job);
    }
    while replay.release().is_some() {}
    let nvda = NVDA.replace("say l", "say unheard");
    let report = run(&nvda).judge(&replay, None).expect_err("it fails");
    let expected = CARET_MISSES[0].to_owned()
        + "FAILED notepad_caret, world 1, before step 1: speech: \
                    the recording has no request \"early\" left
FAILED notepad_caret, world 1, step 1: press rightarrow
NVDA, run 1:
  say unheard
Verbatim:
  cut unheard
speech: the recording has no request \"unheard\" left
";
    assert!(report.starts_with(&expected), "{report}");
}

#[test]
fn spaces_in_a_row_are_judged_as_one_and_printed_as_they_are() {
    let mut replay = holding(&spoken(CARET, &CARETS));
    while replay.release().is_some() {}
    for said in &mut replay.said {
        said.words = said.words.replace("6 6", "6   6");
    }
    let said = ["0 0  1", "1 1 6", "6 6 23", "23 23 17"].into_iter();
    let steps = STEPS.into_iter().zip(said);
    let steps = steps.map(|(heading, said)| format!("{heading}\nsay {said}\n"));
    let nvda: String = steps.collect();
    let report = run(&nvda).judge(&replay, None);
    let passed = CARET_MISSES[0].to_owned() + "passed notepad_caret, world 1\n";
    assert_eq!(report, Ok(passed));

    let nvda = nvda.replace("0 0  1", "0 0  2").replace("6 6 23", "66 23");
    let report = run(&nvda).judge(&replay, None);
    assert_eq!(failed(&report), [STEPS[0], STEPS[2]]);
    let report = report.expect_err("it fails");
    for speech in [
        "  say 0 0  2\nVerbatim:\n  say 0 0 1\n",
        "  say 66 23\nVerbatim:\n  say 6   6 23\n",
    ] {
        assert!(report.contains(speech), "{report}");
    }
}

#[test]
fn a_line_that_waits_for_a_piece_of_verbatim_is_printed_as_not_judged() {
    const NVDA: &str = include_str!(
        "../../verbatim-core-rewrite/src/features/focus/scenarios/switching_windows/nvda.txt"
    );
    let run = Run::new("switching_windows", 1, SWITCHING, NVDA).expect("a run");
    let report = run.judge(&replay(SWITCHING), None);
    let report = report.expect_err("it fails");
    let expected = "not judged: switching_windows, world 1, step 1: press downarrow, then close: \
                    cut This line goes on for long enough to be playing when another window \
                    comes forward\n";
    assert!(report.starts_with(expected), "{report}");
    assert_eq!(report.matches("not judged").count(), 1, "{report}");
}

#[test]
fn a_miss_fails_its_step_and_a_keys_every_later_one() {
    let mut replay = replay(CARET);
    for now in [20_000_000, 53_700_000] {
        until(&mut replay, now);
        let unread = ElementId("1.2.3".to_owned());
        let mut server = replay.server.borrow_mut();
        assert!(server.runtime_id(SimTime(now), unread).is_err());
    }
    while replay.release().is_some() {}
    let report = silent().judge(&replay, None);
    assert_eq!(failed(&report), [STEPS[2]]);
    let report = report.expect_err("it fails");
    assert!(report.starts_with("notepad_caret, world 1, before step 1: missing from"));
    assert!(report.contains("\nmissing from the recording: at 53.700 s, "));

    // The loop never sees the release of the third step's key.
    let mut replay = self::replay(CARET);
    until(&mut replay, 53_095_924);
    while replay
        .server
        .borrow_mut()
        .next(SimTime(53_097_375))
        .is_some()
    {}
    while replay.release().is_some() {}
    assert_eq!(failed(&silent().judge(&replay, None)), STEPS[2..]);
}

#[test]
fn a_stopped_run_fails_the_step_it_stopped_in() {
    let mut replay = replay(CARET);
    until(&mut replay, 20_000_000);
    let report = silent().judge(&replay, Some("why"));
    assert_eq!(failed(&report), STEPS[..1]);
    until(&mut replay, 43_500_000);
    let report = silent().judge(&replay, Some("why"));
    assert_eq!(failed(&report), [STEPS[1]]);
    // No later step ran, so none is compared.
    assert_eq!(failed(&run(NVDA).judge(&replay, Some("why"))), STEPS[..2]);
    let report = report.expect_err("it fails");
    assert!(report.contains("\nthe run stopped: why\n"), "{report}");
    let later = STEPS[2..].iter();
    let later = later.map(|step| format!("not judged: notepad_caret, world 1, {step}\n"));
    assert!(report.ends_with(&later.collect::<String>()), "{report}");
}

/// The element has a newer read, which does not count until the next key is
/// passed.
#[test]
fn an_events_sender_always_has_its_runtime_id() {
    const SELECTED: u64 = 83_934_306;
    let mut replay = replay(SWITCHING);
    until(&mut replay, SELECTED);
    assert_eq!(missed(&replay), []);
    let sender = ElementId("6316.431171456.0".to_owned());
    let id = replay
        .server
        .borrow_mut()
        .runtime_id(SimTime(SELECTED), sender);
    assert_eq!(id, Ok(vec![6316, 431_171_456, 0]));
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
/// as long after its key as Notepad took: 5 to 13 ms, but 54 ms for the
/// second run's first key. The clock's name changes meanwhile too, which is
/// not the text's.
#[test]
fn a_watched_text_tells_each_move_of_its_caret_and_nothing_else() {
    for (world, delays) in [
        (CARET, [11_443, 10_384, 8_648, 5_446]),
        (CARET_AGAIN, [54_310, 12_387, 7_538, 7_806]),
    ] {
        let mut replay = replay(world);
        every_step_replays(&mut replay, 4);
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
    every_step_replays(&mut replay, 4);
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
            assert!(focus.node().is_some());
            let reads = focus.reads();
            let name = reads.first().and_then(|read| read.name());
            assert_eq!(name.map(String::as_str), Some("Inner"));
        }
        while replay.release().is_some() {}
        assert_eq!(missed(&replay), []);
    }
}

/// File Explorer's vertical scroll bar, its own window, tells each value it
/// scrolls to as Down Arrow is held in the folder.
#[test]
fn a_changed_property_is_told_with_its_value() {
    const FROM: u64 = 75_000_000;
    for (world, bar, told) in [
        (SWITCHING, 18_416_406, [83_924_955, 84_434_848, 84_496_002]),
        (
            SWITCHING_AGAIN,
            15_336_490,
            [81_245_358, 81_775_925, 81_837_194],
        ),
    ] {
        let mut replay = replay(world);
        let explorer = in_front(&replay, FROM);
        let subject = Subject::Window {
            which: WindowOf::Handle(WindowHandle(bar)),
            backend: Backend::Uia,
            visible: false,
        };
        let watched = watch(&mut replay, FROM, explorer, subject);
        until(&mut replay, 90_000_000);
        let told = told
            .into_iter()
            .zip([61.0, 150.0, 250.0])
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
/// Core cuts and enters its window; holding Down Arrow enters nothing; Notepad
/// in front is cut and entered again.
#[test]
fn switching_windows_commits_each_focus_and_enters_what_it_did_not_meet() {
    for world in [SWITCHING, SWITCHING_AGAIN] {
        let mut replay = replay(world);
        every_step_replays(&mut replay, 3);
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
        every_step_replays(&mut replay, 4);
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
    const MOVED: u64 = 32_987_296;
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
/// job. The held step runs none: its foci are read only from its end, which
/// these recordings did not read again (the held-step limit).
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
        every_step_replays(&mut replay, 3);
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
    assert_eq!(missed(&replay), []);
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
    every_step_replays(&mut replay, 3);
    let ended = |line: &&String| {
        line.contains("Core takes") && line.contains("end: Msaa(WindowHandle(2361460))")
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
    for (world, box_window) in [(SWITCHING, 2_230_500), (SWITCHING_AGAIN, 6_424_772)] {
        let mut replay = replay(world);
        while let Some(due) = replay.release()
            && !matches!(due.what, What::Step(_))
        {}
        assert_eq!(missed(&replay), []);
        assert!(told(&replay, EventKind::MsaaFocus));
        let core = replay.records();
        let focus = core.focus();
        let window = focus.window().map(|window| window.handle);
        assert_eq!(window, Some(verbatim_model::WindowHandle(box_window)));
        assert!(focus.node().is_some());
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
        let passed = format!(
            "{}passed notepad_caret, world {number}\n",
            CARET_MISSES[number - 1]
        );
        assert_eq!(run.judge(&replay, None), Ok(passed));
    }
}

const REVIEW: &str = recording!("review/scenarios/review_word/world-1");

/// Has Verbatim say `words` at `at`, and gives when its utterance ended, if
/// it ended in the replay, and whether it was cut.
fn heard_for(world: &str, at: u64, words: &'static str) -> (Option<u64>, bool) {
    let mut replay = replay(world);
    let job = probe::Job::new("says", move |mut cx: Cx| async move {
        cx.say(words);
        Ok(())
    });
    replay.probe(SimTime(at), job);
    until(&mut replay, at + 10_000_000);
    let said = replay.said.iter().find(|said| said.words == words);
    let cut = said.expect("it was said").cut;
    (when(&replay, at, "Ended {").first().copied(), cut)
}

/// NVDA asked for its window's title as it is written, and its symbol
/// processing gave its synthesizer "dot txt" for ".txt", so the title lasts
/// as long as that utterance took, from its giving to its end.
#[test]
fn a_request_nvda_reworded_lasts_as_long_as_its_utterance_took() {
    const AT: u64 = 25_000_000;
    let title = "verbatim-e2e-notepad_caret-mxcd76uf.txt - Notepad";
    let (ended, cut) = heard_for(CARET, AT, title);
    assert!(!cut);
    assert_eq!(ended, Some(AT + (20_199_199 - 15_876_373)));
}

/// NVDA spelt "beta" in five utterances, one a character and the last
/// empty, all of one request, which lasts as long as they took in all.
#[test]
fn a_spelt_request_lasts_as_long_as_all_its_utterances_took() {
    const AT: u64 = 60_000_000;
    let (ended, cut) = heard_for(REVIEW, AT, "b e t a");
    assert!(!cut);
    let utterances = [
        49_195_623 - 48_923_645,
        49_451_548 - 49_211_488,
        49_719_404 - 49_464_534,
        49_991_700 - 49_735_675,
        50_008_179 - 50_007_534,
    ];
    assert_eq!(ended, Some(AT + utterances.iter().sum::<u64>()));
}
