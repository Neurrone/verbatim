//! The focus through each window's API: the walk the listener ends at an
//! MSAA window and the program's outpost completes, the ancestors met by
//! their nodes, each window's verdict, where a focus's window is judged, and
//! the MSAA focus (`docs/parity/backends.md`, "When a focus's window is
//! judged", and ADR 0003, "A UI Automation focus read").

use verbatim_model::objects::ProviderAnswer;

use std::time::Duration;

use verbatim_model::event_kind::EventKind;
use verbatim_model::objects::MsaaIds;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{State, StateSet, WindowHandle};
use verbatim_protocol::peer::batch::{Ancestry, Done, NodeRead, StepOutcome, WalkEnd};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::window::{TellWindow, WindowFacts};
use verbatim_protocol::peer::{AppFailure, NoAnswer, PropertyRead, PropertyReads};
use verbatim_protocol::peer::{FromListener, ProcessKey, Tell, Told, fixtures};

use super::Did;
use super::focus::{entered, gained, held};
use super::pump::{inside_the_focus, item, watched};
use super::{APP, Rig, control_of, has};
use super::{control, finds, first, focuses, hears, joined, reacted};
use crate::features::CandidateRead;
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
    super::addressed(ancestor(number, ids.window.0, focused), ids)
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
        ids.window.0,
        super::answers::<CandidateRead>([states]),
    );
    super::addressed(read, ids)
}

/// The application answers the candidate's read of `ids` with its object,
/// focused, as node `number`: the drawn focus's job then asks for that
/// node and its line.
#[track_caller]
pub(super) fn drawn(rig: &mut Rig, number: u64, ids: MsaaIds) {
    let read = vec![Done::Read(candidate(number, ids, true))];
    assert_eq!(answers(rig, read), ["ask 40 Read Ancestors"]);
}

/// Ancestor `number` as the live walk of `shouldAllowIAccessibleFocusEvent`
/// reads it, its states alone.
pub(super) fn states_of(number: u64, focused: bool) -> NodeRead {
    let states = if focused {
        StateSet::new().with(State::Focused)
    } else {
        StateSet::new()
    };
    let answer = PropertyRead {
        id: PropertyId::States,
        value: Ok(Some(PropertyValue::States(states))),
    };
    fixtures::node_read(number, 1, PropertyReads(vec![answer]))
}

/// The client object of [`WINDOW`], child `child`.
pub(super) const fn client(child: i32) -> MsaaIds {
    MsaaIds {
        window: WindowHandle(WINDOW),
        object: -4,
        child,
    }
}

/// The listener tells of the application's process, so Core keeps its
/// verdicts, and has the listener watch it.
#[track_caller]
fn told_of(rig: &mut Rig) {
    let process = FromListener::Process(ProcessKey::Run(fixtures::RUN));
    assert_eq!(rig.tells(process), ["watch 40 created 1"]);
}

/// The application answers with the outcomes `steps`.
#[track_caller]
pub(super) fn answers(rig: &mut Rig, steps: Vec<Done>) -> Did {
    let steps = steps.into_iter().map(StepOutcome::Done);
    rig.answer(APP, super::answered(steps))
}

/// The listener tells of an MSAA focus on `ids`, in a window of `class`,
/// which asks for a pump at once: what Core did.
#[track_caller]
fn msaa_tell(rig: &mut Rig, ids: MsaaIds, class: &str) -> Did {
    let tell = Tell {
        object: Told::Msaa(ids),
        window: Ok(Some(fixtures::window_of_class(ids.window.0, class))),
        ..fixtures::tell(EventKind::MsaaFocus, 1)
    };
    rig.heard(tell)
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
    assert_eq!(ids.window, WindowHandle(WINDOW));
    let did = msaa_tell(rig, ids, class);
    accepted(rig, &did, class)
}

/// The listener tells of a UI Automation focus on control `number` in
/// [`WINDOW`], of `class`, with its probe of the window when it made one,
/// and Core does nothing.
fn uia_focus(rig: &mut Rig, number: u64, window: TellWindow, probe: Option<bool>) {
    uia_tell(rig, number, window, probe).nothing();
}

/// The listener tells of a UI Automation focus on control `number` in
/// [`WINDOW`], of `class`, with its probe of the window, begun now, when it
/// made one: what Core did.
#[track_caller]
pub(super) fn uia_tell(rig: &mut Rig, number: u64, window: TellWindow, probe: Option<bool>) -> Did {
    let probe = probe.map(|provider| {
        let answer = if provider {
            ProviderAnswer::Provider
        } else {
            ProviderAnswer::NoProvider
        };
        super::probe(WINDOW, answer, rig.now.0)
    });
    let tell = Tell {
        object: super::element(number, WINDOW),
        window,
        checked: Some(super::checked(probe)),
        ..fixtures::tell(EventKind::UiaFocus, number)
    };
    rig.heard(tell)
}

