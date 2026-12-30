//! The focus through each window's API: the walk the listener ends at an
//! MSAA window and the program's outpost completes, the ancestors met by
//! their nodes, each window's verdict, where a focus's window is judged, and
//! the MSAA focus (`docs/parity/backends.md`, "When a focus's window is
//! judged", and ADR 0003, "A UI Automation focus read").

pub(super) mod items;
mod repeats;
mod returns;
mod verdicts;

use verbatim_model::objects::{ProviderAnswer, objid};

use crate::tests::inputs::NodeRead;
use verbatim_control_protocol::{CommittedFocus, ControlIdentity, EntryWindow, WindowClass};
use verbatim_model::class::Class;
use verbatim_model::objects::MsaaIds;
use verbatim_model::property::{Attribute, Attributes};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::window::RawWindow;
use verbatim_model::{Role, State, StateSet, WindowHandle};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::ReaderMsaaNodeRef;
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    FromListener, ListenerTell, ProcessKey, ReaderUiaFocusTell, fixtures,
};
use verbatim_protocol::peer::{PropertyRead, PropertyReads};

use super::APP;
use super::focus::{entered, gained, held};
use super::inputs::{as_found, committed_read, control_of, has};
use super::inputs::{control, focuses, hears, joined, reacted};
use super::pump::{inside_the_focus, item, watched};
use super::rig::Did;
use super::rig::Rig;
use crate::features::{CandidateRead, EnteredRead};
use crate::sim::in_window_of;
use crate::{Input, Peer};

/// The window the tests' MSAA objects are in, whose class decides no API.
pub(super) const WINDOW: u64 = 9;

/// A class NVDA's lists do not name.
const UNDECIDED: &str = "Undecided";

/// An MSAA ancestor `number` in window `window`, which the outpost keeps as
/// its node `number` and which has no identity, as a reached object has
/// none.
pub(super) fn ancestor(number: u64, window: u64, focused: bool) -> NodeRead {
    let states = if focused {
        StateSet::new().with(State::Focused)
    } else {
        StateSet::new()
    };
    let states = has(PropertyId::States, PropertyValue::States(states));
    fixtures::node_read(number, window, control_of(number, [states]))
}

/// The MSAA object `ids`, read as its event named it, the outpost's node
/// `number`.
pub(super) fn object(number: u64, ids: MsaaIds, focused: bool) -> NodeRead {
    super::inputs::addressed(ancestor(number, ids.window.get(), focused), ids)
}

/// The MSAA object `ids` as a candidate's read answers it, its role and
/// states alone, the outpost's node `number`.
pub(super) fn candidate(number: u64, ids: MsaaIds, focused: bool) -> NodeRead {
    let states = if focused {
        StateSet::new().with(State::Focused)
    } else {
        StateSet::new()
    };
    let states = has(PropertyId::States, PropertyValue::States(states));
    let read = fixtures::node_read(
        number,
        ids.window.get(),
        super::inputs::answers::<CandidateRead>([states]),
    );
    super::inputs::addressed(read, ids)
}

/// `read` as of an `IAccessible2` object with the unique id `unique_id`, made by
/// the event ids `event`, or reached from another object.
pub(super) fn ia2(mut read: NodeRead, event: Option<MsaaIds>, unique_id: i32) -> NodeRead {
    use verbatim_model::objects::HeldIds;
    use verbatim_protocol::peer::{ReaderMsaaNodeRef, ReaderNodeRef, ReaderRef};
    let held = HeldIds {
        event: event.map(MsaaIds::event_ids),
        held_child: 0,
    };
    read.values.0.extend([
        has(PropertyId::MsaaAddress, PropertyValue::MsaaAddress(held)),
        has(PropertyId::Ia2UniqueId, PropertyValue::Integer(unique_id)),
    ]);
    let sent = ReaderRef::sent(read.node.id(), read.node.window());
    read.node = ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Ia2(sent));
    read
}

/// The application answers the candidate's read of `ids` with its object,
/// focused, as node `number`: the drawn focus's job then asks for that
/// node and its ancestry.
#[track_caller]
pub(super) fn drawn(rig: &mut Rig, number: u64, ids: MsaaIds) {
    let read = vec![Done::Read(candidate(number, ids, true))];
    assert_eq!(answers(rig, read), [MSAA_READ]);
}

