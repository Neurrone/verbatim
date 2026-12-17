//! A foreground whose object is being read as a UI Automation focus is told
//! (`docs/design/live-focus.md`, section 13.2), over the sequence of a run
//! of `dialog_in_notepad` (2026-12-17): Escape closed Notepad's Open dialog,
//! the document's focus was told 0.2 ms before the foreground's object read
//! answered, and told again 4 ms after.

use verbatim_model::objects::ProviderAnswer;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{EventKind, ListenerTell, ReaderUiaFocusTell, fixtures};

use super::{
    CANDIDATE, FRONT, READ, TOP, accepts, candidate_of, front_is, reads, reads_object, told, window,
};
use crate::Peer;
use crate::features::ControlRead;
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::tests::APP;
use crate::tests::inputs::{self, NodeRead, has};
use crate::tests::msaa::{answers, object_committed};
use crate::tests::rig::{Did, Rig};

/// The document's window, under [`TOP`].
const DOCUMENT: u64 = 9;

/// The focus job's read by the listener.
const LISTENER_READ: &str = "ask Listener Read Ancestors";

/// The tell of a UI Automation focus on element `number` in the window of
/// `facts`, the listener's check having found the element of token `kept`
/// still focused.
fn focus(number: u64, mut facts: Box<WindowFacts>, kept: Option<u64>) -> ListenerTell {
    facts.window.class = verbatim_model::class::Class::of("RAIL_WINDOW");
    let handle = facts.window.handle.get();
    let probe = inputs::probe(handle, ProviderAnswer::Provider, 0);
    let mut checked = inputs::checked(Some(probe));
    checked.kept = kept
        .into_iter()
        .map(|number| (fixtures::sent(number, handle), Ok(true)))
        .collect();
    ListenerTell::UiaFocus(ReaderUiaFocusTell {
        element: inputs::element(number, handle),
        window: facts,
        checked,
        ..fixtures::focus(number)
    })
}

/// The tell of a focus on the document, kept as token `number`.
fn document_focus(number: u64, kept: Option<u64>) -> ListenerTell {
    focus(number, window(DOCUMENT, TOP, TOP), kept)
}

/// Notepad's top-level client, read as node `number`: a pane with a system
/// menu, named by the window's title.
fn title(number: u64) -> NodeRead {
    let values = inputs::answers::<ControlRead>([
        has(
            PropertyId::Name,
            PropertyValue::Text("a.txt - Notepad".into()),
        ),
        has(PropertyId::Role, PropertyValue::Role(Role::Pane)),
        has(PropertyId::SystemMenu, PropertyValue::Flag(true)),
    ]);
    inputs::addressed(fixtures::node_read(number, TOP, values), FRONT)
}

/// The document, read as node `number`.
fn document(number: u64) -> NodeRead {
    let values = inputs::answers::<ControlRead>([
        has(PropertyId::Name, PropertyValue::Text("Text editor".into())),
        has(PropertyId::Role, PropertyValue::Role(Role::Document)),
    ]);
    let read = inputs::identified(7, DOCUMENT, values);
    inputs::windowed(
        NodeRead {
            node: fixtures::node(number, DOCUMENT),
            ..read
        },
        |window| {
            window.top_level = WindowHandle::of::<TOP>();
            window.root_owner = WindowHandle::of::<TOP>();
        },
    )
}

/// The foreground of [`TOP`] told and drained: its object's read is asked.
#[track_caller]
fn foreground_being_read(rig: &mut Rig) {
    told(rig, EventKind::Foreground, FRONT).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    assert_eq!(front_is(rig, TOP), [reads(&[TOP])]);
    assert_eq!(accepts(rig, &[TOP]), [CANDIDATE]);
}

