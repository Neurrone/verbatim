//! A control's behaviours, chosen as the commit brings it into the focus
//! ancestry and kept in its ancestry entry, and a behaviour's entry, which
//! runs only on a control with that behaviour.

use crate::tests::inputs::NodeRead;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{FocusTextKind, Pid, Role, State, WindowHandle};
use verbatim_protocol::peer::RequestNumber;
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::fixtures;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::window::Facet;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    AppFailure, Cached, EventKind, NodeApi, PropertyRead, PropertyReads,
};
use verbatim_rule_matcher::KnownWindow;

use super::APP;
use super::classic;
use super::events::states_now;
use super::inputs::{answers, control_of, has};
use super::inputs::{finds, focuses, identified};
use super::rig::Did;
use super::rig::{RULES, Rig, module_of};
use crate::control_behaviours::behaviours::{self, ClassRead, Is, Judged};
use crate::features::{AncestryRead, ControlRead, EnteredRead, focus_text};
use crate::machinery::commands_and_events::event_data::{chosen_told, class_told};
use crate::machinery::commands_and_events::event_judging::NearWindow;
use crate::machinery::commands_and_events::uia_events::ElementFacts;
use crate::machinery::settings_apps_and_rules::rules::{Generation, Generations, ProgramRules};
use crate::sim::in_window_of;
use crate::{Decision, Peer};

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

