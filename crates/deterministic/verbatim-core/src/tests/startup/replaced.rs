//! The focus read once a listener that ended has been replaced: a focus that
//! moved while no listener heard is said, and one that stayed is not said
//! again.

use std::time::Duration;

use verbatim_model::objects::objid;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State, WindowHandle};
use verbatim_protocol::peer::batch::Done;
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{EventKind, Outcome, RequestNumber, fixtures};

use super::super::APP;
use super::super::events::property_now;
use super::super::rig::{Did, Rig};
use super::super::{drain, inputs, msaa, pool};
use super::{
    FOCUS_READ, READS, answered, draws, plain_candidate, plain_read, program, started, told,
};
use crate::features::CandidateRead;
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::machinery::queue::last_focus::{
    CaretEvents, CaretTarget, LastQueuedFocus, QueuedObject,
};
use crate::machinery::work::FocusWindowRead;
use crate::{Input, Peer, Posted};

/// Core ready, its focus the object 20, child 5 of window 9's client, which the
/// startup read found through the window's API: MSAA's for an `Edit`.
pub(super) fn ready() -> Rig {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, program("Edit")), FOCUS_READ);
    rig.read.take().expect("a read was asked");
    let did = draws(&mut rig, 20, drain::ids(9, objid::CLIENT, 5));
    let said = [
        "work FocusWindow(Foreground)",
        "ready",
        "stop all speech",
        "say c20",
    ];
    assert_eq!(did, said);
    rig
}

/// What is logged of a focus whose reader ended before it answered.
pub(super) const GAVE_UP: &str = "gave up focus after waiting: GaveUp(Unanswered(ReaderEnded))";

/// The listener ends, and the next is launched.
#[track_caller]
pub(super) fn relaunched(rig: &mut Rig) {
    let listener = rig.generation(Peer::Listener);
    assert_eq!(rig.step(Input::PipeEnded(listener)), ["close gone"]);
    assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
}

/// The listener ends, and the next has its hooks in and its registration made,
/// as which Core reads the window with the focus.
#[track_caller]
fn replaced(rig: &mut Rig) {
    relaunched(rig);
    rig.listening_asking([READS]);
    let decided = rig.decided();
    assert!(
        decided
            .iter()
            .all(|it| it.contains("ended") || it.contains("exited")),
        "{decided:?}"
    );
}

/// The focus is read again once the new listener is registered, by the read
/// the start makes, and the object found, not the focus held, is said.
#[test]
fn a_focus_that_moved_while_no_listener_heard_is_said() {
    let mut rig = ready();
    replaced(&mut rig);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    let moved = drain::ids(9, objid::CLIENT, 6);
    let candidate = vec![Done::Read(msaa::candidate(21, moved, true))];
    assert_eq!(
        msaa::answers(&mut rig, candidate),
        ["ask 40 Read Ancestors"]
    );
    let said = ["work FocusWindow(Foreground)", "stop all speech", "say c21"];
    assert_eq!(drain::answers_object(&mut rig, 21, moved), said);
}

/// Core ready, with element 1 told, committed and said.
fn on_an_element() -> Rig {
    let mut rig = told::read_at_startup();
    let end = ReaderCrossingWalkEnd::Exhausted;
    let said = [
        told::LISTENER_READ,
        "ask 40 Read",
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say c1",
    ];
    assert_eq!(inputs::gains(&mut rig, 1, (&[], end), 1), said);
    rig
}

/// Core with element 1 committed and said, and its listener then replaced: the
/// focus is read again.
fn replaced_on_an_element() -> Rig {
    let mut rig = on_an_element();
    replaced(&mut rig);
    rig
}

/// What Core does as the element 7 is read, then found.
const SAID: [&str; 4] = [
    "ask 40 Follow",
    "work FocusWindow(Foreground)",
    "stop all speech",
    "say c7",
];

/// The same, replacing a focus whose watch was sent.
const SAID_NEXT: [&str; 5] = [
    "ask 40 Follow",
    "work FocusWindow(Foreground)",
    "cancel 40 Withdrawn",
    "stop all speech",
    "say c7",
];

/// The application answers the read of the object with the focus with the
/// object `ids`, as node `number`: what Core then did.
#[track_caller]
pub(super) fn found(rig: &mut Rig, number: u64, ids: verbatim_model::objects::MsaaIds) -> Did {
    rig.read.take().expect("a read was asked");
    msaa::answers(rig, vec![Done::Read(msaa::candidate(number, ids, true))])
}

