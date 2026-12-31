//! What a rule that makes a control a dialog, or no dialog, does to the texts that are read.

use verbatim_model::objects::{MsaaIds, objid};
use verbatim_model::{Role, State};
use verbatim_protocol::peer::batch::{Done, Missing, StepOutcome};
use verbatim_protocol::peer::walk_answers::{
    PauseWhy, ReaderCrossingWalkEnd, ReaderPathAnswer, ReaderTreeEnd, SubtreeAnswer, TreeNode,
};
use verbatim_protocol::peer::{AppFailure, PropertyReads};

use super::super::msaa;
use super::super::rig::rigs_module;
use super::super::rules::controls::{begins, content, focused, focused_as, module_with, said};
use super::super::rules::turn::of_app;
use super::super::rules::{begin_module, telling};
use super::{
    APP, PropertyId, PropertyValue, Rig, TIMED_OUT, answered, child, done, from_window, has,
    identified, inputs, names, only_named, part, paused,
};
use verbatim_rule_types::Module;

const WHOLE: ReaderCrossingWalkEnd = ReaderCrossingWalkEnd::Exhausted;

/// A window's frame that a rule calls a dialog, as `delphi-options-window` does, is judged
/// by the role that the application gave it: it is not announced, so its text is not read
/// either. Its content, made one too, is announced, and its text read.
#[test]
fn a_frame_that_a_rule_makes_a_dialog_is_not_announced() {
    let made = "set.role = \"dialog\"\nadd-behaviours = \"dialog\"";
    let rules = [("role = \"window\"", made), ("role = \"pane\"", made)];
    let entered = |object, role, name: &str| {
        let mut rig = Rig::listening_with(&[APP]);
        let mut module = module_with("msaa", &rules, "").expect("rules that load");
        let rigs = rigs_module();
        let rigs = &rigs.outcome().expect("it loads").module().window_rules;
        module.window_rules.clone_from(rigs);
        begin_module(&mut rig, module);
        let (focus, above) = (
            msaa::client(3),
            MsaaIds {
                object,
                ..msaa::client(0)
            },
        );
        assert_eq!(msaa::msaa_focus(&mut rig, focus, "Edit"), ["ask 40 Read"]);
        msaa::drawn(&mut rig, 21, focus);
        let above = msaa::object(30, above, false);
        let above = telling(above, PropertyId::Role, PropertyValue::Role(role));
        let above = telling(
            above,
            PropertyId::Name,
            PropertyValue::Text(name.to_owned()),
        );
        let above = [of_app(above)];
        let steps = [
            inputs::committed_read(msaa::object(21, focus, true)),
            inputs::walk(above.into(), ReaderCrossingWalkEnd::Exhausted),
        ];
        rig.answer(APP, done(steps)).all()
    };
    let frame = entered(objid::WINDOW, Role::Window, "Options");
    assert_eq!(said(&frame), ["c21"], "{frame:?}");
    assert!(
        !frame.iter().any(|line| line.contains("Subtree")),
        "{frame:?}"
    );
    let client = entered(objid::CLIENT, Role::Pane, "Options");
    assert_eq!(client.last().map(String::as_str), Some("ask 40 Subtree"));
}

/// A dialog whose description a rule clears or gives, as `netui-page-has-no-description`
/// clears a page's, is one still, whose text is not walked for: it would not be said. One
/// that a rule only tidies is described by it.
#[test]
fn a_dialog_whose_description_a_rule_says_is_not_walked_for_its_text() {
    let walked = "ask 40 Read Subtree";
    for (does, last) in [
        ("clear = \"description\"", "say c1"),
        ("set.description = \"Ruled\"", "say c1"),
        ("transform.description = \"strip-ampersand\"", walked),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        begins(&mut rig, &[("uia-class-name = \"Row\"", does)]);
        let role = PropertyValue::Role(Role::PropertyPage);
        let page = telling(content(2, "Row"), PropertyId::Role, role);
        let did = focused(&mut rig, vec![page]);
        assert_eq!(
            did.last().map(String::as_str),
            Some(last),
            "{does}: {did:?}"
        );
    }
}

