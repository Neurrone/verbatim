//! The startup focus job and the return to the user's desktop, each reading the
//! focus as NVDA's `objectWithFocus`.

mod plain;
mod replaced;
mod told;

use std::time::Duration;

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::synth::ids;
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::{Done, Missing, Results, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{
    ListenerTell, Outcome, ProcessKey, PropertyRead, PropertySet, WinEvent, fixtures,
};
use verbatim_settings::{ConfigValue, SpeechConfig};

use super::APP;
use super::drain::{SWITCHED, answers_object, under_top};
use super::rig::{Did, Rig};
use crate::features::{EnteredRead, FocusedRead};
use crate::machinery::work::{FocusWindowRead, WorkDone};
use crate::{Input, Peer};

/// The work that reads the window NVDA's `objectWithFocus` starts from.
pub(super) const READS: &str = "work FocusWindow(Focus)";

/// The application's outpost taken from the pool, asked for the focus
/// alone, and the pool filled again.
pub(super) const FOCUS_READ: [&str; 4] = ["open 40", "assign 40", "ask 40 Read", "launch Outpost"];

/// The application answers the read of the object with the focus with
/// the object of `ids`, focused, as node `number`: its job then reads that
/// node and its ancestry, answered with no ancestors walked: what Core did
/// then.
#[track_caller]
fn draws(rig: &mut Rig, number: u64, ids: verbatim_model::objects::MsaaIds) -> Did {
    let candidate = vec![Done::Read(super::msaa::candidate(number, ids, true))];
    assert_eq!(
        super::msaa::answers(rig, candidate),
        ["ask 40 Read Ancestors"]
    );
    answers_object(rig, number, ids)
}

/// How long after a return to the user's desktop its job runs: NVDA's 200
/// ms, then the delayed pump that `callLater`'s queued function asks for.
const RETURN: Duration = Duration::from_millis(210);

/// A millisecond short of [`RETURN`].
const SHORT: Duration = Duration::from_millis(209);

/// The shell answers the focus window's work with `read`: what Core did.
#[track_caller]
pub(super) fn answered(rig: &mut Rig, read: FocusWindowRead) -> Did {
    let number = rig.work.take().expect("the work was begun");
    rig.step(Input::worked(number, Some(WorkDone::FocusWindow(read))))
}

/// The startup job's read of the window, begun, finds it gone, twice: it
/// ends with nothing queued, and the queue is free.
#[track_caller]
pub(super) fn finds_none(rig: &mut Rig) {
    assert_eq!(answered(rig, FocusWindowRead::Gone), [READS]);
    answered(rig, FocusWindowRead::Gone).nothing();
    assert_eq!(rig.decided(), ["no object Gone", "no object Gone"]);
}

/// A console window whose host cannot be read gives no object, logged as
/// such, not as a window gone or one no program serves.
#[test]
fn a_console_whose_host_is_unread_gives_no_object() {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    let unread = FocusWindowRead::ConsoleHostUnread(WindowHandle::of::<9>());
    answered(&mut rig, unread).nothing();
    assert_eq!(rig.decided(), ["no object ConsoleHostUnread"]);
}

/// The application's window 9, of class `class`, served by the
/// application's run.
pub(super) fn program(class: &str) -> FocusWindowRead {
    let mut facts = under_top(9);
    facts.window.class = verbatim_model::class::Class::of(class);
    FocusWindowRead::Program {
        facts,
        program: ProcessKey::Run(fixtures::RUN),
    }
}

/// Core with its children up, its listener's filters set and its hook
/// installed, the startup focus job begun: what Core did.
pub(super) fn started() -> (Rig, Did) {
    let mut rig = Rig::pooled();
    rig.listening();
    let did = rig.step(Input::Hooked);
    (rig, did)
}

/// The startup job reads the window, and once more when it has just gone;
/// gone twice gives no object, with no third read: Core stays unready until a
/// focus is committed.
#[test]
fn the_startup_reads_the_focus_window_once_readiness_but_the_focus_holds() {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(
        rig.starts().last().map(String::as_str),
        Some("initial focus, no event, nowhere")
    );
    finds_none(&mut rig);
    rig.pass(Duration::from_secs(1)).nothing();
    assert!(!rig.reducer.status().ready());
    rig.step(Input::Hooked).nothing();
}

/// A window gone at the startup's first read is followed by one more, whose
/// answer is judged as the first's: here the desktop window, which is read
/// when no window is in front.
#[test]
fn a_window_gone_at_startup_is_read_once_more() {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, FocusWindowRead::Gone), [READS]);
    let desktop = FocusWindowRead::Desktop(WindowHandle::of::<1>());
    assert_eq!(answered(&mut rig, desktop), ["ask Listener Read"]);
    let did = rig.answer(Peer::Listener, plain_candidate(1, "#32769"));
    assert_eq!(did, ["ask Listener Read Ancestors"]);
    let did = rig.answer(Peer::Listener, plain_read(1, "#32769", ""));
    let committed = [
        "work FocusWindow(Foreground)",
        "ready",
        "stop all speech",
        "say Desktop Window",
    ];
    assert_eq!(did, committed);
    assert_eq!(rig.decided(), ["no object Gone"]);
}

