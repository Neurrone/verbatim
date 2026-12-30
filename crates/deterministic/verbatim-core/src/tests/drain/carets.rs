//! MSAA's caret events, and the menus' and drawn focuses that a drain brings.

use std::time::Duration;

use verbatim_model::objects::{MsaaIds, objid};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State, StateSet, WindowHandle};
use verbatim_protocol::peer::batch::{Done, Missing, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{EventKind, PropertyReads, fixtures};

use super::{
    CANDIDATE, READ, TOP, accepts, candidate_of, ids, last_focus, msaa_focus_committed, reads,
    reads_node, told, under_top, win,
};
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::machinery::queue::last_focus::{
    CaretEvents, CaretTarget, LastQueuedFocus, QueuedObject,
};
use crate::objects::behaviours::{ClassRead, UiaFacts};
use crate::tests::APP;
use crate::tests::inputs;
use crate::tests::msaa::{answers, client, committed, object_committed};
use crate::tests::rig::{Did, Rig};
use crate::{Cx, Input, Peer};

/// The MSAA caret's location change, drained: what Core did at the drain.
pub(in crate::tests) fn caret_drained(rig: &mut Rig) -> Did {
    told(rig, EventKind::SystemCaret, ids(9, objid::CARET, 0)).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    accepts(rig, &[9])
}

/// As [`caret_drained`], on an element, whose window's own object is asked
/// first ([`no_ia2_object`]).
fn caret_drained_on_an_element(rig: &mut Rig) -> Did {
    assert_eq!(caret_drained(rig), [CANDIDATE]);
    no_ia2_object(rig)
}

/// The application answers the own object of the window whose element an MSAA
/// caret event was sent to: a plain one, no `IAccessible2` object.
#[track_caller]
pub(in crate::tests) fn no_ia2_object(rig: &mut Rig) -> Did {
    let own = fixtures::msaa_read(30, 1, PropertyReads::default());
    answers(rig, vec![Done::Read(own)])
}

/// An MSAA caret's location change goes to the last queued focus, as
/// NVDA's `processGenericWinEvent` queues `caret` on it: it runs on the
/// focus committed at its turn.
#[test]
fn an_msaa_caret_event_goes_to_the_focus() {
    let mut rig = Rig::listening_with(&[APP]);
    msaa_focus_committed(&mut rig);
    caret_drained(&mut rig).nothing();
    assert_eq!(
        crate::tests::pump::watched(&mut rig),
        [EventKind::SystemCaret]
    );
}

/// A caret event whose last queued focus was never committed, the focus
/// refused after it was queued, is dropped at its turn, not run on the
/// focus committed before, as NVDA's caret handlers act only on the focus
/// object.
#[test]
fn an_msaa_caret_event_whose_queued_focus_was_never_committed_is_dropped() {
    let mut rig = Rig::listening_with(&[APP]);
    msaa_focus_committed(&mut rig);
    rig.change(|core| {
        LastQueuedFocus::set(
            core,
            QueuedObject::unnamed(
                WindowHandle::of::<TOP>(),
                None,
                CaretTarget::Judged(CaretEvents::Takes),
            ),
        );
    })
    .nothing();
    caret_drained(&mut rig).nothing();
    assert_eq!(rig.decided(), ["dropped NotFocus"]);
    assert_eq!(crate::tests::pump::watched(&mut rig), []);
}

/// The focuses `focuses`, each a control of window 1, join in turn, then an
/// MSAA caret event sent to the last of them, all behind a job at the front:
/// what Core did as they began to run.
#[track_caller]
fn sent_behind(rig: &mut Rig, focuses: &[u64]) -> Did {
    let drains = crate::probe::Job::new("probe", |mut cx: Cx| async move {
        cx.sleep(Duration::from_millis(1)).await;
        cx.drain(crate::Drain::Only).await;
        Ok(())
    });
    rig.step(Input::Probe(drains)).nothing();
    for number in focuses {
        inputs::focuses(rig, *number, 1).nothing();
    }
    let caret = ids(9, objid::CARET, 0);
    rig.heard(win(EventKind::SystemCaret, caret)).nothing();
    assert_eq!(rig.pass(Duration::from_millis(1)), [reads(&[9])]);
    assert_eq!(accepts(rig, &[9]), [CANDIDATE]);
    no_ia2_object(rig)
}

/// The listener answers a focus job's read: its element has gone.
#[track_caller]
fn refused(rig: &mut Rig) -> Did {
    let walked = inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
    let steps = [
        StepOutcome::NotThere(Missing::Object),
        StepOutcome::Done(walked),
    ];
    rig.answer(Peer::Listener, inputs::answered(steps))
}

/// The committed focus told again behind another focus is a focus of its own,
/// which joins. With both refused at their turns the control is still the
/// focus, and the caret event sent to it runs on it, as NVDA, whose focus is
/// then the object queued last, runs it (`setFocusObject`, `api.py` 80).
#[test]
fn an_msaa_caret_event_runs_on_the_focus_held_when_its_repeat_was_refused() {
    let mut rig = Rig::listening_with(&[APP]);
    inputs::first(&mut rig);
    let ancestors = ["ask Listener Read Ancestors"];
    assert_eq!(sent_behind(&mut rig, &[5, 1]), ancestors);
    assert_eq!(refused(&mut rig), ancestors);
    refused(&mut rig).nothing();
    let given_up = "gave up focus after waiting: GaveUp(Step(NotThere))";
    assert_eq!(rig.decided(), [given_up, given_up]);
    assert_eq!(
        crate::tests::pump::watched(&mut rig),
        [EventKind::SystemCaret]
    );
}

/// A caret event sent to a focus refused at its turn is dropped, though
/// another focus was committed since its own joined: NVDA runs it on the
/// object it was sent to, never on another.
#[test]
fn an_msaa_caret_event_sent_to_a_refused_focus_never_runs_on_another() {
    let mut rig = Rig::listening_with(&[APP]);
    let ancestors = ["ask Listener Read Ancestors"];
    assert_eq!(sent_behind(&mut rig, &[4, 5]), ancestors);
    let every = ReaderCrossingWalkEnd::Exhausted;
    assert_eq!(inputs::hears(&mut rig, 4, 1, &[], every), [CANDIDATE]);
    let did = inputs::finds(&mut rig, 4, 1);
    let lines = [
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c4",
        "ask Listener Read Ancestors",
    ];
    assert_eq!(did, lines);
    refused(&mut rig).nothing();
    let given_up = "gave up focus after waiting: GaveUp(Step(NotThere))";
    assert_eq!(rig.decided(), [given_up, "dropped NotFocus"]);
    assert_eq!(crate::tests::pump::watched(&mut rig), []);
}

/// A job executes a focus at once on control `number` of window 1, whose node
/// it reads through the committed focus: what Core did as it was committed.
#[track_caller]
fn replaced_at_once(rig: &mut Rig, number: u64) -> Did {
    let did = rig.probe(|mut cx: Cx| async move {
        let node = cx.read(|core| core.focus().node()).expect("a node");
        let mut plan = node.plan();
        let read = plan.about(|subject| {
            verbatim_protocol::peer::step::Read::<crate::probe::Nothing>::of(subject).with_node()
        });
        let found = cx.ask_node(plan).await?.get(read)?;
        match cx.focus_now(found.node).await {
            Err(crate::Ended::Refocused(_)) => Ok(()),
            Err(crate::Ended::GaveUp(why)) => Err(why),
        }
    });
    assert_eq!(did, [CANDIDATE]);
    let did = crate::tests::pump::found_104(rig);
    assert_eq!(did, ["ask 40 Read Ancestors"]);
    crate::tests::pump::executes(rig, number, &[], ReaderCrossingWalkEnd::Exhausted)
}

/// A focus executed at once is not the last queued focus, so a caret event is
/// still sent to the focus queued before it, and is dropped: NVDA's focus
/// object is no longer the one it was sent to.
#[test]
fn an_msaa_caret_event_sent_to_a_focus_replaced_at_once_is_dropped() {
    let mut rig = Rig::listening_with(&[APP]);
    inputs::first(&mut rig);
    let lines = [
        "ask 40 Follow",
        "drop stale 1",
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say c4",
    ];
    assert_eq!(replaced_at_once(&mut rig, 4), lines);
    caret_drained_on_an_element(&mut rig).nothing();
    assert_eq!(rig.decided(), ["dropped NotFocus"]);
    assert_eq!(crate::tests::pump::watched(&mut rig), []);
}

/// A focus executed at once on the same control is another focus of it, and
/// the caret event sent to the one queued before runs on it, where NVDA drops
/// it (`docs/parity/focus-events.md`, "The fake focus and the caret
/// redirect").
#[test]
fn an_msaa_caret_event_runs_on_a_focus_executed_at_once_on_the_same_control() {
    let mut rig = Rig::listening_with(&[APP]);
    inputs::first(&mut rig);
    let lines = [
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say c1",
    ];
    assert_eq!(replaced_at_once(&mut rig, 1), lines);
    caret_drained_on_an_element(&mut rig).nothing();
    assert_eq!(
        crate::tests::pump::watched(&mut rig),
        [EventKind::SystemCaret]
    );
}

/// A focus whose object names itself by other ids once it is read to be
/// committed is the same focus, and takes the caret event sent to it.
#[test]
fn an_msaa_caret_event_runs_on_its_focus_committed_by_other_ids() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        told(&mut rig, EventKind::MsaaFocus, client(0)),
        [reads(&[9])]
    );
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    let did = candidate_of(&mut rig, 20, client(0));
    assert_eq!(did, [crate::tests::msaa::MSAA_READ]);
    let did = super::answers_object(&mut rig, 20, client(3));
    assert_eq!(did, object_committed("c20"));
    caret_drained(&mut rig).nothing();
    assert_eq!(
        crate::tests::pump::watched(&mut rig),
        [EventKind::SystemCaret]
    );
}

