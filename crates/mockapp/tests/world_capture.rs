//! World capture of mockapp's window: what one call caches of an element is
//! what each access path reads live, and the world written from it answers
//! as mockapp does.

// The scripted provider sleeps to stand in for a slow application.
// These tests call Windows directly to drive and observe the program under
// test.
// Test code may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
    unsafe_code,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::disallowed_methods,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::map_err_ignore,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

mod common;
#[path = "common/harness.rs"]
mod harness;

use std::collections::BTreeMap;

use verbatim_capture::clock::Clock;
use verbatim_capture::desktop::{header, window};
use verbatim_capture::elements::{Cause, Elements, Found, Tree};
use verbatim_capture::names;
use verbatim_capture::uia::Uia;
use verbatim_capture::variant::value;
use verbatim_world::format::{Line, Value};
use verbatim_world::{Access, Condition, Server, SimTime, Walk, World};
use windows::Win32::UI::Accessibility::{IUIAutomationElement, UIA_PROPERTY_ID};

/// The element under `found` named `name`, with its ancestors read afresh.
fn descendant(
    uia: &mut Uia,
    found: &Found<IUIAutomationElement>,
    name: &str,
) -> Option<Found<IUIAutomationElement>> {
    found.children.iter().flatten().find_map(|child| {
        if child.props["Name"].plain == Value::Text(name.to_owned()) {
            return Some(child.clone());
        }
        let child = uia.read(&child.node, true).expect("a live element");
        descendant(uia, &child, name)
    })
}

/// The window has no frame, because its children are read, and a title
/// bar's buttons wait on the Desktop Window Manager, which falls seconds
/// behind while other tests make windows
/// (`books/dev/src/how-to/troubleshooting.md`).
fn the_cache_holds_what_live_reads_answer_and_the_world_replays_it() {
    let clock = Clock::start().expect("a clock");
    let title = common::unique_title("mockapp-world-capture");
    let app = common::spawn("frameless.json", "uia", &title);
    let hwnd = window(common::find_window(&title)).expect("mockapp's window");
    let mut uia = Uia::new(clock).expect("UI Automation");
    let root = uia.root().expect("the desktop's element");
    let top = uia.of_window(hwnd).expect("the window's element");
    let top = uia.read(&top.node, true).expect("the window's children");
    let slider = descendant(&mut uia, &top, "Level").expect("the slider");
    // Read for itself, since a children list leaves out what is not asked
    // of a child.
    let slider = uia.read(&slider.node, false).expect("the slider");

    let all = (names::FIRST_PROPERTY..).zip(names::PROPERTIES);
    let read = |name: &&str| names::READ.contains(name) || names::RELATIONS.contains(name);
    for (id, name) in all.filter(|(_, name)| read(name)) {
        let live = |ignore_default| {
            // SAFETY: a call on a live element.
            let read = unsafe {
                slider
                    .node
                    .GetCurrentPropertyValueEx(UIA_PROPERTY_ID(id), ignore_default)
            };
            value(&read.expect("an answer"), &mut Vec::new())
        };
        let cached = &slider.props[name];
        assert_eq!((name, &cached.plain), (name, &live(false)));
        assert_eq!((name, &cached.ex), (name, &live(true)));
    }

    let mut elements = Elements::new(&root);
    let now = clock.now();
    let cause = Cause {
        senders: BTreeMap::from([(slider.id.clone(), (now, slider.node.clone()))]),
        first: now,
        turned: None,
        front: None,
    };
    let lines = elements.read(&mut uia, &cause).lines;
    let mut header = header("a test".to_owned(), &clock).expect("a header");
    header.defaults = elements.defaults().clone();
    let header = Line::Header(Box::new(header));
    let lines = std::iter::once(&header).chain(&lines);
    let lines = lines.map(|line| serde_json::to_string(line).expect("JSON"));
    let text: Vec<String> = lines.collect();
    let world = World::load(&text.join("\n")).expect("what was captured loads");
    let mut server = Server::new(world);
    let now = SimTime(now.0);
    let mut name = |id| server.property(now, id, "Name".to_owned(), Access::Plain);
    assert_eq!(name(slider.id.clone()), Ok(Value::Text("Level".to_owned())));
    let sibling = server.walk(now, slider.id.clone(), Walk::Previous, Condition::Control);
    let sibling = sibling.expect("a recorded sibling").expect("the button");
    let mut name = |id| server.property(now, id, "Name".to_owned(), Access::Plain);
    assert_eq!(name(sibling), Ok(Value::Text("Original Name".to_owned())));
    let mut above = slider.id;
    while let Some(parent) = server
        .walk(now, above.clone(), Walk::Parent, Condition::All)
        .expect("every ancestor is recorded")
    {
        above = parent;
    }
    assert_eq!(above, root.id);
    assert_eq!(server.misses(), []);
    app.quit();
}

fn main() {
    harness::run_isolated(&[(
        "the_cache_holds_what_live_reads_answer_and_the_world_replays_it",
        the_cache_holds_what_live_reads_answer_and_the_world_replays_it,
    )]);
}