/// A window that goes after the shell's read at startup, during its
/// application's read or the plain read, is followed by one more read, and a
/// second one gone by none. A reader that ended says nothing of its window, so
/// no read follows it.
#[test]
fn a_window_that_goes_during_its_read_at_startup_is_read_once_more() {
    let missing = || super::inputs::answered([StepOutcome::NotThere(Missing::Object)]);
    let hung = || FocusWindowRead::Hung(WindowHandle::of::<9>());

    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, program("RAIL_WINDOW")), FOCUS_READ);
    assert_eq!(rig.answer(APP, missing()), [READS]);
    assert_eq!(answered(&mut rig, hung()), ["ask Listener Read"]);
    rig.answer(Peer::Listener, missing()).nothing();
    let gone = "no object Unread(Step(NotThere))";
    assert_eq!(rig.decided(), [gone, gone]);

    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, hung()), ["ask Listener Read"]);
    assert_eq!(rig.answer(Peer::Listener, missing()), [READS]);
    answered(&mut rig, FocusWindowRead::Gone).nothing();
    assert_eq!(rig.decided(), [gone, "no object Gone"]);

    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, program("RAIL_WINDOW")), FOCUS_READ);
    rig.answer(APP, Outcome::Ended).nothing();
    let ended = "no object Unread(Unanswered(ReaderEnded))";
    assert_eq!(rig.decided(), [ended]);
}

/// A focus queued before the startup job's turn leaves it nothing to do, as
/// `_setInitialFocus` returns when `lastQueuedFocusObject` is set.
#[test]
fn a_focus_queued_first_leaves_the_startup_job_nothing_to_read() {
    let mut rig = Rig::pooled();
    rig.listening();
    rig.change(|core| {
        use crate::machinery::queue::last_focus::{
            CaretEvents, CaretTarget, LastQueuedFocus, QueuedObject,
        };
        let queued = QueuedObject::unnamed(
            verbatim_model::WindowHandle::of::<8>(),
            None,
            CaretTarget::Judged(CaretEvents::Takes),
        );
        LastQueuedFocus::set(core, queued);
    })
    .nothing();
    rig.step(Input::Hooked).nothing();
}

/// A program's UI Automation window: its outpost is asked for its focused
/// element with the ancestors, which joins as the last queued focus and is
/// committed, after which Core says it is ready.
#[test]
fn a_ui_automation_window_has_its_programs_focus_read_and_committed() {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    let did = answered(&mut rig, program("RAIL_WINDOW"));
    assert_eq!(did, FOCUS_READ);
    let asked = rig.read.take().expect("a read was asked");
    assert!(asked.contains("Focus"), "{asked}");
    let ids = super::drain::ids(9, -4, 0);
    let did = draws(&mut rig, 20, ids);
    assert_eq!(
        did,
        [
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say c20"
        ]
    );
    assert!(rig.read(|core| core.queue.last_focus().is_set()));
}

/// The same, whose read of whether its text can be selected fails: NVDA makes no
/// object of it (`nvda/source/NVDAObjects/UIA/__init__.py` 1484), so no focus is
/// committed.
#[test]
fn a_programs_focus_whose_text_selection_is_not_read_is_not_committed() {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, program("RAIL_WINDOW")), FOCUS_READ);
    let ids = super::drain::ids(9, -4, 0);
    let candidate = vec![Done::Read(super::msaa::candidate(20, ids, true))];
    assert_eq!(
        super::msaa::answers(&mut rig, candidate),
        ["ask 40 Read Ancestors"]
    );
    let failed = PropertyRead {
        id: PropertyId::TextCanBeSelected,
        value: Err(verbatim_protocol::peer::AppFailure::TimedOut),
    };
    let read = super::inputs::identified(20, 9, super::inputs::control_of(20, [failed]));
    let walked = super::inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
    super::msaa::answers(&mut rig, vec![Done::Read(read), walked]).nothing();
    assert_eq!(super::inputs::reacted(&mut rig), []);
    let gave_up = "gave up focus after waiting: GaveUp(Step(Failed(Call(TimedOut))))";
    assert_eq!(rig.decided(), [gave_up]);
}

/// A recorded run's announcement is owed to the first focus: said after
/// that focus's cancel and before its speech, so nothing cuts it, and
/// owed no more.
#[test]
fn the_recordings_announcement_is_said_after_the_first_focus_cancel_and_before_its_speech() {
    let mut rig = Rig::pooled();
    rig.reducer
        .announce_recording(verbatim_model::Message::RecordingVideoEnabled);
    rig.listening();
    let did = rig.step(Input::Hooked);
    assert_eq!(did, [READS]);
    let did = answered(&mut rig, program("RAIL_WINDOW"));
    assert_eq!(did, FOCUS_READ);
    rig.read.take().expect("a read was asked");
    let ids = super::drain::ids(9, -4, 0);
    let did = draws(&mut rig, 20, ids);
    assert_eq!(
        did,
        [
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say RecordingVideoEnabled",
            "say c20"
        ]
    );
}

