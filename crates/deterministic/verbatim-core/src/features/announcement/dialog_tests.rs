use verbatim_model::{Role, State, StateSet};
use verbatim_protocol::peer::NodeApi;

use super::{CONTAINERS, Descendants, Facts, Ruled, Words};

/// One child: its name, role and states, and its container's place.
type Row = (&'static str, Role, &'static [State], Option<usize>);

/// The tree of `rows`, each child's name its node.
fn tree(rows: &[Row]) -> Descendants<&'static str> {
    tree_with(rows, &[], None)
}

/// [`tree`], the rows named in `ids` having those automation ids,
/// in a dialog whose own is `dialog`.
fn tree_with(
    rows: &[Row],
    ids: &[(&str, &str)],
    dialog: Option<&str>,
) -> Descendants<&'static str> {
    let mut tree = Descendants::of(dialog.map(str::to_owned));
    for &(name, role, states, parent) in rows {
        let states = states.iter().copied().fold(StateSet::new(), StateSet::with);
        let id = ids.iter().find(|(named, _)| *named == name);
        let facts = Facts {
            role: Some(role),
            states,
            api: NodeApi::Uia,
            automation_id: id.map(|(_, id)| (*id).to_owned()),
            class_name: Some(if name == "readme.txt" { "UIItem" } else { "" }.to_owned()),
            textless: false,
            ruled: None,
        };
        tree.push(facts, parent, name);
    }
    tree
}

/// The texts of `rows`, by name.
fn texts(rows: &[Row]) -> Vec<&'static str> {
    let tree = tree(rows);
    tree.texts().iter().map(|text| *text.node).collect()
}

/// A message box: its static text is its text; its graphic and buttons give
/// none (`behaviors.py` 130 to 146).
#[test]
fn a_message_boxs_static_text_is_its_text() {
    let rows = [
        ("icon", Role::Graphic, &[][..], None),
        ("Do you want to save changes?", Role::StaticText, &[], None),
        ("Save", Role::Button, &[], None),
        ("Don't Save", Role::Button, &[], None),
    ];
    assert_eq!(texts(&rows), ["Do you want to save changes?"]);
}

/// A static text right in a suggestions list is a list item, as NVDA's
/// `SuggestionListItem` is (`NVDAObjects/UIA/__init__.py` 1425 to 1442, 2891),
/// so it gives no text, and a container there is not descended into, nor does
/// the focus in one end the text. One in any other pane gives its text.
#[test]
fn a_suggestion_in_a_dialog_gives_no_text() {
    let focused = &[State::Focused][..];
    let rows = [
        ("results", Role::Pane, &[][..], None),
        ("a suggestion", Role::StaticText, &[], Some(0)),
        ("a page", Role::PropertyPage, &[], Some(0)),
        ("in the page", Role::StaticText, &[], Some(2)),
        ("deeper", Role::PropertyPage, &[], Some(2)),
        ("the focus", Role::Button, focused, Some(4)),
    ];
    let texts = |id| {
        let tree = tree_with(&rows, &[("results", id)], None);
        let texts: Vec<_> = tree.texts().iter().map(|text| *text.node).collect();
        (texts, tree.end_the_text())
    };
    assert_eq!(texts("SuggestionsList"), (Vec::new(), false));
    assert_eq!(
        texts("Results"),
        (vec!["a suggestion", "in the page"], true)
    );
}

/// So is a static text right in a dialog that is itself the suggestions list.
#[test]
fn a_suggestion_right_in_the_dialog_gives_no_text() {
    let rows = [
        ("a suggestion", Role::StaticText, &[][..], None),
        ("a group", Role::Group, &[], None),
        ("in the group", Role::StaticText, &[], Some(1)),
    ];
    let texts = |id| {
        let tree = tree_with(&rows, &[], Some(id));
        let texts: Vec<_> = tree.texts().iter().map(|text| *text.node).collect();
        texts
    };
    // The group is a list item too, which is no container.
    assert_eq!(texts("SuggestionsList"), Vec::<&str>::new());
    assert_eq!(texts("Results"), ["a suggestion", "in the group"]);
}

