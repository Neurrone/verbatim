//! A control's behaviours, chosen as the commit brings it into the focus
//! line and kept in its line entry, and a behaviour's entry, which runs only
//! on a control with that behaviour
//! (`books/dev/src/reference/crates/verbatim-core-rewrite.md`, "Behaviours").

use verbatim_model::class::Class;
use verbatim_model::event_kind::EventKind;
use verbatim_model::objects::MsaaIds;
use verbatim_model::objects::Probe;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{FocusTextKind, Pid, Role, State, WindowHandle};
use verbatim_protocol::peer::RequestNumber;
use verbatim_protocol::peer::batch::{Done, NodeRead, StepOutcome, WalkEnd};
use verbatim_protocol::peer::fixtures;
use verbatim_protocol::peer::window::Facet;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{AppFailure, NoAnswer, PropertyRead, PropertyReads};

use super::Did;
use super::events::states_now;
use super::{APP, Rig, control_of, has};
use super::{finds, focuses, identified};
use crate::features::behaviours::{Behaviours, Is, Judged, Rules};
use crate::features::focus_text;
use crate::machinery::events::Because;
use crate::machinery::events::Outcome as Ran;
use crate::machinery::what::chosen_told;
use crate::{Decision, Peer, Verdict};

/// Control `number` in window 1, a `role` in a window of class `class`, as
/// a reader sends its read of the focus.
pub(super) fn control(
    number: u64,
    role: Role,
    class: &str,
    text_pattern: Option<bool>,
) -> NodeRead {
    let given = [
        has(PropertyId::Role, PropertyValue::Role(role)),
        has(
            PropertyId::WindowClass,
            PropertyValue::Text(class.to_owned()),
        ),
    ];
    let pattern = text_pattern.map(|it| has(PropertyId::HasTextPattern, PropertyValue::Flag(it)));
    identified(
        number,
        1,
        control_of(number, given.into_iter().chain(pattern)),
    )
}

/// The listener tells of a focus on `read`, control 1, with no ancestor,
/// and the application finds it: the commit is made, and its watch is the
/// application's last request; the foreground steps read the window in
/// front and cut speech, and the focus says `said`.
fn commits(read: NodeRead, said: &str) -> (Rig, RequestNumber) {
    commits_line(read, Vec::new(), said)
}

/// As [`commits`], the walk finding `ancestors`, nearest first.
pub(super) fn commits_line(
    read: NodeRead,
    ancestors: Vec<NodeRead>,
    said: &str,
) -> (Rig, RequestNumber) {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let steps = vec![
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(super::walk(ancestors, WalkEnd::Top)),
    ];
    assert_eq!(
        rig.answer(Peer::Listener, super::answered(steps)),
        ["ask 40 Read"]
    );
    assert_eq!(finds(&mut rig, 1, 1), super::msaa::committed(said));
    rig.ran.clear();
    let watch = rig.last(APP);
    (rig, watch)
}

/// The names of the entries the state change lists ran since this was last
/// asked, each passing.
fn entries(rig: &mut Rig) -> Vec<&'static str> {
    let ran = std::mem::take(&mut rig.ran).into_iter();
    ran.map(|decision| match decision {
        Decision::Entry { entry, outcome, .. } => {
            assert_eq!(outcome, Ran::Verdict(Verdict::Pass), "{entry}");
            entry
        }
        other @ (Decision::Late(_)
        | Decision::Malformed(..)
        | Decision::Untaken(_)
        | Decision::Replaced(_)
        | Decision::WatchEnded(..)
        | Decision::Aborted(..)
        | Decision::Left(_)
        | Decision::GaveUp(..)
        | Decision::NotFocused(_)
        | Decision::Ended(..)
        | Decision::NotOpened(..)
        | Decision::Exited(..)
        | Decision::ManyHeld(..)
        | Decision::Runs { .. }
        | Decision::Unmade { .. }
        | Decision::Refocused(_)
        | Decision::Unusable(_)
        | Decision::Refused(_)
        | Decision::NoObject(_)
        | Decision::NoForeground(_)
        | Decision::Dropped(_)
        | Decision::Capped
        | Decision::Repeat
        | Decision::Skipped
        | Decision::Faked
        | Decision::NoDialogText(_)
        | Decision::Defect(_)) => panic!("only entries: {other:?}"),
    })
    .collect()
}