/// A synthesizer that could not be started is owed to the first focus too:
/// said once, after the recording's announcement and before the focus, and
/// nothing is cut for it.
#[test]
fn a_synthesizer_not_started_is_said_once_after_the_recordings_announcement() {
    let mut rig = unanswered();
    rig.reducer
        .announce_recording(verbatim_model::Message::RecordingEnabled);
    rig.listening();
    rig.step(super::effects::runs(fixtures::request(1), ids::ESPEAK))
        .nothing();
    let did = rig.step(Input::Hooked);
    assert_eq!(did, [READS]);
    let did = answered(&mut rig, program("RAIL_WINDOW"));
    assert_eq!(did, FOCUS_READ);
    rig.read.take().expect("a read was asked");
    let ids = super::drain::ids(9, -4, 0);
    let did = draws(&mut rig, 20, ids);
    assert_eq!(
        did,
        [
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say RecordingEnabled",
            FELL_BACK,
            "say c20"
        ]
    );
    assert!(rig.read(|core| core.reducer.owes_nothing()));
}

/// Speech's settings with `chosen`, each named synthesizer with a rate.
fn choosing(chosen: Option<&str>, rates: &[(&str, i32)]) -> SpeechConfig {
    let rate = |rate| ("rate".to_owned(), ConfigValue::Integer(rate));
    let synths = rates
        .iter()
        .map(|(id, set)| ((*id).to_owned(), [rate(i64::from(*set))].into()));
    SpeechConfig {
        synthesizer: chosen.map(str::to_owned),
        synth_settings: synths.collect(),
        ..SpeechConfig::default()
    }
}

/// Core asks once, before all else, for the chosen synthesizer, or eSpeak NG
/// when none is chosen, then eSpeak NG and `OneCore`, each once with its own
/// settings, one Verbatim has not among them.
#[test]
fn core_asks_first_and_once_for_the_chosen_synthesizer_and_the_two_it_falls_back_to() {
    let rates = [("absent", 10), ("espeak", 20), ("onecore", 30)];
    for (chosen, asks) in [
        (
            None,
            "apply speech espeak rate Number(20), onecore rate Number(30)",
        ),
        (
            Some(ids::ESPEAK),
            "apply speech espeak rate Number(20), onecore rate Number(30)",
        ),
        (
            Some(ids::ONECORE),
            "apply speech onecore rate Number(30), espeak rate Number(20)",
        ),
        (
            Some("absent"),
            "apply speech absent rate Number(10), espeak rate Number(20), onecore rate Number(30)",
        ),
    ] {
        let mut rig = Rig::starting_pooled(choosing(chosen, &rates)).pool_up(asks);
        rig.step(Input::Time).nothing();
    }
}

/// The first request says whether the silence speech starts with is left out,
/// as the settings file does.
#[test]
fn core_asks_for_speech_that_keeps_its_leading_silence_where_the_file_says() {
    let speech = SpeechConfig {
        trim_leading_silence: false,
        ..SpeechConfig::default()
    };
    Rig::starting_pooled(speech).pool_up("apply speech espeak, onecore, not trimmed");
}

/// Core with `OneCore` chosen, whose ask for it is not yet answered.
fn unanswered() -> Rig {
    let mut rig = Rig::starting_pooled(choosing(Some(ids::ONECORE), &[]));
    rig.synthesizer = super::rig::Synthesizer::Awaited;
    rig.pool_up("apply speech onecore, espeak")
}

/// What Core says when `OneCore` was chosen and eSpeak NG runs.
const FELL_BACK: &str =
    "say SynthesizerNotStarted { chosen: SynthId(\"onecore\"), used: SynthId(\"espeak\") }";

/// An answer that names another synthesizer than the first asked for is said:
/// owed to the first focus when none is committed yet, and once one is, in the
/// queue's turn, cutting nothing. The one asked for says nothing.
#[test]
fn a_synthesizer_fallen_back_to_is_said_before_the_first_focus_or_in_turn_after_it() {
    for (before, runs, said) in [
        (true, ids::ESPEAK, true),
        (true, ids::ONECORE, false),
        (false, ids::ESPEAK, true),
        (false, ids::ONECORE, false),
    ] {
        let mut rig = unanswered();
        let answer = super::effects::runs(fixtures::request(1), runs);
        rig.listening();
        let mut answer = Some(answer);
        if before {
            rig.step(answer.take().expect("once")).nothing();
            assert_eq!(rig.read(|core| core.reducer.owes_nothing()), !said);
        }
        assert_eq!(rig.step(Input::Hooked), [READS]);
        assert_eq!(answered(&mut rig, program("RAIL_WINDOW")), FOCUS_READ);
        rig.read.take().expect("a read was asked");
        let did = draws(&mut rig, 20, super::drain::ids(9, -4, 0));
        let mut expected = vec!["work FocusWindow(Foreground)"];
        // Core is not ready before its synthesizer runs.
        expected.extend(before.then_some("ready"));
        expected.push("stop all speech");
        expected.extend((before && said).then_some(FELL_BACK));
        expected.push("say c20");
        assert_eq!(did, expected, "{runs}");
        if let Some(answer) = answer {
            assert_eq!(rig.step(answer), ["ready"]);
            let turn = rig.pass(Duration::from_millis(10));
            let expected: Vec<_> = said.then_some(FELL_BACK).into_iter().collect();
            assert_eq!(turn, expected, "{runs}");
        }
    }
}