/// The focus is in the text of the dialog around it what the rules make of it too: one
/// made a link gives its text, and one that is no link by a rule gives none.
#[test]
fn the_focus_is_what_the_rules_make_of_it_in_a_dialogs_text() {
    for (role, made, last) in [
        (Role::CheckBox, "link", "ask 40 Read"),
        (Role::Link, "check-box", "say c1 CheckBox not Checked"),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        let does = format!("set.role = \"{made}\"");
        begins(&mut rig, &[("uia-class-name = \"Key\"", &does)]);
        let of_role = |read, role| telling(read, PropertyId::Role, PropertyValue::Role(role));
        let dialog = of_role(content(3, "Form"), Role::Dialog);
        focused(&mut rig, vec![dialog]);
        let nodes = vec![child(1, role, &[State::Focused], None)];
        let part = part(nodes, ReaderTreeEnd::Done);
        let did = rig.answer(APP, from_window(3, part)).all();
        assert_eq!(
            did.last().map(String::as_str),
            Some(last),
            "{made}: {did:?}"
        );
    }
}

/// A container whose role was not read as the focus was committed is gone into by the role
/// that the walk read of it.
#[test]
fn a_container_whose_role_the_commit_did_not_read_is_judged_by_the_walks() {
    let mut rig = Rig::listening_with(&[APP]);
    begins(
        &mut rig,
        &[("uia-class-name = \"Key\"", "clear = \"value\"")],
    );
    let mut row = content(2, "Row");
    let role = row
        .values
        .0
        .iter_mut()
        .find(|read| read.id == PropertyId::Role);
    role.expect("it is asked").value = Err(AppFailure::TimedOut);
    let dialog = PropertyValue::Role(Role::Dialog);
    let dialog = telling(content(3, "Form"), PropertyId::Role, dialog);
    focused(&mut rig, vec![row, dialog]);
    let nodes = vec![
        child(2, Role::Pane, &[], None),
        child(6, Role::StaticText, &[], Some(0)),
    ];
    let part = part(nodes, ReaderTreeEnd::Done);
    let did = rig.answer(APP, from_window(3, part)).all();
    assert_eq!(did, ["ask 40 Read"]);
}

/// A container of the focus is in the text of the dialog around it what the rules make of
/// it: one made a dialog, as `delphi-tab-sheet` makes a sheet, ends that text and is said
/// with its own; one that is no dialog by a rule, as `aria-dialog-has-no-text` makes a
/// page's tab panel, does not; and one of a role that NVDA does not go into, though it is a
/// dialog, is left out alone.
#[test]
fn a_container_of_the_focus_is_what_the_rules_make_of_it_in_a_dialogs_text() {
    let walked = |role: Role, does: &str| {
        let mut rig = Rig::listening_with(&[APP]);
        begins(&mut rig, &[("uia-class-name = \"Row\"", does)]);
        let of_role = |read, role| telling(read, PropertyId::Role, PropertyValue::Role(role));
        let row = of_role(content(2, "Row"), role);
        let dialog = of_role(content(3, "Form"), Role::Dialog);
        let did = focused(&mut rig, vec![row, dialog]);
        assert_eq!(did.last().map(String::as_str), Some("ask 40 Read Subtree"));
        let nodes = vec![
            child(6, Role::StaticText, &[], None),
            child(2, role, &[], None),
            child(1, Role::CheckBox, &[State::Focused], Some(1)),
        ];
        let part = part(nodes, paused(PauseWhy::Matched));
        rig.answer(APP, from_window(3, part)).all()
    };
    let sheet = "set.role = \"property-page\"\nadd-behaviours = \"dialog\"";
    let ended = ["say c3 Dialog", "ask 40 Read Subtree"];
    assert_eq!(walked(Role::Pane, sheet), ended);
    let goes_on = ["ask 40 Resume"];
    let no_text = "remove-behaviours = \"dialog\"";
    assert_eq!(walked(Role::PropertyPage, no_text), goes_on);
    let form = "set.role = \"dialog\"\nadd-behaviours = \"dialog\"";
    assert_eq!(walked(Role::Pane, form), goes_on);
}

/// The dialog's own child `number` of `role`, of this class.
fn row(number: u64, role: Role, class: &str) -> TreeNode {
    let mut child = child(number, role, &[], None);
    let class = PropertyValue::Text(class.to_owned());
    child.node = of_app(telling(child.node, PropertyId::ClassName, class));
    child
}

/// The focus on the element 1 enters the dialog 3 with `rules` in force, whose walk answers
/// `nodes`: what Core does then.
fn walked(rules: &[(&str, &str)], nodes: Vec<TreeNode>) -> (Rig, Vec<String>) {
    let module = module_with("uia", rules, "").expect("rules that load");
    walked_with(module, nodes)
}

