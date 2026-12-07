//! The focus through each window's API: the walk the listener ends at an
//! MSAA window and the program's outpost completes, the ancestors met by
//! their nodes, each window's verdict, and the MSAA focus (the build of
//! `docs/porting/state.md`, "Core: `Application`, one per process", and
//! ADR 0003, "A UI Automation focus read").

use verbatim_model::request::ProviderAnswer;

use std::time::Duration;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Ancestry, Done, NodeRead, Results, StepOutcome, WalkEnd};
use verbatim_model::peer::{Checked, Item, Outcome, RequestNumber, Running, Tell, Told, fixtures};
use verbatim_model::property::{PropertyAnswer, PropertyId, PropertyValue, PropertyValues};
use verbatim_model::request::{HeldIds, MsaaIds, Probe};
use verbatim_model::tell::TellWindow;
use verbatim_model::{Pid, State, StateSet, WindowHandle};

use super::Did;
use super::focus::{
    JOINED, control, entered, finds, first, focuses, gained, hears, held, reacted, rig,
};
use super::pump::{inside_the_focus, item, watched};
use super::{APP, Rig};
use crate::{Input, Peer};

/// The window the tests' MSAA objects are in, whose class decides no API.
const WINDOW: u64 = 9;

/// A class NVDA's lists do not name.
const UNDECIDED: &str = "Undecided";

/// The values [`control`] reads, `name` named, `focused` or not, with no
/// identity.
fn values(name: &str, focused: bool) -> PropertyValues {
    let states = if focused {
        StateSet::new().with(State::Focused)
    } else {
        StateSet::new()
    };
    let answer = |id, value| PropertyAnswer { id, value };
    PropertyValues(vec![
        answer(PropertyId::Name, Some(PropertyValue::Text(name.to_owned()))),
        answer(PropertyId::Role, None),
        answer(PropertyId::Value, None),
        answer(PropertyId::States, Some(PropertyValue::States(states))),
        answer(PropertyId::Description, None),
        answer(PropertyId::WindowClass, None),
        answer(PropertyId::HasTextPattern, None),
    ])
}

/// An MSAA ancestor `number` in window `window`, which the outpost keeps as
/// its node `number` and which has no identity, as a reached object has
/// none.
fn ancestor(number: u64, window: u64, focused: bool) -> NodeRead {
    fixtures::node_read(number, window, values(&format!("c{number}"), focused))
}

/// The MSAA object `ids`, read as its event named it, the outpost's node
/// `number`.
fn object(number: u64, ids: MsaaIds, focused: bool) -> NodeRead {
    let mut read = ancestor(number, ids.window.0, focused);
    for answer in &mut read.values.0 {
        if answer.id == PropertyId::MsaaAddress {
            let held = HeldIds {
                event: Some(ids),
                held_child: ids.child,
            };
            answer.value = Some(PropertyValue::MsaaAddress(held));
        }
    }
    read
}

/// The client object of [`WINDOW`], child `child`.
const fn client(child: i32) -> MsaaIds {
    MsaaIds {
        window: WindowHandle(WINDOW),
        object: -4,
        child,
    }
}

/// The listener tells of the application's process, so Core keeps its
/// verdicts.
#[track_caller]
fn told_of(rig: &mut Rig, follow: RequestNumber) -> Did {
    let running = Running::Opened {
        created: 1,
        identity: "app".to_owned(),
    };
    let process = Item::Process {
        pid: Pid(40),
        running,
    };
    rig.item(Peer::Listener, follow, process)
}

/// The application answers with the outcomes `steps`.
#[track_caller]
fn answers(rig: &mut Rig, steps: Vec<Done>) -> Did {
    let steps = steps.into_iter().map(StepOutcome::Done).collect();
    rig.answer(APP, Outcome::Result(Results { steps }))
}

/// A walk's ancestry.
fn ancestry(ancestors: Vec<NodeRead>, end: WalkEnd) -> Done {
    Done::Ancestors(Ancestry {
        ancestors,
        end,
        probes: Vec::new(),
    })
}

/// The listener tells of an MSAA focus on `ids`, in a window of `class`.
#[track_caller]
fn msaa_focus(rig: &mut Rig, follow: RequestNumber, ids: MsaaIds, class: &str) -> Did {
    let tell = Tell {
        object: Told::Msaa(ids),
        window: fixtures::window_of_class(ids.window.0, class),
        ..fixtures::tell(EventKind::MsaaFocus, 1)
    };
    rig.item(Peer::Listener, follow, Item::Event(Box::new(tell)))
}