/// An answer to no request Core awaits, of another number or a second one, is
/// late and says nothing.
#[test]
fn an_answer_about_speech_that_core_does_not_await_is_late() {
    let mut rig = unanswered();
    let answer = |of| super::effects::runs(fixtures::request(of), ids::ESPEAK);
    rig.step(answer(9)).nothing();
    assert_eq!(rig.decided(), ["late 9"]);
    assert!(rig.read(|core| core.reducer.owes_nothing()));
    rig.step(answer(1)).nothing();
    // One that comes once a synthesizer runs is judged in its job's turn.
    rig.step(answer(1)).nothing();
    rig.pass(Duration::from_millis(10)).nothing();
    assert_eq!(rig.decided(), ["late 1"]);
}

/// What the shell has said is said by a job of its own, in the queue's turn and
/// cutting nothing.
#[test]
fn a_message_of_the_shells_is_said_in_turn() {
    let mut rig = Rig::pooled();
    rig.step(Input::Say(verbatim_model::Message::RecordingStopped))
        .nothing();
    // The pump it asked for, as `queueHandler.queueFunction` asks.
    let did = rig.pass(Duration::from_millis(10));
    assert_eq!(did, ["say RecordingStopped"]);
}

/// A Word document with the focus at startup is judged a Word document by
/// its own class name, read with it, as NVDA chooses `WordDocument` for
/// the element (`NVDAObjects/UIA/__init__.py` 1264 to 1273): an input
/// method's MSAA caret events on it are then dropped (#12855).
#[test]
fn a_word_document_with_the_focus_at_startup_ignores_msaa_caret_events() {
    use crate::machinery::queue::last_focus::CaretEvents;
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, program("RAIL_WINDOW")), FOCUS_READ);
    rig.read.take().expect("a read was asked");
    let given = [
        (PropertyId::Role, PropertyValue::Role(Role::Document)),
        (PropertyId::HasTextPattern, PropertyValue::Flag(true)),
        (
            PropertyId::ClassName,
            PropertyValue::Text("_WwG".to_owned()),
        ),
    ];
    let given = given.map(|(id, value)| super::inputs::has(id, value));
    let candidate = super::inputs::answers::<crate::features::CandidateRead>(given.clone());
    let candidate = super::inputs::identified(20, 9, candidate);
    let asked = super::msaa::answers(&mut rig, vec![Done::Read(candidate)]);
    assert_eq!(asked, ["ask 40 Read Ancestors"]);
    let read = super::inputs::identified(20, 9, super::inputs::control_of(20, given));
    let walk = super::inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
    let read = super::inputs::committed_read(read);
    let did = super::msaa::answers(&mut rig, vec![read, walk]);
    let did = super::inputs::with_text_read(&mut rig, did, "alpha");
    assert_eq!(
        did,
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say c20 Document alpha"
        ]
    );
    let caret = rig.read(|core| {
        core.queue
            .last_focus()
            .caret_target()
            .and_then(|(caret, _)| caret.judged())
    });
    assert_eq!(caret, Some(CaretEvents::IgnoresWordDocument));
}

/// A program's MSAA window: its client object is read with its `accFocus`
/// chain followed, by its event ids.
#[test]
fn an_msaa_window_has_its_client_objects_focus_chain_read() {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, program("Edit")), FOCUS_READ);
    let asked = rig.read.take().expect("a read was asked");
    let ids = super::drain::ids(9, -4, 0);
    assert!(asked.contains(&format!("{ids:?}")), "{asked}");
    assert!(asked.contains("FocusChain"), "{asked}");
    // The client object, focused, is committed and said at its turn.
    let did = draws(&mut rig, 20, ids);
    assert_eq!(
        did,
        [
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say c20"
        ]
    );
}