/// The application answers the provider read of [`WINDOW`] with its probe,
/// begun at `began_us`.
#[track_caller]
fn provider(rig: &mut Rig, provider: bool, began_us: u64) -> Did {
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
    let probe = super::probe(WINDOW, answer, began_us);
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
    item(&mut rig, watch, EventKind::ValueChange).nothing();
    // The listener's walk ends at an MSAA window: its outpost completes it,
    // before any pump.
    assert_eq!(
        hears(&mut rig, 4, 1, &[], WalkEnd::Msaa(WindowHandle(5))),
        ["ask 40 Read Ancestors"]
    );
    assert_eq!(watched(&mut rig), []);
    // The completion meets the focus: the watch's item runs, then the
    // commit, with no find of its own.
    let mut focused = control(4, 1);
    focused.node = fixtures::node(104, 1);
    let met = super::walk(vec![ancestor(5, 5, false)], WalkEnd::Met(0));
    assert_eq!(
        answers(&mut rig, vec![Done::Read(focused), met]),
        joined(&[], "c4")[2..].to_vec()
    );
    assert_eq!(watched(&mut rig), [EventKind::ValueChange]);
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
    let mut unnamed = control(3, 1);
    for answer in &mut unnamed.values.0 {
        if answer.id == PropertyId::RuntimeId {
            answer.value = Ok(None);
        }
    }
    let walk = super::walk(vec![control(2, 1), unnamed], WalkEnd::Msaa(WindowHandle(5)));
    let steps = vec![
        StepOutcome::Done(Done::Read(control(1, 1))),
        StepOutcome::Done(walk),
    ];
    assert_eq!(
        rig.answer(Peer::Listener, super::answered(steps)),
        ["ask 40 Read Ancestors"]
    );
    // The application's focus is another control: the focus is not found.
    let walked = vec![ancestor(5, 5, false), ancestor(6, 5, false)];
    assert_eq!(
        answers(
            rig,
            vec![Done::Read(control(8, 1)), super::walk(walked, WalkEnd::Top)],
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
            Some(super::ids(&[5])[0]),
            Some(super::ids(&[6])[0])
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
fn the_end_of_the_reader_that_keeps_an_msaa_ancestor_detaches_the_line() {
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
    let line = held
        .line
        .iter()
        .map(|entry| (entry.identity.as_deref(), entry.window));
    let element = |n| format!("Identity(Element(ElementKey(RuntimeId([42, {n}]))))");
    let (first, second) = (element(1), element(2));
    assert_eq!(
        line.collect::<Vec<_>>(),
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
        ["ended 40 6", "exited 6 Deliberate(PipeClosed)"]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

#[test]
fn a_ui_automation_focus_whose_windows_class_says_msaa_never_waits_as_a_focus() {
    let mut rig = Rig::listening_with(&[APP]);
    // A focus job waits for its read, so a focus told now would wait.
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let edit = Ok(Some(fixtures::window_of_class(WINDOW, "Edit")));
    uia_focus(&mut rig, 7, edit, None);
    assert!(!rig.reducer.core().focus_waits());
    assert_eq!(rig.decided(), ["refused NotNative"]);
}

#[test]
fn an_msaa_focus_whose_windows_class_says_ui_automation_never_waits_as_a_focus() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    // It waits for the pump, unsorted, behind the focus job.
    msaa_tell(&mut rig, client(0), "RAIL_WINDOW").nothing();
    assert!(!rig.reducer.core().focus_waits());
    assert_eq!(hears(&mut rig, 1, 1, &[], WalkEnd::Top), ["ask 40 Read"]);
    let did = [
        &committed("c1")[..],
        &["work Acceptance([WindowHandle(9)])".to_owned()],
    ]
    .concat();
    assert_eq!(finds(&mut rig, 1, 1), did);
    let rail = fixtures::window_of_class(WINDOW, "RAIL_WINDOW");
    rig.accepts(vec![rail]).nothing();
    assert!(!rig.reducer.core().focus_waits());
    assert_eq!(rig.decided(), ["refused UiaWindow"]);
}

/// A UI Automation focus is judged by its own probe as it arrives, whatever
/// verdict stands: one standing on UI Automation does not make a focus
/// whose probe found no provider native.
#[test]
fn a_ui_automation_focus_is_judged_by_its_probe_whatever_stands() {
    let mut rig = Rig::listening_with(&[APP]);
    told_of(&mut rig);
    assert_eq!(msaa_focus(&mut rig, client(0), UNDECIDED), ["ask 40 Read"]);
    provider(&mut rig, true, 0).nothing();
    uia_focus(&mut rig, 7, Ok(Some(undecided())), Some(false));
    assert_eq!(rig.decided(), ["refused UiaWindow", "refused NotNative"]);
}

/// A dropped UI Automation focus's probe that found no provider is written,
/// and the MSAA focus that follows is read with no provider read of its own,
/// its walk sent the verdict.
#[test]
fn a_dropped_ui_automation_focuss_probe_spares_the_next_msaa_focus_its_provider_read() {
    let mut rig = Rig::listening_with(&[APP]);
    uia_focus(&mut rig, 7, Ok(Some(undecided())), Some(false));
    // The MSAA focus that follows is read with no provider read of its own,
    // and its walk is sent the verdict.
    assert_eq!(msaa_focus(&mut rig, client(0), UNDECIDED), ["ask 40 Read"]);
    drawn(&mut rig, 20, client(0));
    let verdicts = rig.verdicts.clone().expect("a walk");
    assert_eq!(
        verdicts,
        "[Verdict { window: WindowHandle(9), backend: Msaa }]"
    );
    assert_eq!(rig.decided(), ["refused NotNative"]);
}

#[test]
fn a_ui_automation_focus_whose_window_has_no_probe_is_not_native() {
    let mut rig = Rig::listening_with(&[APP]);
    told_of(&mut rig);
    uia_focus(&mut rig, 7, Ok(Some(undecided())), None);
    assert_eq!(rig.decided(), ["refused NotNative"]);
}

/// "Versions judged", and the limit of two holders of verdicts: the MSAA
/// focus's provider read times out while the UI Automation focus of the
/// same change arrives with the listener's probe, which found a provider.
/// Each is judged by its own probe, so both are taken, where NVDA's one
/// cache would judge both by its first answer
/// (`docs/parity/backends.md`, "When a focus's window is judged").
#[test]
fn both_focuses_of_one_change_are_taken_when_the_outposts_probe_times_out() {
    let mut rig = Rig::listening_with(&[APP]);
    told_of(&mut rig);
    assert_eq!(msaa_focus(&mut rig, client(0), UNDECIDED), ["ask 40 Read"]);
    uia_focus(&mut rig, 7, Ok(Some(undecided())), Some(true));
    let now = rig.now.0;
    assert_eq!(
        probed(&mut rig, ProviderAnswer::TimedOut, now),
        ["ask 40 Read"]
    );
    // The UI Automation focus was queued as it arrived, while the pump
    // read the MSAA focus, which is queued after it, as NVDA's UI Automation
    // thread queues its focus while the pump runs.
    assert_eq!(
        answers(&mut rig, vec![Done::Read(candidate(20, client(0), true))]),
        ["ask Listener Read Ancestors"]
    );
    assert_eq!(
        hears(&mut rig, 7, WINDOW, &[], WalkEnd::Top),
        ["ask 40 Read"]
    );
    // The UI Automation focus is committed, then the MSAA focus's job reads
    // its line at its turn.
    assert_eq!(
        finds(&mut rig, 7, WINDOW),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c7",
            "ask 40 Read Ancestors"
        ]
    );
    assert_eq!(
        answers(
            &mut rig,
            vec![
                Done::Read(object(20, client(0), true)),
                super::walk(Vec::new(), WalkEnd::Top),
            ],
        ),
        [
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say c20"
        ]
    );
    // Its line was read after the commit before it, so none is stale.
    assert_eq!(rig.decided(), [""; 0]);
}

#[test]
fn an_msaa_focus_in_a_ui_automation_window_ends_at_its_provider_read() {
    let mut rig = Rig::listening_with(&[APP]);
    told_of(&mut rig);
    assert_eq!(msaa_focus(&mut rig, client(0), UNDECIDED), ["ask 40 Read"]);
    provider(&mut rig, true, 0).nothing();
    // The verdict stands: the next ends with no read at all.
    msaa_focus(&mut rig, client(0), UNDECIDED).nothing();
    assert_eq!(rig.decided(), ["refused UiaWindow"; 2]);
}

/// A verdict stands half a second from its probe's start, as NVDA's stands
/// from before its check (`UIAHandler/__init__.py` 1371 to 1378), not from
/// the answer's arrival: a probe that took longer than that is judged by its
/// job, and leaves nothing standing for the next focus, which asks again.
#[test]
fn a_verdict_stands_from_its_probes_start() {
    let mut rig = Rig::listening_with(&[APP]);
    told_of(&mut rig);
    assert_eq!(msaa_focus(&mut rig, client(0), UNDECIDED), ["ask 40 Read"]);
    rig.pass(Duration::from_millis(600)).nothing();
    assert_eq!(provider(&mut rig, false, 0), ["ask 40 Read"]);
    drawn(&mut rig, 20, client(0));
    // Past its half second as it arrives, so not written: the walk is sent
    // no verdict.
    assert_eq!(rig.verdicts.as_deref(), Some("[]"));
    assert_eq!(
        answers(
            &mut rig,
            vec![
                Done::Read(object(20, client(0), true)),
                super::walk(Vec::new(), WalkEnd::Top),
            ],
        ),
        object_committed("c20")
    );
    assert_eq!(msaa_focus(&mut rig, client(4), UNDECIDED), ["ask 40 Read"]);
}

/// A verdict that ends while a UI Automation focus's read waits changes
/// nothing: the focus was judged native as it arrived, and is committed.
#[test]
fn a_verdict_that_ends_while_a_focus_is_read_leaves_its_judgement_as_it_arrived() {
    let mut rig = Rig::listening_with(&[APP]);
    told_of(&mut rig);
    // A verdict of UI Automation on the window, standing from 0.
    assert_eq!(msaa_focus(&mut rig, client(0), UNDECIDED), ["ask 40 Read"]);
    provider(&mut rig, true, 0).nothing();
    // The focus comes inside the verdict's half second, and is read.
    rig.pass(Duration::from_millis(490)).nothing();
    let undecided = Ok(Some(fixtures::window_of_class(WINDOW, UNDECIDED)));
    assert_eq!(
        uia_tell(&mut rig, 7, undecided, Some(true)),
        ["ask Listener Read Ancestors"]
    );
    // The verdict ends while the read waits.
    rig.pass(Duration::from_millis(20)).nothing();
    assert_eq!(
        hears(&mut rig, 7, WINDOW, &[], WalkEnd::Top),
        ["ask 40 Read"]
    );
    assert_eq!(finds(&mut rig, 7, WINDOW), committed("c7"));
    assert_eq!(reacted(&mut rig), [gained(7, true)]);
    assert_eq!(rig.decided(), ["refused UiaWindow"]);
}

/// The same for a verdict that ends while the job asks the program for its
/// focus, after its read.
#[test]
fn a_verdict_that_ends_while_the_programs_focus_is_asked_leaves_its_judgement_as_it_arrived() {
    let mut rig = Rig::listening_with(&[APP]);
    told_of(&mut rig);
    assert_eq!(msaa_focus(&mut rig, client(0), UNDECIDED), ["ask 40 Read"]);
    provider(&mut rig, true, 0).nothing();
    rig.pass(Duration::from_millis(480)).nothing();
    let undecided = Ok(Some(fixtures::window_of_class(WINDOW, UNDECIDED)));
    assert_eq!(
        uia_tell(&mut rig, 7, undecided, Some(true)),
        ["ask Listener Read Ancestors"]
    );
    // The read is answered while the verdict stands, and the find after it
    // ends.
    rig.pass(Duration::from_millis(10)).nothing();
    assert_eq!(
        hears(&mut rig, 7, WINDOW, &[], WalkEnd::Top),
        ["ask 40 Read"]
    );
    rig.pass(Duration::from_millis(20)).nothing();
    assert_eq!(finds(&mut rig, 7, WINDOW), committed("c7"));
    assert_eq!(reacted(&mut rig), [gained(7, true)]);
    assert_eq!(rig.decided(), ["refused UiaWindow"]);
}

/// A provider read answered without its probe, or with its probe's read
/// failed, which the reader never sends, is malformed: the job ends,
/// writing no verdict, so the next
/// focus asks again.
#[test]
fn a_provider_read_answered_without_its_probe_ends_the_job_and_writes_no_verdict() {
    for value in [Ok(None), Err(AppFailure::TimedOut)] {
        let mut rig = Rig::listening_with(&[APP]);
        told_of(&mut rig);
        assert_eq!(msaa_focus(&mut rig, client(0), UNDECIDED), ["ask 40 Read"]);
        let missing = PropertyRead {
            id: PropertyId::UiaProvider,
            value,
        };
        let read = fixtures::msaa_read(50, WINDOW, PropertyReads(vec![missing]));
        answers(&mut rig, vec![Done::Read(read)]).nothing();
        assert_eq!(msaa_focus(&mut rig, client(0), UNDECIDED), ["ask 40 Read"]);
        assert_eq!(rig.decided(), ["refused Unread(Unanswered(Malformed))"]);
    }
}

/// A walk's answer with a probe of [`WINDOW`] that found no provider, begun
/// now, each ancestor answered as a focus's walk reads it.
fn probed_walk(rig: &Rig, ancestors: Vec<NodeRead>, end: WalkEnd) -> Done {
    let probe = super::probe(WINDOW, ProviderAnswer::NoProvider, rig.now.0);
    Done::Ancestors(Ancestry {
        ancestors: ancestors.into_iter().map(super::entered).collect(),
        end,
        probes: vec![probe],
    })
}

/// An MSAA focus in [`WINDOW`], whose class decides nothing, is read with no
/// provider read of its own: a verdict on the window stands.
fn a_verdict_stands(rig: &mut Rig) {
    assert_eq!(msaa_focus(rig, client(5), UNDECIDED), ["ask 40 Read"]);
}

/// The listener's walk carries a probe of a window it crossed: Core writes
/// it as the window's verdict.
#[test]
fn the_probe_of_the_listeners_walk_is_written() {
    let mut rig = Rig::listening_with(&[APP]);
    told_of(&mut rig);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let walk = probed_walk(&rig, Vec::new(), WalkEnd::Top);
    let steps = vec![
        StepOutcome::Done(Done::Read(control(1, 1))),
        StepOutcome::Done(walk),
    ];
    assert_eq!(
        rig.answer(Peer::Listener, super::answered(steps)),
        ["ask 40 Read"]
    );
    assert_eq!(
        finds(&mut rig, 1, 1),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1"
        ]
    );
    a_verdict_stands(&mut rig);
}

/// The outpost's completion carries a probe of a window it crossed.
#[test]
fn the_probe_of_the_outposts_completion_is_written() {
    let mut rig = Rig::listening_with(&[APP]);
    told_of(&mut rig);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    assert_eq!(
        hears(&mut rig, 1, 1, &[], WalkEnd::Msaa(WindowHandle(5))),
        ["ask 40 Read Ancestors"]
    );
    let walked = probed_walk(&rig, vec![ancestor(5, 5, false)], WalkEnd::Top);
    assert_eq!(
        answers(&mut rig, vec![Done::Read(control(8, 1)), walked]),
        ["work FocusWindow(Foreground)", "stop all speech", "say c1"]
    );
    a_verdict_stands(&mut rig);
}

/// An MSAA focus's walk carries a probe of a window it crossed.
#[test]
fn the_probe_of_an_msaa_focuss_walk_is_written() {
    let mut rig = Rig::listening_with(&[APP]);
    told_of(&mut rig);
    assert_eq!(msaa_focus(&mut rig, client(0), "Edit"), ["ask 40 Read"]);
    drawn(&mut rig, 20, client(0));
    let walked = probed_walk(&rig, Vec::new(), WalkEnd::Top);
    assert_eq!(
        answers(
            &mut rig,
            vec![Done::Read(object(20, client(0), true)), walked],
        ),
        object_committed("c20")
    );
    a_verdict_stands(&mut rig);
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
                Done::Read(object(20, client(0), true)),
                super::walk(walked, WalkEnd::Top),
            ],
        ),
        object_committed("c20")
    );
    let kept = rig.read(|core| core.focus().kept_ids());
    assert_eq!(kept, [Some(super::ids(&[5])[0])]);
}

