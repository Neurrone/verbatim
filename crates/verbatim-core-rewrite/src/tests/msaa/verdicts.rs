//! A window's verdict: which API's focus is taken, and what writes it.

use std::time::Duration;

use crate::tests::inputs::NodeRead;
use verbatim_model::objects::ProviderAnswer;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Backend, WindowHandle};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::fixtures::{self, focus_subject};
use verbatim_protocol::peer::walk_answers::{ReaderCrossingWalkAnswer, ReaderCrossingWalkEnd};
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    AppFailure, ListenerTell, PropertyRead, PropertyReads, ReaderUiaTell, UiaEvent,
};

use super::{
    UNDECIDED, WINDOW, ancestor, answers, candidate, client, committed, drawn, msaa_focus,
    msaa_tell, object, object_committed, probed, provider, told_of, uia_focus, uia_tell,
};
use crate::Peer;
use crate::tests::APP;
use crate::tests::focus::gained;
use crate::tests::inputs::{control, finds, focuses, hears, reacted};
use crate::tests::rig::Rig;

#[test]
fn a_ui_automation_focus_whose_windows_class_says_msaa_never_waits_as_a_focus() {
    let mut rig = Rig::listening_with(&[APP]);
    // A focus job waits for its read, so a focus told now would wait.
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let edit = fixtures::window_of_class(WINDOW, "Edit");
    uia_focus(&mut rig, 7, edit, None);
    assert!(!rig.reducer.focus_waits());
    assert_eq!(rig.decided(), ["refused NotNative"]);
}

#[test]
fn an_msaa_focus_whose_windows_class_says_ui_automation_never_waits_as_a_focus() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    // It waits for the pump, unsorted, behind the focus job.
    msaa_tell(&mut rig, client(0)).nothing();
    assert!(!rig.reducer.focus_waits());
    assert_eq!(
        hears(&mut rig, 1, 1, &[], ReaderCrossingWalkEnd::Exhausted),
        ["ask 40 Read"]
    );
    let did = [
        &committed("c1")[..],
        &["work Acceptance([WindowHandle(9)])".to_owned()],
    ]
    .concat();
    assert_eq!(finds(&mut rig, 1, 1), did);
    let rail = fixtures::window_of_class(WINDOW, "RAIL_WINDOW");
    rig.accepts(vec![rail]).nothing();
    assert!(!rig.reducer.focus_waits());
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
    assert_eq!(standing(&mut rig), Some(Backend::Uia));
    uia_focus(&mut rig, 7, undecided(), Some(false));
    assert_eq!(rig.decided(), ["refused UiaWindow", "refused NotNative"]);
}

/// A dropped UI Automation focus's probe that found no provider is written,
/// and the MSAA focus that follows is read with no provider read of its own,
/// its walk sent the verdict.
#[test]
fn a_dropped_ui_automation_focuss_probe_spares_the_next_msaa_focus_its_provider_read() {
    let mut rig = Rig::listening_with(&[APP]);
    uia_focus(&mut rig, 7, undecided(), Some(false));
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
    uia_focus(&mut rig, 7, undecided(), None);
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
    uia_focus(&mut rig, 7, undecided(), Some(true));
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
        hears(&mut rig, 7, WINDOW, &[], ReaderCrossingWalkEnd::Exhausted),
        ["ask 40 Read"]
    );
    // The UI Automation focus is committed, then the MSAA focus's job reads
    // its ancestry at its turn.
    assert_eq!(
        finds(&mut rig, 7, WINDOW),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c7",
            super::MSAA_READ
        ]
    );
    assert_eq!(
        answers(
            &mut rig,
            vec![
                crate::tests::inputs::committed_read(object(20, client(0), true)),
                crate::tests::inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted),
            ],
        ),
        [
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say c20"
        ]
    );
    // Its ancestry was read after the commit before it, so none is stale.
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
                crate::tests::inputs::committed_read(object(20, client(0), true)),
                crate::tests::inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted),
            ],
        ),
        object_committed("c20")
    );
    no_verdict_stands(&mut rig);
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
    assert_eq!(standing(&mut rig), Some(Backend::Uia));
    let undecided = fixtures::window_of_class(WINDOW, UNDECIDED);
    assert_eq!(
        uia_tell(&mut rig, 7, undecided, Some(true)),
        ["ask Listener Read Ancestors"]
    );
    // The verdict ends while the read waits.
    rig.pass(Duration::from_millis(20)).nothing();
    assert_eq!(
        hears(&mut rig, 7, WINDOW, &[], ReaderCrossingWalkEnd::Exhausted),
        ["ask 40 Read"]
    );
    assert_eq!(finds(&mut rig, 7, WINDOW), committed("c7"));
    // No time has passed since the wait, so the verdict ended during it.
    assert_eq!(standing(&mut rig), None);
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
    assert_eq!(standing(&mut rig), Some(Backend::Uia));
    let undecided = fixtures::window_of_class(WINDOW, UNDECIDED);
    assert_eq!(
        uia_tell(&mut rig, 7, undecided, Some(true)),
        ["ask Listener Read Ancestors"]
    );
    // The read is answered while the verdict stands, and the find after it
    // ends.
    rig.pass(Duration::from_millis(10)).nothing();
    assert_eq!(
        hears(&mut rig, 7, WINDOW, &[], ReaderCrossingWalkEnd::Exhausted),
        ["ask 40 Read"]
    );
    rig.pass(Duration::from_millis(20)).nothing();
    assert_eq!(finds(&mut rig, 7, WINDOW), committed("c7"));
    // No time has passed since the wait, so the verdict ended during it.
    assert_eq!(standing(&mut rig), None);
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
        no_verdict_stands(&mut rig);
        assert_eq!(rig.decided(), ["refused Unread(Unanswered(Malformed))"]);
    }
}