/// The listener tells of a UI Automation focus on control `number` in
/// [`WINDOW`], of `class`, with its probe of the window when it made one,
/// and Core does nothing.
fn uia_focus(
    rig: &mut Rig,
    follow: RequestNumber,
    number: u64,
    window: TellWindow,
    probe: Option<bool>,
) {
    uia_tell(rig, follow, number, window, probe).nothing();
}

/// The listener tells of a UI Automation focus on control `number` in
/// [`WINDOW`], of `class`, with its probe of the window, begun now, when it
/// made one: what Core did.
#[track_caller]
fn uia_tell(
    rig: &mut Rig,
    follow: RequestNumber,
    number: u64,
    window: TellWindow,
    probe: Option<bool>,
) -> Did {
    let probe = probe.map(|provider| Probe {
        window: WindowHandle(WINDOW),
        thread: 41,
        answer: if provider {
            ProviderAnswer::Provider
        } else {
            ProviderAnswer::NoProvider
        },
        began_us: rig.now.0,
    });
    let checked = Checked {
        probe,
        keyboard_focus: None,
        kept: std::iter::empty().collect(),
        previous_sibling: None,
    };
    let tell = Tell {
        object: Told::Element {
            token: fixtures::sent(number, WINDOW),
            runtime_id: verbatim_model::property::RuntimeId(vec![42, 7]),
        },
        window,
        checked: Some(checked),
        ..fixtures::tell(EventKind::UiaFocus, number)
    };
    rig.item(Peer::Listener, follow, Item::Event(Box::new(tell)))
}

/// The application answers the provider read of [`WINDOW`] with its probe,
/// begun at `began_us`.
#[track_caller]
fn provider(rig: &mut Rig, provider: bool, began_us: u64) -> Did {
    let probe = Probe {
        window: WindowHandle(WINDOW),
        thread: 41,
        answer: if provider {
            ProviderAnswer::Provider
        } else {
            ProviderAnswer::NoProvider
        },
        began_us,
    };
    let answer = PropertyAnswer {
        id: PropertyId::UiaProvider,
        value: Some(PropertyValue::Probe(probe)),
    };
    let read = fixtures::node_read(50, WINDOW, PropertyValues(vec![answer]));
    answers(rig, vec![Done::Read(read)])
}

/// The commit of a focus the walk met nothing for.
const COMMITTED: [&str; 2] = ["ask 40 Follow", "cut"];