/// NVDA's `TreeViewItem.event_stateChange` calls the default, which says
/// "expanded", then says the count (`NVDAObjects/IAccessible/sysTreeView32.py`
/// 216 to 226, `NVDAObjects/__init__.py` 1341 to 1356). The item is an MSAA
/// object, as every item of a `SysTreeView32` is, whose `WinEvent` tells the
/// change.
#[test]
fn a_focused_tree_view_item_newly_expanded_says_how_many_items_it_holds_after_the_default() {
    let mut rig = classic::item("SysTreeView32", Role::TreeItem);
    let mut changes = |to: &[State]| {
        assert_eq!(classic::changes(&mut rig), ["ask 40 Read"]);
        let mut said = classic::now_with(&mut rig, to);
        if said.lines.last().is_some_and(|last| last == "ask 40 Read") {
            said.push(counts(&mut rig, 3));
        }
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

/// A tell's window's facts, of class `class`.
fn window(class: &str) -> Box<WindowFacts> {
    let mut facts = fixtures::window_of_class(9, "Window");
    facts.window = Facet {
        handle: WindowHandle::of::<9>(),
        raw: fixtures::raw_window(class),
        process: verbatim_model::window::ServingProcess::Process(Pid::of::<40>()),
        thread: verbatim_model::ThreadId::new(41).unwrap(),
    };
    facts
}

/// The text of `id` that a control of these tests has.
fn named(id: PropertyId) -> PropertyValue {
    PropertyValue::Text(id.entry().name.to_owned())
}

/// The values a UI Automation tell caches of a control's role and whether
/// it has a text pattern.
fn cached(role: Role, text_pattern: bool) -> ElementFacts {
    let texts = [
        PropertyId::ClassName,
        PropertyId::AutomationId,
        PropertyId::FrameworkId,
    ];
    let values = [
        (PropertyId::Role, PropertyValue::Role(role)),
        (
            PropertyId::HasTextPattern,
            PropertyValue::Flag(text_pattern),
        ),
    ];
    let values = values.into_iter().chain(texts.map(|id| (id, named(id))));
    let absent = fixtures::cached(EventKind::UiaNotification);
    facts(&values.fold(absent, |cached, (id, value)| {
        fixtures::recached(&cached, id, Ok(Some(value)))
    }))
}

/// The facts of `cached`, which holds all that an event brings.
fn facts(cached: &Cached) -> ElementFacts {
    ElementFacts::parse(cached).expect("each cached")
}

#[test]
fn a_control_outside_the_ancestry_has_the_behaviours_its_tells_cached_values_choose() {
    let none = Generation::none();
    let field = cached(Role::Document, true);
    let edit = Judged::chosen(
        [Is::EditableText, Is::SelectionDetected]
            .into_iter()
            .collect(),
    );
    assert_eq!(
        chosen_told(
            NearWindow::Of(&window("RichEditD2DPT")),
            Some(&field),
            none.on(None)
        ),
        Some(edit)
    );
    assert_eq!(
        chosen_told(NearWindow::None, Some(&field), none.on(None)),
        Some(edit)
    );
    let progress = cached(Role::ProgressBar, false);
    let bar = Judged::chosen([Is::ProgressBar].into_iter().collect());
    assert_eq!(
        chosen_told(
            NearWindow::Of(&window("msctls_progress32")),
            Some(&progress),
            none.on(None)
        ),
        Some(bar)
    );
    // An MSAA tell caches nothing, and a walk that failed names no window.
    let msaa = window("SysTreeView32");
    assert_eq!(
        chosen_told(NearWindow::Of(&msaa), None, none.on(None)),
        Some(Judged::UNREAD)
    );
    assert_eq!(
        chosen_told(NearWindow::NotFound, Some(&field), none.on(None)),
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
    let reading = fixtures::recached;
    let role = Ok(Some(PropertyValue::Role(Role::Document)));
    let heard = reading(&fixtures::cached(kind), PropertyId::Role, role);
    let heard = reading(
        &heard,
        PropertyId::HasTextPattern,
        Ok(Some(PropertyValue::Flag(true))),
    );
    let none = Generation::none();
    for id in kind.entry().cached {
        let id = id.id();
        let told = reading(&heard, id, Err(AppFailure::TimedOut));
        let judged = chosen_told(NearWindow::None, Some(&facts(&told)), none.on(None));
        assert_eq!(judged.is_none(), given_up(id), "{id:?}");
    }
}

/// One control is of one kind whichever way Core comes to know of it: read as
/// the focus or for an event, read as an ancestor, or told of with values. The
/// class that chooses it is the one the rules have its window seen as.
#[test]
fn a_control_read_as_the_focus_as_an_ancestor_or_told_of_is_of_one_kind() {
    fn read<S: AncestryRead>(
        (role, class, text): (Role, &str, bool),
        seen_by: ProgramRules<'_>,
    ) -> ClassRead {
        let read = S::parse(answers::<S>([
            has(PropertyId::Role, PropertyValue::Role(role)),
            in_window_of(class),
            has(PropertyId::HasTextPattern, PropertyValue::Flag(text)),
            has(PropertyId::ClassName, named(PropertyId::ClassName)),
            has(PropertyId::AutomationId, named(PropertyId::AutomationId)),
            has(PropertyId::FrameworkId, named(PropertyId::FrameworkId)),
        ]));
        let (read, _, class) = read.expect("each answered").split(NodeApi::Uia, seen_by);
        ClassRead::of_control(&class, &read, None)
    }
    let generations = Generations::first(module_of("rig", RULES));
    let seen_by = generations.newest().on(None);
    for (role, class, text, is) in [
        (Role::Document, "RichEditD2DPT", true, Is::SelectionDetected),
        (Role::TreeItem, "SysTreeView32", false, Is::TreeViewItem),
        (Role::TreeItem, "TTreeView", false, Is::TreeViewItem),
        (Role::Dialog, "#32770", false, Is::Dialog),
        (Role::Pane, "#32769", false, Is::Desktop),
    ] {
        let kind = behaviours::needs([is].into_iter().collect());
        let focus = read::<ControlRead>((role, class, text), seen_by);
        let ancestor = read::<EnteredRead>((role, class, text), seen_by);
        assert_eq!(focus, ancestor, "{class}");
        assert_eq!(behaviours::of(&focus), kind, "{class}");
        let told = class_told(
            seen_by.seen(KnownWindow::Read(&fixtures::raw_window(class))),
            &cached(role, text),
        );
        assert_eq!(told.expect("each cached"), focus, "{class}");
        let told = chosen_told(
            NearWindow::Of(&window(class)),
            Some(&cached(role, text)),
            seen_by,
        );
        assert_eq!(told, Some(Judged::chosen(kind)), "{class}");
    }
}

/// An MSAA tell caches nothing, so the value of a bar that is not the focus is
/// neither read nor said.
#[test]
fn an_msaa_progress_bars_change_outside_the_ancestry_reads_and_says_nothing() {
    let mut rig = Rig::listening_with(&[APP]);
    let ids = verbatim_model::objects::MsaaIds {
        window: WindowHandle::of::<9>(),
        object: verbatim_model::objects::objid::CLIENT,
        child: 0,
    };
    let tell = super::drain::win(verbatim_protocol::peer::EventKind::ValueChange, ids);
    assert_eq!(rig.heard_pumped(tell), [super::drain::reads(&[9])]);
    rig.accepts([window("msctls_progress32")]).nothing();
}

/// NVDA's UIA control with a text pattern returns from `event_valueChange`
/// with no call to the default (`NVDAObjects/UIA/__init__.py` 2511 to 2514),
/// so an edit field's value change says nothing.
#[test]
fn a_focused_edit_fields_value_change_skips_the_default() {
    let field = control(1, Role::Document, "RichEditD2DPT", Some(true));
    let (mut rig, watch) = commits(field, "c1 Document alpha");
    let tell = super::inputs::follow_change(EventKind::ValueChange, 1);
    rig.followed_pumped(APP, watch, tell).nothing();
    // Its value was never read, so that the default ran would not be heard.
    let ran = |name| {
        let is = |it: &Decision| matches!(it, Decision::Entry { entry, .. } if *entry == name);
        rig.ran.iter().any(is)
    };
    assert!(ran("editable_text::value_change") && !ran("default::value_change"));
}

/// An entered element that UI Automation counts as no content is there for layout, and is
/// not said (`NVDAObjects/UIA/__init__.py` 2121 to 2128), whether it has a runtime id or not.
#[test]
fn an_entered_element_is_said_by_its_content_flag_with_no_runtime_id_too() {
    for (content, said) in [(true, &["say c4 List"][..]), (false, &[])] {
        for has_runtime_id in [true, false] {
            let (mut rig, _) = commits(control(1, Role::Pane, "Pane", None), "c1");
            let list = super::inputs::answers::<crate::features::EnteredRead>([
                has(PropertyId::IsContent, PropertyValue::Flag(content)),
                has(PropertyId::Name, PropertyValue::Text("c4".to_owned())),
                has(PropertyId::Role, PropertyValue::Role(Role::List)),
            ]);
            let list = if has_runtime_id {
                identified(4, 1, list)
            } else {
                fixtures::node_read(4, 1, list)
            };
            focuses(&mut rig, 5, 1).all();
            let steps = [
                Done::Read(control(5, Role::Button, "Button", None)),
                super::inputs::walk(vec![list], ReaderCrossingWalkEnd::Before(0)),
            ];
            let steps = super::inputs::answered(steps.map(StepOutcome::Done));
            rig.answer(Peer::Listener, steps).all();
            let did = finds(&mut rig, 5, 1).all();
            let spoken: Vec<_> = did.iter().filter(|did| did.starts_with("say")).collect();
            let expected = [said, &["say c5 Button"]].concat();
            assert_eq!(spoken, expected, "{content} {has_runtime_id}");
        }
    }
}

/// A focus's ancestry is read with a list's shortcut alone of an ancestor's
/// shortcuts, as an entered ancestor's speech says no other, and the focus says
/// its own shortcut, read as the focus.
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
        has(PropertyId::IsContent, PropertyValue::Flag(true)),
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
    let joined = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "say c4 List Alt+ L",
        "say c5 Button Alt+ S",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(did, joined);
}