/// The desktop's third icon of five with the focus at startup: its read
/// answered with the desktop's list above it, the list is entered and said,
/// then the item with its place, as NVDA says "Desktop list" then "Recycle
/// Bin 3 of 5" (`speech/speech.py` 2180 to 2192 for the place).
#[test]
fn the_desktops_item_at_startup_says_the_desktop_list_then_the_item_and_its_place() {
    use verbatim_model::objects::ProviderAnswer;
    use verbatim_model::{State, StateSet};
    use verbatim_protocol::peer::PropertyReads;

    use crate::features::FocusedRead;
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, program("SysListView32")), FOCUS_READ);
    // The list view's window has no provider of its own: it is read
    // through MSAA, from its client object's focus.
    let has = |id, value| PropertyRead {
        id,
        value: Ok(Some(value)),
    };
    rig.read.take().expect("the probe was asked");
    let probe = super::inputs::probe(9, ProviderAnswer::NoProvider, rig.now.0);
    let probe = has(PropertyId::UiaProvider, PropertyValue::Probe(probe));
    let probe = fixtures::msaa_read(50, 9, PropertyReads(vec![probe]));
    let did = super::msaa::answers(&mut rig, vec![Done::Read(probe)]);
    assert_eq!(did, ["ask 40 Read"]);
    let asked = rig.read.take().expect("a read was asked");
    assert!(asked.contains("FocusChain"), "{asked}");
    let ids = super::drain::ids(9, -4, 3);
    let candidate = vec![Done::Read(super::msaa::candidate(20, ids, true))];
    assert_eq!(
        super::msaa::answers(&mut rig, candidate),
        ["ask 40 Read Ancestors"]
    );
    let text = |text: &str| PropertyValue::Text(text.to_owned());
    let focused = StateSet::new()
        .with(State::Focusable)
        .with(State::Focused)
        .with(State::Selectable)
        .with(State::Selected);
    let item = super::inputs::answers::<FocusedRead>([
        has(PropertyId::Name, text("Recycle Bin")),
        has(PropertyId::Role, PropertyValue::Role(Role::ListItem)),
        has(PropertyId::States, PropertyValue::States(focused)),
        has(PropertyId::PositionInSet, PropertyValue::Count(3)),
        has(PropertyId::SetSize, PropertyValue::Count(5)),
    ]);
    let item = super::inputs::addressed(fixtures::node_read(20, 9, item), ids);
    let list = super::inputs::answers::<FocusedRead>([
        has(PropertyId::Name, text("Desktop")),
        has(PropertyId::Role, PropertyValue::Role(Role::List)),
    ]);
    let list = super::inputs::addressed(
        fixtures::node_read(21, 9, list),
        super::drain::ids(9, -4, 0),
    );
    let answers = vec![
        super::inputs::committed_read(item),
        super::inputs::walk(vec![list], ReaderCrossingWalkEnd::Exhausted),
    ];
    assert_eq!(
        super::msaa::answers(&mut rig, answers),
        [
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say Desktop List",
            "say Recycle Bin 3 of 5"
        ]
    );
}

/// A hung window in front at startup, with no ghost, is read plain, its
/// application not asked (ADR 0003, "A frozen window"), and said with the
/// windows above it, which Core reads one by one: NVDA's three events in the
/// capture of 2026-12-24, "hungwin title window", "middle pane window" and
/// "inner child window".
#[test]
fn a_hung_window_at_startup_is_read_plain_and_said_with_the_windows_above_it() {
    let above = |handle| ReaderCrossingWalkEnd::PlainFrom(WindowHandle::new(handle).unwrap());
    let top = ReaderCrossingWalkEnd::Exhausted;
    let class = "VerbatimHungStart";
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    let hung = FocusWindowRead::Hung(WindowHandle::of::<9>());
    assert_eq!(answered(&mut rig, hung), ["ask Listener Read"]);
    let asked = ["ask Listener Read Ancestors"];
    let did = rig.answer(Peer::Listener, plain_candidate(9, class));
    assert_eq!(did, asked);
    let focus = plain_read_below::<FocusedRead>(9, class, "inner child", above(8));
    assert_eq!(rig.answer(Peer::Listener, focus), asked);
    let middle = plain_read_below::<EnteredRead>(8, class, "middle pane", above(7));
    assert_eq!(rig.answer(Peer::Listener, middle), asked);
    let title = plain_read_below::<EnteredRead>(7, class, "hungwin title", top);
    let did = rig.answer(Peer::Listener, title);
    let committed = [
        "work FocusWindow(Foreground)",
        "ready",
        "stop all speech",
        "say hungwin title Window",
        "say middle pane Window",
        "say inner child Window",
    ];
    assert_eq!(did, committed);
    assert_eq!(rig.decided(), [""; 0]);
}

/// The return from another desktop and the fake focus after a menu's end read
/// a hung window plain and say it, its application not asked, as the startup
/// does: NVDA's `objectWithFocus` serves all three. The menu's end is the
/// capture of 2026-12-24, "hungwin title window".
#[test]
fn a_hung_window_at_the_return_or_a_menus_end_is_read_plain_and_said() {
    let said = [
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say hungwin title Window",
    ];
    let ways: [(fn() -> Rig, Duration); 2] = [(returned, RETURN), (menu_ended, FAKE)];
    for (begun, due) in ways {
        let mut rig = begun();
        assert_eq!(rig.pass(due), [READS]);
        rig.decided();
        let class = "VerbatimHungStart";
        let hung = FocusWindowRead::Hung(WindowHandle::of::<9>());
        assert_eq!(answered(&mut rig, hung), ["ask Listener Read"]);
        let did = rig.answer(Peer::Listener, plain_candidate(9, class));
        assert_eq!(did, ["ask Listener Read Ancestors"]);
        let did = rig.answer(Peer::Listener, plain_read(9, class, "hungwin title"));
        assert_eq!(did, said);
        assert_eq!(rig.decided(), [""; 0]);
    }
}