/// A focus renamed, whose new name was said, is not said again as the new
/// listener tells it, as UI Automation gives the present focus while the
/// listener registers.
#[test]
fn a_renamed_focus_told_again_by_the_new_listener_is_not_said() {
    let mut rig = on_an_element();
    let watch = rig.last(APP);
    let renamed = PropertyValue::Text("Pause".to_owned());
    let did = property_now(&mut rig, watch, PropertyId::Name, renamed);
    assert_eq!(did, ["say Pause"]);
    replaced(&mut rig);
    rig.heard(told::focused(1, 1, "Pause")).nothing();
    assert_eq!(rig.decided(), ["refused Repeat"]);
}

/// A focus that stayed is found and kept: nothing is said, cut or asked.
#[test]
fn a_focus_that_stayed_is_kept_in_silence() {
    let mut rig = ready();
    let held = rig.read(|core| core.queue.last_focus().shown());
    // A focus queued since, and never committed.
    rig.change(|core| {
        let lost = QueuedObject::unnamed(
            WindowHandle::of::<8>(),
            None,
            CaretTarget::Judged(CaretEvents::Takes),
        );
        LastQueuedFocus::set(core, lost);
    })
    .nothing();
    replaced(&mut rig);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    found(&mut rig, 21, drain::ids(9, objid::CLIENT, 5)).nothing();
    assert_eq!(rig.decided(), ["repeat"]);
    assert!(rig.idle());
    // It is the last queued focus again, so the lost one refuses nothing.
    assert_eq!(rig.read(|core| core.queue.last_focus().shown()), held);
}

/// An MSAA caret event runs on a focus found again, which was committed
/// before the listener ended and by nothing since.
#[test]
fn an_msaa_caret_event_runs_on_a_focus_found_again() {
    let mut rig = ready();
    replaced(&mut rig);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    found(&mut rig, 21, drain::ids(9, objid::CLIENT, 5)).nothing();
    assert_eq!(rig.decided(), ["repeat"]);
    drain::carets::caret_drained(&mut rig).nothing();
    assert_eq!(rig.decided(), [""; 0]);
    assert_eq!(
        super::super::pump::watched(&mut rig),
        [EventKind::SystemCaret]
    );
}

/// A ghost, which has no identity, is known again by its window: one that
/// stayed is kept in silence, and another is read.
#[test]
fn a_ghost_that_stayed_in_front_is_kept_in_silence() {
    let ghost = |window: WindowHandle| FocusWindowRead::Ghost {
        window,
        stands_for: WindowHandle::of::<9>(),
    };
    let front = WindowHandle::of::<2>();
    for (now, did, decided) in [
        (front, vec![], vec!["repeat"]),
        (WindowHandle::of::<3>(), vec![told::LISTENER_READ], vec![]),
    ] {
        let (mut rig, reads) = started();
        assert_eq!(reads, [READS]);
        assert_eq!(answered(&mut rig, ghost(front)), ["ask Listener Read"]);
        let asked = rig.answer(Peer::Listener, plain_candidate(2, "Ghost"));
        assert_eq!(asked, [told::LISTENER_READ]);
        let said = rig.answer(Peer::Listener, plain_read(2, "Ghost", "Notepad"));
        let expected = [
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say Notepad Window",
        ];
        assert_eq!(said, expected);
        replaced(&mut rig);
        assert_eq!(answered(&mut rig, ghost(now)), ["ask Listener Read"]);
        let candidate = plain_candidate(now.get(), "Ghost");
        assert_eq!(rig.answer(Peer::Listener, candidate), did);
        assert_eq!(rig.decided(), decided);
    }
}

/// A focus told while the focus is read again is the newer: it alone is said.
#[test]
fn a_focus_told_during_the_read_is_said_alone() {
    let mut rig = ready();
    replaced(&mut rig);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    inputs::focuses(&mut rig, 7, 1).nothing();
    let did = found(&mut rig, 21, drain::ids(9, objid::CLIENT, 6));
    assert_eq!(did, [told::LISTENER_READ]);
    assert_eq!(rig.decided(), ["skipped"]);
    let did = told::reads_told(&mut rig);
    assert_eq!(did, SAID);
    assert!(rig.idle());
}