/// A label gives text as a static text does, and its own text is said without
/// its name (`behaviors.py` 132 and 172 to 175).
#[test]
fn a_label_gives_its_text_without_its_name() {
    let rows = [
        ("Copying the files", Role::Label, &[][..], None),
        ("Cancel", Role::Button, &[], None),
    ];
    assert_eq!(texts(&rows), ["Copying the files"]);
    let words = Words::new(
        Some("Message".to_owned()),
        None,
        None,
        Some("Copying the files".to_owned()),
    );
    assert_eq!(words.said(Some(Role::Label)), ["Copying the files"]);
}

/// An edit field gives text only when it is read-only and has one line.
#[test]
fn only_a_read_only_single_line_edit_gives_text() {
    let rows = [
        ("writable", Role::EditableText, &[][..], None),
        ("read only", Role::EditableText, &[State::ReadOnly], None),
        (
            "lines",
            Role::EditableText,
            &[State::ReadOnly, State::Multiline],
            None,
        ),
        ("link", Role::Link, &[], None),
    ];
    assert_eq!(texts(&rows), ["read only", "link"]);
}

/// The text goes into containers, in the order of the tree; an invisible or
/// unavailable child gives nothing, and the text after a grouping is its
/// description, a graphic between them or not (147 to 155).
#[test]
fn containers_are_entered_and_hidden_children_and_group_descriptions_skipped() {
    let rows = [
        ("pane", Role::Pane, &[][..], None),
        ("Inside", Role::StaticText, &[], Some(0)),
        ("Hidden", Role::StaticText, &[State::Invisible], None),
        ("Greyed", Role::StaticText, &[State::Disabled], None),
        ("Options", Role::Group, &[], None),
        ("In the group", Role::StaticText, &[], Some(4)),
        ("The group's description", Role::StaticText, &[], None),
        ("Another", Role::Group, &[], None),
        ("icon", Role::Graphic, &[], None),
        ("Its description", Role::StaticText, &[], None),
        ("icon", Role::Graphic, &[], None),
        ("Last", Role::StaticText, &[], None),
    ];
    assert_eq!(texts(&rows), ["Inside", "In the group", "Last"]);
}

/// A text with a name is compared with its next sibling, not with the next
/// object of the tree, unless that has a role no label is said with (156 to
/// 171).
#[test]
fn a_text_is_compared_with_a_next_sibling_it_may_label() {
    let compared = |next: Role| {
        let tree = tree(&[
            ("pane", Role::Pane, &[][..], None),
            ("File name:", Role::StaticText, &[], Some(0)),
            ("next", next, &[], Some(0)),
            ("beyond", Role::ComboBox, &[], None),
        ]);
        let texts = tree.texts();
        let label = texts.first().expect("the label");
        assert_eq!(label.compared(None), None);
        assert_eq!(label.compared(Some("")), None);
        label.compared(Some("File name:")).copied()
    };
    for role in [Role::ComboBox, Role::EditableText, Role::Link, Role::Group] {
        assert_eq!(compared(role), Some("next"), "{role:?}");
    }
    for role in [
        Role::Graphic,
        Role::StaticText,
        Role::Separator,
        Role::Window,
        Role::Pane,
        Role::Button,
    ] {
        assert_eq!(compared(role), None, "{role:?}");
    }
    let last = tree(&[
        ("pane", Role::Pane, &[][..], None),
        ("File name:", Role::StaticText, &[], Some(0)),
        ("beyond", Role::ComboBox, &[], None),
    ]);
    assert_eq!(last.texts()[0].compared(Some("File name:")), None);
}

/// The walk goes into NVDA's ten container roles (111 to 122).
#[test]
fn the_text_is_read_inside_each_of_nvdas_containers() {
    let nvda = [
        Role::OptionPane,
        Role::PropertyPage,
        Role::Pane,
        Role::Panel,
        Role::Window,
        Role::Group,
        Role::Paragraph,
        Role::Section,
        Role::TextFrame,
        Role::Unknown,
    ];
    assert_eq!(CONTAINERS[..], nvda[..]);
}

