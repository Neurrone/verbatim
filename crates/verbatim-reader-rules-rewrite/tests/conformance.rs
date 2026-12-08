//! The platform over the world server answers each call as the world's
//! recording says Windows does (`tests/worlds/readers.jsonl`).

// Test code may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]
#![cfg(feature = "world")]

use verbatim_model::request::ProviderAnswer;

use verbatim_model::property::RuntimeId;
use verbatim_model::request::{HeldIds, MsaaIds};
use verbatim_model::{Pid, WindowHandle};
use verbatim_reader_rules_rewrite::bench::Bench;
use verbatim_reader_rules_rewrite::platform::{
    Access, Ancestor, CallError, Condition, End, Field, Platform, RangeUnit, TextLength,
    ThreadWindows, Value, Walk, WindowFacts,
};
use verbatim_reader_rules_rewrite::values::uia;
use verbatim_reader_rules_rewrite::world::WorldPlatform;

const WORLD: &str = include_str!("worlds/readers.jsonl");
const DOCUMENT: WindowHandle = WindowHandle(31);

fn platform(now: u64) -> WorldPlatform {
    Bench::<verbatim_model::peer::FromOutpost>::new(WORLD)
        .expect("the world loads")
        .platform(now)
}

fn text(text: &str) -> Value {
    Value::Text(text.to_owned())
}

#[test]
fn elements_are_read_from_their_caches_and_now() {
    let mut platform = platform(0);
    let cache = [uia::NAME, uia::HAS_TEXT, uia::TOGGLE_STATE];
    let document = platform.focused(&cache).expect("a focus");
    let id = RuntimeId(vec![42, 31]);
    assert_eq!(platform.runtime_id(&document), Ok(id));
    let cached = |platform: &mut WorldPlatform, property, access| {
        platform.cached(&document, property, access)
    };
    let plain = Access::Plain;
    assert_eq!(
        cached(&mut platform, uia::NAME, plain),
        Ok(text("Text editor"))
    );
    assert_eq!(
        cached(&mut platform, uia::HAS_TEXT, plain),
        Ok(Value::Bool(true))
    );
    assert_eq!(
        cached(&mut platform, uia::TOGGLE_STATE, plain),
        Ok(Value::I4(0))
    );
    let supported = cached(&mut platform, uia::TOGGLE_STATE, Access::IgnoreDefault);
    assert_eq!(supported, Ok(Value::Absent));
    // It was not asked to be cached.
    let class = cached(&mut platform, uia::CLASS_NAME, plain);
    assert_eq!(class, Err(CallError::Failed));
    let class = platform.current(&document, uia::CLASS_NAME, plain);
    assert_eq!(class, Ok(text("RichEditD2DPT")));
    assert_eq!(
        platform
            .elements(&document, uia::CONTROLLER_FOR)
            .map(|all| all.len()),
        Ok(0)
    );
}

#[test]
fn a_tree_walker_steps_in_its_view() {
    let mut platform = platform(0);
    let cache = [uia::NAME];
    let pane = platform
        .window_element(WindowHandle(34), &cache)
        .expect("a pane");
    let mut walk = |from: &_, to, view: &Condition| {
        let found = platform.walk(from, to, view, &cache).expect("a walk");
        let name = found
            .as_ref()
            .map(|found| platform.cached(found, uia::NAME, Access::Plain));
        (found, name)
    };
    let named = |name| Some(Ok(text(name)));
    let (save, name) = walk(&pane, Walk::FirstChild, &Condition::Raw);
    assert_eq!(name, named("Save"));
    let (wrap, name) = walk(&pane, Walk::LastChild, &Condition::Control);
    assert_eq!(name, named("Word wrap"));
    let (save, wrap) = (save.expect("a first child"), wrap.expect("a last child"));
    assert_eq!(
        walk(&save, Walk::Next, &Condition::Raw).1,
        named("Word wrap")
    );
    assert_eq!(
        walk(&wrap, Walk::Previous, &Condition::Raw).1,
        named("Save")
    );
    assert_eq!(walk(&wrap, Walk::Next, &Condition::Raw).1, None);
    assert_eq!(
        walk(&save, Walk::Parent, &Condition::Raw).1,
        named("Options")
    );
    let windowless = Condition::Property(uia::NATIVE_WINDOW, Value::I4(0));
    let windows = Condition::Not(Box::new(windowless));
    assert_eq!(walk(&save, Walk::Normalize, &windows).1, named("Options"));
    assert_eq!(platform.same(&save, &wrap), Ok(false));
    assert_eq!(platform.same(&save, &save), Ok(true));
}