#[test]
fn the_pump_runs_when_only_the_outposts_completion_meets_the_focus() {
    let (mut rig, follow) = rig();
    let watch = inside_the_focus(&mut rig, follow);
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
    focused.node = fixtures::sent(104, 1);
    let met = ancestry(vec![ancestor(5, 5, false)], WalkEnd::Met(0));
    assert_eq!(
        answers(&mut rig, vec![Done::Read(focused), met]),
        JOINED[2..]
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
fn completed(rig: &mut Rig, follow: RequestNumber) {
    assert_eq!(focuses(rig, follow, 1, 1), ["ask Listener Read Ancestors"]);
    let mut unnamed = control(3, 1);
    for answer in &mut unnamed.values.0 {
        if answer.id == PropertyId::RuntimeId {
            answer.value = None;
        }
    }
    let walk = Ancestry {
        ancestors: vec![control(2, 1), unnamed],
        end: WalkEnd::Msaa(WindowHandle(5)),
        probes: Vec::new(),
    };
    let steps = vec![
        StepOutcome::Done(Done::Read(control(1, 1))),
        StepOutcome::Done(Done::Ancestors(walk)),
    ];
    assert_eq!(
        rig.answer(Peer::Listener, Outcome::Result(Results { steps })),
        ["ask 40 Read Ancestors"]
    );
    // The application's focus is another control: the focus is not found.
    let walked = vec![ancestor(5, 5, false), ancestor(6, 5, false)];
    assert_eq!(
        answers(
            rig,
            vec![Done::Read(control(8, 1)), ancestry(walked, WalkEnd::Top)],
        ),
        ["cut"]
    );
}

#[test]
fn an_msaa_ancestor_is_known_by_its_node_and_an_element_by_its_runtime_id() {
    let (mut rig, follow) = rig();
    completed(&mut rig, follow);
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
    assert_eq!(
        focuses(&mut rig, follow, 4, 1),
        ["ask Listener Read Ancestors"]
    );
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
    let (mut rig, follow) = rig();
    completed(&mut rig, follow);
    assert!(!held(&mut rig).detached);
    rig.step(Input::PipeEnded(rig.generation(APP))).nothing();
    assert_eq!(
        rig.pass(std::time::Duration::ZERO),
        ["ask Supervisor Serve Outpost(Pid(40))"]
    );
    let held = held(&mut rig);
    assert!(held.detached);
    // The UI Automation entries keep their identities; the MSAA ones, whose
    // reader ended, are left with none.
    let line = held
        .line
        .iter()
        .map(|entry| (entry.identity.as_deref(), entry.window));
    let element = |n| format!("Identity(Element(RuntimeId([42, {n}])))");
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
}

#[test]
fn a_ui_automation_focus_whose_windows_class_says_msaa_never_waits_as_a_focus() {
    let (mut rig, follow) = rig();
    // A focus job waits for its read, so a focus told now would wait.
    assert_eq!(
        focuses(&mut rig, follow, 1, 1),
        ["ask Listener Read Ancestors"]
    );
    let edit = fixtures::window_of_class(WINDOW, "Edit");
    uia_focus(&mut rig, follow, 7, edit, None);
    assert!(!rig.driver.core().focus_waits());
}

#[test]
fn an_msaa_focus_whose_windows_class_says_ui_automation_never_waits_as_a_focus() {
    let (mut rig, follow) = rig();
    assert_eq!(
        focuses(&mut rig, follow, 1, 1),
        ["ask Listener Read Ancestors"]
    );
    msaa_focus(&mut rig, follow, client(0), "RAIL_WINDOW").nothing();
    assert!(!rig.driver.core().focus_waits());
}

#[test]
fn a_ui_automation_focus_with_no_window_is_not_native() {
    let (mut rig, follow) = rig();
    uia_focus(&mut rig, follow, 7, TellWindow::NoWindow, Some(true));
}

#[test]
fn a_ui_automation_focus_is_judged_by_its_probe_when_no_verdict_stands_and_the_probe_stands() {
    let (mut rig, follow) = rig();
    told_of(&mut rig, follow).nothing();
    let undecided = || fixtures::window_of_class(WINDOW, UNDECIDED);
    // No provider: not native, and the verdict is written.
    uia_focus(&mut rig, follow, 7, undecided(), Some(false));
    // The MSAA focus that follows is read with no provider read of its own,
    // and its walk is sent the verdict.
    assert_eq!(
        msaa_focus(&mut rig, follow, client(0), UNDECIDED),
        ["ask 40 Read Ancestors"]
    );
    let verdicts = rig.verdicts.clone().expect("a walk");
    assert_eq!(
        verdicts,
        "[Verdict { window: WindowHandle(9), backend: Msaa }]"
    );
}

#[test]
fn a_ui_automation_focus_whose_window_has_neither_verdict_nor_probe_is_not_native() {
    let (mut rig, follow) = rig();
    told_of(&mut rig, follow).nothing();
    let undecided = fixtures::window_of_class(WINDOW, UNDECIDED);
    uia_focus(&mut rig, follow, 7, undecided, None);
}

/// "Versions judged": the MSAA focus's provider read finds no provider, and
/// the UI Automation focus of the same change, whose listener's probe had
/// found one, is judged by the one verdict: the MSAA focus is taken and the
/// other dropped.
#[test]
fn both_focuses_of_one_change_are_judged_by_one_verdict() {
    let (mut rig, follow) = rig();
    told_of(&mut rig, follow).nothing();
    assert_eq!(
        msaa_focus(&mut rig, follow, client(0), UNDECIDED),
        ["ask 40 Read"]
    );
    uia_focus(
        &mut rig,
        follow,
        7,
        fixtures::window_of_class(WINDOW, UNDECIDED),
        Some(true),
    );
    assert_eq!(provider(&mut rig, false, 0), ["ask 40 Read Ancestors"]);
    assert_eq!(
        answers(
            &mut rig,
            vec![
                Done::Read(object(20, client(0), true)),
                ancestry(Vec::new(), WalkEnd::Top),
            ],
        ),
        COMMITTED
    );
    // The UI Automation focus ran, and read nothing.
    assert!(rig.idle());
    let accepted = rig.read(|core| core.focus().accepted_object());
    assert!(accepted.is_some_and(|it| it.contains("held_child: Some(0)")));
}

#[test]
fn an_msaa_focus_in_a_ui_automation_window_ends_at_its_provider_read() {
    let (mut rig, follow) = rig();
    told_of(&mut rig, follow).nothing();
    assert_eq!(
        msaa_focus(&mut rig, follow, client(0), UNDECIDED),
        ["ask 40 Read"]
    );
    provider(&mut rig, true, 0).nothing();
    // The verdict stands: the next ends with no read at all.
    msaa_focus(&mut rig, follow, client(0), UNDECIDED).nothing();
}

/// A verdict stands half a second from its probe's start, as NVDA's stands
/// from before its check (`UIAHandler/__init__.py` 1371 to 1378), not from
/// the answer's arrival: a probe that took longer than that is judged by its
/// job, and leaves nothing standing for the next focus, which asks again.
#[test]
fn a_verdict_stands_from_its_probes_start() {
    let (mut rig, follow) = rig();
    told_of(&mut rig, follow).nothing();
    assert_eq!(
        msaa_focus(&mut rig, follow, client(0), UNDECIDED),
        ["ask 40 Read"]
    );
    rig.pass(Duration::from_millis(600)).nothing();
    assert_eq!(provider(&mut rig, false, 0), ["ask 40 Read Ancestors"]);
    // Written, but past its half second: the walk is sent no verdict.
    assert_eq!(rig.verdicts.as_deref(), Some("[]"));
    assert_eq!(
        answers(
            &mut rig,
            vec![
                Done::Read(object(20, client(0), true)),
                ancestry(Vec::new(), WalkEnd::Top),
            ],
        ),
        COMMITTED
    );
    assert_eq!(
        msaa_focus(&mut rig, follow, client(4), UNDECIDED),
        ["ask 40 Read"]
    );
}

/// A verdict that ends while a UI Automation focus's read waits judged the
/// focus native at the job's first turn, as NVDA judges it once as the
/// event arrives: the job's decision stands across the wait, and the focus
/// is committed.
#[test]
fn a_verdict_that_ends_while_a_focus_is_read_judged_it_for_the_whole_job() {
    let (mut rig, follow) = rig();
    told_of(&mut rig, follow).nothing();
    // A verdict of UI Automation on the window, standing from 0.
    assert_eq!(
        msaa_focus(&mut rig, follow, client(0), UNDECIDED),
        ["ask 40 Read"]
    );
    provider(&mut rig, true, 0).nothing();
    // The focus comes inside the verdict's half second, and is read.
    rig.pass(Duration::from_millis(490)).nothing();
    let undecided = fixtures::window_of_class(WINDOW, UNDECIDED);
    assert_eq!(
        uia_tell(&mut rig, follow, 7, undecided, Some(true)),
        ["ask Listener Read Ancestors"]
    );
    // The verdict ends while the read waits.
    rig.pass(Duration::from_millis(20)).nothing();
    assert_eq!(
        hears(&mut rig, 7, WINDOW, &[], WalkEnd::Top),
        ["ask 40 Read"]
    );
    assert_eq!(finds(&mut rig, 7, WINDOW), COMMITTED);
    let reactions = reacted(&mut rig);
    assert!(reactions.ends_with(&[gained(7, true)]), "{reactions:?}");
}

/// The same for a verdict that ends while the job asks the program for its
/// focus, after its read.
#[test]
fn a_verdict_that_ends_while_the_programs_focus_is_asked_judged_it_for_the_whole_job() {
    let (mut rig, follow) = rig();
    told_of(&mut rig, follow).nothing();
    assert_eq!(
        msaa_focus(&mut rig, follow, client(0), UNDECIDED),
        ["ask 40 Read"]
    );
    provider(&mut rig, true, 0).nothing();
    rig.pass(Duration::from_millis(480)).nothing();
    let undecided = fixtures::window_of_class(WINDOW, UNDECIDED);
    assert_eq!(
        uia_tell(&mut rig, follow, 7, undecided, Some(true)),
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
    assert_eq!(finds(&mut rig, 7, WINDOW), COMMITTED);
    let reactions = reacted(&mut rig);
    assert!(reactions.ends_with(&[gained(7, true)]), "{reactions:?}");
}

/// A provider read answered without its probe is malformed: the job ends,
/// writing no verdict, so the next focus asks again.
#[test]
fn a_provider_read_answered_without_its_probe_ends_the_job_and_writes_no_verdict() {
    let (mut rig, follow) = rig();
    told_of(&mut rig, follow).nothing();
    assert_eq!(
        msaa_focus(&mut rig, follow, client(0), UNDECIDED),
        ["ask 40 Read"]
    );
    let missing = PropertyAnswer {
        id: PropertyId::UiaProvider,
        value: None,
    };
    let read = fixtures::node_read(50, WINDOW, PropertyValues(vec![missing]));
    answers(&mut rig, vec![Done::Read(read)]).nothing();
    assert_eq!(
        msaa_focus(&mut rig, follow, client(0), UNDECIDED),
        ["ask 40 Read"]
    );
}

/// A walk's answer with a probe of [`WINDOW`] that found no provider, begun
/// now.
fn probed_walk(rig: &Rig, ancestors: Vec<NodeRead>, end: WalkEnd) -> Done {
    let probe = Probe {
        window: WindowHandle(WINDOW),
        thread: 41,
        answer: ProviderAnswer::NoProvider,
        began_us: rig.now.0,
    };
    Done::Ancestors(Ancestry {
        ancestors,
        end,
        probes: vec![probe],
    })
}

/// An MSAA focus in [`WINDOW`], whose class decides nothing, is read with no
/// provider read of its own: a verdict on the window stands.
fn a_verdict_stands(rig: &mut Rig, follow: RequestNumber) {
    assert_eq!(
        msaa_focus(rig, follow, client(5), UNDECIDED),
        ["ask 40 Read Ancestors"]
    );
}

/// The listener's walk carries a probe of a window it crossed: Core writes
/// it as the window's verdict.
#[test]
fn the_probe_of_the_listeners_walk_is_written() {
    let (mut rig, follow) = rig();
    told_of(&mut rig, follow).nothing();
    assert_eq!(
        focuses(&mut rig, follow, 1, 1),
        ["ask Listener Read Ancestors"]
    );
    let walk = probed_walk(&rig, Vec::new(), WalkEnd::Top);
    let steps = vec![
        StepOutcome::Done(Done::Read(control(1, 1))),
        StepOutcome::Done(walk),
    ];
    assert_eq!(
        rig.answer(Peer::Listener, Outcome::Result(Results { steps })),
        ["ask 40 Read"]
    );
    assert_eq!(finds(&mut rig, 1, 1), ["ask 40 Follow", "cut"]);
    a_verdict_stands(&mut rig, follow);
}

/// The outpost's completion carries a probe of a window it crossed.
#[test]
fn the_probe_of_the_outposts_completion_is_written() {
    let (mut rig, follow) = rig();
    told_of(&mut rig, follow).nothing();
    assert_eq!(
        focuses(&mut rig, follow, 1, 1),
        ["ask Listener Read Ancestors"]
    );
    assert_eq!(
        hears(&mut rig, 1, 1, &[], WalkEnd::Msaa(WindowHandle(5))),
        ["ask 40 Read Ancestors"]
    );
    let walked = probed_walk(&rig, vec![ancestor(5, 5, false)], WalkEnd::Top);
    assert_eq!(
        answers(&mut rig, vec![Done::Read(control(8, 1)), walked]),
        ["cut"]
    );
    a_verdict_stands(&mut rig, follow);
}

/// An MSAA focus's walk carries a probe of a window it crossed.
#[test]
fn the_probe_of_an_msaa_focuss_walk_is_written() {
    let (mut rig, follow) = rig();
    told_of(&mut rig, follow).nothing();
    assert_eq!(
        msaa_focus(&mut rig, follow, client(0), "Edit"),
        ["ask 40 Read Ancestors"]
    );
    let walked = probed_walk(&rig, Vec::new(), WalkEnd::Top);
    assert_eq!(
        answers(
            &mut rig,
            vec![Done::Read(object(20, client(0), true)), walked],
        ),
        COMMITTED
    );
    a_verdict_stands(&mut rig, follow);
}

/// An MSAA focus's ancestors are kept by their nodes, as the completion's
/// are, so a later walk meets them.
#[test]
fn an_msaa_focuss_ancestors_are_kept_by_their_nodes() {
    let (mut rig, follow) = rig();
    assert_eq!(
        msaa_focus(&mut rig, follow, client(0), "Edit"),
        ["ask 40 Read Ancestors"]
    );
    let walked = vec![ancestor(5, WINDOW, false)];
    assert_eq!(
        answers(
            &mut rig,
            vec![
                Done::Read(object(20, client(0), true)),
                ancestry(walked, WalkEnd::Top),
            ],
        ),
        COMMITTED
    );
    let kept = rig.read(|core| core.focus().kept_ids());
    assert_eq!(kept, [Some(super::ids(&[5])[0])]);
}

/// A process's exit drops its record, and the verdicts it held with it.
#[test]
fn an_applications_exit_drops_its_verdicts() {
    let (mut rig, follow) = rig();
    told_of(&mut rig, follow).nothing();
    uia_focus(
        &mut rig,
        follow,
        7,
        fixtures::window_of_class(WINDOW, UNDECIDED),
        Some(false),
    );
    let standing = |rig: &mut Rig| {
        rig.read(|core| {
            core.applications
                .standing(Pid(40), WindowHandle(WINDOW), core.now)
        })
    };
    assert_eq!(standing(&mut rig), Some(verbatim_model::Backend::Msaa));
    rig.item(Peer::Listener, follow, Item::ProcessExited { pid: Pid(40) })
        .nothing();
    assert_eq!(standing(&mut rig), None);
}

/// Commits the MSAA focus on `ids`, in a window whose class says MSAA, its
/// object read as node `number`.
#[track_caller]
fn takes(rig: &mut Rig, follow: RequestNumber, ids: MsaaIds, number: u64) -> Did {
    assert_eq!(
        msaa_focus(rig, follow, ids, "Edit"),
        ["ask 40 Read Ancestors"]
    );
    answers(
        rig,
        vec![
            Done::Read(object(number, ids, true)),
            ancestry(Vec::new(), WalkEnd::Top),
        ],
    )
}

#[test]
fn an_msaa_focus_that_repeats_the_last_one_accepted_is_dropped_after_its_read() {
    let (mut rig, follow) = rig();
    assert_eq!(takes(&mut rig, follow, client(0), 20), COMMITTED);
    assert_eq!(takes(&mut rig, follow, client(0), 21), [""; 0]);
}

/// The review's list sequence: a list's focus on its item 3 is taken, and
/// a later focus redirected to item 3 again is no repeat, since a list
/// gives a deleted item's child id to the next item.
#[test]
fn a_focus_redirected_to_the_child_last_accepted_is_no_repeat() {
    let (mut rig, follow) = rig();
    assert_eq!(takes(&mut rig, follow, client(3), 20), COMMITTED);
    let again = [COMMITTED.as_slice(), &["cancel 40 Withdrawn"]].concat();
    assert_eq!(takes(&mut rig, follow, client(3), 21), again);
}

#[test]
fn a_ui_automation_focus_is_never_a_repeat_of_an_msaa_one() {
    let (mut rig, follow) = rig();
    first(&mut rig, follow);
    assert_eq!(
        takes(&mut rig, follow, client(0), 20),
        ["ask 40 Follow", "cut", "cancel 40 Withdrawn"]
    );
    // Control 1 again, which the listener's check says still has the focus.
    assert_eq!(
        focuses(&mut rig, follow, 1, 1),
        ["ask Listener Read Ancestors"]
    );
}

/// NVDA's `shouldAllowIAccessibleFocusEvent`: the object read, then its
/// ancestors, live.
#[test]
fn an_msaa_focus_is_taken_only_if_it_or_an_ancestor_read_up_to_the_top_is_focused() {
    for (focused, taken) in [(false, &[][..]), (true, &COMMITTED[..])] {
        let (mut rig, follow) = rig();
        assert_eq!(
            msaa_focus(&mut rig, follow, client(0), "Edit"),
            ["ask 40 Read Ancestors"]
        );
        let walked = vec![ancestor(5, WINDOW, focused)];
        let read = vec![
            Done::Read(object(20, client(0), false)),
            ancestry(walked, WalkEnd::Top),
        ];
        assert_eq!(answers(&mut rig, read), taken, "{focused}");
    }
}

/// The review's sequence: F is committed; a stale focus for its item C,
/// unfocused, meets F's line, whose states were read at its commit, so they
/// are read again live: F is no longer focused, and C is refused; were it
/// focused, C would be taken.
#[test]
fn an_msaa_focus_that_meets_the_line_held_reads_its_ancestors_states_live() {
    for still in [false, true] {
        let (mut rig, follow) = rig();
        first(&mut rig, follow);
        assert_eq!(
            msaa_focus(&mut rig, follow, client(3), "Edit"),
            ["ask 40 Read Ancestors"]
        );
        assert_eq!(
            answers(
                &mut rig,
                vec![
                    Done::Read(object(20, client(3), false)),
                    ancestry(Vec::new(), WalkEnd::Met(0)),
                ],
            ),
            ["ask 40 Ancestors"]
        );
        assert_eq!(rig.until.as_deref(), Some("[]"));
        let states = |number, focused| {
            let states = if focused {
                StateSet::new().with(State::Focused)
            } else {
                StateSet::new()
            };
            let answer = PropertyAnswer {
                id: PropertyId::States,
                value: Some(PropertyValue::States(states)),
            };
            fixtures::node_read(number, 1, PropertyValues(vec![answer]))
        };
        let above = vec![states(1, still), states(2, false)];
        let taken: &[&str] = if still { &JOINED[2..] } else { &[] };
        let walked = answers(&mut rig, vec![ancestry(above, WalkEnd::Top)]);
        assert_eq!(walked, taken, "{still}");
    }
}

#[test]
fn a_found_ui_automation_focus_is_unchanged_with_no_msaa_window() {
    let (mut rig, follow) = rig();
    assert_eq!(
        focuses(&mut rig, follow, 1, 1),
        ["ask Listener Read Ancestors"]
    );
    assert_eq!(hears(&mut rig, 1, 1, &[2], WalkEnd::Top), ["ask 40 Read"]);
    assert_eq!(finds(&mut rig, 1, 1), ["ask 40 Follow", "cut"]);
}

/// An MSAA focus judged MSAA as it arrives, by the verdict standing then,
/// is taken though that verdict ends while its walk is read: NVDA judges
/// the window once, as the event arrives (`IAccessibleHandler/__init__.py`
/// 576 to 582).
#[test]
fn an_msaa_focus_is_judged_as_it_arrives_though_its_verdict_ends_during_its_walk() {
    let (mut rig, follow) = rig();
    told_of(&mut rig, follow).nothing();
    assert_eq!(
        msaa_focus(&mut rig, follow, client(0), UNDECIDED),
        ["ask 40 Read"]
    );
    assert_eq!(provider(&mut rig, false, 0), ["ask 40 Read Ancestors"]);
    let taken = vec![
        Done::Read(object(20, client(0), true)),
        ancestry(Vec::new(), WalkEnd::Top),
    ];
    assert_eq!(answers(&mut rig, taken), COMMITTED);
    rig.pass(Duration::from_millis(490)).nothing();
    a_verdict_stands(&mut rig, follow);
    rig.pass(Duration::from_millis(20)).nothing();
    let taken = vec![
        Done::Read(object(21, client(5), true)),
        ancestry(Vec::new(), WalkEnd::Top),
    ];
    // The commit ends the first focus's follow.
    assert_eq!(
        answers(&mut rig, taken),
        ["ask 40 Follow", "cut", "cancel 40 Withdrawn"]
    );
}

/// A UI Automation focus judged native as it arrives asks the program for
/// its focus when its completion fails, though the verdict that judged it
/// ended while the completion waited.
#[test]
fn a_ui_automation_focus_whose_completion_fails_is_judged_as_it_arrived() {
    let (mut rig, follow) = rig();
    told_of(&mut rig, follow).nothing();
    assert_eq!(
        msaa_focus(&mut rig, follow, client(0), UNDECIDED),
        ["ask 40 Read"]
    );
    provider(&mut rig, true, 0).nothing();
    rig.pass(Duration::from_millis(480)).nothing();
    let undecided = fixtures::window_of_class(WINDOW, UNDECIDED);
    assert_eq!(
        uia_tell(&mut rig, follow, 7, undecided, None),
        ["ask Listener Read Ancestors"]
    );
    assert_eq!(
        hears(&mut rig, 7, WINDOW, &[], WalkEnd::Msaa(WindowHandle(5))),
        ["ask 40 Read Ancestors"]
    );
    rig.pass(Duration::from_millis(30)).nothing();
    let malformed = Outcome::Result(Results { steps: Vec::new() });
    assert_eq!(rig.answer(APP, malformed), ["ask 40 Read"]);
    assert_eq!(finds(&mut rig, 7, WINDOW), COMMITTED);
}