/// The readers answer the document's focus job, whose walk the listener
/// ends at Notepad's MSAA window and the outpost completes with `above` up
/// to `end`: what Core then did.
#[track_caller]
fn reads_document(rig: &mut Rig, above: Vec<NodeRead>, end: ReaderCrossingWalkEnd) -> Did {
    let msaa = ReaderCrossingWalkEnd::Msaa(WindowHandle::of::<TOP>());
    let steps = [Done::Read(document(1)), inputs::walk(Vec::new(), msaa)];
    let heard = inputs::answered(steps.map(StepOutcome::Done));
    assert_eq!(rig.answer(Peer::Listener, heard), [READ]);
    let found = vec![Done::Read(document(107)), inputs::walk(above, end)];
    answers(rig, found)
}

/// The document's focus, told while the foreground's object is read, is the
/// last queued focus as the foreground would join, so the foreground is
/// refused as the focus within it, its older copy with no read, and the
/// document's focus told again is a repeat: the title is said once, as the
/// window the document's focus enters, and the document once.
#[test]
fn a_focus_told_inside_a_window_whose_foreground_is_being_read_says_the_title_once() {
    let mut rig = Rig::listening_with(&[APP]);
    foreground_being_read(&mut rig);
    rig.heard(document_focus(7, None)).nothing();
    assert_eq!(candidate_of(&mut rig, 30, FRONT), [LISTENER_READ]);
    rig.heard(document_focus(8, Some(7))).nothing();
    let end = ReaderCrossingWalkEnd::Exhausted;
    assert_eq!(
        reads_document(&mut rig, vec![title(31)], end),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say a.txt - Notepad",
            "say Text editor Document"
        ]
    );
    let within = "refused FocusWithin";
    assert_eq!(rig.decided(), [within, within, "refused Repeat"]);
}

/// A foreground with no focus told inside it is said.
#[test]
fn a_foreground_with_no_focus_told_inside_it_is_said() {
    let mut rig = Rig::listening_with(&[APP]);
    foreground_being_read(&mut rig);
    assert_eq!(reads_object(&mut rig, 30, FRONT), object_committed("c30"));
    assert_eq!(rig.decided(), ["skipped"]);
}

/// A focus told in another top-level window, now in front, while the
/// foreground's object is read drops no foreground: the foreground joins
/// behind it, as NVDA queues it.
#[test]
fn a_focus_told_in_another_window_leaves_the_foreground_to_join() {
    let mut rig = Rig::listening_with(&[APP]);
    foreground_being_read(&mut rig);
    rig.heard(focus(7, window(12, 12, 12), None)).nothing();
    assert_eq!(candidate_of(&mut rig, 30, FRONT), [LISTENER_READ]);
    assert_eq!(rig.decided(), ["skipped"]);
    let end = ReaderCrossingWalkEnd::Exhausted;
    assert_eq!(inputs::hears(&mut rig, 7, 12, &[], end), [CANDIDATE]);
    assert_eq!(
        inputs::finds(&mut rig, 7, 12),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c7",
            READ
        ]
    );
    let walked = vec![Done::Read(title(30)), inputs::walk(Vec::new(), end)];
    assert_eq!(
        answers(&mut rig, walked),
        [
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say a.txt - Notepad"
        ]
    );
}

/// A focus told once the foreground has joined enters below it: the title,
/// then the document.
#[test]
fn a_focus_told_after_the_foreground_joined_enters_below_it() {
    let mut rig = Rig::listening_with(&[APP]);
    foreground_being_read(&mut rig);
    assert_eq!(candidate_of(&mut rig, 30, FRONT), [READ]);
    rig.heard(document_focus(7, None)).nothing();
    let end = ReaderCrossingWalkEnd::Exhausted;
    let walked = vec![Done::Read(title(30)), inputs::walk(Vec::new(), end)];
    assert_eq!(
        answers(&mut rig, walked),
        [
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say a.txt - Notepad",
            LISTENER_READ
        ]
    );
    let end = ReaderCrossingWalkEnd::Before(0);
    assert_eq!(
        reads_document(&mut rig, Vec::new(), end),
        ["ask 40 Follow", "say Text editor Document"]
    );
    assert_eq!(rig.decided(), ["skipped"]);
}