/// The focus ends the whole text in a container that is itself a dialog,
/// and in no other, however deep it lies (124 to 129).
#[test]
fn a_focus_ends_the_text_only_directly_in_a_nested_dialog() {
    let ends = |container: Role| {
        let rows = [
            ("page", Role::PropertyPage, &[][..], None),
            ("inner", container, &[], Some(0)),
            ("focused", Role::CheckBox, &[State::Focused], Some(1)),
        ];
        tree(&rows).end_the_text()
    };
    assert!(ends(Role::PropertyPage));
    assert!(!ends(Role::Pane));
    assert!(!ends(Role::Group));
    let own = tree(&[("focused", Role::CheckBox, &[State::Focused], None)]);
    assert!(!own.end_the_text());
}

/// Each way an object's text is said (172 to 187).
#[test]
fn an_objects_own_text_is_said_after_a_name_it_lacks_and_its_basic_text_without_one() {
    let said = |role, own: Option<&str>| {
        let words = Words {
            name: Some("Path".to_owned()),
            value: Some("value".to_owned()),
            description: Some(" ".to_owned()),
            own: own.map(str::to_owned),
        };
        words.said(Some(role))
    };
    assert_eq!(
        said(Role::EditableText, Some("C:\\Windows")),
        ["Path", "C:\\Windows"]
    );
    assert_eq!(said(Role::StaticText, Some("text")), ["text"]);
    for own in [None, Some(""), Some(" \n")] {
        assert_eq!(said(Role::EditableText, own), ["Path value"], "{own:?}");
    }
    assert_eq!(
        Words::default().said(Some(Role::StaticText)),
        Vec::<String>::new()
    );
    let nameless = Words {
        own: Some("text".to_owned()),
        ..Words::default()
    };
    assert_eq!(nameless.said(Some(Role::Link)), ["text"]);
}

/// The value of an item of File Explorer, its name again, is not read into a
/// dialog's text, as NVDA's `UIItem` has none (`NVDAObjects/UIA/__init__.py`
/// 2670 to 2695); any other text's is.
#[test]
fn an_items_view_items_value_is_left_out_of_a_dialogs_text() {
    let rows = [
        ("readme.txt", Role::StaticText, &[][..], None),
        ("a label", Role::StaticText, &[], None),
    ];
    let tree = tree(&rows);
    let texts = tree.texts();
    let values = texts.iter().map(|text| {
        let read = Ok::<_, ()>(Some("its value".to_owned()));
        (*text.node, text.value(read).expect("read"))
    });
    assert_eq!(
        values.collect::<Vec<_>>(),
        [
            ("readme.txt", None),
            ("a label", Some("its value".to_owned()))
        ]
    );
}

/// A container that Core holds is what the rules made of it: gone into by the role it is
/// said with, and ending the text as they make it a dialog or none.
#[test]
fn a_container_that_core_holds_is_judged_as_the_rules_made_it() {
    let texts_and_end = |is: Role, ruled| {
        let mut tree = Descendants::of(None);
        let facts = |role, focused: bool, ruled| Facts {
            role: Some(role),
            states: if focused {
                StateSet::new().with(State::Focused)
            } else {
                StateSet::new()
            },
            api: NodeApi::Uia,
            automation_id: None,
            class_name: None,
            textless: false,
            ruled,
        };
        tree.push(facts(is, false, Some(ruled)), None, "container");
        tree.push(facts(Role::StaticText, false, None), Some(0), "text");
        tree.push(facts(Role::Button, true, None), Some(0), "focus");
        (tree.texts().len(), tree.end_the_text())
    };
    let ruled = |role, is_dialog| Ruled {
        role: Some(role),
        is_dialog,
    };
    for (is, ruled, texts, ends) in [
        (Role::Pane, ruled(Role::PropertyPage, true), 1, true),
        (
            Role::PropertyPage,
            ruled(Role::PropertyPage, false),
            1,
            false,
        ),
        (Role::Pane, ruled(Role::Dialog, true), 0, false),
    ] {
        assert_eq!(texts_and_end(is, ruled), (texts, ends), "{is:?} {ruled:?}");
    }
}
