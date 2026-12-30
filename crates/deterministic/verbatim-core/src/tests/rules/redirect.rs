//! A focus that a rule gives to another control: what is read, said and compared then.

use super::super::dialogs::one_text;
use super::super::keys::press;
use super::super::{AppOutpost, OTHER, startup};
use super::around::{bare, children, failed, near, path, paused};
use super::controls::module_with;
use super::object::{of_focus, read_again_by, tried};
use super::turn::{heard_by, moves, moves_by, of_app, on_focus};
use super::*;
use crate::machinery::reducer::CHECK;
use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::batch::StepOutcome;
use verbatim_protocol::peer::walk::{RawPath, Relation, StepMove};
use verbatim_protocol::peer::walk_answers::{PauseWhy, ReaderCrossingWalkEnd, ReaderTreeEnd};
use verbatim_protocol::peer::{AppFailure, Failure, ServedBy};

const TO_ACTIVE: (&str, &str) = ("redirect-focus active-child", "role = \"list\"");
const REDIRECTED: &str = "by test active-childd: redirected";
const ASKED: [&str; 1] = ["ask 40 PathFrom PathFrom PathFrom PathFrom"];
const READ_TARGET: [&str; 1] = ["ask 40 Read Ancestors"];

/// The item 30 of the list 21, which names it as focused.
fn item_is_active() -> Vec<StepOutcome> {
    let item = near(30, 30, &[State::Focused]);
    vec![
        path(Some(item)),
        path(Some(bare(near(21, 0, &[])))),
        path(None),
        path(None),
    ]
}

/// The item's own read, below a list named "Rows".
fn item_read() -> [StepOutcome; 2] {
    item_read_in(served_by(APP))
}

const fn served_by(of: AppOutpost) -> ServedBy {
    ServedBy::Process(ProcessKey::Run(of.run()))
}

/// The same of an item in a window that `process` serves.
fn item_read_in(process: ServedBy) -> [StepOutcome; 2] {
    let role = |read, role| telling(read, PropertyId::Role, PropertyValue::Role(role));
    let item = msaa::object(30, msaa::client(30), true);
    let item = inputs::windowed(item, |window| {
        window.process = process;
        if let Some(key) = process.key() {
            window.program = ProgramOf::Owner(named(key));
        }
    });
    let item = called(role(item, Role::ListItem), "Red");
    let list = of_app(msaa::object(21, msaa::client(0), false));
    let list = called(role(list, Role::List), "Rows");
    let above = inputs::walk(vec![list], ReaderCrossingWalkEnd::Exhausted);
    [inputs::committed_read(item), above].map(StepOutcome::Done)
}

/// Whether each step last asked begins at the node `number`.
fn are_of(rig: &Rig, number: u64) -> bool {
    let id = format!("number: {number} }}");
    rig.steps_asked.iter().all(|step| step.contains(&id))
}

/// A list named "Bold" that says it has the focus, by these rules, up to the read of the
/// item that it goes to.
fn list_to_item(rules: &[(&str, &str)]) -> (Rig, Vec<String>) {
    let (mut rig, did) = moves(EventKind::MsaaFocus, Role::List, rules);
    assert_eq!(did, ASKED);
    let did = rig.answer(APP, inputs::answered(item_is_active())).all();
    (rig, did)
}

/// The target is read with its own ancestors, and said with them; of the control that
/// reported the focus, and of what is above that one, nothing is. It is not moved on by a
/// rule about it.
#[test]
fn the_control_that_gets_the_focus_is_said_in_place_of_the_one_that_reported_it() {
    let on = ("redirect-focus parent", "role = \"list-item\"");
    let (mut rig, did) = list_to_item(&[TO_ACTIVE, on]);
    assert_eq!(did, READ_TARGET);
    let did = rig
        .answer(APP, inputs::answered(item_read()))
        .all()
        .concat();
    assert!(did.contains("say Rows") && did.contains("say Red"), "{did}");
    assert!(!did.contains("Bold") && !did.contains("Format"), "{did}");
    let logged = rig.decided();
    let moved = logged.iter().filter(|line| line.contains("redirected"));
    assert_eq!(moved.collect::<Vec<_>>(), [REDIRECTED]);
}

/// A silence is judged on the control that the focus goes to, and not on the reporter.
#[test]
fn a_silence_is_of_the_control_that_gets_the_focus() {
    for (role, is_said) in [("list", true), ("list-item", false)] {
        let on = format!("role = \"{role}\"");
        let (mut rig, did) = list_to_item(&[TO_ACTIVE, ("silent", &on)]);
        assert_eq!(did, READ_TARGET);
        let did = rig
            .answer(APP, inputs::answered(item_read()))
            .all()
            .concat();
        assert_eq!(did.contains("say Red"), is_said, "{role}: {did}");
        assert!(did.contains("say Rows"), "{role}: {did}");
        let _ = rig.decided();
    }
}