/// A focus committed by other ids than it was queued with and attached again at
/// its program's new outpost, which finds it by the ids it was committed with,
/// is still the focus queued, and takes the caret event sent to it.
#[test]
fn an_msaa_caret_event_runs_on_its_focus_of_other_ids_after_a_reattach() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        told(&mut rig, EventKind::MsaaFocus, client(0)),
        [reads(&[9])]
    );
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    let did = candidate_of(&mut rig, 20, client(0));
    assert_eq!(did, [crate::tests::msaa::MSAA_READ]);
    let did = super::answers_object(&mut rig, 20, client(3));
    assert_eq!(did, object_committed("c20"));
    let ended = rig.step(Input::PipeEnded(rig.generation(APP)));
    assert_eq!(ended, ["close gone"]);
    assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    let found = fixtures::node_read(21, 9, PropertyReads::default());
    let found = inputs::addressed(found, client(3));
    answers(&mut rig, vec![Done::Read(found)]).nothing();
    assert!(rig.read(|core| core.focus().node()).is_some());
    caret_drained(&mut rig).nothing();
    assert_eq!(
        crate::tests::pump::watched(&mut rig),
        [EventKind::SystemCaret]
    );
    let ends = ["ended 40.1", "exited 40.1 Deliberate(PipeClosed)"];
    assert_eq!(rig.decided(), ends);
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// With no last queued focus, an MSAA caret event has nowhere to go.
#[test]
fn an_msaa_caret_event_with_no_queued_focus_is_refused() {
    let mut rig = Rig::listening_with(&[APP]);
    caret_drained(&mut rig).nothing();
    assert_eq!(rig.decided(), ["refused NoQueuedFocus"]);
}