/// The application answers how many children the focus holds.
#[track_caller]
fn counts(rig: &mut Rig, count: u32) -> Did {
    let values = vec![PropertyRead {
        id: PropertyId::ChildCount,
        value: Ok(Some(PropertyValue::Count(count))),
    }];
    // A tree view's item is an MSAA object, the one API that reads a
    // child count.
    let read = fixtures::msaa_read(101, 1, PropertyReads(values));
    let steps = vec![StepOutcome::Done(Done::Read(read))];
    rig.answer(APP, super::answered(steps))
}

const WITH_COUNT: [&str; 6] = [
    "own_program::state_change",
    "rules",
    "hooks",
    "default::state_change",
    "sys_tree_view32::say_item_count",
    "probe::scripted",
];

/// NVDA's `TreeViewItem.event_stateChange` calls the default, which says
/// "expanded", then says the count (`NVDAObjects/IAccessible/sysTreeView32.py`
/// 216 to 226, `NVDAObjects/__init__.py` 1341 to 1356).
#[test]
fn a_focused_tree_view_item_newly_expanded_says_how_many_items_it_holds_after_the_default() {
    let (mut rig, watch) = commits(control(1, Role::TreeItem, "SysTreeView32", None), "c1");
    assert_eq!(
        states_now(&mut rig, watch, &[State::Expanded]),
        ["say Expanded", "ask 40 Read"]
    );
    assert_eq!(counts(&mut rig, 3), ["say Items(3)"]);
    assert_eq!(entries(&mut rig), WITH_COUNT);
    // Expanded was said, so a change that keeps it says no count, and
    // neither does collapsing.
    assert_eq!(
        states_now(&mut rig, watch, &[State::Expanded, State::Selected]),
        ["say Selected"]
    );
    assert_eq!(
        states_now(&mut rig, watch, &[State::Collapsed]),
        ["say Collapsed"]
    );
    assert_eq!(entries(&mut rig), [WITH_COUNT, WITH_COUNT].concat());
    assert_eq!(focus_text(&rig.reducer.core()), FocusTextKind::None);
}

#[test]
fn a_control_that_is_not_a_tree_view_item_skips_its_entry() {
    let (mut rig, watch) = commits(control(1, Role::TreeItem, "QWidget", None), "c1");
    assert_eq!(
        states_now(&mut rig, watch, &[State::Expanded]),
        ["say Expanded"]
    );
    let without = [
        "own_program::state_change",
        "rules",
        "hooks",
        "default::state_change",
        "probe::scripted",
    ];
    assert_eq!(entries(&mut rig), without);
}

#[test]
fn a_focused_edit_field_holds_the_caret_keys() {
    let (rig, _) = commits(
        control(1, Role::Document, "RichEditD2DPT", Some(true)),
        "c1 Document",
    );
    assert_eq!(focus_text(&rig.reducer.core()), FocusTextKind::Field);
    let (rig, _) = commits(
        control(1, Role::Document, "RichEditD2DPT", Some(false)),
        "c1 Document",
    );
    assert_eq!(focus_text(&rig.reducer.core()), FocusTextKind::None);
    let rig = Rig::listening_with(&[APP]);
    assert_eq!(focus_text(&rig.reducer.core()), FocusTextKind::None);
}

/// Control 1 as `control` reads it, the MSAA object at `object` and `child`
/// of window 1.
fn addressed(read: NodeRead, object: i32, child: i32) -> NodeRead {
    let window = WindowHandle(1);
    super::addressed(
        read,
        MsaaIds {
            window,
            object,
            child,
        },
    )
}

/// The focus on a classic window's control, read as the MSAA object at
/// `object` and `child` of it, as a Windows Forms text box is told by a UI
/// Automation focus and read through MSAA, and found by the application at
/// the same address: the commit is made.
fn commits_addressed(role: Role, object: i32, child: i32) -> Rig {
    let class = "WindowsForms10.EDIT.app.0.34f5582_r6_ad1";
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let read = addressed(control(1, role, class, None), object, child);
    let steps = vec![
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(super::walk(Vec::new(), WalkEnd::Top)),
    ];
    assert_eq!(
        rig.answer(Peer::Listener, super::answered(steps)),
        ["ask 40 Read"]
    );
    // The application finds the object, reading nothing more of it.
    let mut found = addressed(identified(1, 1, PropertyReads::default()), object, child);
    found.node = fixtures::msaa_node(101, 1);
    let steps = vec![StepOutcome::Done(Done::Read(found))];
    assert_eq!(
        rig.answer(APP, super::answered(steps)),
        super::msaa::object_committed(&format!("c1 {role:?}"))
    );
    rig
}