/// An element the read found and said is a repeat when it is told after it.
#[test]
fn a_moved_focus_told_after_it_was_read_is_said_once() {
    let mut rig = replaced_on_an_element();
    assert_eq!(answered(&mut rig, program("RAIL_WINDOW")), ["ask 40 Read"]);
    assert_eq!(told::told_read(&mut rig), ["ask 40 Read Ancestors"]);
    let did = told::told_object(&mut rig);
    assert_eq!(did, SAID_NEXT);
    rig.heard(told::focused(7, 1, "c7")).nothing();
    assert_eq!(rig.decided(), ["refused Repeat"]);
}

/// A hung window is not asked and nothing is said; and since the focus is then
/// not known, the one held is said when it is told again, as when the user comes
/// back to it from the window that hung.
#[test]
fn a_hung_window_is_not_asked_and_the_next_focus_is_said() {
    let mut rig = replaced_on_an_element();
    let hung = FocusWindowRead::Hung(WindowHandle::of::<9>());
    answered(&mut rig, hung).nothing();
    assert_eq!(rig.decided(), ["no object Hung"]);
    let did = rig.heard(told::focused(1, 1, "c1"));
    assert_eq!(did, [told::LISTENER_READ]);
}

/// A listener that ends before its registration has nothing read; the next
/// one's covers it, and a third, on a focus that stayed, is silent.
#[test]
fn a_listener_ended_before_its_registration_has_no_focus_read() {
    let mut rig = ready();
    relaunched(&mut rig);
    let second = rig.generation(Peer::Listener);
    rig.doing(|cx| cx.serve(Peer::Listener));
    rig.step(Input::PipeEnded(second)).nothing();
    assert_eq!(rig.pass(Duration::from_secs(1)), ["launch Listener"]);
    rig.listening_asking([READS]);
    rig.decided();
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    found(&mut rig, 21, drain::ids(9, objid::CLIENT, 5)).nothing();
    assert_eq!(rig.decided(), ["repeat"]);
}

/// A focus queued whose read its listener's end lost was never said, so it is
/// no repeat when the next listener tells it.
#[test]
fn a_focus_lost_with_its_listener_is_said_when_told_again() {
    let mut rig = on_an_element();
    assert_eq!(rig.heard(told::focused(7, 1, "c7")), [told::LISTENER_READ]);
    relaunched(&mut rig);
    rig.listening_asking([READS]);
    rig.heard(told::focused(7, 1, "c7")).nothing();
    assert_eq!(answered(&mut rig, program("RAIL_WINDOW")), ["ask 40 Read"]);
    assert_eq!(told::told_read(&mut rig), [told::LISTENER_READ]);
    let did = told::reads_told(&mut rig);
    assert_eq!(did, SAID_NEXT);
    let decided = rig.decided();
    assert!(decided.contains(&"skipped".to_owned()), "{decided:?}");
}

/// A listener replaced during the start has the focus read as one replaced later
/// does. Where that finds none, the start still reads it.
#[test]
fn a_listener_replaced_during_the_start_whose_read_finds_none_leaves_the_startups() {
    let mut rig = Rig::pooled();
    rig.listening();
    replaced(&mut rig);
    answered(&mut rig, FocusWindowRead::Gone).nothing();
    assert_eq!(rig.decided(), ["no object Gone"]);
    assert_eq!(rig.step(Input::Posted(Posted::Hooked)), [READS]);
    super::finds_none(&mut rig);
    rig.pass(Duration::from_secs(1)).nothing();
}

/// The object that read found, while the start's job already waits, is said once: the
/// start's read finds it again.
#[test]
fn a_focus_read_for_a_new_listener_during_the_start_is_said_once() {
    let mut rig = Rig::pooled();
    rig.listening();
    replaced(&mut rig);
    rig.step(Input::Posted(Posted::Hooked)).nothing();
    assert_eq!(answered(&mut rig, program("Edit")), FOCUS_READ);
    rig.read.take().expect("a read was asked");
    let said = [
        "work FocusWindow(Foreground)",
        "ready",
        "stop all speech",
        "say c21",
        READS,
    ];
    let object = drain::ids(9, objid::CLIENT, 6);
    assert_eq!(draws(&mut rig, 21, object), said);
    rig.decided();
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    found(&mut rig, 22, object).nothing();
    assert_eq!(rig.decided(), ["repeat"]);
    assert!(rig.idle());
}