/// A UI Automation Word document, queued as the focus, ignores MSAA caret
/// events, as NVDA's #12855 does for an input method's.
#[test]
fn a_word_document_focus_ignores_msaa_caret_events() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.change(|core| {
        let word = element(true, Some(Role::Document), [Some("_WwG"), None, None]);
        let word = CaretTarget::of_element(&word, Some(&fixtures::window(9)));
        LastQueuedFocus::set(
            core,
            QueuedObject::unnamed(WindowHandle::of::<TOP>(), Some(Role::Document), word),
        );
    })
    .nothing();
    caret_drained(&mut rig).nothing();
    assert_eq!(rig.decided(), ["refused WordDocument"]);
}

/// NVDA's choice of a Word document: the text pattern, the document role,
/// and Word's class on the element or its window or Word's automation id.
#[test]
fn a_word_document_is_chosen_as_nvda_chooses_it() {
    let doc = Some(Role::Document);
    let ignores = Some(CaretEvents::IgnoresWordDocument);
    let window = fixtures::window(9);
    let word = Some("_WwG");
    let content = Some("UIA_AutomationId_Word_Content_1");
    let of = |text, role, names| {
        CaretTarget::of_element(&element(text, role, names), Some(&window)).judged()
    };
    assert_eq!(of(true, doc, [word, None, None]), ignores);
    assert_eq!(of(true, doc, [None, word, None]), ignores);
    assert_eq!(of(true, doc, [None, None, content]), ignores);
    for (text, role, names) in [
        (false, doc, [word, None, None]),
        (true, Some(Role::EditableText), [word, None, None]),
        (true, doc, [Some("Edit"), Some("Edit"), Some("Word")]),
    ] {
        // Its window is asked when the first such event comes.
        assert_eq!(of(text, role, names), None);
    }
}