/// An element that an MSAA object gave its focus to is silenced as any element with a
/// focus, by a rule of its own interface: NVDA's `gainFocus` names none.
#[test]
fn a_silence_of_an_element_that_gets_an_objects_focus_is_one_of_elements() {
    for (backend, is_said) in [("uia", false), ("msaa", true)] {
        let next = ("redirect-focus next", "role = \"list\"");
        let mut module = on_focus(EventKind::MsaaFocus, &[next]);
        let on = format!("backend = \"{backend}\"\n[event-rules.match]\nkind = \"focus\"");
        let silent = ruled("[\"app40\"]", &[("silent", &on)], Origin::BuiltIn);
        module.event_rules.extend(silent.event_rules);
        let (mut rig, did) = moves_by(EventKind::MsaaFocus, Role::List, module);
        assert_eq!(did, ["ask 40 PathFrom"]);
        let there = path(Some(inputs::as_found(inputs::control(30, 9))));
        let did = rig.answer(APP, inputs::answered([there])).all();
        assert_eq!(did, READ_TARGET);
        let role = PropertyValue::Role(Role::ListItem);
        let read = called(of_app(inputs::control(30, 9)), "Red");
        let read = inputs::committed_read(telling(read, PropertyId::Role, role));
        let walk = inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
        let read = [read, walk].map(StepOutcome::Done);
        let did = rig.answer(APP, inputs::answered(read)).all().concat();
        assert_eq!(did.contains("say Red"), is_said, "{backend}: {did}");
        let _ = rig.decided();
    }
}

/// What is said where the list gives its focus to its item by the event rules
/// `on_event`, and `on_control` correct the controls.
fn corrected_after(on_event: &[(&str, &str)], on_control: &[(&str, &str)]) -> String {
    let mut module = on_focus(EventKind::MsaaFocus, on_event);
    let corrects = module_with("msaa", on_control, "").expect("rules that load");
    module.control_rules = corrects.control_rules;
    let (mut rig, did) = moves_by(EventKind::MsaaFocus, Role::List, module);
    assert_eq!(did, ASKED);
    let did = rig.answer(APP, inputs::answered(item_is_active())).all();
    assert_eq!(did, READ_TARGET);
    let did = rig.answer(APP, inputs::answered(item_read())).all();
    assert_eq!(rig.decided().first().map(String::as_str), Some(REDIRECTED));
    let said = did.iter().filter(|line| line.starts_with("say "));
    said.map(String::as_str).collect::<Vec<_>>().join("; ")
}

const RED_IS_BLUE: (&str, &str) = ("name = \"Red\"", "set.name = \"Blue\"");

/// The control that gets the focus, and what is entered above it, are said as the rules
/// on controls correct them.
#[test]
fn the_control_that_gets_the_focus_is_said_as_corrected() {
    let rows = ("name = \"Rows\"", "set.name = \"Lines\"");
    let said = corrected_after(&[TO_ACTIVE], &[RED_IS_BLUE, rows]);
    assert!(
        said.contains("say Lines") && said.contains("say Blue"),
        "{said}"
    );
    assert!(!said.contains("Rows") && !said.contains("Red"), "{said}");
}

/// A rule on a control and one on its event see what the application said of the control
/// that gets the focus, not what another rule makes of it.
#[test]
fn a_rule_sees_the_raw_facts_of_the_control_that_gets_the_focus() {
    let of_blue = ("name = \"Blue\"", "set.name = \"Green\"");
    for (silent, is_said) in [("name = \"Red\"", false), ("name = \"Blue\"", true)] {
        let on_event = [TO_ACTIVE, ("silent", silent)];
        let said = corrected_after(&on_event, &[RED_IS_BLUE, of_blue]);
        assert!(
            said.contains("say Rows") && !said.contains("Green"),
            "{said}"
        );
        assert_eq!(said.contains("say Blue"), is_said, "{silent}: {said}");
    }
}

/// A window that comes to the front, or a menu that opens, gives its focus away as a focus
/// does: the item is said, below what is above it. Of a window's own steps none follows the
/// item: the window in front is asked for again, the speech is stopped, and the title is
/// said first, as that of the outermost control that the focus enters.
#[test]
fn a_window_or_a_menu_gives_its_focus_away() {
    let above = |number, role, named| {
        let read = msaa::ancestor(number, 9, false);
        let role = telling(read, PropertyId::Role, PropertyValue::Role(role));
        called(role, named)
    };
    let outer = || {
        let title = inputs::addressed(above(22, Role::Pane, "Fruit - Shop"), msaa::client(0));
        telling(title, PropertyId::SystemMenu, PropertyValue::Flag(true))
    };
    for (kind, role, on) in [
        (EventKind::Foreground, Role::List, TO_ACTIVE.1),
        (EventKind::MenuStart, Role::Menu, "role = \"menu\""),
        (EventKind::PopupStart, Role::Menu, "role = \"menu\""),
    ] {
        let (mut rig, did) = moves(kind, role, &[(TO_ACTIVE.0, on)]);
        assert_eq!(did, ASKED, "{kind:?}");
        let did = rig.answer(APP, inputs::answered(item_is_active())).all();
        assert_eq!(did, READ_TARGET, "{kind:?}");
        let [item, _] = item_read();
        let around = vec![above(21, Role::List, "Rows"), outer()];
        let around = inputs::walk(around, ReaderCrossingWalkEnd::Exhausted);
        let read = [item, StepOutcome::Done(around)];
        let did = rig.answer(APP, inputs::answered(read)).all();
        let said = [
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say Fruit - Shop",
            "say Rows List",
            "say Red",
        ];
        assert_eq!(did, said, "{kind:?}");
        let logged = rig.decided();
        let moved = logged.iter().filter(|line| line.contains("redirected"));
        assert_eq!(moved.collect::<Vec<_>>(), [REDIRECTED], "{kind:?}");
    }
}