/// A second return from another desktop finds the same hung window, and says
/// the focus alone: NVDA finds two plain windows of one handle equal
/// (`Window._isEqual`, `NVDAObjects/window/__init__.py` 187 to 188), so its
/// walk meets the ancestry held, at the parent of a child window, whose walk
/// Core gives the windows held, or at a top-level window itself, and enters no
/// ancestor and runs no foreground event (`setFocusObject`, `api.py` 111 to
/// 142; `doPreGainFocus`, `eventHandler.py` 402 to 419).
#[test]
fn a_second_return_to_a_hung_window_says_the_focus_alone() {
    let class = "VerbatimHungStart";
    let asked = ["ask Listener Read Ancestors"];
    // Speech tells the end of the `said` utterances the switch away cut.
    let again = |rig: &mut Rig, said: u64| {
        let reads = [super::drain::reads(&[9])];
        assert_eq!(rig.heard_pumped(super::drain::switch()), reads);
        assert_eq!(super::drain::accepts(rig, &[9]), SWITCHED);
        for utterance in 1..=said {
            super::stale_speech::ends(rig, utterance).nothing();
        }
        assert_eq!(rig.heard_pumped(back()), reads);
        super::drain::accepts(rig, &[9]).nothing();
    };
    let candidate = |rig: &mut Rig| {
        assert_eq!(rig.pass(RETURN), [READS]);
        rig.decided();
        let hung = FocusWindowRead::Hung(WindowHandle::of::<9>());
        assert_eq!(answered(rig, hung), ["ask Listener Read"]);
        let did = rig.answer(Peer::Listener, plain_candidate(9, class));
        assert_eq!(did, asked);
    };

    let mut rig = returned();
    candidate(&mut rig);
    let above = ReaderCrossingWalkEnd::PlainFrom(WindowHandle::of::<7>());
    let focus = plain_read_below::<FocusedRead>(9, class, "inner child", above);
    assert_eq!(rig.answer(Peer::Listener, focus), asked);
    let top = ReaderCrossingWalkEnd::Exhausted;
    let title = plain_read_below::<EnteredRead>(7, class, "hungwin title", top);
    let did = rig.answer(Peer::Listener, title);
    let committed = [
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say hungwin title Window",
        "say inner child Window",
    ];
    assert_eq!(did, committed);
    again(&mut rig, 2);
    candidate(&mut rig);
    let until = rig.until.clone().expect("a walk");
    assert_eq!(until.matches("Node(").count(), 2, "{until}");
    let met = ReaderCrossingWalkEnd::Before(1);
    let focus = plain_read_below::<FocusedRead>(9, class, "inner child", met);
    let did = rig.answer(Peer::Listener, focus);
    assert_eq!(did, ["say inner child Window"]);

    let mut rig = returned();
    candidate(&mut rig);
    let did = rig.answer(Peer::Listener, plain_read(9, class, "hungwin title"));
    let committed = [
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say hungwin title Window",
    ];
    assert_eq!(did, committed);
    again(&mut rig, 1);
    candidate(&mut rig);
    let did = rig.answer(Peer::Listener, plain_read(9, class, "hungwin title"));
    assert_eq!(did, ["say hungwin title Window"]);
}

/// Only the startup reads the focus once more where its window has gone: the
/// return from another desktop leaves it without an object.
#[test]
fn a_window_gone_at_the_return_gives_no_object() {
    let mut rig = returned();
    assert_eq!(rig.pass(RETURN), [READS]);
    rig.decided();
    answered(&mut rig, FocusWindowRead::Gone).nothing();
    assert_eq!(rig.decided(), ["no object Gone"]);
}

/// Window `handle` read plain by the listener as the object with the focus,
/// of class `class`: its role and class, as the plain node it is.
fn plain_candidate(handle: u64, class: &str) -> Outcome<Results> {
    let values = vec![
        PropertyRead {
            id: PropertyId::Role,
            value: Ok(Some(PropertyValue::Role(Role::Window))),
        },
        PropertyRead {
            id: PropertyId::WindowClass,
            value: Ok(Some(PropertyValue::Text(class.to_owned()))),
        },
    ];
    let values = super::inputs::answers::<crate::features::CandidateRead>(values);
    let read = super::inputs::plain(fixtures::node_read(1, handle, values));
    super::inputs::answered(vec![StepOutcome::Done(Done::Read(read))])
}

/// Window `handle` read plain by the listener, of class `class` and with
/// the text `text`, with no ancestors: as the plain node it is, whose name
/// is the window's text and whose role is the window's.
fn plain_read(handle: u64, class: &str, text: &str) -> Outcome<Results> {
    let top = ReaderCrossingWalkEnd::Exhausted;
    plain_read_below::<FocusedRead>(handle, class, text, top)
}