#[test]
fn a_focused_classic_edit_windows_client_object_holds_the_caret_keys_and_its_scroll_bar_does_not() {
    let rig = commits_addressed(Role::EditableText, -4, 0);
    assert_eq!(focus_text(&rig.reducer.core()), FocusTextKind::Field);
    let rig = commits_addressed(Role::Button, -5, 1);
    assert_eq!(focus_text(&rig.reducer.core()), FocusTextKind::None);
}

/// A tell's window's facts, of class `class`.
fn window(class: &str) -> Box<WindowFacts> {
    let Ok(Some(mut facts)) = fixtures::foreground(9).window else {
        unreachable!("a foreground's window is found");
    };
    facts.window = Facet {
        handle: WindowHandle(9),
        class: Class::of(class),
        process: verbatim_model::window::ServingProcess::Process(Pid(40)),
        thread: verbatim_model::ThreadId::new(41).unwrap(),
    };
    facts
}

/// The values a UI Automation tell caches of a control's role and whether
/// it has a text pattern.
fn cached(role: Role, text_pattern: bool) -> PropertyReads {
    PropertyReads(vec![
        PropertyRead {
            id: PropertyId::Role,
            value: Ok(Some(PropertyValue::Role(role))),
        },
        PropertyRead {
            id: PropertyId::HasTextPattern,
            value: Ok(Some(PropertyValue::Flag(text_pattern))),
        },
    ])
}

#[test]
fn a_control_outside_the_line_has_the_behaviours_its_tells_cached_values_choose() {
    let rules = Rules::NONE;
    let field = cached(Role::Document, true);
    let edit = Judged::chosen([Is::EditableText].into_iter().collect());
    assert_eq!(
        chosen_told(&Ok(Some(window("RichEditD2DPT"))), &field, &rules),
        edit
    );
    assert_eq!(chosen_told(&Ok(None), &field, &rules), edit);
    let progress = cached(Role::ProgressBar, false);
    let none = Judged::chosen(Behaviours::NONE);
    assert_eq!(
        chosen_told(&Ok(Some(window("msctls_progress32"))), &progress, &rules),
        none
    );
    // An MSAA tell caches nothing, and a walk that failed names no window.
    let nothing = PropertyReads::default();
    let msaa = Ok(Some(window("SysTreeView32")));
    assert_eq!(chosen_told(&msaa, &nothing, &rules), Judged::UNREAD);
    assert_eq!(
        chosen_told(&Err(NoAnswer::Failed(AppFailure::TimedOut)), &field, &rules),
        Judged::UNREAD
    );
}

#[test]
fn a_progress_bar_outside_the_line_runs_its_entries() {
    let mut rig = Rig::listening_with(&[APP]);
    // A UI Automation progress bar's value, told with what it caches, and
    // an MSAA one's, which caches nothing: each runs every entry but a
    // behaviour's, with no read.
    for cached in [cached(Role::ProgressBar, false), PropertyReads::default()] {
        let mut tell = fixtures::tell(EventKind::ValueChange, 1);
        tell.cached = PropertyReads(
            [
                cached.0,
                vec![PropertyRead {
                    id: PropertyId::Value,
                    value: Ok(Some(PropertyValue::Text("50%".to_owned()))),
                }],
            ]
            .concat(),
        );
        tell.window = Ok(Some(window("msctls_progress32")));
        rig.heard_pumped(tell).nothing();
        let ran = ["rules", "hooks", "default::value_change", "probe::scripted"];
        assert_eq!(entries(&mut rig), ran);
    }
}