/// What gets the focus of a window or a menu has it by that event, by which a silence is
/// judged, also where it is an element that an MSAA object gave its focus to.
#[test]
fn a_silence_of_the_control_that_gets_a_windows_focus_names_the_windows_event() {
    let element = || {
        let role = PropertyValue::Role(Role::ListItem);
        let read = of_app(inputs::control(30, 9));
        called(telling(read, PropertyId::Role, role), "Red")
    };
    let walk = || inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
    for is_element in [false, true] {
        for (kind, role) in [
            (EventKind::Foreground, Role::List),
            (EventKind::MenuStart, Role::Menu),
        ] {
            let next = ("redirect-focus next", "role = [\"list\", \"menu\"]");
            let silent = ("silent", "role = \"list-item\"");
            let (mut rig, did) = moves(kind, role, &[next, silent]);
            assert_eq!(did, ["ask 40 PathFrom"], "{kind:?}");
            let (there, read) = if is_element {
                let there = inputs::as_found(inputs::control(30, 9));
                let read = [inputs::committed_read(element()), walk()];
                (there, read.map(StepOutcome::Done))
            } else {
                (bare(near(30, 30, &[])), item_read())
            };
            let did = rig.answer(APP, inputs::answered([path(Some(there))])).all();
            assert_eq!(did, READ_TARGET, "{kind:?}");
            let did = rig.answer(APP, inputs::answered(read)).all().concat();
            assert!(!did.contains("say Red"), "{kind:?} {is_element}: {did}");
            let logged = rig.decided().concat();
            assert!(
                logged.contains("by test silentd: left out of announcement"),
                "{kind:?} {is_element}: {logged}"
            );
        }
    }
}

/// The element that gets a window's or a menu's focus is corrected by the rules on what is
/// read through UI Automation, as it is itself, though the event is one of MSAA's.
#[test]
fn an_element_that_gets_a_windows_focus_is_corrected_as_an_element() {
    let element = || {
        let read = called(of_app(inputs::control(30, 9)), "Red");
        let role = PropertyValue::Role(Role::ListItem);
        telling(read, PropertyId::Role, role)
    };
    let rule = |backend, name| {
        let does = format!("set.name = \"{name}\"");
        let module = module_with(backend, &[("name = \"Red\"", &*does)], "");
        module.expect("rules that load").control_rules
    };
    for (kind, role) in [
        (EventKind::Foreground, Role::List),
        (EventKind::MenuStart, Role::Menu),
    ] {
        let next = ("redirect-focus next", "role = [\"list\", \"menu\"]");
        let mut module = on_focus(kind, &[next]);
        module.control_rules = [rule("uia", "Element"), rule("msaa", "Object")].concat();
        let (mut rig, did) = moves_by(kind, role, module);
        assert_eq!(did, ["ask 40 PathFrom"], "{kind:?}");
        let there = path(Some(inputs::as_found(inputs::control(30, 9))));
        let did = rig.answer(APP, inputs::answered([there])).all();
        assert_eq!(did, READ_TARGET, "{kind:?}");
        let walk = inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
        let read = [inputs::committed_read(element()), walk].map(StepOutcome::Done);
        let did = rig.answer(APP, inputs::answered(read)).all().concat();
        assert!(did.contains("say Element"), "{kind:?}: {did}");
        let _ = rig.decided();
    }
}

/// Whether the element that gets a window's or a menu's focus is what fills a window is
/// asked of it, by whether it has a window of its own.
#[test]
fn an_element_that_gets_a_windows_focus_is_asked_whether_it_fills_a_window() {
    for (kind, role) in [
        (EventKind::Foreground, Role::List),
        (EventKind::MenuStart, Role::Menu),
    ] {
        for own_window in [None, Some(PropertyValue::Window(WindowHandle::of::<9>()))] {
            let next = ("redirect-focus next", "role = [\"list\", \"menu\"]");
            let content = "role = \"list-item\"\nis-window-content = true";
            let (mut rig, _) = moves(kind, role, &[next, ("silent", content)]);
            let there = path(Some(inputs::as_found(inputs::control(30, 9))));
            let did = rig.answer(APP, inputs::answered([there])).all();
            assert_eq!(did, READ_TARGET, "{kind:?}");
            let item = PropertyValue::Role(Role::ListItem);
            let item = telling(of_app(inputs::control(30, 9)), PropertyId::Role, item);
            let read = inputs::committed_read(called(item, "Red"));
            let above = inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
            let read = [read, above].map(StepOutcome::Done);
            let did = rig.answer(APP, inputs::answered(read)).all();
            assert_eq!(did, ["ask 40 Read"], "{kind:?}");
            assert!(are_of(&rig, 30), "{:?}", rig.steps_asked);
            let told = PropertyRead {
                id: PropertyId::NativeWindow,
                value: Ok(own_window.clone()),
            };
            let told = fixtures::node_read(30, 9, PropertyReads(vec![told]));
            let told = StepOutcome::Done(Done::Read(told));
            let did = rig.answer(APP, inputs::answered([told])).all().concat();
            let is_said = did.contains("say Red");
            assert_eq!(is_said, own_window.is_none(), "{kind:?}: {did}");
            let logged = rig.decided().concat();
            assert_eq!(logged.contains("by test silentd"), !is_said, "{logged}");
        }
    }
}