/// A walk's answer with a probe of [`WINDOW`] that found no provider, begun
/// now, each ancestor answered as a focus's walk reads it.
fn probed_walk(rig: &Rig, ancestors: Vec<NodeRead>, end: ReaderCrossingWalkEnd) -> Done {
    let probe = crate::tests::inputs::probe(WINDOW, ProviderAnswer::NoProvider, rig.now.0);
    Done::Ancestors(ReaderCrossingWalkAnswer {
        nodes: ancestors.into_iter().map(crate::tests::entered).collect(),
        end,
        probes: vec![probe],
    })
}

/// The verdict on [`WINDOW`] that stands now, asked while no job waits.
fn standing(rig: &mut Rig) -> Option<Backend> {
    rig.read(|core| core.verdict_on(WindowHandle::of::<WINDOW>()))
}

/// An MSAA focus in [`WINDOW`], whose class decides nothing, is read with no
/// provider read of its own: a verdict on the window stands.
#[track_caller]
fn a_verdict_stands(rig: &mut Rig) {
    assert_eq!(msaa_focus(rig, client(5), UNDECIDED), ["ask 40 Read"]);
    assert!(!asked_the_provider(rig));
}

/// The same focus's window is asked for its provider: no verdict on it stands.
#[track_caller]
fn no_verdict_stands(rig: &mut Rig) {
    assert_eq!(msaa_focus(rig, client(5), UNDECIDED), ["ask 40 Read"]);
    assert!(asked_the_provider(rig));
}

/// Whether the last read asked was a window's provider read, rather than the read
/// of an MSAA focus's candidate, whose line is the same.
fn asked_the_provider(rig: &mut Rig) -> bool {
    let asked = rig.read.take().expect("a read");
    asked.contains("UiaProvider")
}