/// The object that read found is lost as its job gives up, behind which the
/// start's job waited: the start reads the focus, which is said.
#[test]
fn a_focus_read_for_a_new_listener_that_gives_up_leaves_the_startups_read() {
    let mut rig = Rig::pooled();
    rig.listening();
    replaced(&mut rig);
    rig.step(Input::Posted(Posted::Hooked)).nothing();
    assert_eq!(answered(&mut rig, program("Edit")), FOCUS_READ);
    let asked = found(&mut rig, 21, drain::ids(9, objid::CLIENT, 6));
    assert_eq!(asked, ["ask 40 Read Ancestors"]);
    assert_eq!(rig.answer(APP, Outcome::Ended), [READS]);
    assert_eq!(rig.decided(), [GAVE_UP]);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    rig.read.take().expect("a read was asked");
    let said = [
        "work FocusWindow(Foreground)",
        "ready",
        "stop all speech",
        "say c22",
    ];
    assert_eq!(draws(&mut rig, 22, drain::ids(9, objid::CLIENT, 6)), said);
    assert!(rig.idle());
}

/// Core has the focus read again for what `then` tells, during the start, while
/// it reads a window's foreground and the user has moved on unheard: the window
/// is said, then the focus read behind it, with the start's own read to come. It
/// gives what Core did as the object found was read.
#[track_caller]
pub(super) fn after_a_focus_moved_unheard(rig: &mut Rig, then: impl FnOnce(&mut Rig)) -> Did {
    let front = drain::FRONT;
    let top = front.window.get();
    let event = drain::win(EventKind::Foreground, front);
    assert_eq!(rig.heard_pumped(event), ["work ForegroundWindow"]);
    assert_eq!(drain::front_is(rig, top), [drain::reads(&[top])]);
    let did = drain::accepts(rig, &[top]).all();
    assert!(did.contains(&"ask 40 Read".to_owned()), "{did:?}");
    then(rig);
    assert_eq!(found(rig, 20, front), ["ask 40 Read Ancestors"]);
    let did = drain::answers_object(rig, 20, front);
    let said = [
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c20",
        READS,
    ];
    assert_eq!(did, said);
    // The foreground's older copy.
    assert_eq!(rig.decided(), ["skipped"]);
    assert_eq!(rig.step(Input::Posted(Posted::Hooked)), ["ready"]);
    assert_eq!(answered(rig, program("Edit")), ["ask 40 Read"]);
    let moved = drain::ids(9, objid::CLIENT, 6);
    assert_eq!(found(rig, 21, moved), ["ask 40 Read Ancestors"]);
    drain::answers_object(rig, 21, moved)
}

/// The focus moves unheard after a new listener has its hooks and before it has
/// registered, which it says while a window's foreground it told is read.
#[test]
fn a_foreground_read_during_the_start_does_not_stand_for_the_focus_now() {
    let mut rig = Rig::pooled();
    rig.listening();
    relaunched(&mut rig);
    let next = rig.generation(Peer::Listener);
    rig.deaf.insert(next);
    rig.listening();
    rig.decided();
    let registration = rig.last(Peer::Listener);
    let did = after_a_focus_moved_unheard(&mut rig, |rig| {
        rig.answers(Peer::Listener, registration, inputs::registered())
            .nothing();
    });
    let said = [
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c21",
        READS,
    ];
    assert_eq!(did, said);
    told::start_finds_hung(&mut rig);
    assert!(rig.idle());
}

/// Where a focus was said during the start, the object a new listener has read
/// is said once, though the start reads the focus again.
#[test]
fn a_listener_replaced_after_a_focus_told_during_the_start_has_the_focus_read() {
    let mut rig = told::said_during_the_start();
    replaced(&mut rig);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    let moved = drain::ids(9, objid::CLIENT, 6);
    assert_eq!(found(&mut rig, 21, moved), ["ask 40 Read Ancestors"]);
    let said = [
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say c21",
    ];
    assert_eq!(drain::answers_object(&mut rig, 21, moved), said);
    let hooked = rig.step(Input::Posted(Posted::Hooked));
    assert_eq!(hooked, [READS, "ready"]);
    rig.decided();
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    found(&mut rig, 22, moved).nothing();
    assert_eq!(rig.decided(), ["repeat"]);
    assert!(rig.idle());
}

