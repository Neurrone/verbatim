//! MSAA's caret events, and the menus' and drawn focuses that a drain brings.

use verbatim_model::objects::{MsaaIds, objid};
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::batch::Done;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{EventKind, fixtures};

use super::{
    CANDIDATE, READ, TOP, accepts, candidate_of, ids, last_focus, reads, reads_node, reads_object,
    told, under_top, win,
};
use crate::features::{CaretRead, CaretReadFields};
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::machinery::queue::last_focus::{CaretTarget, QueuedFocus};
use crate::tests::APP;
use crate::tests::msaa::{answers, client, committed, object_committed};
use crate::tests::rig::{Did, Rig};
use crate::{Cx, Input};

/// The focus committed from the application's client object, by an MSAA
/// focus drained.
fn msaa_focus_committed(rig: &mut Rig) {
    assert_eq!(told(rig, EventKind::MsaaFocus, client(0)), [reads(&[9])]);
    assert_eq!(accepts(rig, &[9]), [CANDIDATE]);
    assert_eq!(reads_object(rig, 20, client(0)), object_committed("c20"));
}

/// The MSAA caret's location change, drained: what Core did at the drain.
fn caret_drained(rig: &mut Rig) -> Did {
    told(rig, EventKind::SystemCaret, ids(9, objid::CARET, 0)).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    accepts(rig, &[9])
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
        let after = core.focus.this_commit();
        core.queue.last_focus_mut().queue(
            QueuedFocus::Object {
                identity: None,
                root: WindowHandle::of::<TOP>(),
                role: None,
                caret: CaretTarget::Takes,
            },
            after,
        );
    })
    .nothing();
    caret_drained(&mut rig).nothing();
    assert_eq!(rig.decided(), ["dropped NeverCommitted"]);
    assert_eq!(crate::tests::pump::watched(&mut rig), []);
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
        let word = CaretTarget::of_element(&caret_read(
            true,
            Some(Role::Document),
            [Some("_WwG"), None, None],
        ));
        let after = core.focus.this_commit();
        core.queue.last_focus_mut().queue(
            QueuedFocus::Object {
                identity: None,
                root: WindowHandle::of::<TOP>(),
                role: Some(Role::Document),
                caret: word,
            },
            after,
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
    let ignores = CaretTarget::IgnoresWordDocument;
    let word = Some("_WwG");
    let content = Some("UIA_AutomationId_Word_Content_1");
    let of = |text, role, names| CaretTarget::of_element(&caret_read(text, role, names));
    assert_eq!(of(true, doc, [word, None, None]), ignores);
    assert_eq!(of(true, doc, [None, word, None]), ignores);
    assert_eq!(of(true, doc, [None, None, content]), ignores);
    for (text, role, names) in [
        (false, doc, [word, None, None]),
        (true, Some(Role::EditableText), [word, None, None]),
        (true, doc, [Some("Edit"), Some("Edit"), Some("Word")]),
    ] {
        assert_eq!(of(text, role, names), CaretTarget::Takes);
    }
}

/// What a caret target is judged from: the text pattern, the role, and the
/// class name, the window's class and the automation id.
fn caret_read(text: bool, role: Option<Role>, names: [Option<&str>; 3]) -> CaretRead {
    let [class_name, window_class, automation_id] = names.map(|name| Ok(name.map(str::to_owned)));
    CaretRead::new(CaretReadFields {
        role: Ok(role),
        class_name,
        automation_id,
        text_pattern: Ok(Some(text)),
        window_class,
    })
}

/// A generic MSAA event in a window neither its class nor a verdict
/// standing decides has the window's provider probed, as the focus's
/// candidate does.
#[test]
fn a_generic_event_in_an_undecided_window_probes_it() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.heard(win(EventKind::NameChange, client(0))).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    let mut unknown = under_top(9);
    unknown.window.class = verbatim_model::class::Class::of("Unknown");
    unknown.root.class = verbatim_model::class::Class::of("Unknown");
    assert_eq!(rig.accepts([unknown]), ["ask 40 Read"]);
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

/// The candidate's read is of the object alone: the drawn focus F joins as
/// the last queued focus at its answer, with no walk, so a UI Automation
/// focus U told while F's job reads its ancestry at its turn joins behind it.
/// F is committed and said, then U, each once, as NVDA's pump queues F
/// before its UI Automation thread queues U (`docs/design/live-focus.md`,
/// section 13.2).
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
            "ended 40 6",
            "gave up focus after waiting: GaveUp(Unanswered(ReaderEnded))",
            "exited 6 Deliberate(PipeClosed)"
        ]
    );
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
    told(&mut rig, EventKind::MenuStart, client(1)).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    rig.read = None;
    let did = answers(&mut rig, vec![Done::Read(menu_candidate(20, client(1)))]);
    assert_eq!(did, [READ]);
    assert_eq!(reads_node(&mut rig, 20, client(1)), object_committed("c20"));
    assert_eq!(rig.decided(), [""; 0]);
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

/// A change of values run on an MSAA event's object cannot be made, since
/// no reader keeps such an object to read: the nested event is logged
/// unmade and gives up alone, and the event it ran in goes on.
#[test]
fn a_kind_with_values_run_on_an_msaa_object_is_unmade() {
    use crate::machinery::events::{Outcome, Verdict};
    use crate::machinery::what::On;
    use crate::{Decision, Ended, GaveUp, Start, ValueChange};
    use verbatim_protocol::peer::Unanswered;
    async fn runs_value(cx: &mut Cx, on: &On) -> Result<Verdict, Ended> {
        cx.run_event::<ValueChange>(on).await?;
        Ok(Verdict::Pass)
    }
    crate::probe::script([(|cx, on, _| Box::pin(runs_value(cx, on))) as crate::probe::EntryScript]);
    let mut rig = Rig::listening_with(&[APP]);
    told(&mut rig, EventKind::NameChange, client(2)).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    accepts(&mut rig, &[9]).nothing();
    let passed = |event, entry| Decision::Entry {
        event,
        entry,
        outcome: Outcome::Verdict(Verdict::Pass),
    };
    let msaa = std::mem::discriminant(&On::Element(crate::EventObject::Msaa(client(2))));
    let not_there = GaveUp::from(Unanswered::NotThere);
    let expected = [
        passed(1, "rules"),
        passed(1, "hooks"),
        passed(1, "default::name_change"),
        Decision::Runs {
            event: 2,
            inside: Some(1),
            kind: "valueChange",
            on: msaa,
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