/// The listener's walk carries a probe of a window it crossed: Core writes
/// it as the window's verdict.
#[test]
fn the_probe_of_the_listeners_walk_is_written() {
    let mut rig = Rig::listening_with(&[APP]);
    told_of(&mut rig);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let walk = probed_walk(&rig, Vec::new(), ReaderCrossingWalkEnd::Exhausted);
    let steps = vec![
        StepOutcome::Done(Done::Read(control(1, 1))),
        StepOutcome::Done(walk),
    ];
    assert_eq!(
        rig.answer(Peer::Listener, crate::tests::inputs::answered(steps)),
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
        hears(
            &mut rig,
            1,
            1,
            &[],
            ReaderCrossingWalkEnd::Msaa(WindowHandle::of::<5>())
        ),
        ["ask 40 Read Ancestors"]
    );
    let walked = probed_walk(
        &rig,
        vec![ancestor(5, 5, false)],
        ReaderCrossingWalkEnd::Exhausted,
    );
    assert_eq!(
        answers(
            &mut rig,
            vec![
                Done::Read(crate::tests::inputs::as_found(control(8, 1))),
                walked
            ]
        ),
        ["ask 40 Read"]
    );
    assert_eq!(
        finds(&mut rig, 8, 1),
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
    let walked = probed_walk(&rig, Vec::new(), ReaderCrossingWalkEnd::Exhausted);
    assert_eq!(
        answers(
            &mut rig,
            vec![
                crate::tests::inputs::committed_read(object(20, client(0), true)),
                walked
            ],
        ),
        object_committed("c20")
    );
    a_verdict_stands(&mut rig);
}

/// A verdict no longer standing is dropped at the next write, so the record
/// holds only the windows probed in the last half second, with no owner to
/// end it.
#[test]
fn a_verdict_no_longer_standing_is_dropped_at_the_next_write() {
    let mut rig = Rig::listening_with(&[APP]);
    uia_focus(&mut rig, 7, undecided(), Some(false));
    let held = |rig: &mut Rig| rig.read(|core| core.verdicts.len());
    assert_eq!(held(&mut rig), 1);
    rig.pass(Duration::from_millis(510)).nothing();
    // Another window's probe, which is written, and drops the first.
    let probe = crate::tests::inputs::probe(WINDOW + 1, ProviderAnswer::NoProvider, rig.now.0);
    let tell = ReaderUiaTell {
        window: Ok(Some(fixtures::window_of_class(WINDOW + 1, UNDECIDED))),
        ..fixtures::uia(UiaEvent::ElementSelected, 3)
    };
    let checked = crate::tests::inputs::checked(Some(probe));
    rig.heard(ListenerTell::Uia { tell, checked }).nothing();
    assert_eq!(held(&mut rig), 1);
    let standing = rig.read(|core| core.verdict_on(WindowHandle::of::<{ WINDOW + 1 }>()));
    assert_eq!(standing, Some(Backend::Msaa));
    assert_eq!(rig.decided(), ["refused NotNative"]);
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
        crate::tests::inputs::committed_read(object(20, client(0), true)),
        crate::tests::inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted),
    ];
    assert_eq!(answers(&mut rig, taken), object_committed("c20"));
    rig.pass(Duration::from_millis(490)).nothing();
    a_verdict_stands(&mut rig);
    drawn(&mut rig, 21, client(5));
    rig.pass(Duration::from_millis(20)).nothing();
    let taken = vec![
        crate::tests::inputs::committed_read(object(21, client(5), true)),
        crate::tests::inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted),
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
    assert_eq!(standing(&mut rig), Some(Backend::Uia));
    let undecided = fixtures::window_of_class(WINDOW, UNDECIDED);
    assert_eq!(
        uia_tell(&mut rig, 7, undecided, Some(true)),
        ["ask Listener Read Ancestors"]
    );
    assert_eq!(
        hears(
            &mut rig,
            7,
            WINDOW,
            &[],
            ReaderCrossingWalkEnd::Msaa(WindowHandle::of::<5>())
        ),
        ["ask 40 Read Ancestors"]
    );
    rig.pass(Duration::from_millis(30)).nothing();
    let malformed = crate::tests::inputs::answered(Vec::new());
    assert_eq!(rig.answer(APP, malformed), ["ask 40 Read"]);
    assert_eq!(finds(&mut rig, 7, WINDOW), committed("c7"));
    // No time has passed since the wait, so the verdict ended during it.
    assert_eq!(standing(&mut rig), None);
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
    uia_focus(&mut rig, 7, undecided(), Some(false));
    assert!(!rig.reducer.focus_waits());
    assert_eq!(rig.decided(), ["refused NotNative"]);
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
    msaa_tell(&mut rig, client(0)).nothing();
    uia_focus(&mut rig, 7, undecided(), Some(true));
    assert_eq!(
        hears(&mut rig, 1, 1, &[], ReaderCrossingWalkEnd::Exhausted),
        ["ask 40 Read"]
    );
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

