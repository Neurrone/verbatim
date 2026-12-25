//! A control's behaviours, chosen as the commit brings it into the focus
//! ancestry and kept in its ancestry entry, and a behaviour's entry, which
//! runs only on a control with that behaviour.

use crate::tests::inputs::NodeRead;
use verbatim_model::class::Class;
use verbatim_model::objects::MsaaIds;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{FocusTextKind, Pid, Role, State, WindowHandle};
use verbatim_protocol::peer::RequestNumber;
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::fixtures;
use verbatim_protocol::peer::tell::PropertyChange;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::window::Facet;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    AppFailure, Cached, EventKind, NoAnswer, NodeApi, PropertyRead, PropertyReads, UiaProperty,
};

use super::APP;
use super::classic;
use super::events::states_now;
use super::inputs::{answers, control_of, has};
use super::inputs::{finds, focuses, identified};
use super::rig::Did;
use super::rig::Rig;
use crate::features::{AncestryRead, ControlRead, EnteredRead, focus_text};
use crate::machinery::events::Because;
use crate::machinery::events::Outcome as Ran;
use crate::machinery::what::{chosen_told, class_cached};
use crate::objects::behaviours::{self, ClassRead, Is, Judged, Rules};
use crate::{Decision, Peer, Verdict};

pub(super) use crate::sim::classed as control;

/// The listener tells of a focus on `read`, control 1, with no ancestor,
/// and the application finds it: the commit is made, and its watch is the
/// application's last request; the foreground steps read the window in
/// front and cut speech, and the focus says `said`.
fn commits(read: NodeRead, said: &str) -> (Rig, RequestNumber) {
    commits_ancestry(read, Vec::new(), said)
}

/// As [`commits`], the walk finding `ancestors`, nearest first.
pub(super) fn commits_ancestry(
    read: NodeRead,
    ancestors: Vec<NodeRead>,
    said: &str,
) -> (Rig, RequestNumber) {
    commits_in(Rig::listening_with(&[APP]), read, ancestors, said)
}

/// As [`commits_ancestry`], in `rig`, whose listener and application are
/// up.
pub(super) fn commits_in(
    mut rig: Rig,
    read: NodeRead,
    ancestors: Vec<NodeRead>,
    said: &str,
) -> (Rig, RequestNumber) {
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let steps = vec![
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(super::inputs::walk(
            ancestors,
            ReaderCrossingWalkEnd::Exhausted,
        )),
    ];
    assert_eq!(
        rig.answer(Peer::Listener, super::inputs::answered(steps)),
        ["ask 40 Read"]
    );
    let did = finds(&mut rig, 1, 1);
    // The watch is asked before an edit field's text.
    let asked = rig.asked_of(APP);
    let texted = did
        .lines
        .last()
        .is_some_and(|last| last == super::inputs::FOCUS_TEXT);
    let watch = asked[asked.len() - 1 - usize::from(texted)];
    let did = super::inputs::with_text_read(&mut rig, did, "alpha");
    assert_eq!(did, super::msaa::committed(said));
    rig.ran.clear();
    (rig, watch)
}

