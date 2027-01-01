//! A change of a control of the focus ancestry read through MSAA, told by its
//! `WinEvent` (`machinery/focus/record/named.rs`): which control it is about,
//! what is read of it, and what is said. The rows and sequences are NVDA's
//! `processGenericWinEvent` and its handlers' (`docs/parity/
//! changes-and-selection.md`).

use verbatim_model::objects::MsaaIds;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State, WindowHandle};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{
    AppFailure, EventKind, ProcessKey, PropertyRead, PropertyReads, Reading, fixtures,
};

use super::APP;
use super::drain::{accepts, reads, win};
use super::inputs::{
    NodeRead, addressed, answers as read_of, committed_read, control_of, has, role_held, walk,
};
use super::msaa::{WINDOW, answers, client, drawn, ia2, msaa_focus, provider};
use super::rig::{Did, Rig};
use crate::features::{DescriptionRead, NameRead, StatesRead, ValueRead};
use crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY;
use crate::machinery::jobs::work::FocusWindowRead;
use crate::machinery::reducer::NoObject;
use crate::sim::in_window_of;

/// One read of the focus or of an ancestor.
const READ: &str = "ask 40 Read";

/// The object `ids`, node `number`, of `role` in a window of `class`, with
/// `states` and `more`.
fn control(
    (number, ids): (u64, MsaaIds),
    (role, class): (Role, &str),
    states: &[State],
    more: Vec<(PropertyId, PropertyValue)>,
) -> NodeRead {
    let states = states.iter().copied().collect();
    let mut given = vec![
        has(PropertyId::Role, PropertyValue::Role(role)),
        in_window_of(class),
        has(PropertyId::States, PropertyValue::States(states)),
    ];
    given.extend(more.into_iter().map(|(id, value)| has(id, value)));
    addressed(
        fixtures::node_read(number, WINDOW, control_of(number, given)),
        ids,
    )
}

/// The focus on `read`, of the client's child `child` and node `number`, in
/// `ancestors`, its walk ended as `end`, which says it.
#[track_caller]
fn commits(
    rig: &mut Rig,
    (read, child, number): (NodeRead, i32, u64),
    ancestors: Vec<NodeRead>,
    end: ReaderCrossingWalkEnd,
) {
    assert_eq!(msaa_focus(rig, client(child), "Button"), [READ]);
    drawn(rig, number, client(child));
    let did = answers(rig, vec![committed_read(read), walk(ancestors, end)]);
    // A focus in dialogs is said once their texts are read.
    let asks = did.lines.last().is_some_and(|last| last.starts_with("ask"));
    assert_eq!(did.said().is_empty(), asks);
}

/// A focus on `read`, the client object, with no ancestor.
#[track_caller]
fn focused(read: NodeRead) -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    let end = ReaderCrossingWalkEnd::Exhausted;
    commits(&mut rig, (read, 0, 20), Vec::new(), end);
    rig
}

/// The event of `kind` on `ids`, heard, drained and run: what Core did.
#[track_caller]
fn told(rig: &mut Rig, kind: EventKind, ids: MsaaIds) -> Did {
    rig.heard(win(kind, ids)).nothing();
    let drained = rig.pass(PUMP_MAX_DELAY);
    assert_eq!(drained, [reads(&[WINDOW])]);
    accepts(rig, &[WINDOW])
}

/// The application answers the read with the property `id` alone, `value`.
#[track_caller]
fn now(rig: &mut Rig, node: (u64, MsaaIds), id: PropertyId, value: PropertyValue) -> Did {
    now_reads(rig, node, id, Ok(Some(value)))
}

/// As [`now`], with a read that answers `value`, or fails.
#[track_caller]
fn now_reads(rig: &mut Rig, (number, ids): (u64, MsaaIds), id: PropertyId, value: Reading) -> Did {
    let given = [PropertyRead { id, value }];
    let values = if id == PropertyId::States {
        read_of::<StatesRead>(given.into_iter().chain([role_held(rig, 0)]))
    } else if id == PropertyId::Name {
        read_of::<NameRead>(given)
    } else if id == PropertyId::Value {
        read_of::<ValueRead>(given)
    } else {
        read_of::<DescriptionRead>(given)
    };
    let read = addressed(fixtures::node_read(number, WINDOW, values), ids);
    answers(rig, vec![Done::Read(read)])
}