/// A burst of MSAA focuses in one window asks one provider read: the second
/// focus's job finds the first's probe, written as its answer arrived, by
/// its window alone.
#[test]
fn a_burst_of_msaa_focuses_in_one_window_asks_one_provider_read() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(msaa_focus(&mut rig, client(0), UNDECIDED), ["ask 40 Read"]);
    msaa_tell(&mut rig, client(1)).nothing();
    assert_eq!(provider(&mut rig, false, 0), ["ask 40 Read"]);
    drawn(&mut rig, 20, client(0));
    let taken = vec![
        crate::tests::inputs::committed_read(object(20, client(0), true)),
        crate::tests::inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted),
    ];
    // The second waited for the next pump, which reads its window.
    let second = [
        &object_committed("c20")[..],
        &["work Acceptance([WindowHandle(9)])".to_owned()],
    ]
    .concat();
    assert_eq!(answers(&mut rig, taken), second);
    assert_eq!(rig.accepts(vec![undecided()]), ["ask 40 Read"]);
    assert!(!asked_the_provider(&mut rig));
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
        crate::tests::inputs::committed_read(object(20, client(0), true)),
        crate::tests::inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted),
    ];
    assert_eq!(answers(&mut rig, taken), object_committed("c20"));
    let accepted = rig.read(|core| core.queue.last_focus().shown());
    let ids = "EventIds { window: Some(WindowHandle(9)), object: -4, child: 0 }";
    let object = format!("Some(Identity(Object {{ ids: {ids}, held_child: Some(0) }}))");
    assert_eq!(accepted, format!("object {object}"));
    assert_eq!(standing(&mut rig), Some(Backend::Msaa));
    assert_eq!(
        uia_tell(&mut rig, 7, undecided(), Some(true)),
        ["ask Listener Read Ancestors"]
    );
    assert_eq!(
        hears(&mut rig, 7, WINDOW, &[], ReaderCrossingWalkEnd::Exhausted),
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
    let probe = crate::tests::inputs::probe(WINDOW, ProviderAnswer::NoProvider, rig.now.0);
    let tell = ReaderUiaTell {
        window: Ok(Some(undecided())),
        ..fixtures::uia(UiaEvent::ElementSelected, 3)
    };
    let checked = crate::tests::inputs::checked(Some(probe));
    rig.heard(ListenerTell::Uia { tell, checked }).nothing();
    a_verdict_stands(&mut rig);
    let mut rig = Rig::listening_with(&[APP]);
    uia_focus(&mut rig, 7, undecided(), Some(false));
    a_verdict_stands(&mut rig);
    assert_eq!(rig.decided(), ["refused NotNative"]);
}

/// A walk's probes are written as its answer arrives, though its job ends
/// before it reads the walk: an executed focus whose read failed.
#[test]
fn a_walks_probe_is_written_though_its_job_ends_before_reading_it() {
    use crate::probe::Nothing;
    use crate::tests::pump::found_104;
    use crate::{Cx, Ended};
    use verbatim_protocol::peer::batch::Missing;
    use verbatim_protocol::peer::step;
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let read =
                step::Read::<Nothing>::of(focus_subject::<verbatim_protocol::peer::NodeRef>());
            let found = cx
                .ask(&crate::tests::effects::at(APP, 1), read.with_node())
                .await?;
            match cx.focus_now(found.node).await {
                Err(Ended::Refocused(_)) => Ok(()),
                Err(Ended::GaveUp(why)) => Err(why),
            }
        }),
        ["ask 40 Read"]
    );
    assert_eq!(found_104(&mut rig), [super::MSAA_READ]);
    let walked = probed_walk(&rig, Vec::new(), ReaderCrossingWalkEnd::Exhausted);
    let steps = vec![
        StepOutcome::NotThere(Missing::Object),
        StepOutcome::Done(walked),
    ];
    rig.answer(APP, crate::tests::inputs::answered(steps))
        .nothing();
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
    uia_focus(&mut rig, 7, undecided(), Some(false));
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
    let probe = crate::tests::inputs::probe(WINDOW, ProviderAnswer::Provider, rig.now.0);
    let answer = PropertyRead {
        id: PropertyId::UiaProvider,
        value: Ok(Some(PropertyValue::Probe(probe))),
    };
    let read = fixtures::msaa_read(50, WINDOW, PropertyReads(vec![answer]));
    let extra = crate::tests::inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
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