/// A verdict no longer standing is dropped at the next write, so the record
/// holds only the windows probed in the last half second, with no owner to
/// end it.
#[test]
fn a_verdict_no_longer_standing_is_dropped_at_the_next_write() {
    let mut rig = Rig::listening_with(&[APP]);
    uia_focus(&mut rig, 7, Ok(Some(undecided())), Some(false));
    let held = |rig: &mut Rig| rig.read(|core| core.verdicts.len());
    assert_eq!(held(&mut rig), 1);
    rig.pass(Duration::from_millis(510)).nothing();
    // Another window's probe, which is written, and drops the first.
    let probe = super::probe(WINDOW + 1, ProviderAnswer::NoProvider, rig.now.0);
    let tell = Tell {
        window: Ok(Some(fixtures::window_of_class(WINDOW + 1, UNDECIDED))),
        checked: Some(super::checked(Some(probe))),
        ..fixtures::tell(EventKind::NameChange, 3)
    };
    rig.heard(tell).nothing();
    assert_eq!(held(&mut rig), 1);
    let standing = rig.read(|core| core.verdict_on(WindowHandle(WINDOW + 1)));
    assert_eq!(standing, Some(verbatim_model::Backend::Msaa));
    assert_eq!(rig.decided(), ["refused NotNative"]);
}