/// An `IAccessible2` object queued as the focus takes no MSAA caret event
/// (655 to 660), and a plain MSAA one does.
#[test]
fn an_ia2_objects_msaa_caret_events_are_refused() {
    let plain = super::candidate(20, client(0), true);
    let focused = StateSet::new().with(State::Focused);
    let states = inputs::has(PropertyId::States, PropertyValue::States(focused));
    let answered = inputs::answers::<crate::features::CandidateRead>([states]);
    let read = fixtures::node_read(20, 9, answered);
    let ia2 = crate::tests::msaa::ia2(read, Some(client(0)), 5);
    for (read, takes) in [(plain, CaretEvents::Takes), (ia2, CaretEvents::IgnoresIa2)] {
        let mut rig = Rig::listening_with(&[APP]);
        let did = told(&mut rig, EventKind::MsaaFocus, client(0));
        assert_eq!(did, [reads(&[9])]);
        assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
        assert_eq!(answers(&mut rig, vec![Done::Read(read)]), [READ]);
        let target = rig.reducer.core().queue.last_focus().caret_target();
        assert_eq!(target.and_then(|(caret, _)| caret.judged()), Some(takes));
    }
}

/// What a caret target is judged from: the text pattern, the role, and the
/// class name, the window's class and the automation id.
fn element(text: bool, role: Option<Role>, names: [Option<&str>; 3]) -> ClassRead {
    let [class_name, _, automation_id] = names.map(|name| name.map(str::to_owned));
    let window_class = names[1].map(crate::machinery::rules::Generation::unruled);
    let facts = UiaFacts {
        text_pattern: Some(text),
        class_name: Ok(class_name),
        automation_id: Ok(automation_id),
        ..UiaFacts::NONE
    };
    ClassRead::of_element(role, window_class, facts)
}

/// The facts of window 9, whose class decides no API.
fn undecided() -> Box<WindowFacts> {
    let mut unknown = under_top(9);
    unknown.window.raw.class = verbatim_model::class::Class::of("Unknown");
    unknown.root.raw.class = verbatim_model::class::Class::of("Unknown");
    unknown
}

/// A generic MSAA event in a window neither its class nor a verdict
/// standing decides has the window's provider probed, as the focus's
/// candidate does; nothing is asked beside it that needs the window's object.
#[test]
fn a_generic_event_in_an_undecided_window_probes_it() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.heard(win(EventKind::NameChange, client(0))).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    assert_eq!(rig.accepts([undecided()]), ["ask 40 Read"]);
    let asked = rig.read.take().expect("a read");
    assert!(asked.contains("UiaProvider"), "{asked}");
    assert!(!asked.contains("Ia2UniqueId"), "{asked}");
}

