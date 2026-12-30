//! What a rule that makes a control a dialog, or no dialog, does to the texts that are read.

use verbatim_model::objects::{MsaaIds, objid};
use verbatim_model::{Role, State};
use verbatim_protocol::peer::AppFailure;
use verbatim_protocol::peer::walk_answers::{PauseWhy, ReaderCrossingWalkEnd, ReaderTreeEnd};

use super::super::msaa;
use super::super::rig::rigs_module;
use super::super::rules::controls::{begins, content, focused, module_with, said};
use super::super::rules::turn::of_app;
use super::super::rules::{begin_module, telling};
use super::{APP, PropertyId, PropertyValue, Rig, child, done, from_window, inputs, part, paused};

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