/// The application answers the read of the focus's states with `role` and
/// `states`.
#[track_caller]
fn states_read(rig: &mut Rig, role: Reading, states: Reading) -> Did {
    let given = [(PropertyId::Role, role), (PropertyId::States, states)];
    let given = given.map(|(id, value)| PropertyRead { id, value });
    let read = fixtures::node_read(NODE.0, WINDOW, read_of::<StatesRead>(given));
    answers(rig, vec![Done::Read(addressed(read, NODE.1))])
}

/// The focus as an object of a page, read through `IAccessible2`, of `role`
/// with `states`.
fn page(role: Role, states: &[State]) -> NodeRead {
    let mut plain = control(NODE, (role, "Chrome_RenderWidgetHostHWND"), states, vec![]);
    let values = &mut plain.values.0;
    values.retain(|value| value.id != PropertyId::MsaaAddress);
    ia2(plain, Some(FOCUS), -5)
}

/// A focus on an item of `role` in a window of `class`.
pub(super) fn item(class: &str, role: Role) -> Rig {
    focused(control(NODE, (role, class), &[], Vec::new()))
}

/// A change of the focus's states, told: what Core did.
#[track_caller]
pub(super) fn changes(rig: &mut Rig) -> Did {
    told(rig, EventKind::StateChange, FOCUS)
}

/// The application answers that the focus has the states `on`.
#[track_caller]
pub(super) fn now_with(rig: &mut Rig, on: &[State]) -> Did {
    now(rig, NODE, PropertyId::States, states(on))
}

fn states(states: &[State]) -> PropertyValue {
    PropertyValue::States(states.iter().copied().collect())
}

fn text(text: &str) -> PropertyValue {
    PropertyValue::Text(text.to_owned())
}

const FOCUS: MsaaIds = client(0);
const NODE: (u64, MsaaIds) = (20, FOCUS);

/// A Win32 tree view's own top items are at level 0, which is said as any
/// level (`NVDAObjects/IAccessible/sysTreeView32.py` 193).
#[test]
fn a_tree_items_level_of_zero_is_said() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(msaa_focus(&mut rig, FOCUS, "Button"), [READ]);
    drawn(&mut rig, NODE.0, FOCUS);
    let level = vec![(PropertyId::Level, PropertyValue::Count(0))];
    let read = control(NODE, (Role::TreeItem, "SysTreeView32"), &[], level);
    let walked = walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
    let said = answers(&mut rig, vec![committed_read(read), walked]).said();
    assert!(said.concat().contains("Level(0)"), "{said:?}");
}

/// A check box ticked, told again, and unticked: its states alone are read, and
/// only what changed is said (`NVDAObjects/__init__.py` 1341 to 1356).
#[test]
fn a_ticked_check_box_says_so_once() {
    let on = [State::Focused, State::Checkable];
    let mut rig = focused(control(NODE, (Role::CheckBox, "Button"), &on, Vec::new()));
    rig.read = None;
    for (now_on, said) in [
        (vec![State::Checked], vec!["say Checked"]),
        (vec![State::Checked], vec![]),
        (vec![], vec!["say not Checked"]),
    ] {
        assert_eq!(told(&mut rig, EventKind::StateChange, FOCUS), [READ]);
        let asked = rig.read.take().expect("a read");
        for other in ["Name", "Value", "PositionInSet", "Description"] {
            assert!(!asked.contains(other), "{asked}");
        }
        let value = states(&[&on[..], &now_on].concat());
        assert_eq!(now(&mut rig, NODE, PropertyId::States, value), said);
        assert!(rig.idle());
    }
}

