//! The focus job and the focus's record, one test per row of the core surface
//! design's "Rules per input" and per cell where the states differ.

mod cells;
mod commits;
mod detached;
mod kept;
mod refused;

use verbatim_model::objects::RuntimeId;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{Id, fixtures, step};
use verbatim_protocol::peer::{ListenerTell, NoAnswer, ReaderChecked, ReaderUiaFocusTell};

use super::APP;
use super::inputs::{
    FOUND, finds, first, focus_tell, focuses, gains, hears, ids, joined, reacted, runtime,
};
use super::rig::Rig;
use crate::features::FocusSlot;
use crate::machinery::focus::EntryFields;
use crate::probe::{self, Focused};

/// The record, whole, as a test compares it: each field of the commit held,
/// every field of each ancestry entry, and the last queued focus's element.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Held {
    pub(super) generation: Option<String>,
    pub(super) detached: bool,
    pub(super) node: Option<Id>,
    /// The focus, then its ancestors.
    pub(super) ancestry: Vec<EntryFields>,
    pub(super) late: Vec<FocusSlot>,
    pub(super) queued: Option<Id>,
}

#[track_caller]
pub(super) fn held(rig: &mut Rig) -> Held {
    rig.read(|core| {
        let focus = core.focus();
        Held {
            generation: focus.generation().map(|it| format!("{it:?}")),
            detached: focus.detached(),
            node: focus.node().map(|node| node.test_node().id()),
            ancestry: focus.ancestry_fields(),
            late: focus.late(),
            queued: core.queue.last_focus().element_id(),
        }
    })
}

/// Nothing was said of a control.
const NEVER_SAID: &str =
    "Reported { name: Never, value: Never, states: Never, description: Never }";

/// Control `number` of window 1, as [`control`](super::inputs::control) reads it, of a program the
/// listener has not told, with no behaviour; `said` when its focus was
/// announced, which remembers what was read; read as the focus when
/// `focus`, else as an entered ancestor.
pub(super) fn entry(number: u64, said: bool, focus: bool) -> EntryFields {
    let name = format!("Some(\"c{number}\")");
    let reported = if said {
        let was = "value: Was(None), states: Was(StateSet(0)), description: Was(None)";
        format!("Reported {{ name: Was(Some(Name(Read(\"c{number}\")))), {was} }}")
    } else {
        NEVER_SAID.to_owned()
    };
    let unread = format!(
        "role: Ok(None), value: Ok(None), states: Ok(None), description: Ok(None), {PRESENTATION}"
    );
    EntryFields {
        identity: Some(format!(
            "Identity(Element(ElementKey(RuntimeId([42, {number}]))))"
        )),
        window: 1,
        app: "NotRead".to_owned(),
        read: format!("FocusRead {{ fields: FocusReadFields {{ name: Ok({name}), {unread} }} }}"),
        text: None,
        placed: if focus { FOCUS_PLACED } else { ENTERED_PLACED }.to_owned(),
        composed: "Composed { plain: Behaviours(0), edit: None }".to_owned(),
        reported,
    }
}

/// What the focus's place read of a test's control: no shortcut, no level.
const FOCUS_PLACED: &str = "Focus { keyboard_shortcut: Ok(None), level: Ok(None) }";

/// What an entered ancestor's place read of a test's control: no list's
/// shortcut.
const ENTERED_PLACED: &str = "Entered { list_shortcut: Ok(None) }";

/// What an ancestry entry's read holds of the facts its speech and
/// presentability add, none of which the tests' controls have.
const PRESENTATION: &str = "position_in_set: Ok(None), set_size: Ok(None), is_content: Ok(None), system_menu: Ok(None), automation_id: Ok(None), ia2_attributes: Ok(None)";

/// What a fixture commit holds of its focus, which nothing was read of.
pub(super) fn fixture_entry() -> EntryFields {
    let unread = format!(
        "name: Ok(None), role: Ok(None), value: Ok(None), states: Ok(None), description: Ok(None), {PRESENTATION}"
    );
    EntryFields {
        identity: None,
        window: 1,
        app: "NotRead".to_owned(),
        read: format!("FocusRead {{ fields: FocusReadFields {{ {unread} }} }}"),
        text: None,
        placed: FOCUS_PLACED.to_owned(),
        composed: "Composed { plain: Behaviours(0), edit: None }".to_owned(),
        reported: NEVER_SAID.to_owned(),
    }
}