/// A window may drop its provider while its element is the focus, as when an
/// application turns its accessibility off, and its next events are its MSAA
/// object's: the window is asked again once its probe lapsed, by a caret event as
/// by a focus, as NVDA asks it (`UIAHandler/__init__.py` 1369 to 1381).
#[test]
fn the_window_of_a_focused_element_is_probed_again() {
    for event in [EventKind::MsaaFocus, EventKind::Ia2CaretMoved] {
        let mut rig = Rig::listening_with(&[APP]);
        let asked = inputs::focuses(&mut rig, 1, 9);
        assert_eq!(asked, ["ask Listener Read Ancestors"]);
        let end = ReaderCrossingWalkEnd::Exhausted;
        assert_eq!(inputs::hears(&mut rig, 1, 9, &[], end), ["ask 40 Read"]);
        assert_eq!(inputs::finds(&mut rig, 1, 9), committed("c1"));
        rig.pass(Duration::from_secs(1)).nothing();
        let heard = rig.heard(win(event, client(0)));
        if event == EventKind::MsaaFocus {
            assert_eq!(heard, [reads(&[9])]);
        } else {
            heard.nothing();
            assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
        }
        assert_eq!(rig.accepts([undecided()]), ["ask 40 Read"], "{event:?}");
        let asked = rig.read.take().expect("a read");
        assert!(asked.contains("UiaProvider"), "{asked}");
    }
}

/// A caret's show goes to the focus as a caret event, as NVDA queues it as
/// `caret`, so the caret wait's pending test counts it as one.
#[test]
fn an_msaa_caret_show_goes_to_the_focus_as_a_caret_event() {
    let mut rig = Rig::listening_with(&[APP]);
    msaa_focus_committed(&mut rig);
    told(&mut rig, EventKind::Show, ids(9, objid::CARET, 0)).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    accepts(&mut rig, &[9]).nothing();
    assert_eq!(
        crate::tests::pump::watched(&mut rig),
        [EventKind::SystemCaret]
    );
}

/// The candidate's read is of the object alone: the drawn focus F joins as the
/// last queued focus at its answer, with no walk, so a UI Automation focus U
/// told while F's job reads its ancestry at its turn joins behind it. F is
/// committed and said, then U, each once, as NVDA's pump queues F before its UI
/// Automation thread queues U.
#[test]
fn a_ui_automation_focus_told_during_a_drawn_focuss_turn_read_is_committed_after_it() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        told(&mut rig, EventKind::MsaaFocus, client(0)),
        [reads(&[9])]
    );
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    assert_eq!(candidate_of(&mut rig, 20, client(0)), [READ]);
    // F is the last queued focus from its candidate's answer.
    assert!(last_focus(&rig).starts_with("object "));
    let rail = fixtures::window_of_class(9, "RAIL_WINDOW");
    crate::tests::msaa::uia_tell(&mut rig, 7, rail, None).nothing();
    let then = [
        &object_committed("c20")[..],
        &["ask Listener Read Ancestors".to_owned()],
    ]
    .concat();
    assert_eq!(reads_node(&mut rig, 20, client(0)), then);
    assert_eq!(
        crate::tests::inputs::hears(&mut rig, 7, 9, &[], ReaderCrossingWalkEnd::Exhausted),
        ["ask 40 Read"]
    );
    assert_eq!(crate::tests::inputs::finds(&mut rig, 7, 9), committed("c7"));
    assert_eq!(rig.decided(), [""; 0]);
}

