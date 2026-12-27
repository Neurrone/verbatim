//! `step Ancestors` through UI Automation: the walk up from a node of
//! mockapp's fixture.

use verbatim_model::Role;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;

use crate::common::{
    Api, Child, MockApp, Reader, after_gone, ancestors, ancestry, answer, hung, place_under,
    reached, role, text,
};

/// Above the fixture's node: its window's element, then the desktop.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Uia);
    let outcome = answer(&app, Child::Notes, ancestors);
    assert_eq!(
        ancestry(&outcome),
        (
            vec![vec![text("Matrix Window"), role(Role::Window)]],
            ReaderCrossingWalkEnd::Exhausted
        )
    );
}

/// A walk from a node gone where it stands.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Uia);
    let outcome = after_gone(&mut app, Child::Notes, ancestors);
    // UI Automation answers a parent its provider fails to give as none,
    // so the walk goes on from the window above the element's, as NVDA's
    // does (`nvda/source/NVDAObjects/UIA/__init__.py` 2136 to 2145): here
    // the desktop, the top.
    let end = ReaderCrossingWalkEnd::Exhausted;
    assert_eq!(ancestry(&outcome), (Vec::new(), end));
    drop(app);
    let mut app = MockApp::start(Api::Uia);
    let mut reader = Reader::new();
    let (notes, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let above = app.thread_window();
    place_under(isize::from(app.window()), above);
    app.apply(&format!("disconnect {}", Child::Notes.id()));
    let mut outcomes = reader.keep(vec![ancestors(notes)]);
    let [outcome] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    // The window above is Windows' own `STATIC`, read through MSAA: its client
    // area and its own object. The element's own window is left out.
    let untitled = |is| vec![None, role(is)];
    let above = vec![untitled(Role::StaticText), untitled(Role::Window)];
    assert_eq!(ancestry(outcome), (above, end));
    reader.release_all(&mut [&mut kept, &mut outcomes]);
}

/// A worker abandoned while the application holds its call answers once
/// the call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start(Api::Uia);
    let (held, outcome) = hung(&mut app, Child::Notes, ancestors);
    assert_eq!(held, "FragmentRoot");
    // The held call was the first parent's; the call after it is refused,
    // which stops the run there.
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
}