fn walked_with(module: Module, nodes: Vec<TreeNode>) -> (Rig, Vec<String>) {
    let mut rig = Rig::listening_with(&[APP]);
    begin_module(&mut rig, module);
    let dialog = PropertyValue::Role(Role::Dialog);
    let dialog = telling(content(3, "Form"), PropertyId::Role, dialog);
    let did = focused(&mut rig, vec![dialog]);
    assert_eq!(did.last().map(String::as_str), Some("ask 40 Read Subtree"));
    let did = rig.answer(APP, from_window(3, part(nodes, ReaderTreeEnd::Done)));
    (rig, did.all())
}

/// What the dialog is described by, once its texts named `names` are read, which have
/// nothing else.
fn described(rig: &mut Rig, asked: &[&str], texts: usize) -> Option<String> {
    if !asked.is_empty() {
        let did = rig.answer(APP, names(asked)).all();
        let read = format!("ask 40 {}", vec!["Read ReadRange"; texts].join(" "));
        assert_eq!(did, [read]);
    }
    let did = rig.answer(APP, only_named(texts)).all();
    assert!(
        did.last().is_some_and(|last| last.starts_with("say ")),
        "{did:?}"
    );
    super::super::focus::held(rig).ancestry.swap_remove(1).text
}

/// Every control in a dialog's text is what the rules make of it, and a rule that needs no
/// more than the walk read costs no request.
#[test]
fn every_control_in_a_dialogs_text_is_what_the_rules_make_of_it() {
    let rules = [
        (
            "uia-class-name = \"Mark\"",
            "set.role = \"static-text\"\nset.name = \"Named\"\nset.value = \"5\"\n\
             set.description = \"told\"",
        ),
        ("uia-class-name = \"Box\"", "set.role = \"check-box\""),
        ("uia-class-name = \"Hidden\"", "add-states = \"invisible\""),
    ];
    let nodes = vec![
        row(6, Role::StaticText, "Box"),
        row(7, Role::CheckBox, "Mark"),
        row(8, Role::StaticText, "Hidden"),
        row(9, Role::StaticText, "Other"),
    ];
    let (mut rig, did) = walked(&rules, nodes);
    assert_eq!(did, ["ask 40 Read Read"]);
    let text = described(&mut rig, &["raw", "Other"], 2);
    assert_eq!(text.as_deref(), Some("Named 5 told\nOther"));
}

/// The controls that a rule must ask are asked in one request, those that it cannot be
/// about left out, and a name so read is not read again.
#[test]
fn the_rules_on_a_dialogs_controls_ask_together_and_each_name_once() {
    let rule = (
        "uia-class-name = \"Row\"\nname = \"Label\"",
        "set.role = \"check-box\"",
    );
    let nodes = vec![
        row(6, Role::StaticText, "Row"),
        row(7, Role::StaticText, "Row"),
        row(8, Role::StaticText, "Other"),
    ];
    let (mut rig, did) = walked(&[rule], nodes);
    assert_eq!(did, ["ask 40 Read Read"]);
    let named = |name: &str| {
        let name = has(PropertyId::Name, PropertyValue::Text(name.to_owned()));
        Done::Read(identified(99, 1, PropertyReads(vec![name])))
    };
    let did = rig
        .answer(APP, done([named("First"), named("Label")]))
        .all();
    assert_eq!(did, ["ask 40 Read"]);
    let text = described(&mut rig, &["Other"], 2);
    assert_eq!(text.as_deref(), Some("First\nOther"));
}

/// What is near several controls of a dialog is asked once: the parent that all of them
/// have for its children.
#[test]
fn a_parent_that_a_dialogs_controls_share_is_asked_once() {
    let rule = (
        "uia-class-name = \"Row\"\nparent.child.name = \"Label\"",
        "set.name = \"Ruled\"",
    );
    let rows = (6..9).map(|number| row(number, Role::StaticText, "Row"));
    let (mut rig, did) = walked(&[rule], rows.collect());
    assert_eq!(did, ["ask 40 PathFrom PathFrom PathFrom"]);
    let parent = || {
        Done::PathFrom(ReaderPathAnswer::Node(identified(
            3,
            1,
            PropertyReads::default(),
        )))
    };
    let did = rig.answer(APP, done([parent(), parent(), parent()])).all();
    assert_eq!(did, ["ask 40 Subtree"]);
    let name = has(PropertyId::Name, PropertyValue::Text("Label".to_owned()));
    let label = TreeNode {
        node: identified(20, 1, PropertyReads(vec![name])),
        parent: None,
    };
    let listed = SubtreeAnswer::Tree(part(vec![label], ReaderTreeEnd::Done));
    let did = rig.answer(APP, done([Done::Subtree(listed)])).all();
    assert_eq!(did, ["ask 40 Read Read Read"]);
    let text = described(&mut rig, &["one", "two", "three"], 3);
    assert_eq!(text.as_deref(), Some("Ruled\nRuled\nRuled"));
}