/// Whether the focus is in an open menu, as a new listener has it read again, is told of
/// the control that got the focus, and not of the one that reported it: one in a menu is
/// asked whether it is selected still, and for any other the control with the focus is.
#[test]
fn an_open_menu_is_told_of_the_control_that_got_the_focus() {
    let next = ("redirect-focus next", "role = [\"list\", \"menu\"]");
    for (kind, reporter, target, asks) in [
        (
            EventKind::MsaaFocus,
            Role::List,
            Role::MenuItem,
            "ask 40 Read",
        ),
        (
            EventKind::MenuStart,
            Role::Menu,
            Role::ListItem,
            startup::READS,
        ),
    ] {
        let (mut rig, _) = moves(kind, reporter, &[next]);
        let there = path(Some(bare(near(30, 30, &[]))));
        let did = rig.answer(APP, inputs::answered([there])).all();
        assert_eq!(did, READ_TARGET, "{reporter:?}");
        let item = msaa::object(30, msaa::client(30), true);
        let item = telling(of_app(item), PropertyId::Role, PropertyValue::Role(target));
        let read = inputs::committed_read(called(item, "Red"));
        let above = inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
        let read = [read, above].map(StepOutcome::Done);
        let did = rig.answer(APP, inputs::answered(read)).all().concat();
        assert!(did.contains("say Red"), "{did}");
        rig.step(Input::PipeEnded(rig.generation(Peer::Listener)))
            .all();
        rig.pass(std::time::Duration::ZERO).all();
        rig.listening_asking([asks]);
        assert!(
            rig.decided()
                .contains(&"by test nextd: redirected".to_owned())
        );
    }
}

/// The focus stays where there is no such control, where whether there is one could not be
/// read, where it answers no more, and where it is in another program or in one not known.
/// The log says why a control that the rule found did not get it.
#[test]
fn a_focus_with_no_control_to_go_to_stays() {
    let next = ("redirect-focus next", "role = \"list\"");
    let gone = || vec![failed(), failed()];
    let found = || path(Some(bare(near(30, 30, &[]))));
    let mut late = item_read();
    late[1] = StepOutcome::Failed(Failure::PastDue);
    for (there, read, why) in [
        (path(None), None, None),
        (failed(), None, None),
        (
            found(),
            Some(gone()),
            Some("control not read: GaveUp(Step(Failed(Call(TimedOut))))"),
        ),
        (found(), Some(late.into()), Some("time used up")),
        (
            found(),
            Some(item_read_in(served_by(OTHER)).into()),
            Some("in another program"),
        ),
        (
            found(),
            Some(item_read_in(ServedBy::Unreadable).into()),
            Some("program not read"),
        ),
    ] {
        let case = format!("{there:?} {read:?}");
        let (mut rig, did) = moves(EventKind::MsaaFocus, Role::List, &[next]);
        assert_eq!(did, ["ask 40 PathFrom"], "{case}");
        let mut did = rig.answer(APP, inputs::answered([there])).all();
        if let Some(read) = read {
            assert_eq!(did, READ_TARGET, "{case}");
            did = rig.answer(APP, inputs::answered(read)).all();
        }
        assert!(did.concat().contains("say Bold"), "{did:?} {case}");
        let logged = rig.decided();
        let logged = logged.iter().filter(|line| line.contains("redirected"));
        let why = why.map(|why| format!("by test nextd: not redirected, {why}"));
        assert_eq!(logged.collect::<Vec<_>>(), Vec::from_iter(&why), "{case}");
    }
}

/// Where another focus is committed while the control that gets it is read, the focus is
/// read and given away again, and the log has only the time that it was committed.
#[test]
fn a_focus_given_away_twice_for_a_stale_commit_is_logged_once() {
    let (mut rig, did) = list_to_item(&[TO_ACTIVE]);
    assert_eq!(did, READ_TARGET);
    rig.reducer
        .change_ahead(|core| core.commit_focus_fixture(None, fixtures::window(1)));
    let did = rig.answer(APP, inputs::answered(item_read())).all();
    assert_eq!(did.first().map(String::as_str), Some(READ_TARGET[0]));
    assert_eq!(rig.decided(), ["not focused Walk"]);
    let list = msaa::object(21, msaa::client(0), true);
    let list = telling(
        of_app(list),
        PropertyId::Role,
        PropertyValue::Role(Role::List),
    );
    let above = inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
    let did = msaa::answers(&mut rig, vec![inputs::committed_read(list), above]).all();
    assert_eq!(did, ASKED);
    let did = rig.answer(APP, inputs::answered(item_is_active())).all();
    assert_eq!(did, READ_TARGET);
    let did = rig.answer(APP, inputs::answered(item_read())).all();
    assert!(did.concat().contains("say Red"), "{did:?}");
    assert_eq!(rig.decided(), [REDIRECTED]);
}

/// A rule that the control rules out asks nothing.
#[test]
fn a_focus_that_no_rule_gives_away_costs_no_more() {
    let (_, plain) = moves(EventKind::MsaaFocus, Role::Button, &[]);
    let (_, ruled) = moves(EventKind::MsaaFocus, Role::Button, &[TO_ACTIVE]);
    assert_eq!(ruled, plain);
}

/// Of several rules that match, the last gives the focus, though an earlier one is
/// answered already.
#[test]
fn the_last_rule_that_matches_gives_the_focus() {
    let next = ("redirect-focus next", "role = \"list\"");
    let (mut rig, did) = moves(EventKind::MsaaFocus, Role::List, &[next, TO_ACTIVE]);
    assert_eq!(did, ASKED);
    let did = rig.answer(APP, inputs::answered(item_is_active())).all();
    assert_eq!(did, READ_TARGET);
}