/// A page's button that gets a pressed state at its first press is a toggle
/// button from then on, so its release is said too: NVDA reads its role again
/// with its states (`NVDAObjects/IAccessible/__init__.py` 1060 to 1075).
#[test]
fn a_button_that_gains_a_pressed_state_says_its_release() {
    let on = [State::Focused];
    let mut rig = focused(control(NODE, (Role::Button, "Button"), &on, Vec::new()));
    for (now_on, said) in [
        (&[State::Focused, State::Pressed][..], "say Pressed"),
        (&on, "say not Pressed"),
    ] {
        assert_eq!(changes(&mut rig), [READ]);
        let toggle = PropertyValue::Role(Role::ToggleButton);
        let did = states_read(&mut rig, Ok(Some(toggle)), Ok(Some(states(now_on))));
        assert_eq!(did, [said]);
    }
}

/// Each selection kind is a change of states
/// (`NVDAObjects/IAccessible/__init__.py` 2086 to 2093).
#[test]
fn a_change_of_selection_is_one_of_states() {
    for kind in [
        EventKind::Selection,
        EventKind::SelectionAdd,
        EventKind::SelectionRemove,
        EventKind::SelectionWithin,
    ] {
        let on = [State::Focused, State::Selectable];
        let mut rig = focused(control(NODE, (Role::ListItem, "ListBox"), &on, Vec::new()));
        assert_eq!(told(&mut rig, kind, FOCUS), [READ], "{kind:?}");
        let value = states(&[&on[..], &[State::Selected]].concat());
        let did = now(&mut rig, NODE, PropertyId::States, value);
        assert_eq!(did, ["say Selected"], "{kind:?}");
    }
}

/// A slider moved says its value, and a button renamed or described again its
/// name or description (1403 to 1419).
#[test]
fn a_value_a_name_and_a_description_are_said_of_the_focus() {
    let cases = [
        (Role::Slider, EventKind::ValueChange, PropertyId::Value),
        (Role::Button, EventKind::NameChange, PropertyId::Name),
        (
            Role::Button,
            EventKind::DescriptionChange,
            PropertyId::Description,
        ),
    ];
    for (role, kind, id) in cases {
        let mut rig = focused(control(
            NODE,
            (role, "msctls_trackbar32"),
            &[State::Focused],
            Vec::new(),
        ));
        assert_eq!(told(&mut rig, kind, FOCUS), [READ]);
        assert_eq!(now(&mut rig, NODE, id, text("60")), ["say 60"], "{kind:?}");
        assert_eq!(told(&mut rig, kind, FOCUS), [READ]);
        now(&mut rig, NODE, id, text("60")).nothing();
    }
}

/// A name, a value or a description that cannot be read is none, and says
/// nothing, so the same one read next is new and is said again: NVDA's getters
/// answer `None` for one that fails (`NVDAObjects/IAccessible/__init__.py` 973
/// to 984 and 1167 to 1178), and what was said is compared with that.
#[test]
fn a_property_that_fails_and_comes_back_is_said_again() {
    for (kind, id) in [
        (EventKind::ValueChange, PropertyId::Value),
        (EventKind::NameChange, PropertyId::Name),
        (EventKind::DescriptionChange, PropertyId::Description),
    ] {
        let class = (Role::Slider, "msctls_trackbar32");
        let mut rig = focused(control(NODE, class, &[State::Focused], Vec::new()));
        for (read, says) in [
            (Ok(Some(text("60"))), &["say 60"][..]),
            (Err(AppFailure::TimedOut), &[]),
            (Ok(Some(text("60"))), &["say 60"]),
            (Ok(Some(text("60"))), &[]),
        ] {
            assert_eq!(told(&mut rig, kind, FOCUS), [READ], "{kind:?}");
            let case = format!("{kind:?} {read:?}");
            assert_eq!(now_reads(&mut rig, NODE, id, read), says, "{case}");
        }
    }
}

/// A value of a text is its content, so its change says nothing and asks
/// nothing: a field of a web page, by its role or by its editable state, and an
/// edit field of a class with no rule here
/// (`NVDAObjects/IAccessible/__init__.py` 595 to 597, 2019 to 2023).
#[test]
fn typing_in_a_text_says_and_asks_nothing_of_its_value() {
    let typed = [
        page(Role::EditableText, &[State::Focused]),
        page(Role::ComboBox, &[State::Focused, State::Editable]),
        control(
            NODE,
            (Role::EditableText, "CustomText"),
            &[State::Focused],
            Vec::new(),
        ),
    ];
    for read in typed {
        let mut rig = focused(read);
        told(&mut rig, EventKind::ValueChange, FOCUS).nothing();
        assert!(rig.idle());
    }
    // One that is no text says it.
    let mut rig = focused(page(Role::ComboBox, &[State::Focused]));
    assert_eq!(told(&mut rig, EventKind::ValueChange, FOCUS), [READ]);
}