/// A control that only a rule makes a container is walked for the texts in it, which are
/// said in its place, and the focus in it ends the text where the rule makes it a dialog.
#[test]
fn a_control_that_a_rule_makes_a_container_is_gone_into() {
    let walked = |does: &str| {
        let nodes = vec![row(6, Role::List, "Row"), row(7, Role::StaticText, "Other")];
        let (rig, did) = walked(&[("uia-class-name = \"Row\"", does)], nodes);
        assert_eq!(did, ["ask 40 Subtree"]);
        rig
    };
    let inside = |nodes| {
        let part = SubtreeAnswer::Tree(part(nodes, ReaderTreeEnd::Done));
        done([Done::Subtree(part)])
    };
    let mut rig = walked("set.role = \"pane\"");
    let nodes = vec![
        child(20, Role::Pane, &[], None),
        child(21, Role::StaticText, &[], Some(0)),
    ];
    assert_eq!(rig.answer(APP, inside(nodes)).all(), ["ask 40 Read Read"]);
    let text = described(&mut rig, &["Inside", "After"], 2);
    assert_eq!(text.as_deref(), Some("Inside\nAfter"));

    let mut rig = walked("set.role = \"property-page\"\nadd-behaviours = \"dialog\"");
    let focus = vec![child(1, Role::CheckBox, &[State::Focused], None)];
    let did = rig.answer(APP, inside(focus)).all();
    assert_eq!(did.last().map(String::as_str), Some("say c1"), "{did:?}");
}

/// Containers that only a rule makes ones, each found in the last, are walked no farther
/// down than a walk goes, so that a tree that loops ends.
#[test]
fn a_container_by_a_rule_that_holds_itself_is_walked_to_the_depth_limit() {
    let most = verbatim_protocol::peer::walk::Depth::MAX.get();
    let rule = ("uia-class-name = \"Row\"", "set.role = \"pane\"");
    let (mut rig, mut did) = walked(&[rule], vec![row(6, Role::List, "Row")]);
    let mut walks = 0;
    // Past some answers the program is told what Core holds of it, beside the walk.
    while did.first().is_some_and(|did| did == "ask 40 Subtree") {
        walks += 1;
        assert!(walks < most, "the walk goes on past level {most}");
        let inside = part(vec![row(6, Role::List, "Row")], ReaderTreeEnd::Done);
        let inside = done([Done::Subtree(SubtreeAnswer::Tree(inside))]);
        did = rig.answer(APP, inside).all();
    }
    assert_eq!(walks, most - 1, "{did:?}");
    assert_eq!(did.last().map(String::as_str), Some("say c1"), "{did:?}");
}

/// A container that only a rule makes one and that is gone as it is walked, or whose walk
/// fails, now or as it goes on, has no more children, and the text of the others is said.
#[test]
fn a_container_by_a_rule_that_is_gone_leaves_the_dialog_its_other_texts() {
    let gone = || StepOutcome::NotThere(Missing::Object);
    for failed in [gone(), StepOutcome::Failed(TIMED_OUT)] {
        let nodes = vec![
            row(6, Role::List, "Row"),
            row(7, Role::List, "Row"),
            row(8, Role::StaticText, "Other"),
        ];
        let rule = ("uia-class-name = \"Row\"", "set.role = \"pane\"");
        let (mut rig, did) = walked(&[rule], nodes);
        assert_eq!(did, ["ask 40 Subtree"]);
        assert_eq!(rig.answer(APP, answered([failed])), ["ask 40 Subtree"]);
        let inside = vec![child(20, Role::StaticText, &[], None)];
        let inside = SubtreeAnswer::Tree(part(inside, paused(PauseWhy::Budget)));
        let did = rig.answer(APP, done([Done::Subtree(inside)]));
        assert_eq!(did, ["ask 40 Resume"]);
        assert_eq!(rig.answer(APP, answered([gone()])), ["ask 40 Read Read"]);
        let text = described(&mut rig, &["Inside", "After"], 2);
        assert_eq!(text.as_deref(), Some("Inside\nAfter"));
    }
}