/// Commits the MSAA focus on `ids`, in a window whose class says MSAA, its
/// object read as node `number`.
#[track_caller]
pub(super) fn takes(rig: &mut Rig, ids: MsaaIds, number: u64) -> Did {
    assert_eq!(msaa_focus(rig, ids, "Edit"), ["ask 40 Read"]);
    drawn(rig, number, ids);
    answers(
        rig,
        vec![
            Done::Read(object(number, ids, true)),
            super::walk(Vec::new(), WalkEnd::Top),
        ],
    )
}

#[test]
fn an_msaa_focus_that_repeats_the_last_one_accepted_is_dropped_after_its_read() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(takes(&mut rig, client(0), 20), object_committed("c20"));
    assert_eq!(msaa_focus(&mut rig, client(0), "Edit"), ["ask 40 Read"]);
    let again = vec![Done::Read(candidate(21, client(0), true))];
    assert_eq!(answers(&mut rig, again), [""; 0]);
    assert_eq!(rig.decided(), ["repeat"]);
}

/// The review's list sequence: a list's focus on its item 3 is taken, and
/// a later focus redirected to item 3 again is no repeat, since a list
/// gives a deleted item's child id to the next item.
#[test]
fn a_focus_redirected_to_the_child_last_accepted_is_no_repeat() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(takes(&mut rig, client(3), 20), object_committed("c20"));
    let again = object_committed("c21");
    assert_eq!(takes(&mut rig, client(3), 21), again);
}