/// Whether a control is a text is chosen as the focus comes to it, as NVDA
/// chooses an object's classes once, as it makes it
/// (`NVDAObjects/IAccessible/__init__.py` 595 to 597): one that becomes editable
/// goes on saying its values, and a text that is editable no more, or whose
/// states or role could not be read once, does not begin to.
#[test]
fn a_control_is_a_text_or_not_from_its_focus_on() {
    let gone = || Err(AppFailure::TimedOut);
    let role = |role| Ok(Some(PropertyValue::Role(role)));
    let (focused_only, editable) = ([State::Focused], [State::Focused, State::Editable]);
    for (first, then, on, asks) in [
        (
            Role::ComboBox,
            role(Role::ComboBox),
            &focused_only[..],
            true,
        ),
        (Role::ComboBox, role(Role::ComboBox), &editable, false),
        (Role::ComboBox, gone(), &editable, false),
        (Role::EditableText, gone(), &focused_only, false),
    ] {
        let was = states(on);
        let becomes = if on.len() == 1 {
            &editable[..]
        } else {
            &focused_only
        };
        for now_on in [Ok(Some(states(becomes))), gone()] {
            let case = format!("{first:?} {was:?} read as {then:?} {now_on:?}");
            let mut rig = focused(page(first, on));
            assert_eq!(changes(&mut rig), [READ], "{case}");
            states_read(&mut rig, then.clone(), now_on).nothing();
            let did = told(&mut rig, EventKind::ValueChange, FOCUS);
            assert_eq!(did, if asks { &[READ][..] } else { &[] }, "{case}");
        }
    }
}

/// A progress bar's percentage is not said, for which NVDA beeps; a value that
/// is no number is, and one of a bar that is invisible or off the screen
/// (`NVDAObjects/behaviors.py` 43 to 57).
#[test]
fn a_focused_progress_bar_in_sight_says_no_percentage() {
    let bar = (Role::ProgressBar, "msctls_progress32");
    let percentage: &[&str] = &["say 40%"];
    for (state, said) in [
        (None, &[][..]),
        (Some(State::Invisible), percentage),
        (Some(State::Offscreen), percentage),
    ] {
        let states: Vec<_> = [State::Focused].into_iter().chain(state).collect();
        let mut rig = focused(control(NODE, bar, &states, Vec::new()));
        for (value, said) in [("40%", said), ("busy", &["say busy"])] {
            assert_eq!(told(&mut rig, EventKind::ValueChange, FOCUS), [READ]);
            let did = now(&mut rig, NODE, PropertyId::Value, text(value));
            assert_eq!(did, *said, "{state:?}");
        }
    }
}

/// A selected MSAA focus asks nothing of a container, which NVDA has for an
/// `IAccessible2` table's cell alone (`NVDAObjects/IAccessible/__init__.py` 1656 to
/// 1659): it is said at once, so that its next event is read.
#[test]
fn a_selected_msaa_focus_asks_for_no_container() {
    let all = [
        State::Focused,
        State::Focusable,
        State::Selectable,
        State::Selected,
    ];
    let tab = control(NODE, (Role::Tab, "SysTabControl32"), &all, Vec::new());
    let mut rig = focused(tab);
    assert_eq!(told(&mut rig, EventKind::StateChange, FOCUS), [READ]);
}

/// Node 3, a grouping around the focus, node 4 around it, and node 5, the window
/// in front, by their child ids.
fn containers() -> Vec<NodeRead> {
    let of = |number: u64, child, role| {
        control((number, client(child)), (role, "#32770"), &[], Vec::new())
    };
    vec![
        of(3, 3, Role::PropertyPage),
        of(4, 4, Role::Dialog),
        of(5, 5, Role::Pane),
    ]
}