/// [`plain_read`], asked the properties `S`, whose walk ends at `end`.
fn plain_read_below<S: PropertySet>(
    handle: u64,
    class: &str,
    text: &str,
    end: ReaderCrossingWalkEnd,
) -> Outcome<Results> {
    let values = vec![
        PropertyRead {
            id: PropertyId::Name,
            value: Ok(Some(PropertyValue::Text(text.to_owned()))),
        },
        PropertyRead {
            id: PropertyId::Role,
            value: Ok(Some(PropertyValue::Role(Role::Window))),
        },
        PropertyRead {
            id: PropertyId::WindowClass,
            value: Ok(Some(PropertyValue::Text(class.to_owned()))),
        },
    ];
    let values = super::inputs::answers::<S>(values);
    let read = super::inputs::plain(fixtures::node_read(1, handle, values));
    let steps = vec![
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(super::inputs::walk(Vec::new(), end)),
    ];
    super::inputs::answered(steps)
}

/// The desktop window and a ghost in front are read plain by the focus
/// listener, no program asked, and committed as NVDA's plain `Window`: the
/// desktop as its `Desktop`, "Desktop window", a ghost by its text; then Core
/// is ready.
#[test]
fn the_desktop_window_and_a_ghost_in_front_are_read_plain_and_said() {
    let ghost = FocusWindowRead::Ghost {
        window: WindowHandle::of::<2>(),
        stands_for: WindowHandle::of::<9>(),
    };
    for (read, class, text, said) in [
        (
            FocusWindowRead::Desktop(WindowHandle::of::<1>()),
            "#32769",
            "",
            "say Desktop Window",
        ),
        (
            ghost,
            "Ghost",
            "Notepad (Not Responding)",
            "say Notepad (Not Responding) Window",
        ),
    ] {
        let (mut rig, did) = started();
        assert_eq!(did, [READS]);
        assert_eq!(answered(&mut rig, read), ["ask Listener Read"]);
        let handle = if class == "Ghost" { 2 } else { 1 };
        let did = rig.answer(Peer::Listener, plain_candidate(handle, class));
        assert_eq!(did, ["ask Listener Read Ancestors"], "{class}");
        let did = rig.answer(Peer::Listener, plain_read(handle, class, text));
        let committed = [
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            said,
        ];
        assert_eq!(did, committed, "{class}");
        assert_eq!(rig.decided(), [""; 0], "{class}");
    }
}

/// The listener's tell of a switch to the user's desktop.
fn back() -> ListenerTell {
    let back = WinEvent::DesktopSwitch {
        input_desktop_open: true,
    };
    let ids = super::drain::ids(9, verbatim_model::objects::objid::CLIENT, 0);
    ListenerTell::WinEvent(fixtures::win(back, ids))
}

/// Core, listening, with the return's switch drained: what Core did.
fn returned() -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.heard_pumped(back()), [super::drain::reads(&[9])]);
    super::drain::accepts(&mut rig, &[9]).nothing();
    rig
}

/// The return to the user's desktop reads the focus 200 ms later, as
/// NVDA's `callLater(200, _handleUserDesktop)`, and not before.
#[test]
fn the_return_reads_the_focus_200_ms_later() {
    let mut rig = returned();
    rig.pass(SHORT).nothing();
    rig.starts();
    assert_eq!(rig.pass(Duration::from_millis(1)), [READS]);
    assert_eq!(rig.starts(), ["desktop return, no event, nowhere"]);
    let read = answered(&mut rig, program("RAIL_WINDOW"));
    assert_eq!(read, ["ask 40 Read"]);
    rig.read.take().expect("a read was asked");
    let ids = super::drain::ids(9, -4, 0);
    assert_eq!(
        draws(&mut rig, 20, ids),
        super::msaa::object_committed("c20")
    );
    assert!(rig.read(|core| core.queue.last_focus().is_set()));
}

/// A focus committed within the 200 ms leaves the due, which reads the
/// focus again, as NVDA's `_handleUserDesktop` queues it with no test.
#[test]
fn a_focus_committed_within_the_200_ms_leaves_the_due() {
    let mut rig = returned();
    let commit = |core: &mut crate::Core| core.commit_focus_fixture(None, fixtures::window(1));
    rig.change(commit).nothing();
    assert_eq!(rig.pass(RETURN), [READS]);
}

/// A second return within the 200 ms replaces the first's due: the focus is
/// read once, 200 ms after the second.
#[test]
fn a_second_return_replaces_the_first_due() {
    let mut rig = returned();
    rig.pass(Duration::from_millis(100)).nothing();
    assert_eq!(rig.heard_pumped(back()), [super::drain::reads(&[9])]);
    super::drain::accepts(&mut rig, &[9]).nothing();
    rig.pass(SHORT).nothing();
    assert_eq!(rig.pass(Duration::from_millis(1)), [READS]);
    answered(&mut rig, FocusWindowRead::Gone).nothing();
    assert_eq!(rig.decided(), ["no object Gone"]);
    rig.pass(Duration::from_secs(1)).nothing();
}

/// The switch away cuts speech and says "Secure Desktop", NVDA's
/// `_handleSecureDesktopChange`.
#[test]
fn the_switch_away_cuts_speech_and_says_secure_desktop() {
    let mut rig = Rig::listening_with(&[APP]);
    let away = super::drain::switch();
    assert_eq!(rig.heard_pumped(away), [super::drain::reads(&[9])]);
    assert_eq!(super::drain::accepts(&mut rig, &[9]), SWITCHED);
}