#[test]
fn a_ui_automation_focus_is_never_a_repeat_of_an_msaa_one() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(
        takes(&mut rig, client(0), 20),
        [
            "drop stale 1",
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say c20"
        ]
    );
    // Control 1 again, which the listener's check says still has the focus.
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
}

/// NVDA's `shouldAllowIAccessibleFocusEvent`
/// (`NVDAObjects/IAccessible/__init__.py` 874 to 892): the object's own
/// states, then, only when it is not focused, its ancestors' states read
/// live up to the top, whatever line is held: taken when one is focused,
/// refused when none is or the walk fails.
#[test]
fn an_msaa_focus_is_taken_only_if_it_or_an_ancestor_read_up_to_the_top_is_focused() {
    // Focused itself: no walk, and taken.
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(takes(&mut rig, client(0), 20), object_committed("c20"));
    assert_eq!(rig.decided(), [""; 0]);
    // Not focused, with a focus committed: its ancestors read live from the
    // top, not up to the line held.
    for above in [Some(true), Some(false), None] {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        assert_eq!(msaa_focus(&mut rig, client(3), "Edit"), ["ask 40 Read"]);
        let unfocused = vec![Done::Read(candidate(20, client(3), false))];
        assert_eq!(answers(&mut rig, unfocused), ["ask 40 Ancestors"]);
        assert_eq!(rig.until.as_deref(), Some("[]"));
        let walked = if let Some(focused) = above {
            let line = vec![states_of(1, false), states_of(2, focused)];
            answers(&mut rig, vec![super::walk(line, WalkEnd::Top)])
        } else {
            let failed = StepOutcome::NotThere(verbatim_protocol::peer::batch::Missing::Object);
            rig.answer(APP, super::answered([failed]))
        };
        let (taken, logged): (&[&str], &[&str]) = if above == Some(true) {
            (&["ask 40 Read Ancestors"], &[])
        } else {
            (&[], &["refused NotFocused"])
        };
        assert_eq!(walked, taken, "{above:?}");
        assert_eq!(rig.decided(), logged, "{above:?}");
    }
}