/// A drawn focus whose reader ends while its job reads its ancestry at its
/// turn ends that job, logged, with nothing said.
#[test]
fn a_drawn_focus_whose_reader_ends_before_its_turn_read_is_answered_ends_logged() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        told(&mut rig, EventKind::MsaaFocus, client(0)),
        [reads(&[9])]
    );
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    assert_eq!(candidate_of(&mut rig, 20, client(0)), [READ]);
    let ended = rig.step(Input::PipeEnded(rig.generation(APP)));
    assert_eq!(ended, ["close gone"]);
    assert_eq!(
        rig.decided(),
        [
            "ended 40.1",
            "gave up focus after waiting: GaveUp(Unanswered(ReaderEnded))",
            "exited 40.1 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// An MSAA focus whose outpost ends is asked for by MSAA at its program's next
/// outpost, and is live again with nothing said, so its caret keys are heard. Asked
/// for by UI Automation, it was no such object, and the keys said nothing until
/// the next focus (2026-12-25).
#[test]
fn an_msaa_focus_is_attached_again_silently_at_its_programs_new_outpost() {
    let mut rig = Rig::listening_with(&[APP]);
    msaa_focus_committed(&mut rig);
    rig.read.take();
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
    assert!(rig.read(|core| core.focus().caret_focus().is_none()));
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    let asked = rig.read.take().expect("a read");
    assert!(asked.contains("FocusChain"), "{asked}");
    let ids = client(0);
    let found = fixtures::node_read(21, ids.window.get(), PropertyReads::default());
    let found = crate::tests::inputs::addressed(found, ids);
    // Its WinEvents are heard without a watch at its outpost.
    answers(&mut rig, vec![Done::Read(found)]).nothing();
    assert!(rig.read(|core| core.focus().caret_focus().is_some()));
    let ends = ["ended 40.1", "exited 40.1 Deliberate(PipeClosed)"];
    assert_eq!(rig.decided(), ends);
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// The MSAA object `ids` as a candidate's read answers it, a menu with no
/// states, the outpost's node `number`.
fn menu_candidate(number: u64, ids: MsaaIds) -> crate::tests::inputs::NodeRead {
    use crate::features::CandidateRead;
    use verbatim_model::property::{PropertyId, PropertyValue};
    let role = crate::tests::inputs::has(PropertyId::Role, PropertyValue::Role(Role::Menu));
    let read = fixtures::node_read(
        number,
        ids.window.get(),
        crate::tests::inputs::answers::<CandidateRead>([role]),
    );
    crate::tests::inputs::addressed(read, ids)
}

/// NVDA's `processMenuStartWinEvent` (`IAccessibleHandler/__init__.py` 940
/// to 974): a menu start with no valid focus before it in its batch is a
/// focus on the menu, queued with no tests but that it is a menu; a second
/// start on the same menu is queued again, since NVDA forces it past the
/// duplicate test (`processFocusNVDAEvent`, 762 to 783).
#[test]
fn a_menu_start_focuses_the_menu_each_time() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.starts();
    told(&mut rig, EventKind::MenuStart, client(1)).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    rig.read = None;
    let did = answers(&mut rig, vec![Done::Read(menu_candidate(20, client(1)))]);
    assert_eq!(did, [READ]);
    assert_eq!(reads_node(&mut rig, 20, client(1)), object_committed("c20"));
    assert_eq!(rig.decided(), [""; 0]);
    assert_eq!(
        rig.starts(),
        [
            "pump, no event, nowhere",
            "focus, menu start, window 9 of 40"
        ]
    );
    let menu = "object Some(Identity(Object { ids: EventIds { window: Some(WindowHandle(9)), object: -4, child: 1 }, held_child: Some(1) }))";
    assert_eq!(last_focus(&rig), menu);
    told(&mut rig, EventKind::MenuStart, client(1)).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    rig.read = None;
    let did = answers(&mut rig, vec![Done::Read(menu_candidate(20, client(1)))]);
    assert_eq!(did, [READ]);
    assert_eq!(reads_node(&mut rig, 20, client(1)), object_committed("c20"));
    assert_eq!(rig.decided(), [""; 0]);
}

/// Only an MSAA menu item needs no menu start after it, not a UI Automation
/// one (951 to 958), as the object with the focus read at a restart is.
#[test]
fn a_last_focus_is_a_menu_only_as_an_msaa_object() {
    let mut rig = Rig::listening_with(&[APP]);
    let mut is_menu = |identity, role| {
        rig.change(move |core| {
            let window = WindowHandle::of::<TOP>();
            let item =
                QueuedObject::unnamed(window, Some(role), CaretTarget::Judged(CaretEvents::Takes));
            LastQueuedFocus::set(core, item.with_identity(identity));
        })
        .nothing();
        rig.read(|core| core.queue.last_focus().is_menu())
    };
    let msaa = || verbatim_protocol::peer::Identity::object(client(1));
    let element = || {
        let of_listener = verbatim_protocol::peer::PeerGeneration(fixtures::request(2));
        fixtures::held(of_listener, fixtures::told(3)).identity()
    };
    assert!(is_menu(msaa(), Role::MenuItem));
    assert!(is_menu(msaa(), Role::Menu));
    assert!(!is_menu(msaa(), Role::Button));
    assert!(!is_menu(element(), Role::MenuItem));
}

/// A menu start whose object is not a menu is refused.
#[test]
fn a_menu_start_on_no_menu_is_refused() {
    let mut rig = Rig::listening_with(&[APP]);
    told(&mut rig, EventKind::MenuStart, client(1)).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    candidate_of(&mut rig, 20, client(1)).nothing();
    assert_eq!(rig.decided(), ["refused NotMenu"]);
    assert_eq!(last_focus(&rig), "none");
}

/// A change of values run on an MSAA event's object reads that object by the
/// ids the event named it by, from the event's program, and carries its value.
#[test]
fn a_kind_with_values_run_on_an_msaa_object_reads_it() {
    use crate::machinery::events::Verdict;
    use crate::machinery::what::On;
    use crate::{Ended, ValueChange};
    use verbatim_model::property::{PropertyId, PropertyValue};
    async fn runs_value(cx: &mut Cx, on: &On) -> Result<Verdict, Ended> {
        cx.run_event::<ValueChange>(on).await?;
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says(cx: &mut Cx, data: &dyn std::any::Any) -> Result<Verdict, Ended> {
        let change = data.downcast_ref::<ValueChange>();
        let change = change.expect("a value change");
        cx.say(format!("{:?}", change.presented().value()));
        Ok(Verdict::Pass)
    }
    crate::probe::script([
        (|cx, on, _| Box::pin(runs_value(cx, on))) as crate::probe::EntryScript,
        |cx, _, data| Box::pin(says(cx, data)),
    ]);
    let mut rig = Rig::listening_with(&[APP]);
    told(&mut rig, EventKind::NameChange, client(2)).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), ["ask 40 Read"]);
    let sent = rig.read.clone().expect("a read");
    assert!(sent.contains("child: 2"), "{sent}");
    assert!(sent.contains("redirect: No"), "{sent}");
    let value = PropertyValue::Text("half".to_owned());
    let values =
        super::super::inputs::control_of(20, [super::super::inputs::has(PropertyId::Value, value)]);
    let read = verbatim_protocol::peer::fixtures::node_read(20, 9, values);
    let read = super::super::inputs::addressed(read, client(2));
    let read = vec![verbatim_protocol::peer::batch::Done::Read(read)];
    let did = super::super::msaa::answers(&mut rig, read);
    assert_eq!(did, [r#"say Some("half")"#]);
}

/// A change of values run on an object no reader keeps cannot be made: the
/// nested event is logged unmade and gives up alone, and the event it ran in
/// goes on.
#[test]
fn a_kind_with_values_run_on_an_unkept_object_is_unmade() {
    use crate::machinery::events::{Outcome, Verdict};
    use crate::machinery::what::On;
    use crate::{Decision, Ended, GaveUp, Start, ValueChange};
    use verbatim_protocol::peer::Unanswered;
    async fn runs_value(cx: &mut Cx) -> Result<Verdict, Ended> {
        let unkept = On::Element(crate::EventObject::Followed(None));
        cx.run_event::<ValueChange>(&unkept).await?;
        Ok(Verdict::Pass)
    }
    crate::probe::script([(|cx, _, _| Box::pin(runs_value(cx))) as crate::probe::EntryScript]);
    let mut rig = Rig::listening_with(&[APP]);
    told(&mut rig, EventKind::NameChange, client(2)).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    accepts(&mut rig, &[9]).nothing();
    let passed = |event, entry| Decision::Entry {
        event,
        entry,
        outcome: Outcome::Verdict(Verdict::Pass),
    };
    let element = std::mem::discriminant(&On::Element(crate::EventObject::Followed(None)));
    let not_there = GaveUp::from(Unanswered::NotThere);
    let expected = [
        passed(1, "hooks"),
        passed(1, "default::name_change"),
        Decision::Runs {
            event: 2,
            inside: Some(1),
            kind: "valueChange",
            on: element,
            start: Start::Top,
        },
        Decision::Unmade {
            event: 2,
            why: not_there,
        },
        passed(1, "probe::scripted"),
    ];
    assert_eq!(std::mem::take(&mut rig.ran), expected);
}