/// NVDA's UIA control with a text pattern returns from `event_valueChange`
/// with no call to the default (`NVDAObjects/UIA/__init__.py` 2511 to 2514),
/// so an edit field's value change says nothing; any other control's runs
/// the default.
#[test]
fn a_focused_edit_fields_value_change_skips_the_default() {
    let field = control(1, Role::Document, "RichEditD2DPT", Some(true));
    let (mut rig, watch) = commits(field, "c1 Document");
    super::events::property_now(
        &mut rig,
        watch,
        PropertyId::Value,
        PropertyValue::Text("typed".to_owned()),
    )
    .nothing();
    let ran = std::mem::take(&mut rig.ran);
    let overridden = Ran::Verdict(Verdict::stop(Because::Overridden(Is::EditableText)));
    let ran: Vec<_> = ran
        .into_iter()
        .map(|decision| match decision {
            Decision::Entry { entry, outcome, .. } => (entry, outcome),
            other @ (Decision::Late(_)
            | Decision::Malformed(..)
            | Decision::Untaken(_)
            | Decision::Replaced(_)
            | Decision::WatchEnded(..)
            | Decision::Aborted(..)
            | Decision::Left(_)
            | Decision::GaveUp(..)
            | Decision::NotFocused(_)
            | Decision::Ended(..)
            | Decision::NotOpened(..)
            | Decision::Exited(..)
            | Decision::ManyHeld(..)
            | Decision::Runs { .. }
            | Decision::Unmade { .. }
            | Decision::Refocused(_)
            | Decision::Unusable(_)
            | Decision::Refused(_)
            | Decision::NoObject(_)
            | Decision::NoForeground(_)
            | Decision::Dropped(_)
            | Decision::Capped
            | Decision::Repeat
            | Decision::Skipped
            | Decision::Faked
            | Decision::NoDialogText(_)
            | Decision::Defect(_)) => panic!("only entries: {other:?}"),
        })
        .collect();
    let pass = || Ran::Verdict(Verdict::Pass);
    let stopped = [
        ("rules", pass()),
        ("hooks", pass()),
        ("editable_text::value_change", overridden),
    ];
    assert_eq!(ran, stopped);
    let (mut rig, watch) = commits(control(1, Role::Button, "Button", Some(false)), "c1 Button");
    let said = super::events::property_now(
        &mut rig,
        watch,
        PropertyId::Value,
        PropertyValue::Text("on".to_owned()),
    );
    assert_eq!(said, ["say on"]);
    let ran = ["rules", "hooks", "default::value_change", "probe::scripted"];
    assert_eq!(entries(&mut rig), ran);
}

/// A focus's line is read with a list's shortcut alone of an ancestor's
/// shortcuts, and no level, as an entered ancestor's speech says no other
/// (`docs/design/live-focus.md`, section 13.6): an entered list keeps its
/// shortcut for its speech (which `speech_tests.rs` checks), and the focus
/// says its own shortcut, read as the focus.
#[test]
fn an_entered_list_says_its_shortcut_and_the_focus_its_own() {
    let text = |text: &str| PropertyValue::Text(text.to_owned());
    let (mut rig, _) = commits(control(1, Role::Pane, "Pane", None), "c1");
    let focus = control_of(
        5,
        [
            has(PropertyId::Role, PropertyValue::Role(Role::Button)),
            has(PropertyId::KeyboardShortcut, text("Alt+S")),
        ],
    );
    let list = super::answers::<crate::features::EnteredRead>([
        has(PropertyId::Name, text("c4")),
        has(PropertyId::Role, PropertyValue::Role(Role::List)),
        has(PropertyId::ListShortcut, text("Alt+L")),
    ]);
    let mut did = focuses(&mut rig, 5, 1);
    let steps = vec![
        StepOutcome::Done(Done::Read(identified(5, 1, focus))),
        StepOutcome::Done(super::walk(vec![identified(4, 1, list)], WalkEnd::Met(0))),
    ];
    did.push(rig.answer(Peer::Listener, super::answered(steps)));
    did.push(finds(&mut rig, 5, 1));
    let said = "say c5 Button Alt+ S";
    let joined = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        said,
    ];
    assert_eq!(did, [joined.as_slice(), &["cancel 40 Withdrawn"]].concat());
    // The list keeps its shortcut, as the focus keeps its own and its level.
    let line = super::focus::held(&mut rig).line;
    let placed: Vec<_> = line.iter().map(|entry| entry.placed.as_str()).collect();
    assert_eq!(
        placed,
        [
            r#"Focus { keyboard_shortcut: Ok(Some("Alt+S")), level: Ok(None) }"#,
            r#"Entered { list_shortcut: Ok(Some("Alt+L")) }"#,
            "Focus { keyboard_shortcut: Ok(None), level: Ok(None) }",
        ]
    );
}