/// A focus on a button, child `child` of the client and node `number`.
fn button(child: i32, number: u64) -> (NodeRead, i32, u64) {
    let at = (number, client(child));
    let read = control(at, (Role::Button, "Button"), &[State::Focused], Vec::new());
    (read, child, number)
}

/// A focus in the containers, the window in front read as the foreground
/// object.
#[track_caller]
fn in_containers() -> Rig {
    in_these_containers((button(1, 20), containers()))
}

/// The same of `focus` and its ancestors.
#[track_caller]
fn in_these_containers((focus, above): ((NodeRead, i32, u64), Vec<NodeRead>)) -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    rig.in_front = Some(crate::tests::rig::in_front(
        fixtures::window_of_class(WINDOW, "#32770"),
        crate::tests::rig::named(ProcessKey::Run(fixtures::RUN)),
    ));
    let end = ReaderCrossingWalkEnd::Exhausted;
    commits(&mut rig, focus, above, end);
    assert_eq!(provider(&mut rig, false, 0), [READ]);
    let front = fixtures::node_read(50, WINDOW, PropertyReads::default());
    let did = answers(&mut rig, vec![Done::Read(addressed(front, client(5)))]);
    assert_eq!(did, ["stop all speech", "ask 40 Subtree"]);
    assert!(rig.no_foreground.is_empty(), "{:?}", rig.no_foreground);
    texts_fail(rig)
}

/// The same, the window in front gone as it is read.
#[track_caller]
pub(super) fn in_containers_with_no_front() -> Rig {
    in_these_containers_with_no_front((button(1, 20), containers()))
}

/// The same of `focus` and its ancestors.
#[track_caller]
fn in_these_containers_with_no_front((focus, above): ((NodeRead, i32, u64), Vec<NodeRead>)) -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    commits(&mut rig, focus, above, ReaderCrossingWalkEnd::Exhausted);
    assert_eq!(std::mem::take(&mut rig.no_foreground), [NoObject::Gone]);
    texts_fail(rig)
}

/// `rig` once the texts of the dialogs entered could not be read.
#[track_caller]
fn texts_fail(mut rig: Rig) -> Rig {
    // The dialogs' texts, asked as they are entered.
    while !rig.idle() {
        let failed = StepOutcome::Failed(super::inputs::TIMED_OUT);
        rig.answer(APP, super::inputs::answered(vec![failed]))
            .said();
    }
    rig.decided();
    rig
}

/// Which of the containers says that it became unavailable, by child id.
#[track_caller]
fn unavailable(rig: &mut Rig) -> Vec<i32> {
    let mut said = Vec::new();
    for child in [3, 4, 5, 6] {
        let did = told(rig, EventKind::StateChange, client(child));
        if did.lines.is_empty() {
            continue;
        }
        // Its states alone, and no text of the dialog.
        assert_eq!(did, [READ]);
        let at = (u64::try_from(child).expect("positive"), client(child));
        let did = now(rig, at, PropertyId::States, states(&[State::Disabled]));
        assert_eq!(did, ["say Disabled"]);
        assert!(rig.idle());
        said.push(child);
    }
    said
}

/// An ancestor's states are said (`NVDAObjects/__init__.py` 1341 to 1356), but
/// not the foreground object's, which NVDA made after the ancestor of the same
/// ids (`eventHandler.py` 403), and no other object's, which costs no call.
/// Its name, value and description cost none either.
#[test]
fn an_ancestors_states_are_said_but_the_foreground_objects() {
    let mut rig = in_containers();
    for kind in [
        EventKind::NameChange,
        EventKind::ValueChange,
        EventKind::DescriptionChange,
    ] {
        told(&mut rig, kind, client(3)).nothing();
    }
    assert_eq!(unavailable(&mut rig), [3, 4]);
}

