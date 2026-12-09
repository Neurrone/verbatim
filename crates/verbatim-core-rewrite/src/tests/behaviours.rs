//! A control's behaviours, chosen as the commit brings it into the focus
//! line and kept in its line entry, and a behaviour's entry, which runs only
//! on a control with that behaviour
//! (`books/dev/src/reference/crates/verbatim-core-rewrite.md`, "Behaviours").

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::RequestNumber;
use verbatim_model::peer::batch::{Ancestry, Done, NodeRead, Results, StepOutcome, WalkEnd};
use verbatim_model::peer::window::TellWindow;
use verbatim_model::peer::{Outcome, fixtures};
use verbatim_model::property::{PropertyAnswer, PropertyId, PropertyValue, PropertyValues};
use verbatim_model::request::{HeldIds, MsaaIds};
use verbatim_model::tell::WindowFacet;
use verbatim_model::{FocusTextKind, Pid, Role, State, WindowHandle};

use super::Did;
use super::events::states_now;
use super::focus::{finds, focuses, identified, rig};
use super::{APP, Rig};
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
    let answer = |id, value| PropertyAnswer { id, value };
    let values = vec![
        answer(
            PropertyId::Name,
            Some(PropertyValue::Text(format!("c{number}"))),
        ),
        answer(PropertyId::Role, Some(PropertyValue::Role(role))),
        answer(PropertyId::Value, None),
        answer(PropertyId::States, None),
        answer(PropertyId::Description, None),
        answer(
            PropertyId::WindowClass,
            Some(PropertyValue::Text(class.to_owned())),
        ),
        answer(
            PropertyId::HasTextPattern,
            text_pattern.map(PropertyValue::Flag),
        ),
    ];
    identified(number, 1, PropertyValues(values))
}

/// The listener tells of a focus on `read`, control 1, with no ancestor,
/// and the application finds it: the commit is made, and its watch is the
/// application's last request.
fn commits(read: NodeRead) -> (Rig, RequestNumber) {
    commits_line(read, Vec::new())
}

/// As [`commits`], the walk finding `ancestors`, nearest first.
pub(super) fn commits_line(read: NodeRead, ancestors: Vec<NodeRead>) -> (Rig, RequestNumber) {
    let mut rig = rig();
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let steps = vec![
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(Done::Ancestors(Ancestry {
            ancestors,
            end: WalkEnd::Top,
            probes: Vec::new(),
        })),
    ];
    assert_eq!(
        rig.answer(Peer::Listener, Outcome::Result(Results { steps })),
        ["ask 40 Read"]
    );
    assert_eq!(finds(&mut rig, 1, 1), ["ask 40 Follow", "stop all speech"]);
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
        | Decision::Exited(..)
        | Decision::ManyHeld(..)
        | Decision::Runs { .. }
        | Decision::Unmade { .. }
        | Decision::Refocused(_)
        | Decision::Unusable(_)
        | Decision::Defect(_)) => panic!("only entries: {other:?}"),
    })
    .collect()
}

/// The application answers how many children the focus holds.
#[track_caller]
fn counts(rig: &mut Rig, count: u32) -> Did {
    let values = vec![PropertyAnswer {
        id: PropertyId::ChildCount,
        value: Some(PropertyValue::Count(count)),
    }];
    let read = fixtures::node_read(101, 1, PropertyValues(values));
    let steps = vec![StepOutcome::Done(Done::Read(read))];
    rig.answer(APP, Outcome::Result(Results { steps }))
}

const WITH_COUNT: [&str; 5] = [
    "rules",
    "hooks",
    "default::state_change",
    "tree_view::say_item_count",
    "probe::scripted",
];