/// The names of the entries the state change lists ran since this was last
/// asked, each passing.
fn entries(rig: &mut Rig) -> Vec<&'static str> {
    let ran = std::mem::take(&mut rig.ran).into_iter();
    ran.map(|decision| {
        let Decision::Entry { entry, outcome, .. } = decision else {
            panic!("only entries: {decision:?}");
        };
        assert_eq!(outcome, Ran::Verdict(Verdict::Pass), "{entry}");
        entry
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
    rig.answer(APP, super::inputs::answered(steps))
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
/// 216 to 226, `NVDAObjects/__init__.py` 1341 to 1356). The item is an MSAA
/// object, as every item of a `SysTreeView32` is, whose `WinEvent` tells the
/// change.
#[test]
fn a_focused_tree_view_item_newly_expanded_says_how_many_items_it_holds_after_the_default() {
    let mut rig = classic::item("SysTreeView32", Role::TreeItem);
    rig.ran.clear();
    let mut changes = |to: &[State]| {
        assert_eq!(classic::changes(&mut rig), ["ask 40 Read"]);
        let mut said = classic::now_with(&mut rig, to);
        if said.lines.last().is_some_and(|last| last == "ask 40 Read") {
            said.push(counts(&mut rig, 3));
        }
        rig.ran.retain(|it| matches!(it, Decision::Entry { .. }));
        assert_eq!(entries(&mut rig), WITH_COUNT);
        said
    };
    let expanded = changes(&[State::Expanded]);
    assert_eq!(expanded, ["say Expanded", "ask 40 Read", "say Items(3)"]);
    // Expanded was said, so a change that keeps it says no count, and
    // neither does collapsing.
    let selected = changes(&[State::Expanded, State::Selected]);
    assert_eq!(selected, ["say Selected"]);
    assert_eq!(changes(&[State::Collapsed]), ["say Collapsed"]);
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
        "c1 Document alpha",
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
    let window = WindowHandle::of::<1>();
    super::inputs::addressed(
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
        StepOutcome::Done(super::inputs::walk(
            Vec::new(),
            ReaderCrossingWalkEnd::Exhausted,
        )),
    ];
    assert_eq!(
        rig.answer(Peer::Listener, super::inputs::answered(steps)),
        ["ask 40 Read"]
    );
    // The application finds the object, reading nothing more of it.
    let mut found = addressed(identified(1, 1, crate::sim::no_properties()), object, child);
    found.node = fixtures::msaa_node(101, 1);
    let steps = vec![StepOutcome::Done(Done::Read(found))];
    let did = rig.answer(APP, super::inputs::answered(steps));
    let did = super::inputs::with_text_read(&mut rig, did, "alpha");
    let text = if role == Role::EditableText {
        " alpha"
    } else {
        ""
    };
    assert_eq!(
        did,
        super::msaa::object_committed(&format!("c1 {role:?}{text}"))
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
    let mut facts = fixtures::window_of_class(9, "Window");
    facts.window = Facet {
        control_id: 0,
        handle: WindowHandle::of::<9>(),
        class: Class::of(class),
        process: verbatim_model::window::ServingProcess::Process(Pid::of::<40>()),
        thread: verbatim_model::ThreadId::new(41).unwrap(),
    };
    facts
}

/// The values a UI Automation tell caches of a control's role and whether
/// it has a text pattern.
/// The text of `id` that a control of these tests has.
fn named(id: PropertyId) -> PropertyValue {
    PropertyValue::Text(id.entry().name.to_owned())
}

fn cached(role: Role, text_pattern: bool) -> Cached {
    let text = |id| PropertyRead {
        id,
        value: Ok(Some(named(id))),
    };
    let reads = PropertyReads(vec![
        PropertyRead {
            id: PropertyId::Role,
            value: Ok(Some(PropertyValue::Role(role))),
        },
        PropertyRead {
            id: PropertyId::HasTextPattern,
            value: Ok(Some(PropertyValue::Flag(text_pattern))),
        },
        text(PropertyId::ClassName),
        text(PropertyId::AutomationId),
        text(PropertyId::FrameworkId),
    ]);
    Cached::new(reads).expect("each of its property's kind")
}

#[test]
fn a_control_outside_the_ancestry_has_the_behaviours_its_tells_cached_values_choose() {
    let rules = Rules::NONE;
    let field = cached(Role::Document, true);
    let edit = Judged::chosen(
        [Is::EditableText, Is::SelectionDetected]
            .into_iter()
            .collect(),
    );
    assert_eq!(
        chosen_told(&Ok(Some(window("RichEditD2DPT"))), &field, &rules),
        Some(edit)
    );
    assert_eq!(chosen_told(&Ok(None), &field, &rules), Some(edit));
    let progress = cached(Role::ProgressBar, false);
    let bar = Judged::chosen([Is::ProgressBar].into_iter().collect());
    assert_eq!(
        chosen_told(&Ok(Some(window("msctls_progress32"))), &progress, &rules),
        Some(bar)
    );
    // An MSAA tell caches nothing, and a walk that failed names no window.
    let nothing = Cached::default();
    let msaa = Ok(Some(window("SysTreeView32")));
    assert_eq!(chosen_told(&msaa, &nothing, &rules), Some(Judged::UNREAD));
    assert_eq!(
        chosen_told(&Err(NoAnswer::Failed(AppFailure::TimedOut)), &field, &rules),
        Some(Judged::UNREAD)
    );
}

/// An event whose cache failed at one property, the others answering, is given
/// up where NVDA makes no object without that property, its own window, type,
/// class name and framework (`NVDAObjects/UIA/__init__.py` 1596, 1222, 1223
/// and 1446), and heard at any other.
#[test]
fn a_failed_read_gives_up_the_event_where_nvda_makes_no_object() {
    let given_up = |id| {
        matches!(
            id,
            PropertyId::NativeWindow
                | PropertyId::Role
                | PropertyId::ControlType
                | PropertyId::ClassName
                | PropertyId::FrameworkId
        )
    };
    let kind = EventKind::UiaNotification;
    let reading = |cached: &Cached, id, value| {
        let property = UiaProperty::of(id).expect("UI Automation reads it");
        cached.with(&PropertyChange::new(property, value).expect("of its kind"))
    };
    let role = Ok(Some(PropertyValue::Role(Role::Document)));
    let heard = reading(&fixtures::cached(kind), PropertyId::Role, role);
    let heard = reading(
        &heard,
        PropertyId::HasTextPattern,
        Ok(Some(PropertyValue::Flag(true))),
    );
    for id in kind.entry().cached {
        let id = id.id();
        let told = reading(&heard, id, Err(AppFailure::TimedOut));
        let judged = chosen_told(&Ok(None), &told, &Rules::NONE);
        assert_eq!(judged.is_none(), given_up(id), "{id:?}");
    }
}

/// One control is of one kind whichever way Core comes to know of it: read as
/// the focus or for an event, read as an ancestor, or told of with values.
#[test]
fn a_control_read_as_the_focus_as_an_ancestor_or_told_of_is_of_one_kind() {
    fn read<S: AncestryRead>(role: Role, class: &str, text: bool) -> ClassRead {
        let read = S::parse(answers::<S>([
            has(PropertyId::Role, PropertyValue::Role(role)),
            has(
                PropertyId::WindowClass,
                PropertyValue::Text(class.to_owned()),
            ),
            has(PropertyId::HasTextPattern, PropertyValue::Flag(text)),
            has(PropertyId::ClassName, named(PropertyId::ClassName)),
            has(PropertyId::AutomationId, named(PropertyId::AutomationId)),
            has(PropertyId::FrameworkId, named(PropertyId::FrameworkId)),
        ]));
        let (_, _, class) = read.expect("each answered").split(None, NodeApi::Uia);
        class
    }
    let rules = Rules::NONE;
    for (role, class, text, is) in [
        (Role::Document, "RichEditD2DPT", true, Is::SelectionDetected),
        (Role::TreeItem, "SysTreeView32", false, Is::TreeViewItem),
        (Role::Dialog, "#32770", false, Is::Dialog),
        (Role::Pane, "#32769", false, Is::Desktop),
    ] {
        let kind = behaviours::needs([is].into_iter().collect());
        let focus = read::<ControlRead>(role, class, text);
        let ancestor = read::<EnteredRead>(role, class, text);
        assert_eq!(focus, ancestor, "{class}");
        assert_eq!(behaviours::of(&focus, &rules), kind, "{class}");
        let told = class_cached(Some(class.to_owned()), &cached(role, text));
        assert_eq!(told.expect("each cached"), focus, "{class}");
        let told = chosen_told(&Ok(Some(window(class))), &cached(role, text), &rules);
        assert_eq!(told, Some(Judged::chosen(kind)), "{class}");
    }
}

#[test]
fn a_progress_bar_outside_the_ancestry_runs_its_entries() {
    let mut rig = Rig::listening_with(&[APP]);
    // An MSAA progress bar's value change, which caches nothing: it runs
    // every entry but a behaviour's, with no read.
    let ids = verbatim_model::objects::MsaaIds {
        window: WindowHandle::of::<9>(),
        object: verbatim_model::objects::objid::CLIENT,
        child: 0,
    };
    let tell = super::drain::win(verbatim_protocol::peer::EventKind::ValueChange, ids);
    assert_eq!(rig.heard_pumped(tell), [super::drain::reads(&[9])]);
    rig.accepts([window("msctls_progress32")]).nothing();
    let ran = ["rules", "hooks", "default::value_change", "probe::scripted"];
    assert_eq!(entries(&mut rig), ran);
}

/// NVDA's UIA control with a text pattern returns from `event_valueChange`
/// with no call to the default (`NVDAObjects/UIA/__init__.py` 2511 to 2514),
/// so an edit field's value change says nothing; any other control's runs
/// the default.
#[test]
fn a_focused_edit_fields_value_change_skips_the_default() {
    let field = control(1, Role::Document, "RichEditD2DPT", Some(true));
    let (mut rig, watch) = commits(field, "c1 Document alpha");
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
        .map(|decision| {
            let Decision::Entry { entry, outcome, .. } = decision else {
                panic!("only entries: {decision:?}");
            };
            (entry, outcome)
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

/// A focus's ancestry is read with a list's shortcut alone of an ancestor's
/// shortcuts, and no level, as an entered ancestor's speech says no other: an
/// entered list keeps its shortcut for its speech (which `speech_tests.rs`
/// checks), and the focus says its own shortcut, read as the focus.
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
    let list = super::inputs::answers::<crate::features::EnteredRead>([
        has(PropertyId::Name, text("c4")),
        has(PropertyId::Role, PropertyValue::Role(Role::List)),
        has(PropertyId::ListShortcut, text("Alt+L")),
    ]);
    let mut did = focuses(&mut rig, 5, 1);
    let steps = vec![
        StepOutcome::Done(Done::Read(identified(5, 1, focus))),
        StepOutcome::Done(super::inputs::walk(
            vec![identified(4, 1, list)],
            ReaderCrossingWalkEnd::Before(0),
        )),
    ];
    did.push(rig.answer(Peer::Listener, super::inputs::answered(steps)));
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
    let ancestry = super::focus::held(&mut rig).ancestry;
    let placed: Vec<_> = ancestry.iter().map(|entry| entry.placed.as_str()).collect();
    assert_eq!(
        placed,
        [
            r#"Focus { keyboard_shortcut: Ok(Some("Alt+S")), level: Ok(None) }"#,
            r#"Entered { list_shortcut: Ok(Some("Alt+L")) }"#,
            "Focus { keyboard_shortcut: Ok(None), level: Ok(None) }",
        ]
    );
}