/// When the window in front could not be read, the foreground object is the
/// outermost ancestor itself, so its states are said as another ancestor's are
/// (`eventHandler.py` 404 to 408, `NVDAObjects/__init__.py` 1341 to 1356), also
/// after a focus elsewhere in the same window.
#[test]
fn the_outermost_ancestors_states_are_said_when_the_window_in_front_was_not_read() {
    let mut rig = in_containers_with_no_front();
    assert_eq!(unavailable(&mut rig), [3, 4, 5]);

    let mut rig = in_containers_with_no_front();
    let end = ReaderCrossingWalkEnd::Before(1);
    commits(&mut rig, button(2, 21), Vec::new(), end);
    assert_eq!(unavailable(&mut rig), [4, 5]);
    // The foreground object and the outermost ancestor are one entry, held by both.
    let entries = |rig: &mut Rig| rig.read(|core| core.holders.controls().len());
    assert_eq!(entries(&mut rig), 4);
    commits(
        &mut rig,
        button(3, 22),
        Vec::new(),
        ReaderCrossingWalkEnd::ProcessBoundary,
    );
    assert_eq!(entries(&mut rig), 2);
}

/// An outermost ancestor that becomes the foreground object as its focus is committed
/// says its states, though the one before it, read live, had its ids: no object was made
/// after it (`eventHandler.py` 404 to 408).
#[test]
fn an_outermost_ancestor_that_becomes_the_foreground_object_says_its_states() {
    let mut rig = in_containers();
    let cut = ReaderCrossingWalkEnd::ProcessBoundary;
    commits(&mut rig, button(2, 21), Vec::new(), cut);
    rig.in_front = Some(FocusWindowRead::Gone);
    let end = ReaderCrossingWalkEnd::Exhausted;
    commits(&mut rig, button(1, 22), containers(), end);
    assert_eq!(std::mem::take(&mut rig.no_foreground), [NoObject::Gone]);
    let mut rig = texts_fail(rig);
    assert_eq!(unavailable(&mut rig), [3, 4, 5]);
}