#[test]
fn ranges_move_by_the_providers_units() {
    let mut platform = platform(0);
    let document = platform.focused(&[]).expect("a focus");
    let read = |platform: &mut WorldPlatform, range: &_| {
        let units = platform
            .text(range, TextLength::most(100).expect("a count in range"))
            .expect("text");
        String::from_utf16(&units).expect("whole characters")
    };
    let whole = platform.document(&document).expect("a text");
    assert_eq!(read(&mut platform, &whole), "one two\rred fox\rend\r");
    assert_eq!(platform.visible(&document), Ok(vec![whole.clone()]));
    let caret = platform
        .selection(&document)
        .expect("a selection")
        .remove(0);
    assert_eq!(read(&mut platform, &caret), "");
    let word = platform.expand(&caret, RangeUnit::Word).expect("a word");
    assert_eq!(read(&mut platform, &word), "one ");
    let (next, moved) = platform
        .move_by(&caret, RangeUnit::Line, 1)
        .expect("a move");
    assert_eq!(moved, 1);
    let line = platform.expand(&next, RangeUnit::Line).expect("a line");
    assert_eq!(read(&mut platform, &line), "red fox\r");
    let three = platform.extend(&next, 3).expect("a range");
    assert_eq!(read(&mut platform, &three), "red");
    let both = platform.set_end(&word, End::Finish, &three, End::Start);
    assert_eq!(read(&mut platform, &both.expect("a range")), "one two\r");
    let past = platform.compare(&three, End::Start, &word, End::Start);
    assert!(past.is_ok_and(|past| past > 0));
    assert_eq!(platform.attribute(&word, uia::CULTURE), Ok(Value::I4(2057)));
    assert_eq!(platform.locale(2057).as_deref(), Some("en-GB"));
    let end = platform.compare(&whole, End::Finish, &whole, End::Finish);
    assert_eq!(end, Ok(0));
}

#[test]
fn windows_answer_with_no_call_into_them() {
    let mut platform = platform(0);
    let facts = WindowFacts {
        class: "RichEditD2DPT".to_owned(),
        process: Some(Pid(8120)),
        program: Some(Pid(8120)),
        thread: verbatim_model::peer::fixtures::thread(8124),
        visible: true,
        topmost: false,
        hidden_frame: false,
    };
    assert_eq!(platform.window(DOCUMENT), Some(facts));
    assert_eq!(platform.window(WindowHandle(99)), None);
    let top = Some(WindowHandle(30));
    for which in [Ancestor::Parent, Ancestor::Root, Ancestor::RootOwner] {
        assert_eq!(platform.ancestor(DOCUMENT, which), top);
    }
    assert_eq!(platform.foreground(), top);
    assert_eq!(platform.desktop(), Some(WindowHandle(10)));
    let thread = ThreadWindows {
        active: top,
        focus: Some(DOCUMENT),
    };
    assert_eq!(platform.foreground_thread(), Some(thread));
    assert_eq!(platform.provider(DOCUMENT), Ok(ProviderAnswer::Provider));
    assert_eq!(
        platform.provider(WindowHandle(33)),
        Ok(ProviderAnswer::NoProvider)
    );
}

#[test]
fn msaa_objects_are_read_by_their_ids() {
    let mut platform = platform(0);
    let ids = |child| MsaaIds {
        window: WindowHandle(33),
        object: -4,
        child,
    };
    // An object reached from another has no event's ids.
    let reached = |held_child| HeldIds {
        event: None,
        held_child,
    };
    let tree = platform.object(ids(0)).expect("a tree view");
    assert_eq!(platform.field(&tree, Field::Name), Ok(text("Folders")));
    assert_eq!(platform.field(&tree, Field::Role), Ok(Value::I4(35)));
    let location = platform.field(&tree, Field::Location);
    assert_eq!(location, Ok(Value::I4s(vec![1, 2, 3, 4])));
    let children = platform.object_children(&tree).expect("children");
    let children: Vec<_> = children
        .iter()
        .map(|child| platform.object_ids(child))
        .collect();
    assert_eq!(children, [reached(5), reached(6)]);
    let focus = platform.object_focus(&tree).expect("a focus").expect("one");
    assert_eq!(platform.object_ids(&focus), reached(5));
    let parent = platform
        .object_parent(&focus)
        .expect("a parent")
        .expect("one");
    assert_eq!(platform.object_ids(&parent), reached(0));
    assert!(matches!(platform.object(ids(9)), Err(CallError::Failed)));
}