/// The record after a commit of the generation `generation`, the first's 2, since
/// the starting state is the first: of the ancestry `names`, whose focus was
/// announced and accepted as a UI Automation focus, found as control `found`
/// or not.
pub(super) fn live(generation: u64, found: Option<u64>, names: &[u64]) -> Held {
    let focus = &names[..names.len().min(1)];
    live_said(generation, found, names, focus, focus.first().copied())
}

/// The same, where the controls `said` were announced as the focus, by
/// this commit or an earlier one whose ancestry it kept, and the last focus
/// accepted is control `accepted`.
pub(super) fn live_said(
    generation: u64,
    found: Option<u64>,
    names: &[u64],
    said: &[u64],
    accepted: Option<u64>,
) -> Held {
    let found = found.map(|number| ids(&[number + 100])[0]);
    let ancestry = names.iter().enumerate().map(|(at, number)| {
        let said = said.contains(number);
        entry(*number, said, at == 0 || said)
    });
    Held {
        generation: Some(format!("Generation<Focus>({generation})")),
        detached: false,
        node: found,
        ancestry: ancestry.collect(),
        late: Vec::new(),
        queued: accepted.map(|number| ids(&[number])[0]),
    }
}

pub(super) fn entered(number: u64) -> Focused {
    Focused::Entered(Some(format!("c{number}")))
}

pub(super) fn gained(number: u64, found: bool) -> Focused {
    Focused::Gained(Some(format!("c{number}")), found)
}

/// The walk stops at these controls' runtime ids, in order.
pub(super) fn stops_at(numbers: &[u64]) -> String {
    let known = numbers.iter().map(|number| {
        verbatim_protocol::peer::batch::Known::Runtime(RuntimeId(vec![42, runtime(*number)]))
    });
    format!("{:?}", known.collect::<Vec<_>>())
}

#[test]
fn a_first_focus_found_is_watched_cuts_and_enters_every_ancestor() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        held(&mut rig),
        Held {
            generation: None,
            detached: false,
            node: None,
            ancestry: Vec::new(),
            late: Vec::new(),
            queued: None,
        }
    );
    let did = gains(&mut rig, 1, (&[2, 3], ReaderCrossingWalkEnd::Exhausted), 1);
    assert_eq!(did, FOUND);
    assert_eq!(rig.until, Some(stops_at(&[])));
    assert_eq!(held(&mut rig), live(2, Some(1), &[1, 2, 3]));
    let outermost_first = [entered(3), entered(2), gained(1, true)];
    assert_eq!(reacted(&mut rig), outermost_first);
}

#[test]
fn a_focus_that_meets_the_ancestry_joins_it_drops_the_old_watch_and_enters_only_what_it_walked() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let did = gains(&mut rig, 4, (&[5], ReaderCrossingWalkEnd::Before(1)), 4);
    assert_eq!(did, joined(&[1], "c4"));
    assert_eq!(rig.until, Some(stops_at(&[1, 2, 3])));
    // Met at place 1, control 2: the new ancestry is 4, 5, then 2 and 3.
    assert_eq!(held(&mut rig), live(3, Some(4), &[4, 5, 2, 3]));
    assert_eq!(reacted(&mut rig), [entered(5), gained(4, true)]);
}

#[test]
fn a_focus_inside_the_committed_focus_enters_nothing() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let did = gains(&mut rig, 4, (&[], ReaderCrossingWalkEnd::Before(0)), 4);
    assert_eq!(did, joined(&[], "c4"));
    // The old focus, now an ancestor, keeps what was said of it.
    let kept = live_said(3, Some(4), &[4, 1, 2, 3], &[4, 1], Some(4));
    assert_eq!(held(&mut rig), kept);
    assert_eq!(reacted(&mut rig), [gained(4, true)]);
}

#[test]
fn a_focus_whose_node_is_not_found_is_committed_unfound() {
    let mut rig = Rig::listening_with(&[APP]);
    let did = gains(&mut rig, 1, (&[2], ReaderCrossingWalkEnd::Exhausted), 1);
    assert_eq!(did, FOUND);
    assert_eq!(reacted(&mut rig), [entered(2), gained(1, true)]);
    // The application reports another element focused, and its window's
    // element is another, as Start's search results do.
    let did = gains(&mut rig, 4, (&[], ReaderCrossingWalkEnd::Exhausted), 9);
    // Control 1 left the ancestry, so its speech is dropped; the walk met
    // nothing, so the foreground steps run.
    let unfound = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Read",
        "drop stale 1",
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say c4",
    ];
    assert_eq!(did, unfound);
    assert_eq!(held(&mut rig), live(3, None, &[4]));
    assert_eq!(reacted(&mut rig), [gained(4, false)]);
}