/// A reattach finds the focus's node alone: what an ancestor's event says is
/// not read, since no reader keeps a node of the ancestor, and the focus's own
/// is read by its new node.
#[test]
fn a_reattach_leaves_the_ancestors_with_no_node() {
    let mut rig = in_containers_with_no_front();
    let ancestors = |rig: &mut Rig| {
        let kept = rig.read(|core| core.focus().kept_ids());
        kept.iter().map(Option::is_some).collect::<Vec<_>>()
    };
    assert_eq!(ancestors(&mut rig), [true; 3]);
    let ended = rig.step(crate::Input::PipeEnded(rig.generation(APP)));
    assert_eq!(ended, ["close gone"]);
    let runs = rig.pass(std::time::Duration::ZERO);
    assert_eq!(runs, ["open 40", "launch Outpost"]);
    assert_eq!(rig.ready(APP), ["assign 40", READ]);
    let found = Done::Read(super::msaa::candidate(31, client(1), true));
    answers(&mut rig, vec![found]).nothing();
    assert_eq!(ancestors(&mut rig), [false; 3]);
    assert_eq!(unavailable(&mut rig), [0; 0]);
    assert_eq!(told(&mut rig, EventKind::StateChange, client(1)), [READ]);
    let asked = rig.read.take().expect("a read was asked");
    assert!(asked.contains("number: 31 }"), "{asked}");
    let ends = ["ended 40.1", "exited 40.1 Deliberate(PipeClosed)"];
    assert_eq!(rig.decided(), ends);
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// The container that two focuses share says nothing from then on, as NVDA
/// made a second object of it at the second (`api.py` 111 to 135); one above
/// it still does. A focus that goes to a container itself makes none.
#[test]
fn a_container_two_focuses_share_is_silent() {
    let mut rig = in_containers();
    let end = ReaderCrossingWalkEnd::Before(1);
    commits(&mut rig, button(2, 21), Vec::new(), end);
    assert_eq!(unavailable(&mut rig), [4]);

    let mut rig = in_containers();
    let at = (30, client(3));
    let page = (Role::PropertyPage, "#32770");
    let read = control(
        at,
        page,
        &[State::Focused],
        vec![(PropertyId::Description, text("page"))],
    );
    let end = ReaderCrossingWalkEnd::Before(2);
    commits(&mut rig, (read, 3, 30), Vec::new(), end);
    let did = told(&mut rig, EventKind::StateChange, client(4));
    assert_eq!(did, [READ]);
}

/// An ancestor entered again under a foreground object of its ids is silent, where the
/// focus between had an ancestry cut below it: NVDA's ancestry always reaches the
/// desktop, so its walk meets the ancestor that it holds and makes an object that is none
/// (`api.py` 109 to 139). The foreground object is one made last, which had the ids
/// (`eventHandler.py` 402 to 413, `NVDAObjects/IAccessible/__init__.py` 861), or that
/// ancestor itself, where the window in front could not be read. Those below it, objects
/// that this walk made, say their states.
#[test]
fn an_ancestor_entered_again_under_the_foreground_object_is_silent() {
    let below = |read| {
        super::inputs::windowed(read, |window| {
            window.top_level = WindowHandle::of::<1>();
        })
    };
    let all = || containers().into_iter().map(below).collect::<Vec<_>>();
    let on = |child, number| {
        let (read, child, number) = button(child, number);
        (below(read), child, number)
    };
    let end = ReaderCrossingWalkEnd::Exhausted;
    for mut rig in [
        in_these_containers((on(1, 20), all())),
        in_these_containers_with_no_front((on(1, 20), all())),
    ] {
        let cut = ReaderCrossingWalkEnd::ProcessBoundary;
        commits(&mut rig, on(2, 21), Vec::new(), cut);
        assert_eq!(unavailable(&mut rig), [0; 0]);
        commits(&mut rig, on(1, 22), all(), end);
        let mut rig = texts_fail(rig);
        assert_eq!(unavailable(&mut rig), [3, 4]);
    }
}

/// Of two ancestors of the same event ids, the outermost is meant, since NVDA makes their
/// objects from the focus outward (`api.py` 109 to 147) and the newest has the ids
/// (`NVDAObjects/IAccessible/__init__.py` 861).
#[test]
fn of_two_ancestors_of_the_same_ids_the_outermost_is_meant() {
    let mut rig = Rig::listening_with(&[APP]);
    let end = ReaderCrossingWalkEnd::Exhausted;
    let mut twice = containers();
    let (number, ids) = (30, client(3));
    twice.push(control(
        (number, ids),
        (Role::Pane, "#32770"),
        &[],
        Vec::new(),
    ));
    commits(&mut rig, button(1, 20), twice, end);
    let mut rig = texts_fail(rig);
    assert_eq!(told(&mut rig, EventKind::StateChange, ids), [READ]);
    let asked = rig.read.take().expect("a read was asked");
    assert!(asked.contains("number: 30 }"), "{asked}");
}

/// A change of a control the focus has left, and one queued before the focus
/// came to it, say nothing and ask nothing.
#[test]
fn a_change_of_a_control_not_yet_or_no_longer_focused_is_silent() {
    let mut rig = in_containers();
    told(&mut rig, EventKind::StateChange, client(2)).nothing();
    let end = ReaderCrossingWalkEnd::Before(1);
    commits(&mut rig, button(2, 21), Vec::new(), end);
    told(&mut rig, EventKind::StateChange, client(1)).nothing();
    assert_eq!(told(&mut rig, EventKind::StateChange, client(2)), [READ]);
}

/// Changes during a read wait for it, and are one read more.
#[test]
fn changes_during_a_read_are_one_read_more() {
    let on = [State::Focused, State::Checkable];
    let mut rig = focused(control(NODE, (Role::CheckBox, "Button"), &on, Vec::new()));
    assert_eq!(told(&mut rig, EventKind::StateChange, FOCUS), [READ]);
    for _ in 0..3 {
        rig.heard(win(EventKind::StateChange, FOCUS)).nothing();
    }
    let ticked = states(&[State::Focused, State::Checkable, State::Checked]);
    let did = now(&mut rig, NODE, PropertyId::States, ticked.clone());
    assert_eq!(did, ["say Checked"]);
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[WINDOW])]);
    assert_eq!(accepts(&mut rig, &[WINDOW]), [READ]);
    now(&mut rig, NODE, PropertyId::States, ticked).nothing();
    assert!(rig.idle());
    // The limiter keeps the newest of the three.
    assert_eq!(rig.decided().len(), 2);
}
