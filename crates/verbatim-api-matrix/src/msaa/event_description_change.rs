//! `event DescriptionChange`: `EVENT_OBJECT_DESCRIPTIONCHANGE`, heard by the
//! listener's hooks. mockapp's scripted objects raise it: no control of Windows'
//! is known to.

use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::EventKind::DescriptionChange;

use crate::common::{Api, Listener, MockApp, Reached, property_after, text};

/// The event's ids reach the slider, whose new description is then read.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start(Api::Msaa);
    let listener = Listener::hooks();
    app.apply("set-description level How loud it plays");
    let heard = listener.win_events(&[app.window()], &[DescriptionChange], 1);
    let changed = Reached::Object(heard[0].ids);
    let description = property_after(Vec::new(), changed, PropertyId::Description);
    assert_eq!(description, text("How loud it plays"));
}

/// Three changes are heard in the order the application raised them.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start(Api::Msaa);
    let listener = Listener::hooks();
    for id in ["bare", "level", "notes"] {
        app.apply(&format!("set-description {id} Changed"));
    }
    let heard = listener.win_events(&[app.window()], &[DescriptionChange], 3);
    let objects: Vec<i32> = heard.iter().map(|tell| tell.ids.object).collect();
    // mockapp gives each node the object id of its place in the tree, the
    // window's own being 1.
    assert_eq!(objects, [4, 3, 2]);
}