/// NVDA's `TreeViewItem.event_stateChange` calls the default, which says
/// "expanded", then says the count (`NVDAObjects/IAccessible/sysTreeView32.py`
/// 216 to 226, `NVDAObjects/__init__.py` 1341 to 1356). The default's
/// "expanded" is owed until `announcement::speak` speaks (its `TODO(port)`),
/// so only the count is said here.
#[test]
fn a_focused_tree_view_item_newly_expanded_says_how_many_items_it_holds_after_the_default() {
    let (mut rig, watch) = commits(control(1, Role::TreeItem, "SysTreeView32", None));
    assert_eq!(
        states_now(&mut rig, watch, &[State::Expanded]),
        ["ask 40 Read"]
    );
    assert_eq!(counts(&mut rig, 3), ["say Items(3)"]);
    assert_eq!(entries(&mut rig), WITH_COUNT);
    // Expanded was said, so a change that keeps it says no count, and
    // neither does collapsing.
    states_now(&mut rig, watch, &[State::Expanded, State::Selected]).nothing();
    states_now(&mut rig, watch, &[State::Collapsed]).nothing();
    assert_eq!(entries(&mut rig), [WITH_COUNT, WITH_COUNT].concat());
    assert_eq!(focus_text(&rig.reducer.core()), FocusTextKind::None);
}

#[test]
fn a_control_that_is_not_a_tree_view_item_skips_its_entry() {
    let (mut rig, watch) = commits(control(1, Role::TreeItem, "QWidget", None));
    states_now(&mut rig, watch, &[State::Expanded]).nothing();
    let without = ["rules", "hooks", "default::state_change", "probe::scripted"];
    assert_eq!(entries(&mut rig), without);
}

#[test]
fn a_focused_edit_field_holds_the_caret_keys() {
    let (rig, _) = commits(control(1, Role::Document, "RichEditD2DPT", Some(true)));
    assert_eq!(focus_text(&rig.reducer.core()), FocusTextKind::Field);
    let (rig, _) = commits(control(1, Role::Document, "RichEditD2DPT", Some(false)));
    assert_eq!(focus_text(&rig.reducer.core()), FocusTextKind::None);
    let rig = super::focus::rig();
    assert_eq!(focus_text(&rig.reducer.core()), FocusTextKind::None);
}

/// Control 1 as `control` reads it, the MSAA object at `object` and `child`
/// of window 1.
fn addressed(mut read: NodeRead, object: i32, child: i32) -> NodeRead {
    let ids = MsaaIds {
        window: WindowHandle(1),
        object,
        child,
    };
    let address = HeldIds {
        event: Some(ids),
        held_child: child,
    };
    for answer in &mut read.values.0 {
        match answer.id {
            PropertyId::RuntimeId => answer.value = None,
            PropertyId::MsaaAddress => answer.value = Some(PropertyValue::MsaaAddress(address)),
            PropertyId::Name
            | PropertyId::Role
            | PropertyId::Value
            | PropertyId::States
            | PropertyId::Description
            | PropertyId::KeyboardShortcut
            | PropertyId::PositionInSet
            | PropertyId::SetSize
            | PropertyId::Level
            | PropertyId::Rect
            | PropertyId::ClassName
            | PropertyId::AutomationId
            | PropertyId::NativeWindow
            | PropertyId::Process
            | PropertyId::HasKeyboardFocus
            | PropertyId::HasTextPattern
            | PropertyId::RangeValue
            | PropertyId::Cell
            | PropertyId::TableCounts
            | PropertyId::TextSummary
            | PropertyId::ValueFromSelection
            | PropertyId::Suggestions
            | PropertyId::HasValuePattern
            | PropertyId::WindowClass
            | PropertyId::ComboBoxList
            | PropertyId::ParentAutomationId
            | PropertyId::ChildCount
            | PropertyId::FocusedWithin
            | PropertyId::WindowShown
            | PropertyId::IsContent
            | PropertyId::UiaProvider => {}
        }
    }
    read
}

/// The focus on a classic window's control, read as the MSAA object at
/// `object` and `child` of it, as a Windows Forms text box is told by a UI
/// Automation focus and read through MSAA, and found by the application at
/// the same address: the commit is made.
fn commits_addressed(role: Role, object: i32, child: i32) -> Rig {
    let class = "WindowsForms10.EDIT.app.0.34f5582_r6_ad1";
    let mut rig = super::focus::rig();
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let read = addressed(control(1, role, class, None), object, child);
    let steps = vec![
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(Done::Ancestors(Ancestry {
            ancestors: Vec::new(),
            end: WalkEnd::Top,
            probes: Vec::new(),
        })),
    ];
    assert_eq!(
        rig.answer(Peer::Listener, Outcome::Result(Results { steps })),
        ["ask 40 Read"]
    );
    let mut found = addressed(control(1, role, class, None), object, child);
    found.node = fixtures::sent(101, 1);
    let steps = vec![StepOutcome::Done(Done::Read(found))];
    assert_eq!(
        rig.answer(APP, Outcome::Result(Results { steps })),
        ["stop all speech"]
    );
    rig
}