/// An MSAA focus's read: its object with its text, and its ancestors.
pub(super) const MSAA_READ: &str = "ask 40 Read Ancestors";

/// Ancestor `number` as the walk of `shouldAllowIAccessibleFocusEvent`
/// answers it, whose reader judged its states.
pub(super) fn unread(number: u64) -> NodeRead {
    fixtures::node_read(number, 1, PropertyReads::default())
}

/// The client object of [`WINDOW`], child `child`.
pub(super) const fn client(child: i32) -> MsaaIds {
    MsaaIds {
        window: WindowHandle::of::<WINDOW>(),
        object: objid::CLIENT,
        child,
    }
}

/// The object `ids` names in [`WINDOW`], as an event names it.
pub(super) fn named(ids: MsaaIds) -> crate::EventObject {
    let window = fixtures::window_of_class(WINDOW, "Edit");
    let program = ProcessKey::Run(fixtures::RUN);
    crate::EventObject::Msaa(crate::EventMsaa::of(
        &window, program, ids.object, ids.child,
    ))
}

/// The listener tells of the application's process, whose record Core
/// already holds, so it keeps its verdicts, and nothing more is done.
#[track_caller]
fn told_of(rig: &mut Rig) {
    let process = FromListener::Process(ProcessKey::Run(fixtures::RUN));
    rig.tells(process).nothing();
}

/// The application answers with the outcomes `steps`.
#[track_caller]
pub(super) fn answers(rig: &mut Rig, steps: Vec<Done>) -> Did {
    let steps = steps.into_iter().map(StepOutcome::Done);
    rig.answer(APP, super::inputs::answered(steps))
}

/// The listener tells of an MSAA focus on `ids`, which asks for a pump at
/// once: what Core did.
#[track_caller]
fn msaa_tell(rig: &mut Rig, ids: MsaaIds) -> Did {
    rig.heard(super::drain::win(EventKind::MsaaFocus, ids))
}

/// The pump reads the acceptance facts of [`WINDOW`], of `class`, the
/// window in front, with nothing else running.
#[track_caller]
fn accepted(rig: &mut Rig, did: &Did, class: &str) -> Did {
    assert_eq!(*did, ["work Acceptance([WindowHandle(9)])"]);
    rig.accepts(vec![fixtures::window_of_class(WINDOW, class)])
}

/// The listener tells of an MSAA focus on `ids` in [`WINDOW`], of `class`,
/// with nothing else running, so the pump it asks for reads its window's
/// acceptance facts at once: what Core did once they are answered.
#[track_caller]
pub(super) fn msaa_focus(rig: &mut Rig, ids: MsaaIds, class: &str) -> Did {
    assert_eq!(ids.window, WindowHandle::of::<WINDOW>());
    let did = msaa_tell(rig, ids);
    accepted(rig, &did, class)
}

/// The listener tells of a UI Automation focus on control `number` in
/// [`WINDOW`], of `class`, with its probe of the window when it made one,
/// and Core does nothing.
fn uia_focus(rig: &mut Rig, number: u64, window: Box<WindowFacts>, probe: Option<bool>) {
    uia_tell(rig, number, window, probe).nothing();
}

/// The listener tells of a UI Automation focus on control `number` in
/// [`WINDOW`], of `class`, with its probe of the window, begun now, when it
/// made one: what Core did.
#[track_caller]
pub(super) fn uia_tell(
    rig: &mut Rig,
    number: u64,
    window: Box<WindowFacts>,
    probe: Option<bool>,
) -> Did {
    let probe = probe.map(|provider| {
        let answer = if provider {
            ProviderAnswer::Provider
        } else {
            ProviderAnswer::NoProvider
        };
        super::inputs::probe(WINDOW, answer, rig.now.0)
    });
    let tell = ReaderUiaFocusTell {
        element: super::inputs::element(number, WINDOW),
        window,
        checked: super::inputs::checked(probe),
        ..fixtures::focus(number)
    };
    rig.heard(ListenerTell::UiaFocus(tell))
}

/// The application answers the provider read of [`WINDOW`] with its probe,
/// begun at `began_us`.
#[track_caller]
pub(super) fn provider(rig: &mut Rig, provider: bool, began_us: u64) -> Did {
    let answer = if provider {
        ProviderAnswer::Provider
    } else {
        ProviderAnswer::NoProvider
    };
    probed(rig, answer, began_us)
}