#[test]
fn a_found_ui_automation_focus_is_unchanged_with_no_msaa_window() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    assert_eq!(hears(&mut rig, 1, 1, &[2], WalkEnd::Top), ["ask 40 Read"]);
    assert_eq!(
        finds(&mut rig, 1, 1),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1"
        ]
    );
}

/// An MSAA focus judged MSAA at its job's first turn, by the verdict
/// standing then, is taken though that verdict ends while its walk is read.
#[test]
fn an_msaa_focus_judged_at_its_first_turn_is_taken_though_its_verdict_ends_during_its_walk() {
    let mut rig = Rig::listening_with(&[APP]);
    told_of(&mut rig);
    assert_eq!(msaa_focus(&mut rig, client(0), UNDECIDED), ["ask 40 Read"]);
    assert_eq!(provider(&mut rig, false, 0), ["ask 40 Read"]);
    drawn(&mut rig, 20, client(0));
    let taken = vec![
        Done::Read(object(20, client(0), true)),
        super::walk(Vec::new(), WalkEnd::Top),
    ];
    assert_eq!(answers(&mut rig, taken), object_committed("c20"));
    rig.pass(Duration::from_millis(490)).nothing();
    a_verdict_stands(&mut rig);
    drawn(&mut rig, 21, client(5));
    rig.pass(Duration::from_millis(20)).nothing();
    let taken = vec![
        Done::Read(object(21, client(5), true)),
        super::walk(Vec::new(), WalkEnd::Top),
    ];
    // Neither MSAA focus's watch was sent, so the commit cancels nothing.
    assert_eq!(answers(&mut rig, taken), object_committed("c21"));
}

/// A UI Automation focus judged native as it arrived asks the program for
/// its focus when its completion fails, though the verdict on its window
/// ended while the completion waited.
#[test]
fn a_ui_automation_focus_whose_completion_fails_keeps_its_judgement_as_it_arrived() {
    let mut rig = Rig::listening_with(&[APP]);
    told_of(&mut rig);
    assert_eq!(msaa_focus(&mut rig, client(0), UNDECIDED), ["ask 40 Read"]);
    provider(&mut rig, true, 0).nothing();
    rig.pass(Duration::from_millis(480)).nothing();
    let undecided = Ok(Some(fixtures::window_of_class(WINDOW, UNDECIDED)));
    assert_eq!(
        uia_tell(&mut rig, 7, undecided, Some(true)),
        ["ask Listener Read Ancestors"]
    );
    assert_eq!(
        hears(&mut rig, 7, WINDOW, &[], WalkEnd::Msaa(WindowHandle(5))),
        ["ask 40 Read Ancestors"]
    );
    rig.pass(Duration::from_millis(30)).nothing();
    let malformed = super::answered(Vec::new());
    assert_eq!(rig.answer(APP, malformed), ["ask 40 Read"]);
    assert_eq!(finds(&mut rig, 7, WINDOW), committed("c7"));
    assert_eq!(
        rig.decided(),
        ["refused UiaWindow", "malformed 6 Some(StepCount)"]
    );
}