/// An element is asked for the selected child alone, since UI Automation names no focused
/// one; it goes there with the node that the answer gave.
#[test]
fn an_element_is_asked_for_its_selected_child() {
    let list = PropertyValue::Role(Role::List);
    let list = telling(inputs::control(1, 1), PropertyId::Role, list);
    let mut rig = heard_by(&[TO_ACTIVE], list, Vec::new());
    let did = inputs::finds(&mut rig, 1, 1).all();
    assert_eq!(did, ["ask 40 PathFrom PathFrom"]);
    let item = path(Some(near(30, 30, &[State::Selected])));
    let list = path(Some(inputs::as_found(inputs::control(1, 1))));
    let did = rig.answer(APP, inputs::answered([item, list])).all();
    assert_eq!(did, READ_TARGET, "{:?}", rig.decided());
    let did = rig
        .answer(APP, inputs::answered(item_read()))
        .all()
        .concat();
    assert!(did.contains("say Red"), "{did}");
    assert_eq!(rig.decided(), [REDIRECTED]);
}

/// Two programs that could not be read may be two, so the focus stays with the element that
/// reported it.
#[test]
fn a_focus_stays_where_neither_program_is_known() {
    let list = PropertyValue::Role(Role::List);
    let list = telling(inputs::control(1, 1), PropertyId::Role, list);
    let list = inputs::windowed(list, |window| window.process = ServedBy::Unreadable);
    let mut rig = heard_by(&[TO_ACTIVE], list, Vec::new());
    let did = inputs::finds(&mut rig, 1, 1).all();
    assert_eq!(did, ["ask 40 PathFrom PathFrom"]);
    let item = path(Some(near(30, 30, &[State::Selected])));
    let list = path(Some(inputs::as_found(inputs::control(1, 1))));
    let did = rig.answer(APP, inputs::answered([item, list])).all();
    assert_eq!(did, READ_TARGET, "{:?}", rig.decided());
    let read = inputs::answered(item_read_in(ServedBy::Unreadable));
    let did = rig.answer(APP, read).all().concat();
    assert!(did.contains("say c1"), "{did}");
    let stayed = "by test active-childd: not redirected, program not read";
    assert_eq!(rig.decided(), [stayed]);
}

/// The focus read again after a new listener is compared by the control that a rule gives
/// it to: that one has the focus already, so nothing is said again.
#[test]
fn a_focus_read_again_that_a_rule_gave_away_is_not_said_again() {
    let next = ("redirect-focus next", "role = \"editable-text\"");
    let edit = |read| {
        telling(
            read,
            PropertyId::Role,
            PropertyValue::Role(Role::EditableText),
        )
    };
    for (child, stands) in [(COMMITTED, true), (30, false)] {
        let (mut rig, did) = read_again_by(of_focus(&[next]), edit);
        assert_eq!(did, ["ask 40 PathFrom"]);
        let there = path(Some(bare(near(20, child, &[]))));
        let did = rig.answer(APP, inputs::answered([there])).all();
        assert_eq!(did.is_empty(), stands, "{child}: {did:?}");
        let logged: &[&str] = if stands { &["repeat"] } else { &[] };
        assert_eq!(rig.decided(), logged, "{child}");
    }
}

/// The focus that a rule gave to an item is attached again at the item when the program's
/// new outpost answers that the list has the focus, and nothing is said. Where the item in
/// it is another by now, or none, it stays detached.
#[test]
fn a_focus_that_a_rule_gave_away_is_attached_again_at_the_control_that_got_it() {
    let there = |child| {
        let mut all = item_is_active();
        if child != 30 {
            all.splice(0..1, [path(Some(near(30, child, &[State::Focused])))]);
        }
        all
    };
    for (child, attached) in [(30, true), (31, false)] {
        let (mut rig, did) = list_to_item(&[TO_ACTIVE]);
        assert_eq!(did, READ_TARGET);
        rig.answer(APP, inputs::answered(item_read())).all();
        rig.step(Input::PipeEnded(rig.generation(APP))).all();
        rig.pass(std::time::Duration::ZERO).all();
        assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
        let _ = (rig.decided(), rig.ended());
        let list = msaa::candidate(21, msaa::client(0), true);
        let list = telling(
            of_app(list),
            PropertyId::Role,
            PropertyValue::Role(Role::List),
        );
        let did = msaa::answers(&mut rig, vec![Done::Read(list)]);
        assert_eq!(did, ASKED, "{child}");
        rig.answer(APP, inputs::answered(there(child))).nothing();
        assert_eq!(
            rig.read(|core| core.focus().detached()),
            !attached,
            "{child}"
        );
        assert_eq!(rig.decided(), [""; 0], "{child}");
    }
}

/// The client's child that is the committed focus there.
const COMMITTED: i32 = 0;

/// The committed focus read again stands though a rule would give it away: it was not given
/// away as it came, for want of a control that could get it. Nothing is asked.
#[test]
fn a_committed_focus_read_again_that_no_rule_gave_away_stands() {
    let next = ("redirect-focus next", "role = \"editable-text\"");
    let itself = |_| {
        let edit = PropertyValue::Role(Role::EditableText);
        let read = msaa::candidate(21, msaa::client(COMMITTED), true);
        telling(of_app(read), PropertyId::Role, edit)
    };
    let (mut rig, did) = read_again_by(of_focus(&[next]), itself);
    assert_eq!(did, [""; 0]);
    assert_eq!(rig.decided(), ["repeat"]);
}