/// An element that fills a window and that a rule so makes a dialog, as
/// `dialogs-known-by-class` does, has told the rule all it needs as the focus was read: it
/// is said with its text, as the focus and above it, and nothing is asked for the rule.
#[test]
fn an_element_that_fills_a_window_is_a_dialog_by_a_rule_that_asks_nothing() {
    let rule = "is-window-content = true\nuia-class-name = \"Form\"";
    let does = "set.role = \"dialog\"\nadd-behaviours = \"dialog\"";
    let form = |number| {
        let window = PropertyValue::Window(verbatim_model::WindowHandle::of::<9>());
        telling(content(number, "Form"), PropertyId::NativeWindow, window)
    };
    for is_focus in [true, false] {
        let mut rig = Rig::listening_with(&[APP]);
        begins(&mut rig, &[(rule, does)]);
        let (number, did, walk) = if is_focus {
            let did = focused_as(&mut rig, 1, form(1), Vec::new(), WHOLE);
            (1, did, "ask 40 Subtree")
        } else {
            (3, focused(&mut rig, vec![form(3)]), "ask 40 Read Subtree")
        };
        let asked = did.iter().filter(|line| line.starts_with("ask "));
        let asked: Vec<_> = asked.collect();
        assert_eq!(asked, ["ask 40 Follow", walk], "{did:?}");
        let text = part(
            vec![child(6, Role::StaticText, &[], None)],
            ReaderTreeEnd::Done,
        );
        let text = if is_focus {
            done([Done::Subtree(SubtreeAnswer::Tree(text))])
        } else {
            from_window(number, text)
        };
        assert_eq!(rig.answer(APP, text), ["ask 40 Read"]);
        assert_eq!(rig.answer(APP, names(&["Text"])), ["ask 40 Read ReadRange"]);
        let did = rig.answer(APP, only_named(1)).all();
        assert_eq!(
            said(&did).first(),
            Some(&&*format!("c{number} Dialog Text")),
            "{did:?}"
        );
    }
}

/// A fact that the walk does not read, as `web-block-quote` needs the attributes of a
/// section, is asked in one request, of the controls that the rule may be about.
#[test]
fn a_fact_that_the_walk_does_not_read_is_asked_of_the_controls_it_may_decide() {
    let rule = (
        "role = \"section\"\nattributes.tag = \"blockquote\"",
        "set.role = \"block-quote\"",
    );
    let module = module_with("msaa", &[rule], "").expect("rules that load");
    let object = |number: u32, role| {
        let ids = MsaaIds {
            object: 100_i32.saturating_add_unsigned(number),
            ..msaa::client(0)
        };
        let mut child = row(number.into(), role, "");
        child.node = inputs::addressed(child.node, ids);
        child
    };
    let nodes = vec![
        object(6, Role::Section),
        object(7, Role::Button),
        object(8, Role::Section),
    ];
    let (_, did) = walked_with(module, nodes);
    assert_eq!(did, ["ask 40 Read Read"]);
}

/// The focus gives a dialog's text the name that a rule gave it, in place of the one that
/// the application says; and one of the focus's containers is a dialog by a rule also where
/// the commit did not read its role.
#[test]
fn what_core_holds_keeps_in_a_dialogs_text_what_the_rules_made_of_it() {
    let mut focus = child(1, Role::Link, &[State::Focused], None);
    focus.node = of_app(focus.node);
    let rule = ("uia-class-name = \"Key\"", "set.name = \"Ruled\"");
    let (mut rig, did) = walked(&[rule], vec![focus]);
    assert_eq!(did, ["ask 40 Read"]);
    let did = rig.answer(APP, names(&["raw"])).all();
    assert_eq!(did, ["ask 40 Read ReadRange"]);
    assert_eq!(described(&mut rig, &[], 1).as_deref(), Some("Ruled"));

    let mut rig = Rig::listening_with(&[APP]);
    begins(
        &mut rig,
        &[("uia-class-name = \"Row\"", "add-behaviours = \"dialog\"")],
    );
    let mut sheet = content(2, "Row");
    let mut reads = sheet.values.0.iter_mut();
    let role = reads.find(|read| read.id == PropertyId::Role);
    role.expect("it is asked").value = Err(AppFailure::TimedOut);
    let dialog = PropertyValue::Role(Role::Dialog);
    let dialog = telling(content(3, "Form"), PropertyId::Role, dialog);
    let did = focused(&mut rig, vec![sheet, dialog]);
    assert_eq!(did.last().map(String::as_str), Some("ask 40 Read Subtree"));
    let nodes = vec![
        child(2, Role::Pane, &[], None),
        child(1, Role::CheckBox, &[State::Focused], Some(0)),
    ];
    let did = rig.answer(APP, from_window(3, part(nodes, paused(PauseWhy::Matched))));
    assert!(!did.all().iter().any(|line| line.contains("Resume")));
}
