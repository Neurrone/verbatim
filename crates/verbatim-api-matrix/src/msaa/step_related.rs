//! `step Related` through MSAA: a sibling or a child is one `accNavigate`
//! from the object's child id, and a child of an object with none of its
//! own is `AccessibleChildren`'s first (`docs/design/live-focus.md`,
//! section 13.3).

use verbatim_protocol::peer::batch::{Missing, Relation, StepOutcome};

use crate::common::{
    Api, Child, MockApp, after_gone, answer, answer_alone, hung, msaa_child, related,
    related_names, text,
};

/// The fixture's text field's next sibling, the slider; a real list
/// view's first item and an item's next and previous ones.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    {
        let app = MockApp::start(Api::Msaa);
        let next = answer(&app, Child::Notes, |node| {
            related(node, Relation::NextSibling)
        });
        assert_eq!(related_names(&next), [text("Level")]);
        let before = answer(&app, Child::Notes, |node| {
            related(node, Relation::PreviousSibling)
        });
        assert_eq!(related_names(&before), []);
    }
    let app = MockApp::start_native();
    let list = app.native("SysListView32");
    let first = answer_alone(related(msaa_child(list, 0), Relation::FirstChild));
    assert_eq!(related_names(&first), [text("readme.txt")]);
    let next = answer_alone(related(msaa_child(list, 2), Relation::NextSibling));
    assert_eq!(related_names(&next), [text("todo.txt")]);
    let before = answer_alone(related(msaa_child(list, 2), Relation::PreviousSibling));
    assert_eq!(related_names(&before), [text("readme.txt")]);
}

/// A step from an object gone where it stands.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Msaa);
    let outcome = after_gone(&mut app, Child::Notes, |node| {
        related(node, Relation::NextSibling)
    });
    assert!(
        matches!(outcome, StepOutcome::NotThere(Missing::Object)),
        "{outcome:?}"
    );
}

/// A worker abandoned while the application holds its first call, the
/// object's fetch, answers once the call returns, and makes no call after
/// it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start(Api::Msaa);
    let (held, outcome) = hung(&mut app, Child::Notes, |node| {
        related(node, Relation::NextSibling)
    });
    assert_eq!(held, "GetObject");
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
}