#[test]
fn a_focused_classic_edit_windows_client_object_holds_the_caret_keys_and_its_scroll_bar_does_not() {
    let mut rig = commits_addressed(Role::EditableText, -4, 0);
    assert_eq!(focus_text(&rig.reducer.core()), FocusTextKind::Field);
    assert_eq!(rig.decided(), ["malformed 6 Some(Properties)"]);
    let mut rig = commits_addressed(Role::Button, -5, 1);
    assert_eq!(focus_text(&rig.reducer.core()), FocusTextKind::None);
    assert_eq!(rig.decided(), ["malformed 6 Some(Properties)"]);
}

/// A tell's window, of class `class`.
fn window(class: &str) -> TellWindow {
    let mut facts = match fixtures::foreground(9).window {
        TellWindow::Found(facts) => facts,
        TellWindow::NoWindow | TellWindow::Failed => unreachable!("a foreground's window is found"),
    };
    facts.window = WindowFacet {
        handle: WindowHandle(9),
        class: class.to_owned(),
        process: Some(Pid(40)),
        thread: 41,
    };
    TellWindow::Found(facts)
}

/// The values a UI Automation tell caches of a control's role and whether
/// it has a text pattern.
fn cached(role: Role, text_pattern: bool) -> PropertyValues {
    PropertyValues(vec![
        PropertyAnswer {
            id: PropertyId::Role,
            value: Some(PropertyValue::Role(role)),
        },
        PropertyAnswer {
            id: PropertyId::HasTextPattern,
            value: Some(PropertyValue::Flag(text_pattern)),
        },
    ])
}

#[test]
fn a_control_outside_the_line_has_the_behaviours_its_tells_cached_values_choose() {
    let rules = Rules::NONE;
    let field = cached(Role::Document, true);
    let edit = Judged::chosen([Is::EditableText].into_iter().collect());
    assert_eq!(chosen_told(&window("RichEditD2DPT"), &field, &rules), edit);
    assert_eq!(chosen_told(&TellWindow::NoWindow, &field, &rules), edit);
    let progress = cached(Role::ProgressBar, false);
    let none = Judged::chosen(Behaviours::NONE);
    assert_eq!(
        chosen_told(&window("msctls_progress32"), &progress, &rules),
        none
    );
    // An MSAA tell caches nothing, and a walk that failed names no window.
    let nothing = PropertyValues::default();
    let msaa = window("SysTreeView32");
    assert_eq!(chosen_told(&msaa, &nothing, &rules), Judged::UNREAD);
    assert_eq!(
        chosen_told(&TellWindow::Failed, &field, &rules),
        Judged::UNREAD
    );
}

#[test]
fn a_progress_bar_outside_the_line_runs_its_entries() {
    let mut rig = super::focus::rig();
    // A UI Automation progress bar's value, told with what it caches, and
    // an MSAA one's, which caches nothing: each runs every entry but a
    // behaviour's, with no read.
    for cached in [cached(Role::ProgressBar, false), PropertyValues::default()] {
        let mut tell = fixtures::tell(EventKind::ValueChange, 1);
        tell.cached = PropertyValues(
            [
                cached.0,
                vec![PropertyAnswer {
                    id: PropertyId::Value,
                    value: Some(PropertyValue::Text("50%".to_owned())),
                }],
            ]
            .concat(),
        );
        tell.window = window("msctls_progress32");
        rig.heard(tell).nothing();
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
    let (mut rig, watch) = commits(field);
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
            | Decision::Exited(..)
            | Decision::ManyHeld(..)
            | Decision::Runs { .. }
            | Decision::Unmade { .. }
            | Decision::Refocused(_)
            | Decision::Unusable(_)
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
    let (mut rig, watch) = commits(control(1, Role::Button, "Button", Some(false)));
    super::events::property_now(
        &mut rig,
        watch,
        PropertyId::Value,
        PropertyValue::Text("on".to_owned()),
    )
    .nothing();
    let ran = ["rules", "hooks", "default::value_change", "probe::scripted"];
    assert_eq!(entries(&mut rig), ran);
}