/// The application answers the provider read of [`WINDOW`] with a probe
/// that answered `answer`, begun at `began_us`.
#[track_caller]
fn probed(rig: &mut Rig, answer: ProviderAnswer, began_us: u64) -> Did {
    let probe = super::inputs::probe(WINDOW, answer, began_us);
    let answer = PropertyRead {
        id: PropertyId::UiaProvider,
        value: Ok(Some(PropertyValue::Probe(probe))),
    };
    let read = fixtures::msaa_read(50, WINDOW, PropertyReads(vec![answer]));
    answers(rig, vec![Done::Read(read)])
}

/// The commit of a focus the walk met nothing for: its watch, the
/// foreground steps' read of the window in front and their cut, then what
/// the focus says, `said`.
pub(super) fn committed(said: &str) -> [String; 4] {
    [
        "ask 40 Follow".to_owned(),
        "work FocusWindow(Foreground)".to_owned(),
        "stop all speech".to_owned(),
        format!("say {said}"),
    ]
}

/// The commit of an MSAA object's focus the walk met nothing for: as
/// [`committed`], but its watch sends no follow, since a follow registers
/// on UI Automation elements alone.
pub(super) fn object_committed(said: &str) -> [String; 3] {
    [
        "work FocusWindow(Foreground)".to_owned(),
        "stop all speech".to_owned(),
        format!("say {said}"),
    ]
}

/// The same as [`object_committed`], replacing a focus whose watch was
/// sent: that watch is cancelled while the window in front is read.
pub(super) fn object_replacing(said: &str) -> [String; 4] {
    [
        "work FocusWindow(Foreground)".to_owned(),
        "cancel 40 Withdrawn".to_owned(),
        "stop all speech".to_owned(),
        format!("say {said}"),
    ]
}

#[test]
fn the_pump_runs_when_only_the_outposts_completion_meets_the_focus() {
    let mut rig = Rig::listening_with(&[APP]);
    let watch = inside_the_focus(&mut rig);
    item(&mut rig, watch, EventKind::UiaTextChanged).nothing();
    // The listener's walk ends at an MSAA window: its outpost completes it,
    // before any pump.
    assert_eq!(
        hears(
            &mut rig,
            4,
            1,
            &[],
            ReaderCrossingWalkEnd::Msaa(WindowHandle::of::<5>())
        ),
        ["ask 40 Read Ancestors"]
    );
    assert_eq!(watched(&mut rig), []);
    // The completion meets the focus: the watch's item runs, then the
    // commit, with no find of its own.
    let mut focused = control(4, 1);
    focused.node = fixtures::node(104, 1);
    let met = super::inputs::walk(
        vec![ancestor(5, 5, false)],
        ReaderCrossingWalkEnd::Before(0),
    );
    assert_eq!(
        answers(&mut rig, vec![Done::Read(as_found(focused)), met]),
        joined(&[], "c4")[2..].to_vec()
    );
    assert_eq!(watched(&mut rig), [EventKind::UiaTextChanged]);
    let reactions = reacted(&mut rig);
    assert!(
        reactions.ends_with(&[entered(5), gained(4, true)]),
        "{reactions:?}"
    );
}

/// Commits control 1, its listener's ancestors `listener` (the second with
/// no runtime id), then the outpost's MSAA ancestors 5 and 6 of window 5.
fn completed(rig: &mut Rig) {
    assert_eq!(focuses(rig, 1, 1), ["ask Listener Read Ancestors"]);
    // NVDA's 100 objects, the focus counted.
    let climbs = Some("Container None Some(Steps(99))");
    assert_eq!(rig.ends_at.as_deref(), climbs);
    let mut unnamed = control(3, 1);
    for answer in &mut unnamed.values.0 {
        if answer.id == PropertyId::RuntimeId {
            answer.value = Ok(None);
        }
    }
    let walk = super::inputs::walk(
        vec![control(2, 1), unnamed],
        ReaderCrossingWalkEnd::Msaa(WindowHandle::of::<5>()),
    );
    let steps = vec![
        StepOutcome::Done(Done::Read(control(1, 1))),
        StepOutcome::Done(walk),
    ];
    assert_eq!(
        rig.answer(Peer::Listener, super::inputs::answered(steps)),
        ["ask 40 Read Ancestors"]
    );
    // The outpost walks on for what is left of the most a walk takes.
    assert_eq!(
        rig.ends_at.as_deref(),
        Some("Container None Some(Steps(97))")
    );
    // The application's focus is another control: the focus is not found.
    let walked = vec![ancestor(5, 5, false), ancestor(6, 5, false)];
    assert_eq!(
        answers(
            rig,
            vec![
                Done::Read(as_found(control(8, 1))),
                super::inputs::walk(walked, ReaderCrossingWalkEnd::Exhausted)
            ],
        ),
        ["work FocusWindow(Foreground)", "stop all speech", "say c1"]
    );
}