/// How long after a menu or switch end with no valid focus the fake focus
/// runs: NVDA's 50 ms.
const FAKE: Duration = Duration::from_millis(50);

/// Core with the application's client object committed as the focus, then
/// a menu end alone drained: what Core did at the drain.
fn menu_ended() -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    let focus = super::drain::ids(9, -4, 0);
    let tell = super::drain::win(EventKind::MsaaFocus, focus);
    assert_eq!(rig.heard(tell), [super::drain::reads(&[9])]);
    assert_eq!(super::drain::accepts(&mut rig, &[9]), ["ask 40 Read"]);
    rig.read.take().expect("the focus was read");
    assert_eq!(
        draws(&mut rig, 20, focus),
        super::msaa::object_committed("c20")
    );
    let end = super::drain::win(EventKind::MenuEnd, super::drain::ids(9, -4, 0));
    assert_eq!(rig.heard_pumped(end), [super::drain::reads(&[9])]);
    super::drain::accepts(&mut rig, &[9]).nothing();
    assert_eq!(rig.decided(), ["faked"]);
    rig
}

/// A menu end with no valid focus has the object with the focus read 50 ms
/// later, NVDA's fake focus, and queued as a focus when it is another
/// object, focused.
#[test]
fn a_menu_end_with_no_valid_focus_reads_the_focus_50_ms_later() {
    let mut rig = menu_ended();
    rig.pass(Duration::from_millis(49)).nothing();
    rig.starts();
    assert_eq!(rig.pass(Duration::from_millis(1)), [READS]);
    assert_eq!(rig.starts(), ["fake focus, no event, nowhere"]);
    let read = answered(&mut rig, program("Edit"));
    assert_eq!(read, ["ask 40 Read"]);
    rig.read.take().expect("a read was asked");
    let other = super::drain::ids(9, -4, 5);
    let did = draws(&mut rig, 21, other);
    assert_eq!(
        did,
        ["work FocusWindow(Foreground)", "stop all speech", "say c21"]
    );
    // No event named the object with the focus.
    assert_eq!(rig.starts(), ["focus, no event, window 9 of 40"]);
}

/// The fake focus tests the object with the focus as an MSAA focus with no
/// force: the focus already queued is a repeat, and nothing is queued.
#[test]
fn the_fake_focus_of_the_focus_already_queued_is_a_repeat() {
    let mut rig = menu_ended();
    assert_eq!(rig.pass(FAKE), [READS]);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    rig.read.take().expect("a read was asked");
    let again = super::msaa::candidate(21, super::drain::ids(9, -4, 0), true);
    super::msaa::answers(&mut rig, vec![Done::Read(again)]).nothing();
    assert_eq!(rig.decided(), ["repeat"]);
}

/// A commit of another control within the 50 ms makes the fake focus
/// needless, as `_fakeFocus` returns when the focus object changed.
#[test]
fn a_commit_within_the_50_ms_drops_the_fake_focus() {
    let mut rig = menu_ended();
    let commit = |core: &mut crate::Core| core.commit_focus_fixture(None, fixtures::window(1));
    rig.change(commit).nothing();
    rig.pass(Duration::from_secs(1)).nothing();
}

/// With no focus committed whose node is found, nothing compares and no
/// fake focus is read; that is logged.
#[test]
fn a_menu_end_with_no_focus_committed_reads_no_fake_focus() {
    let mut rig = Rig::listening_with(&[APP]);
    let end = super::drain::win(EventKind::MenuEnd, super::drain::ids(9, -4, 0));
    assert_eq!(rig.heard_pumped(end), [super::drain::reads(&[9])]);
    super::drain::accepts(&mut rig, &[9]).nothing();
    assert_eq!(rig.decided(), ["faked", "not focused Late(FakeFocus)"]);
    rig.pass(Duration::from_secs(1)).nothing();
}

/// The fake focus finding a ghost in front reads it plain and queues it with no
/// MSAA test, since NVDA's `processFocusNVDAEvent` tests only an `IAccessible`.
#[test]
fn the_fake_focus_on_a_plain_object_runs_no_msaa_test() {
    let mut rig = menu_ended();
    assert_eq!(rig.pass(FAKE), [READS]);
    let ghost = FocusWindowRead::Ghost {
        window: WindowHandle::of::<2>(),
        stands_for: WindowHandle::of::<9>(),
    };
    assert_eq!(answered(&mut rig, ghost), ["ask Listener Read"]);
    let did = rig.answer(Peer::Listener, plain_candidate(2, "Ghost"));
    assert_eq!(did, ["ask Listener Read Ancestors"]);
    let did = rig.answer(
        Peer::Listener,
        plain_read(2, "Ghost", "Notepad (Not Responding)"),
    );
    let said = [
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say Notepad (Not Responding) Window",
    ];
    assert_eq!(did, said);
    assert_eq!(rig.decided(), [""; 0]);
}