#[test]
fn a_first_focus_not_found_is_committed_unfound() {
    let mut rig = Rig::listening_with(&[APP]);
    let did = gains(&mut rig, 1, (&[2], ReaderCrossingWalkEnd::Exhausted), 9);
    let unfound = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c1",
    ];
    assert_eq!(did, unfound);
    assert_eq!(held(&mut rig), live(2, None, &[1, 2]));
    assert_eq!(reacted(&mut rig), [entered(2), gained(1, false)]);
}

/// Tab, then a quick Shift+Tab: the focus returns to the last focus accepted
/// while the newer one is still read. NVDA judges the repeat against the
/// last focus queued, the newer one (`UIAHandler/__init__.py` 902 to 917), so
/// it queues the return and says it; the focus job judges it at its turn,
/// when the newer one is accepted, and reads it.
#[test]
fn a_return_to_the_last_focus_accepted_behind_a_newer_focus_is_said() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(focuses(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
    let still = ReaderChecked {
        worked: fixtures::worked(0, 0, 0),
        probe: None,
        keyboard_focus: None,
        kept: [(fixtures::sent(1, 1), Ok(true))].into_iter().collect(),
    };
    let back = focus_tell(1, 1, Some(still));
    rig.heard(back).nothing();
    assert_eq!(
        hears(&mut rig, 4, 1, &[], ReaderCrossingWalkEnd::Before(1)),
        ["ask 40 Read"]
    );
    let next = [
        "ask 40 Follow",
        "drop stale 1",
        "say c4",
        "ask Listener Read Ancestors",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(finds(&mut rig, 4, 1), next);
    assert_eq!(
        hears(&mut rig, 1, 1, &[], ReaderCrossingWalkEnd::Before(1)),
        ["ask 40 Read"]
    );
    assert_eq!(finds(&mut rig, 1, 1), joined(&[2], "c1")[2..].to_vec());
    assert_eq!(held(&mut rig), live(4, Some(1), &[1, 2, 3]));
    assert_eq!(reacted(&mut rig), [gained(4, true), gained(1, true)]);
}

/// Has the probe call the focus, and keep the call for it.
fn keeps_a_call(rig: &mut Rig) {
    assert_eq!(
        rig.does(|cx| {
            let focus = cx.read(|core| core.focus().node()).expect("a focus");
            cx.call_focus(
                &focus,
                |asked| asked.about_action(|subject| step::Activate { subject }),
                |_act, got| probe::answered(got),
            )
            .expect("the focus has an action")
            .keep_for(FocusSlot::Probe);
        }),
        ["ask 40 Activate"]
    );
}

fn ended() -> verbatim_protocol::peer::NotRead {
    verbatim_protocol::peer::NotRead::Unanswered(verbatim_protocol::peer::Unanswered::ReaderEnded)
}

/// What a job judges of the focus it kept: whether it is the focus, and
/// whether it is still of the commit it was kept from.
fn judged(rig: &mut Rig, kept: &crate::FocusHandle) -> (bool, bool) {
    let kept = kept.clone();
    let judged = rig.doing(move |cx| (cx.is(&kept), cx.still(&kept)));
    rig.done().nothing();
    judged
}

/// The focus the record lends now.
fn kept(rig: &mut Rig) -> crate::FocusHandle {
    rig.read(|core| core.focus().focus_handle())
        .expect("a focus is committed")
}

/// What the listener's check found of a focus: the element of `kept`
/// still focused or not, and the keyboard focus `keyboard_focus`.
fn checked_with(
    kept: Vec<(u64, Result<bool, NoAnswer>)>,
    keyboard_focus: Option<Result<bool, NoAnswer>>,
) -> ReaderChecked {
    ReaderChecked {
        worked: fixtures::worked(0, 0, 0),
        probe: None,
        keyboard_focus,
        kept: kept
            .into_iter()
            .map(|(number, kept)| (fixtures::sent(number, 1), kept))
            .collect(),
    }
}

/// The tell's window, with another top-level window in front and active.
fn behind(mut tell: ReaderUiaFocusTell) -> ListenerTell {
    use verbatim_model::objects::WindowRelation;
    let facts = &mut tell.window;
    if let Some(front) = facts.foreground.as_mut() {
        front.window_is = WindowRelation::Outside;
        front.root_owner_is = WindowRelation::Outside;
        front.same_root_owner = false;
    }
    if let Some(active) = facts.active.as_mut() {
        active.window_is = WindowRelation::Outside;
    }
    ListenerTell::UiaFocus(tell)
}

/// The UI Automation arrival chain's checks run in NVDA's order, each tell
/// refused by the first that refuses it (`UIAHandler/__init__.py` 887 to
/// 922, then `eventHandler.shouldAcceptEvent`): not native, then the
/// repeat, then acceptance, then the keyboard focus. Each refusal is logged
/// on the tell's own trace, makes no entry and leaves the last queued focus
/// as it was.
#[test]
fn the_arrival_chains_checks_run_in_order() {
    let repeated = || checked_with(vec![(1, Ok(true))], None);
    let unfocused = || checked_with(Vec::new(), Some(Ok(false)));
    let foreign = |mut tell: ReaderUiaFocusTell| {
        tell.window = fixtures::window_of_class(1, "Edit");
        ListenerTell::UiaFocus(tell)
    };
    let focus_of = super::inputs::focus_of;
    let cases: [(ListenerTell, &str); 3] = [
        (
            foreign(focus_of(1, 1, Some(repeated()))),
            "refused NotNative",
        ),
        (behind(focus_of(1, 1, Some(repeated()))), "refused Repeat"),
        (
            behind(focus_of(4, 1, Some(unfocused()))),
            "refused Acceptance(Unrelated)",
        ),
    ];
    for (tell, logged) in cases {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        let before = held(&mut rig);
        rig.heard(tell).nothing();
        assert_eq!(held(&mut rig), before, "{logged}");
        assert_eq!(rig.decided(), [logged]);
    }
}

/// A repeat check with no answer drops nothing, as NVDA's `COMError` drops
/// nothing (`UIAHandler/__init__.py` 902 to 922): the focus is read.
#[test]
fn a_repeat_check_with_no_answer_drops_nothing() {
    use verbatim_protocol::peer::AppFailure;
    for kept in [
        Err(NoAnswer::Gone),
        Err(NoAnswer::Failed(AppFailure::TimedOut)),
        Err(NoAnswer::Defect),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        let name = format!("{kept:?}");
        let tell = focus_tell(1, 1, Some(checked_with(vec![(1, kept)], None)));
        assert_eq!(rig.heard(tell), ["ask Listener Read Ancestors"], "{name}");
    }
}

/// A text step about a node whose API reads no text, and an act on a node
/// with no action, are refused as a reader refuses them, never written: an
/// `IAccessible2` object's text is not read yet, and a plain window has
/// neither text nor action. A plain MSAA object's text is asked, which the
/// reader answers for a classic edit control's.
#[test]
fn a_step_about_a_text_or_action_its_node_lacks_is_refused_unwritten() {
    use crate::machinery::control::{action_subject, text_subject};
    use verbatim_protocol::peer::{PeerGeneration, ReaderMsaaNodeRef, ReaderNodeRef};
    let held = |node| fixtures::held(PeerGeneration(fixtures::request(2)), node);
    let element = held(fixtures::node(1, 1));
    let object = held(fixtures::msaa_node(2, 1));
    let ia2 = held(ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Ia2(fixtures::sent(
        4, 1,
    ))));
    let window = held(ReaderNodeRef::Window(fixtures::sent(3, 1)));
    assert!(text_subject(&element).is_ok());
    assert!(text_subject(&object).is_ok());
    let refused = |node| format!("{:?}", text_subject(node));
    assert_eq!(refused(&ia2), "Err(Refused(NoText))");
    assert_eq!(refused(&window), "Err(Refused(Unsupported))");
    let acts = [&element, &object, &window].map(|node| action_subject(node).is_ok());
    assert_eq!(acts, [true, true, false]);
    assert_eq!(
        format!("{:?}", action_subject(&window)),
        "Err(Refused(Unsupported))"
    );
}