/// A window of [`WINDOW`] whose class decides nothing.
fn undecided() -> Box<WindowFacts> {
    fixtures::window_of_class(WINDOW, UNDECIDED)
}

/// Sequence A's kind: a UI Automation focus whose listener's probe found no
/// provider is not native, and is dropped as it arrives (`isNativeUIAElement`,
/// `UIAHandler/__init__.py` 1534 to 1541, judged at 887).
#[test]
fn a_ui_automation_focus_whose_probe_found_no_provider_never_waits_as_a_focus() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    uia_focus(&mut rig, 7, Ok(Some(undecided())), Some(false));
    assert!(!rig.reducer.core().focus_waits());
    assert_eq!(rig.decided(), ["refused NotNative"]);
}

/// Sequence A2: a UI Automation focus with no found window, or whose
/// window's lookup failed, is not native (1573 to 1575), and is dropped as it
/// arrives.
#[test]
fn a_ui_automation_focus_with_no_window_never_waits_as_a_focus() {
    for window in [Ok(None), Err(NoAnswer::Failed(AppFailure::TimedOut))] {
        let mut rig = Rig::listening_with(&[APP]);
        assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
        let name = format!("{window:?}");
        // The listener's check makes no probe of a window it did not find.
        uia_focus(&mut rig, 7, window, None);
        assert!(!rig.reducer.core().focus_waits(), "{name}");
        assert_eq!(rig.decided(), ["refused NotNative"], "{name}");
    }
}

/// Sequence B: an MSAA focus waits behind another job, and its window's UI
/// Automation focus is told before its turn, with a probe that found a
/// provider: at its turn the verdict written as that tell arrived stands,
/// and it ends with no provider read, as NVDA's pump finds what its UI
/// Automation thread cached (`IAccessibleHandler/__init__.py` 577).
#[test]
fn an_msaa_focus_ends_at_its_turn_on_the_verdict_its_windows_ui_automation_focus_brought() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    msaa_tell(&mut rig, client(0), UNDECIDED).nothing();
    uia_focus(&mut rig, 7, Ok(Some(undecided())), Some(true));
    assert_eq!(hears(&mut rig, 1, 1, &[], WalkEnd::Top), ["ask 40 Read"]);
    // Focus 1 is committed, and the pump reads the MSAA focus's window.
    let did = [
        &committed("c1")[..],
        &["work Acceptance([WindowHandle(9)])".to_owned()],
    ]
    .concat();
    assert_eq!(finds(&mut rig, 1, 1), did);
    // It ends with no read, and the UI Automation focus's job asks its
    // read.
    assert_eq!(
        rig.accepts(vec![undecided()]),
        ["ask Listener Read Ancestors"]
    );
    assert_eq!(rig.decided(), ["refused UiaWindow"]);
}

/// A burst of MSAA focuses in one window of a program Core has no record
/// of asks one provider read: the second focus's job finds the first's
/// probe, written as its answer arrived, by its window alone.
#[test]
fn a_burst_of_msaa_focuses_in_a_program_not_told_of_asks_one_provider_read() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(msaa_focus(&mut rig, client(0), UNDECIDED), ["ask 40 Read"]);
    msaa_tell(&mut rig, client(1), UNDECIDED).nothing();
    assert_eq!(provider(&mut rig, false, 0), ["ask 40 Read"]);
    drawn(&mut rig, 20, client(0));
    let taken = vec![
        Done::Read(object(20, client(0), true)),
        super::walk(Vec::new(), WalkEnd::Top),
    ];
    // The second waited for the next pump, which reads its window.
    let second = [
        &object_committed("c20")[..],
        &["work Acceptance([WindowHandle(9)])".to_owned()],
    ]
    .concat();
    assert_eq!(answers(&mut rig, taken), second);
    assert_eq!(rig.accepts(vec![undecided()]), ["ask 40 Read"]);
}

/// Sequence D: a UI Automation focus whose listener's probe found a provider
/// is judged by that probe as it arrives, though a probe of its window that
/// timed out was written as MSAA before; it is committed.
#[test]
fn a_ui_automation_focus_is_committed_by_its_own_probe_though_a_timed_out_one_stands() {
    let mut rig = Rig::listening_with(&[APP]);
    told_of(&mut rig);
    assert_eq!(msaa_focus(&mut rig, client(0), UNDECIDED), ["ask 40 Read"]);
    let now = rig.now.0;
    assert_eq!(
        probed(&mut rig, ProviderAnswer::TimedOut, now),
        ["ask 40 Read"]
    );
    drawn(&mut rig, 20, client(0));
    let taken = vec![
        Done::Read(object(20, client(0), true)),
        super::walk(Vec::new(), WalkEnd::Top),
    ];
    assert_eq!(answers(&mut rig, taken), object_committed("c20"));
    let accepted = rig.read(|core| core.queue.last_focus().shown());
    let ids = "MsaaIds { window: WindowHandle(9), object: -4, child: 0 }";
    let object = format!("Some(Identity(Object {{ ids: {ids}, held_child: Some(0) }}))");
    assert_eq!(accepted, format!("object {object}"));
    assert_eq!(
        uia_tell(&mut rig, 7, Ok(Some(undecided())), Some(true)),
        ["ask Listener Read Ancestors"]
    );
    assert_eq!(
        hears(&mut rig, 7, WINDOW, &[], WalkEnd::Top),
        ["ask 40 Read"]
    );
    assert_eq!(
        finds(&mut rig, 7, WINDOW),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c7"
        ]
    );
}