/// A refusal is judged on the control that reported the focus, and never on the one that
/// it goes to: nothing is refused for what that one is.
#[test]
fn a_refusal_is_of_the_control_that_reported_the_focus() {
    let refuse = ("refuse", "role = \"list-item\"");
    let (mut rig, did) = list_to_item(&[TO_ACTIVE, refuse]);
    assert_eq!(did, READ_TARGET);
    let did = rig
        .answer(APP, inputs::answered(item_read()))
        .all()
        .concat();
    assert!(did.contains("say Red"), "{did}");
    assert_eq!(rig.decided(), [REDIRECTED]);

    let edit = |read| {
        let edit = PropertyValue::Role(Role::EditableText);
        telling(read, PropertyId::Role, edit)
    };
    let next = ("redirect-focus next", "role = \"editable-text\"");
    let refuse = ("refuse", "role = \"editable-text\"");
    let (mut rig, did) = read_again_by(of_focus(&[next, refuse]), edit);
    assert_eq!(did, ["ask 40 PathFrom"]);
    let there = path(Some(bare(near(20, 30, &[]))));
    rig.answer(APP, inputs::answered([there])).nothing();
    let refused = "by test refused: refused by its object";
    assert_eq!(rig.decided(), [refused]);
}

/// The focus stays where the window of the control that would get it hangs, and is said
/// in full. If the user has left the program meanwhile, nothing is.
#[test]
fn a_focus_whose_new_control_hangs_stays_unless_the_user_left() {
    let (mut rig, did) = list_to_item(&[TO_ACTIVE]);
    assert_eq!(did, READ_TARGET);
    let did = rig.answer(APP, Outcome::NotResponding).all().concat();
    assert!(did.contains("say Bold"), "{did}");
    let why = "control not read: GaveUp(Unanswered(NotResponding))";
    let stayed = format!("by test active-childd: not redirected, {why}");
    assert!(rig.decided().contains(&stayed));

    let (mut rig, did) = list_to_item(&[TO_ACTIVE]);
    assert_eq!(did, READ_TARGET);
    rig.goes_to(&[3]);
    let did = rig.pass(CHECK * 2).all().concat();
    assert!(!did.contains("say "), "{did}");
    let logged = rig.decided().concat();
    assert!(
        logged.contains("Left") && !logged.contains("redirected"),
        "{logged}"
    );
}

/// A newer focus told while the control is read waits, as behind any focus: the control
/// is committed, and the newer one after it.
#[test]
fn a_newer_focus_waits_for_the_control_that_gets_the_focus() {
    let (mut rig, did) = list_to_item(&[TO_ACTIVE]);
    assert_eq!(did, READ_TARGET);
    inputs::focuses(&mut rig, 7, 1).nothing();
    let did = rig.answer(APP, inputs::answered(item_read())).all();
    assert!(did.contains(&"say Red".to_owned()), "{did:?}");
    let newer = "ask Listener Read Ancestors";
    assert_eq!(did.last().map(String::as_str), Some(newer), "{did:?}");
    assert_eq!(rig.decided(), [REDIRECTED]);
}

/// Each path leads to its own control: the ancestor is the one that the match found, and
/// not the nearest.
#[test]
fn a_focus_goes_to_an_ancestor_or_a_first_child() {
    let ancestor = (
        "redirect-focus ancestor",
        "role = \"menu-item\"\nancestor.role = \"menu\"",
    );
    let (mut rig, did) = moves(EventKind::MsaaFocus, Role::MenuItem, &[ancestor]);
    assert_eq!(did, ["ask 40 Ancestors"]);
    let above = |number, role| {
        let mut read = bare(near(number, 30, &[]));
        let role = inputs::has(PropertyId::Role, PropertyValue::Role(role));
        read.values.0.push(role);
        read
    };
    let above = vec![above(29, Role::Pane), above(28, Role::Menu)];
    let above = inputs::walk(above, ReaderCrossingWalkEnd::Exhausted);
    let did = rig
        .answer(APP, inputs::answered([StepOutcome::Done(above)]))
        .all();
    assert_eq!(did, READ_TARGET);
    assert!(are_of(&rig, 28), "{:?}", rig.steps_asked);

    let first = ("redirect-focus first-child", "role = \"list\"");
    let (mut rig, did) = moves(EventKind::MsaaFocus, Role::List, &[first]);
    assert_eq!(did, ["ask 40 PathFrom"]);
    let path_of = RawPath::of([Relation::Move(StepMove::FirstChild)]);
    assert_eq!(rig.read, Some(format!("{path_of:?}")));
    let there = path(Some(bare(near(30, 30, &[]))));
    let did = rig.answer(APP, inputs::answered([there])).all();
    assert_eq!(did, READ_TARGET);
    assert!(are_of(&rig, 30), "{:?}", rig.steps_asked);
}

/// The text of a dialog that the focus goes to is read from it and said, and none of the
/// dialog that reported the focus.
#[test]
fn the_text_of_the_dialog_that_gets_the_focus_is_said() {
    let next = ("redirect-focus next", "role = \"dialog\"");
    let (mut rig, did) = moves(EventKind::MsaaFocus, Role::Dialog, &[next]);
    assert_eq!(did, ["ask 40 PathFrom"]);
    let there = path(Some(bare(near(30, 30, &[]))));
    let did = rig.answer(APP, inputs::answered([there])).all();
    assert_eq!(did, READ_TARGET);
    let [item, above] = item_read();
    let StepOutcome::Done(Done::Read(item)) = item else {
        panic!("a read");
    };
    let dialog = telling(item, PropertyId::Role, PropertyValue::Role(Role::Dialog));
    let read = [StepOutcome::Done(Done::Read(dialog)), above];
    let did = rig.answer(APP, inputs::answered(read)).all();
    assert_eq!(did.last().map(String::as_str), Some("ask 40 Subtree"));
    assert!(are_of(&rig, 30), "{:?}", rig.steps_asked);
    let did = one_text(&mut rig, "Saving").all();
    assert_eq!(did, ["say Red Dialog Saving"]);
    assert_eq!(rig.decided(), ["by test nextd: redirected"]);
}