#[test]
fn an_msaa_ancestor_is_known_by_its_node_and_an_element_by_its_runtime_id() {
    let mut rig = Rig::listening_with(&[APP]);
    completed(&mut rig);
    let kept = rig.read(|core| core.focus().kept_ids());
    assert_eq!(
        kept,
        [
            None,
            None,
            Some(super::inputs::ids(&[5])[0]),
            Some(super::inputs::ids(&[6])[0])
        ]
    );
    assert_eq!(focuses(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
    // The focus and control 2 by their runtime ids; control 3, which the
    // listener read and has none, by nothing; 5 and 6 by their nodes.
    let until = rig.until.clone().expect("a walk");
    assert!(
        until.starts_with("[Runtime(RuntimeId([42, 1])), Runtime(RuntimeId([42, 2])), Node("),
        "{until}"
    );
    assert_eq!(until.matches("Node(").count(), 2, "{until}");
}

#[test]
fn the_end_of_the_reader_that_keeps_an_msaa_ancestor_detaches_the_ancestry() {
    let mut rig = Rig::listening_with(&[APP]);
    completed(&mut rig);
    assert!(!held(&mut rig).detached);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    assert_eq!(
        rig.pass(std::time::Duration::ZERO),
        ["open 40", "launch Outpost"]
    );
    let held = held(&mut rig);
    assert!(held.detached);
    // The UI Automation entries keep their identities; the MSAA ones, whose
    // reader ended, are left with none.
    let ancestry = held
        .ancestry
        .iter()
        .map(|entry| (entry.identity.as_deref(), entry.window));
    let element = |n| format!("Identity(Element(ElementKey(RuntimeId([42, {n}]))))");
    let (first, second) = (element(1), element(2));
    assert_eq!(
        ancestry.collect::<Vec<_>>(),
        [
            (Some(first.as_str()), 1),
            (Some(second.as_str()), 1),
            (None, 1),
            (None, 5),
            (None, 5)
        ]
    );
    assert_eq!(
        rig.decided(),
        ["ended 40.1", "exited 40.1 Deliberate(PipeClosed)"]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// A plain window among a program's ancestors, whose own object its outpost
/// could not fetch, is entered as any is and said by its title
/// (`nvda/source/NVDAObjects/__init__.py` 262 to 270).
#[test]
fn a_plain_window_a_programs_walk_answers_is_said_by_its_title() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let msaa = ReaderCrossingWalkEnd::Msaa(WindowHandle::of::<5>());
    assert_eq!(hears(&mut rig, 1, 1, &[], msaa), ["ask 40 Read Ancestors"]);
    let title = [
        has(PropertyId::Name, PropertyValue::Text("Fruit".to_owned())),
        has(PropertyId::Role, PropertyValue::Role(Role::Window)),
    ];
    let title = super::inputs::answers::<EnteredRead>(title);
    let window = super::inputs::plain(fixtures::node_read(5, 5, title));
    let above = super::inputs::walk(
        vec![window, ancestor(6, 5, false)],
        ReaderCrossingWalkEnd::Exhausted,
    );
    let did = answers(&mut rig, vec![Done::Read(as_found(control(1, 1))), above]);
    let said = [
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say Fruit Window",
        "say c1",
    ];
    assert_eq!(did, said);
}

/// The focus report gives what a rule can name of an `IAccessible2` object and
/// of a plain window: of both their window, and of the object its attributes.
#[test]
fn the_focus_report_tells_an_object_and_a_plain_window_apart() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let msaa = ReaderCrossingWalkEnd::Msaa(WindowHandle::of::<5>());
    assert_eq!(hears(&mut rig, 1, 1, &[], msaa), ["ask 40 Read Ancestors"]);
    let attributes = Attributes([("tag".to_owned(), Attribute::Text("p".to_owned()))].into());
    let read = || {
        let raw = RawWindow {
            class: Class::of("Page"),
            control_id: 7,
        };
        super::inputs::answers::<EnteredRead>([
            has(PropertyId::RawWindow, PropertyValue::RawWindow(raw)),
            has(
                PropertyId::Ia2Attributes,
                PropertyValue::Attributes(attributes.clone()),
            ),
        ])
    };
    let mut page = fixtures::msaa_read(6, 5, read());
    page.node =
        verbatim_protocol::peer::ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Ia2(fixtures::sent(6, 5)));
    let window = super::inputs::plain(fixtures::node_read(5, 5, read()));
    let above = super::inputs::walk(vec![page, window], ReaderCrossingWalkEnd::Exhausted);
    let did = answers(&mut rig, vec![Done::Read(as_found(control(1, 1))), above]);
    let said = [
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c1",
    ];
    assert_eq!(did, said);
    let CommittedFocus::Live { ancestry, .. } = rig.reducer.focus_report() else {
        panic!("a live focus");
    };
    let told = ancestry.ancestors.into_iter();
    let told = told.map(|entry| (entry.window_read, entry.identity));
    let window = EntryWindow {
        class: Some(WindowClass {
            seen: "Page".to_owned(),
            real: "Page".to_owned(),
        }),
        control_id: 7,
    };
    let window = Ok(Some(window));
    let object = ControlIdentity::Ia2 {
        attributes: Ok(Some(attributes.clone())),
    };
    assert_eq!(
        told.collect::<Vec<_>>(),
        [(window.clone(), object), (window, ControlIdentity::Window),]
    );
}

/// An MSAA focus's ancestors are kept by their nodes, as the completion's
/// are, so a later walk meets them.
#[test]
fn an_msaa_focuss_ancestors_are_kept_by_their_nodes() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(msaa_focus(&mut rig, client(0), "Edit"), ["ask 40 Read"]);
    drawn(&mut rig, 20, client(0));
    let walked = vec![ancestor(5, WINDOW, false)];
    assert_eq!(
        answers(
            &mut rig,
            vec![
                committed_read(object(20, client(0), true)),
                super::inputs::walk(walked, ReaderCrossingWalkEnd::Exhausted),
            ],
        ),
        object_committed("c20")
    );
    let kept = rig.read(|core| core.focus().kept_ids());
    assert_eq!(kept, [Some(super::inputs::ids(&[5])[0])]);
}

