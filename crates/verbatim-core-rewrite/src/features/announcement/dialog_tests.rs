use verbatim_model::{Role, State, StateSet};

use super::{Child, Node, text_of};

/// A child of `role` named `name`, under the node at `parent`.
fn node(parent: Option<usize>, role: Role, name: &str) -> Node {
    Node {
        child: Child {
            name: (!name.is_empty()).then(|| name.to_owned()),
            role: Some(role),
            ..Child::default()
        },
        parent,
    }
}

/// The same with `states`.
fn with(mut node: Node, states: &[State]) -> Node {
    node.child.states = states.iter().copied().fold(StateSet::new(), StateSet::with);
    node
}

/// A message box: its static text is its text; a button and its label for
/// the next object say nothing (`behaviors.py` 156 to 171).
#[test]
fn a_message_boxs_static_text_is_its_text() {
    let nodes = [
        node(None, Role::Graphic, ""),
        node(None, Role::StaticText, "Do you want to save changes?"),
        node(None, Role::Button, "Save"),
        node(None, Role::Button, "Don't Save"),
    ];
    assert_eq!(
        text_of(&nodes, false).as_deref(),
        Some("Do you want to save changes?")
    );
}

/// A label whose name is the next control's is that control's label, and
/// gives no text; the same label before a button is kept.
#[test]
fn a_label_for_the_next_control_gives_no_text() {
    let labelled = [
        node(None, Role::StaticText, "File name:"),
        node(None, Role::ComboBox, "File name:"),
    ];
    assert_eq!(text_of(&labelled, false).as_deref(), Some(""));
    let before_a_button = [
        node(None, Role::StaticText, "File name:"),
        node(None, Role::Button, "File name:"),
    ];
    assert_eq!(
        text_of(&before_a_button, false).as_deref(),
        Some("File name:")
    );
}

/// The walk descends into a container; an invisible or unavailable child
/// gives nothing, and the text after a grouping is its description.
#[test]
fn containers_are_descended_and_hidden_children_and_group_descriptions_skipped() {
    let nodes = [
        node(None, Role::Pane, ""),
        node(Some(0), Role::StaticText, "Inside"),
        with(node(None, Role::StaticText, "Hidden"), &[State::Invisible]),
        with(node(None, Role::StaticText, "Greyed"), &[State::Disabled]),
        node(None, Role::Group, "Options"),
        node(None, Role::StaticText, "The group's description"),
        node(None, Role::StaticText, "Last"),
    ];
    assert_eq!(text_of(&nodes, false).as_deref(), Some("Inside\nLast"));
}

/// A read-only single-line edit gives its name, then its text; a writable
/// one gives nothing.
#[test]
fn a_read_only_line_gives_its_name_and_its_text() {
    let mut read_only = with(node(None, Role::EditableText, "Path"), &[State::ReadOnly]);
    read_only.child.value = Some("C:\\Windows".to_owned());
    let mut writable = node(None, Role::EditableText, "Other");
    writable.child.value = Some("typed".to_owned());
    let nodes = [read_only, writable];
    assert_eq!(text_of(&nodes, false).as_deref(), Some("Path\nC:\\Windows"));
}

/// A nested dialog whose descendant has the focus ends the whole text
/// with none (`behaviors.py` 124 to 129).
#[test]
fn a_focus_in_a_nested_dialog_gives_no_text() {
    let nodes = [
        node(None, Role::StaticText, "Outside"),
        node(None, Role::PropertyPage, "General"),
        with(
            node(Some(1), Role::StaticText, "Focused"),
            &[State::Focused],
        ),
    ];
    assert_eq!(text_of(&nodes, false), None);
    // The same under a plain pane is kept.
    let nodes = [
        node(None, Role::StaticText, "Outside"),
        node(None, Role::Pane, ""),
        with(
            node(Some(1), Role::StaticText, "Focused"),
            &[State::Focused],
        ),
    ];
    assert_eq!(text_of(&nodes, false).as_deref(), Some("Outside\nFocused"));
}

/// With the dialog itself answered first, its children are those under it.
#[test]
fn a_subject_answered_first_is_the_dialog() {
    let nodes = [
        node(None, Role::Dialog, "Open"),
        node(Some(0), Role::StaticText, "Pick a file"),
    ];
    assert_eq!(text_of(&nodes, true).as_deref(), Some("Pick a file"));
}