/// An element that names no selected child gives the focus to the first of its children
/// that says it is focused or selected.
#[test]
fn an_elements_active_child_is_found_among_its_children() {
    let list = PropertyValue::Role(Role::List);
    let list = telling(inputs::control(1, 1), PropertyId::Role, list);
    let mut rig = heard_by(&[TO_ACTIVE], list, Vec::new());
    let did = inputs::finds(&mut rig, 1, 1).all();
    assert_eq!(did, ["ask 40 PathFrom PathFrom"]);
    let did = rig
        .answer(APP, inputs::answered([path(None), path(None)]))
        .all();
    assert_eq!(did, ["ask 40 Subtree"]);
    let rows = vec![near(29, 29, &[]), near(30, 30, &[State::Focused])];
    let rows = children(rows, paused(PauseWhy::Matched));
    let did = rig.answer(APP, inputs::answered([rows])).all();
    assert_eq!(did, READ_TARGET);
    assert!(are_of(&rig, 30), "{:?}", rig.steps_asked);
}

/// What the focus's own read told of an element is asked for no second time, by a rule
/// that gives the focus away or by one that keeps it silent, and what it could not read
/// neither.
#[test]
fn what_the_read_of_an_element_told_is_asked_no_second_time() {
    let class = |answer| {
        let mut read = inputs::control(1, 1);
        let held = read.values.0.iter_mut();
        let mut held = held.filter(|each| each.id == PropertyId::ClassName);
        held.next().expect("it is read").value = answer;
        read
    };
    let asks = |rules: &[(&str, &str)], answer| {
        let mut rig = heard_by(rules, class(answer), Vec::new());
        inputs::finds(&mut rig, 1, 1).all()
    };
    let named = || Ok(Some(PropertyValue::Text("Key".to_owned())));
    let failed = || Err(AppFailure::Unreadable);
    let on = [
        "uia-class-name = \"Other\"",
        "automation-id = \"other\"",
        "framework = \"other\"",
        "control-type = \"MenuItem\"",
        "supports = \"text\"",
    ];
    for on in on {
        let on = &format!("role = \"unknown\"\n{on}");
        for does in ["redirect-focus next", "silent"] {
            for answer in [named, failed as fn() -> _] {
                assert_eq!(
                    asks(&[(does, on)], answer()),
                    asks(&[], answer()),
                    "{does} {on}"
                );
            }
        }
    }
}

/// If the user leaves the program while a rule's own question is out, the focus it is
/// about is neither committed nor said, ahead of the one that the user went to.
#[test]
fn a_focus_left_while_a_rule_asks_is_not_said() {
    for rule in [TO_ACTIVE, ("silent", "role = \"list\"\nchild-count = 2")] {
        let (mut rig, did) = moves(EventKind::MsaaFocus, Role::List, &[rule]);
        assert!(
            did.last().is_some_and(|last| last.starts_with("ask 40 ")),
            "{did:?}"
        );
        rig.goes_to(&[3]);
        let did = rig.pass(CHECK * 2).all().concat();
        assert!(!did.contains("say "), "{rule:?}: {did}");
        let logged = rig.decided().concat();
        assert!(logged.contains("rules unjudged Left"), "{rule:?}: {logged}");
    }
}

/// What Core logs once the user left the program while a rule's own question is out, after
/// the end of its request, with which nothing is said, committed or asked.
fn left(rig: &mut Rig) -> Vec<String> {
    rig.goes_to(&[3]);
    let did = rig.pass(CHECK * 2).all();
    assert_eq!(did, ["cancel 40 Withdrawn"]);
    rig.decided().split_off(1)
}

/// If the user leaves while the drain tries a focus, it is not queued, with a refusal that could not
/// be judged as with one that would let it in.
#[test]
fn a_focus_left_as_the_drain_tries_it_is_not_queued() {
    for rule in [
        ("refuse", "role = \"document\"\nfocus-inside = true"),
        ("trust-focus", "role = \"document\"\nchild-count = 2"),
    ] {
        let (mut rig, asked) = tried(&[rule], Role::Document, false);
        assert_eq!(asked.len(), 1, "{rule:?} {asked:?}");
        let refused = "refused Unread(Unanswered(Left))";
        assert_eq!(left(&mut rig), ["rules unjudged Left", refused], "{rule:?}");
    }
}

/// If the user leaves while the focus is read again for a new listener: the committed one stands, and
/// the one read is not queued.
#[test]
fn a_focus_left_as_it_is_read_again_is_not_queued() {
    let refuse = ("refuse", "states = \"focused\"\nfocus-inside = true");
    let next = ("redirect-focus next", "role = \"editable-text\"");
    for rule in [refuse, next] {
        let edit = PropertyValue::Role(Role::EditableText);
        let (mut rig, asked) = read_again_by(of_focus(&[rule]), |read| {
            telling(read, PropertyId::Role, edit)
        });
        assert_eq!(asked.len(), 1, "{rule:?} {asked:?}");
        let none = "no object Unread(Unanswered(Left))";
        assert_eq!(left(&mut rig), ["rules unjudged Left", none], "{rule:?}");
    }
}