/// The same where neither that read nor the start's finds any.
#[test]
fn a_focus_said_during_the_start_is_not_said_again_as_it_ends() {
    let mut rig = told::said_during_the_start();
    replaced(&mut rig);
    answered(&mut rig, FocusWindowRead::Hung(WindowHandle::of::<9>())).nothing();
    assert_eq!(rig.decided(), ["no object Hung"]);
    let hooked = rig.step(Input::Posted(Posted::Hooked));
    assert_eq!(hooked, [READS, "ready"]);
    told::start_finds_hung(&mut rig);
    assert!(rig.idle());
}

/// A focus that came while the first listener registered was told by no one, so the
/// start reads the object with the focus although a focus is committed, and it is said
/// when it is another.
#[test]
fn a_focus_lost_before_the_first_registration_is_read_by_the_start() {
    let (mut rig, registration) = first_unregistered();
    let asked = inputs::focuses(&mut rig, 7, 1);
    assert_eq!(asked, [told::LISTENER_READ]);
    let end = ReaderCrossingWalkEnd::Exhausted;
    assert_eq!(
        inputs::hears(&mut rig, 7, 1, &[], end),
        ["open 40", "assign 40", "ask 40 Read", "launch Outpost"]
    );
    assert_eq!(inputs::finds(&mut rig, 7, 1), SAID);
    rig.answers(Peer::Listener, registration, inputs::registered())
        .nothing();
    let hooked = rig.step(Input::Posted(Posted::Hooked));
    assert_eq!(hooked, [READS, "ready"]);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    let moved = drain::ids(9, objid::CLIENT, 6);
    assert_eq!(found(&mut rig, 21, moved), ["ask 40 Read Ancestors"]);
    let said = [
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say c21",
    ];
    assert_eq!(drain::answers_object(&mut rig, 21, moved), said);
}

/// The first listener, its registration not made yet, and the request for that.
fn first_unregistered() -> (Rig, RequestNumber) {
    let mut rig = Rig::pooled();
    rig.knows(APP);
    let first = rig.generation(Peer::Listener);
    rig.deaf.insert(first);
    rig.listening();
    let registration = rig.last(Peer::Listener);
    (rig, registration)
}

/// The same of a window's foreground that the hooks told and that the pump had not
/// taken as the registration was made, with the pool not up: the window is said, then
/// the focus in it.
#[test]
fn a_foreground_the_pump_holds_at_the_first_registration_does_not_stand_for_the_focus_now() {
    let (mut rig, registration) = first_unregistered();
    let ended = pool::pooled(&rig)[0];
    rig.lingering.insert(ended);
    assert_eq!(rig.step(Input::PipeEnded(ended)), ["close unassigned"]);
    rig.step(Input::Posted(Posted::Hooked)).nothing();
    let front = drain::FRONT;
    let top = front.window.get();
    rig.heard(drain::win(EventKind::Foreground, front))
        .nothing();
    rig.answers(Peer::Listener, registration, inputs::registered())
        .nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    assert_eq!(drain::front_is(&mut rig, top), [drain::reads(&[top])]);
    let did = drain::accepts(&mut rig, &[top]).all();
    assert!(did.contains(&"ask 40 Read".to_owned()), "{did:?}");
    assert_eq!(found(&mut rig, 20, front), ["ask 40 Read Ancestors"]);
    let said = ["work FocusWindow(Foreground)", "stop all speech", "say c20"];
    assert_eq!(drain::answers_object(&mut rig, 20, front), said);
    rig.decided();
    let exited = Input::Exited(ended, ChildEnd::Deliberate(ReaderEnd::PipeClosed));
    assert_eq!(rig.step(exited), ["launch Outpost", READS, "ready"]);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    let inside = drain::ids(9, objid::CLIENT, 6);
    assert_eq!(found(&mut rig, 21, inside), ["ask 40 Read Ancestors"]);
    let did = drain::answers_object(&mut rig, 21, inside).all();
    assert_eq!(did.last().map(String::as_str), Some("say c21"));
    rig.decided();
    assert!(rig.idle());
}