/// A page's row is not said as the focus enters it, though its cell names it
/// by `accParent`, which gives no event ids: its unique id is its identity
/// (`NVDAObjects/IAccessible/ia2Web.py` 187 to 192). Its table is said.
#[test]
fn a_pages_row_reached_from_its_cell_is_not_said() {
    use verbatim_model::Role;
    let reached = |number: u64, role: Role, class: &str| {
        let values = control_of(
            number,
            [
                in_window_of(class),
                has(PropertyId::Role, PropertyValue::Role(role)),
            ],
        );
        let id = i32::try_from(number).expect("a small number");
        ia2(fixtures::node_read(number, WINDOW, values), None, -id)
    };
    let start = ["work FocusWindow(Foreground)", "stop all speech"];
    for (class, entered) in [
        ("MozillaWindowClass", &["say c107 Table"][..]),
        (UNDECIDED, &["say c107 Table", "say c106 Row"]),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        assert_eq!(msaa_focus(&mut rig, client(5), "Edit"), ["ask 40 Read"]);
        drawn(&mut rig, 105, client(5));
        let row = reached(106, Role::Row, class);
        let table = reached(107, Role::Table, class);
        let steps = vec![
            committed_read(object(105, client(5), true)),
            super::inputs::walk(vec![row, table], ReaderCrossingWalkEnd::Exhausted),
        ];
        let said = [&start[..], entered, &["say c105"]].concat();
        assert_eq!(answers(&mut rig, steps), said, "{class}");
    }
}