/// What Core does as the list 22 tells of its focus after its item did, by these rules, and
/// gives it to an item named `named`, or, after a key, what it has done once that is said;
/// with nothing between them, it asks last whether that is the item with the focus.
fn list_after_its_item(rules: &[(&str, &str)], named: &str, key: bool) -> (Rig, Vec<String>) {
    let (mut rig, _) = moves(EventKind::MsaaFocus, Role::ListItem, rules);
    rig.decided();
    if key {
        press(&mut rig, 1, inputs::says("key")).all();
    }
    let ids = msaa::client(4);
    let role = |read, role| telling(read, PropertyId::Role, PropertyValue::Role(role));
    assert_eq!(msaa::msaa_focus(&mut rig, ids, "Edit"), ["ask 40 Read"]);
    let list = role(of_app(msaa::candidate(22, ids, true)), Role::List);
    let did = msaa::answers(&mut rig, vec![Done::Read(list)]).all();
    assert_eq!(did, [msaa::MSAA_READ]);
    let none = || inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
    let list = role(of_app(msaa::object(22, ids, true)), Role::List);
    let did = msaa::answers(&mut rig, vec![inputs::committed_read(list), none()]).all();
    assert_eq!(did, ASKED);
    let mut there = item_is_active();
    there[1] = path(Some(bare(near(22, 4, &[]))));
    let did = rig.answer(APP, inputs::answered(there)).all();
    assert_eq!(did, READ_TARGET);
    let item = msaa::object(30, msaa::client(30), true);
    let item = called(role(of_app(item), Role::ListItem), named);
    let did = msaa::answers(&mut rig, vec![inputs::committed_read(item), none()]).all();
    (rig, did)
}

const IS_IT: [&str; 1] = ["ask 40 Ancestors"];

/// Whether the item is the one with the focus, answered so.
fn is_the_focus(rig: &mut Rig, is_it: bool) -> Vec<String> {
    let met = if is_it {
        ReaderCrossingWalkEnd::Before(0)
    } else {
        ReaderCrossingWalkEnd::Exhausted
    };
    msaa::answers(rig, vec![inputs::walk(Vec::new(), met)]).all()
}

/// A list that tells of its focus after its item did, with nothing between, as Qt's does,
/// hands it on to the item that has it: said once. Another control, one that reads
/// otherwise, and the item after a key are said.
#[test]
fn a_list_that_gives_the_focus_to_the_item_that_has_it_says_nothing() {
    for (is_it, named, key, says) in [
        (true, "Bold", false, false),
        (false, "Bold", false, true),
        (true, "Thin", false, true),
        (true, "Bold", true, true),
    ] {
        let case = format!("{is_it} {named} {key}");
        let (mut rig, mut did) = list_after_its_item(&[TO_ACTIVE], named, key);
        if !key {
            assert_eq!(did, IS_IT, "{case}");
            // The item itself is compared, and nothing above it, with the committed focus.
            assert!(are_of(&rig, 30), "{:?}", rig.steps_asked);
            let step = &rig.steps_asked[0];
            for part in [
                "include_start: true",
                "number: 21 }",
                "most: Some(Steps(1))",
            ] {
                assert!(step.contains(part), "{part}: {step}");
            }
            did = is_the_focus(&mut rig, is_it);
        }
        assert_eq!(did.concat().contains("say "), says, "{case}: {did:?}");
        let logged: &[&str] = if says {
            &[REDIRECTED]
        } else {
            &[REDIRECTED, "repeat"]
        };
        assert_eq!(rig.decided(), logged, "{case}");
    }
}

/// A rule that lets a focus repeat, on the list that hands it on or on the item that has
/// it, has the item said again. It is asked of a focus that would go unsaid alone, and what
/// it does is logged only there.
#[test]
fn a_focus_handed_on_to_the_item_that_has_it_repeats_by_a_rule() {
    const LETS: &str = "by test allow-repeatd: allowed to repeat";
    let counts = "role = \"list-item\"\nchild-count = 0";
    for (on, named, asks, logged) in [
        ("role = \"list\"", "Bold", false, &[LETS, REDIRECTED][..]),
        ("role = \"list-item\"", "Bold", false, &[LETS, REDIRECTED]),
        (counts, "Bold", true, &[LETS, REDIRECTED]),
        (counts, "Thin", false, &[REDIRECTED]),
        ("role = \"button\"", "Bold", false, &[REDIRECTED, "repeat"]),
    ] {
        let case = format!("{on} {named}");
        let rules = [TO_ACTIVE, ("allow-repeat", on)];
        let (mut rig, did) = list_after_its_item(&rules, named, false);
        assert_eq!(did, IS_IT, "{case}");
        let mut did = is_the_focus(&mut rig, true);
        if asks {
            assert_eq!(did, ["ask 40 Subtree"], "{case}");
            let none = children(Vec::new(), ReaderTreeEnd::Done);
            did = rig.answer(APP, inputs::answered([none])).all();
        }
        let is_said = did.concat().contains(&format!("say {named}"));
        assert_eq!(is_said, !logged.contains(&"repeat"), "{case}: {did:?}");
        assert_eq!(rig.decided(), logged, "{case}");
    }
}