/// A focus drawn by a read begun before the listener ended can be older than
/// where the focus is now: it is said, and the focus is read behind it.
#[test]
fn a_focus_drawn_by_an_older_read_does_not_stand_for_the_focus_now() {
    let mut rig = ready();
    let end = drain::win(EventKind::MenuEnd, drain::ids(9, objid::CLIENT, 0));
    assert_eq!(rig.heard_pumped(end), [drain::reads(&[9])]);
    drain::accepts(&mut rig, &[9]).nothing();
    relaunched(&mut rig);
    rig.doing(|cx| cx.serve(Peer::Listener));
    let next = rig.generation(Peer::Listener);
    // The fake focus of the menu's end begins its read while none hears.
    assert_eq!(rig.pass(super::FAKE), [READS]);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    let launched = rig.launched(next);
    rig.step(launched).nothing();
    rig.decided();
    let older = drain::ids(9, objid::CLIENT, 7);
    assert_eq!(found(&mut rig, 21, older), ["ask 40 Read Ancestors"]);
    let did = drain::answers_object(&mut rig, 21, older);
    assert_eq!(
        did.and(rig.pass(Duration::from_millis(20))),
        [
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c21",
            READS
        ]
    );
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    let now = drain::ids(9, objid::CLIENT, 6);
    assert_eq!(found(&mut rig, 22, now), ["ask 40 Read Ancestors"]);
}

/// A focus whose reads were answered before its listener ended is committed and
/// said after that, so the next listener's tell of it is a repeat.
#[test]
fn a_focus_said_after_its_listener_ended_is_said_once() {
    let mut rig = on_an_element();
    assert_eq!(rig.heard(told::focused(7, 1, "c7")), [told::LISTENER_READ]);
    let end = ReaderCrossingWalkEnd::Exhausted;
    assert_eq!(inputs::hears(&mut rig, 7, 1, &[], end), ["ask 40 Read"]);
    let listener = rig.generation(Peer::Listener);
    assert_eq!(rig.step(Input::PipeEnded(listener)), ["close gone"]);
    assert_eq!(inputs::finds(&mut rig, 7, 1), SAID_NEXT);
    assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
    rig.listening_asking([READS]);
    rig.decided();
    rig.heard(told::focused(7, 1, "c7")).nothing();
    assert_eq!(rig.decided(), ["refused Repeat"]);
}

/// The object `ids`, node `number`, as a candidate of role `role` in the states
/// `states`.
fn menu_read(
    number: u64,
    ids: verbatim_model::objects::MsaaIds,
    role: Role,
    states: &[State],
) -> Vec<Done> {
    let states = states.iter().copied().collect();
    let given = [
        inputs::has(PropertyId::Role, PropertyValue::Role(role)),
        inputs::has(PropertyId::States, PropertyValue::States(states)),
    ];
    let read = inputs::answers::<CandidateRead>(given);
    let read = fixtures::node_read(number, ids.window.get(), read);
    vec![Done::Read(inputs::addressed(read, ids))]
}

/// A classic menu takes no window's focus, which stays on the control behind it
/// (`GetGUIThreadInfo`). So while the menu is open the control is not said, with
/// an item selected and before any is; once it has closed, the control is.
#[test]
fn the_control_behind_an_open_menu_is_not_said() {
    let selected = [State::Focused];
    let cases = [
        (Role::MenuItem, 2, &selected[..], true),
        (Role::MenuItem, 2, &[], false),
        (Role::Menu, 0, &[], true),
        (Role::Menu, 0, &[State::Invisible], false),
    ];
    for (role, child, states, open) in cases {
        let mut rig = ready();
        let menu = drain::ids(5, objid::CLIENT, child);
        let heard = rig.heard(drain::win(EventKind::MsaaFocus, menu));
        assert_eq!(heard, [drain::reads(&[5])]);
        assert_eq!(drain::accepts(&mut rig, &[5]), ["ask 40 Read"]);
        let candidate = menu_read(30, menu, role, &selected);
        assert_eq!(
            msaa::answers(&mut rig, candidate),
            ["ask 40 Read Ancestors"]
        );
        let said = ["work FocusWindow(Foreground)", "stop all speech", "say c30"];
        assert_eq!(drain::answers_object(&mut rig, 30, menu), said);
        relaunched(&mut rig);
        rig.listening_asking(["ask 40 Read"]);
        rig.decided();
        let did = msaa::answers(&mut rig, menu_read(30, menu, role, states));
        if open {
            did.nothing();
            assert_eq!(rig.decided(), ["repeat"], "{role:?} {states:?}");
            assert!(rig.read(|core| core.queue.last_focus().is_menu()));
        } else {
            assert_eq!(did, [READS], "{role:?} {states:?}");
        }
    }
}