/// The probe of a tell that is no focus, and of a focus dropped as it
/// arrives, is written as the tell arrives.
#[test]
fn the_probe_of_a_tell_that_is_no_focus_or_is_dropped_is_written_as_it_arrives() {
    let mut rig = Rig::listening_with(&[APP]);
    let probe = super::probe(WINDOW, ProviderAnswer::NoProvider, rig.now.0);
    let tell = Tell {
        window: Ok(Some(undecided())),
        checked: Some(super::checked(Some(probe))),
        ..fixtures::tell(EventKind::NameChange, 3)
    };
    rig.heard(tell).nothing();
    a_verdict_stands(&mut rig);
    let mut rig = Rig::listening_with(&[APP]);
    uia_focus(&mut rig, 7, Ok(Some(undecided())), Some(false));
    a_verdict_stands(&mut rig);
    assert_eq!(rig.decided(), ["refused NotNative"]);
}

/// A walk's probes are written as its answer arrives, though its job ends
/// before it reads the walk: an executed focus whose read failed.
#[test]
fn a_walks_probe_is_written_though_its_job_ends_before_reading_it() {
    use super::pump::found_104;
    use crate::probe::Nothing;
    use crate::{Cx, Ended};
    use verbatim_protocol::peer::batch::Missing;
    use verbatim_protocol::peer::step;
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let read =
                step::Read::<Nothing>::of(focus_subject::<verbatim_protocol::peer::NodeRef>());
            let found = cx.ask(&super::at(APP, 1), read.with_node()).await?;
            match cx.focus_now(found.node).await {
                Err(Ended::Refocused(_)) => Ok(()),
                Err(Ended::GaveUp(why)) => Err(why),
            }
        }),
        ["ask 40 Read"]
    );
    assert_eq!(found_104(&mut rig), ["ask 40 Read Ancestors"]);
    let walked = probed_walk(&rig, Vec::new(), WalkEnd::Top);
    let steps = vec![
        StepOutcome::NotThere(Missing::Object),
        StepOutcome::Done(walked),
    ];
    rig.answer(APP, super::answered(steps)).nothing();
    // The executed focus gave up at its read, before it reached the walk.
    assert_eq!(
        rig.decided(),
        ["gave up probe after waiting: GaveUp(Step(NotThere))"]
    );
    a_verdict_stands(&mut rig);
}

/// A verdict that stands is kept against a later probe of its window, as
/// NVDA's cache keeps the first answer of its half second
/// (`UIAHandler/__init__.py` 1372 to 1378): a tell's probe that found no
/// provider leaves the verdict of UI Automation, and the next MSAA focus
/// ends with no read.
#[test]
fn a_standing_verdict_is_kept_against_a_later_probe() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(msaa_focus(&mut rig, client(0), UNDECIDED), ["ask 40 Read"]);
    provider(&mut rig, true, 0).nothing();
    uia_focus(&mut rig, 7, Ok(Some(undecided())), Some(false));
    msaa_focus(&mut rig, client(0), UNDECIDED).nothing();
    let logged = [
        "refused UiaWindow",
        "refused NotNative",
        "refused UiaWindow",
    ];
    assert_eq!(rig.decided(), logged);
}

/// An answer that does not parse writes none of its probes: a provider read
/// answered with a step too many, whose read found a provider, leaves no
/// verdict, so the next focus asks again.
#[test]
fn an_answer_that_does_not_parse_writes_no_probe() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(msaa_focus(&mut rig, client(0), UNDECIDED), ["ask 40 Read"]);
    let probe = super::probe(WINDOW, ProviderAnswer::Provider, rig.now.0);
    let answer = PropertyRead {
        id: PropertyId::UiaProvider,
        value: Ok(Some(PropertyValue::Probe(probe))),
    };
    let read = fixtures::msaa_read(50, WINDOW, PropertyReads(vec![answer]));
    let extra = super::walk(Vec::new(), WalkEnd::Top);
    answers(&mut rig, vec![Done::Read(read), extra]).nothing();
    assert_eq!(
        rig.decided(),
        [
            "malformed 6 Some(StepCount)",
            "refused Unread(Unanswered(Malformed))"
        ]
    );
    assert_eq!(msaa_focus(&mut rig, client(0), UNDECIDED), ["ask 40 Read"]);
}