/// A dialog the focus enters, with no description of its own, is walked
/// for its text in the focus's job, from its window's element, which is
/// checked to be the dialog; the text is its description in the line
/// (`docs/design/live-focus.md`, section 13.5, after NVDA's
/// `Dialog._get_description` in `NVDAObjects/behaviors.py`). A window's
/// element that is not the dialog gives it no text.
#[test]
fn an_entered_dialogs_text_is_read_in_the_focus_job_as_its_description() {
    let (_, did, read, decisions) = dialog_walked(4, Vec::new());
    let asked = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Descendants",
        "ask 40 Follow",
        "say c5 Button",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(did, asked);
    assert!(
        read.contains(r#"description: Ok(Some("Pick a file"))"#),
        "{read}"
    );
    assert_eq!(decisions, Vec::<String>::new());
    let (_, did, read, decisions) = dialog_walked(8, Vec::new());
    assert_eq!(did, asked);
    assert!(read.contains("description: Ok(None)"), "{read}");
    assert_eq!(decisions, ["no dialog text NotTheWindows"]);
}

/// A focus on button 5 entering dialog 4, whose window's walk is answered
/// from element `root` with `probes`: the rig, what Core did, the dialog's
/// read in the line, and the decisions logged.
fn dialog_walked(root: u64, probes: Vec<Probe>) -> (Rig, Did, String, Vec<String>) {
    use verbatim_protocol::peer::batch::{Descendant, Descended};
    let text = |text: &str| PropertyValue::Text(text.to_owned());
    let (mut rig, _) = commits(control(1, Role::Pane, "Pane", None), "c1");
    let focus = control_of(
        5,
        [has(PropertyId::Role, PropertyValue::Role(Role::Button))],
    );
    let dialog = super::answers::<crate::features::EnteredRead>([
        has(PropertyId::Name, text("Open")),
        has(PropertyId::Role, PropertyValue::Role(Role::Dialog)),
    ]);
    let mut did = focuses(&mut rig, 5, 1);
    let steps = vec![
        StepOutcome::Done(Done::Read(identified(5, 1, focus))),
        StepOutcome::Done(super::walk(vec![identified(4, 1, dialog)], WalkEnd::Met(0))),
    ];
    did.push(rig.answer(Peer::Listener, super::answered(steps)));
    did.push(finds(&mut rig, 5, 1));
    let child = |number: u64, role: Role, name: &str, parent: Option<u32>| {
        let values = super::answers::<crate::features::announcement::dialog::ChildRead>([
            has(PropertyId::Name, text(name)),
            has(PropertyId::Role, PropertyValue::Role(role)),
        ]);
        Descendant {
            node: identified(number, 1, values),
            parent,
            root: 0,
        }
    };
    let nodes = vec![
        child(root, Role::Dialog, "Open", None),
        child(6, Role::StaticText, "Pick a file", Some(0)),
        child(7, Role::Button, "OK", Some(0)),
    ];
    let walked = StepOutcome::Done(Done::Descendants(Descended {
        nodes,
        complete: true,
        probes,
    }));
    did.push(rig.answer(APP, super::answered([walked])));
    let read = super::focus::held(&mut rig).line[1].read.clone();
    let decided = rig.decided();
    (rig, did, read, decided)
}

/// The dialog's walk is sent across windows, and a probe it made as it
/// crossed into a child window is written as its answer arrives, so the
/// next walk is sent its verdict and that window is not probed again
/// (`docs/design/live-focus.md`, section 13.5).
#[test]
fn a_dialog_walks_probe_is_written_as_its_answer_arrives() {
    let probe = super::probe(9, verbatim_model::objects::ProviderAnswer::NoProvider, 0);
    let (mut rig, did, _, _) = dialog_walked(4, vec![probe]);
    let asked = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Descendants",
        "ask 40 Follow",
        "say c5 Button",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(did, asked);
    let sent = rig.descended.as_deref().unwrap_or_default();
    assert!(
        sent.ends_with("windows: Cross { verdicts: [] } }"),
        "{sent}"
    );
    assert_eq!(
        super::focuses(&mut rig, 6, 1),
        ["ask Listener Read Ancestors"]
    );
    assert_eq!(
        rig.verdicts.as_deref(),
        Some("[Verdict { window: WindowHandle(9), backend: Msaa }]")
    );
}
