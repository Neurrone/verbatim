//! The same calls through Rust and through the C interface, over one fixed
//! world, must answer alike.

#![expect(unsafe_code, reason = "the test calls the C interface")]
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

use std::collections::BTreeSet;

use serde_json::{Value as Json, json};
use verbatim_world::c::{
    Handle, Text, verbatim_world_call, verbatim_world_close, verbatim_world_free,
    verbatim_world_open,
};
use verbatim_world::format::{
    Action, ElementId, Hwnd, ObjectId, Span, Subject, Unit, Value, WorldTime,
};
use verbatim_world::{
    Access, Ancestor, CacheRequest, Cached, CachedFrom, Condition, Deed, Endpoint, Range, Read,
    ReadTimes, Server, SimTime, Walk, World,
};

const WORLD: &str = include_str!("worlds/notepad.jsonl");

/// Takes a text the library returned.
fn take(text: Text) -> String {
    // SAFETY: the library's text is this many readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(text.start, text.length) }.to_vec();
    // SAFETY: it came from the library, and is freed once.
    unsafe { verbatim_world_free(text) };
    String::from_utf8(bytes).expect("UTF-8")
}

/// Opens a world through C: its server, and why there is none.
fn open(world: &str) -> (*mut Handle, String) {
    let mut server = std::ptr::null_mut();
    // SAFETY: `world` is readable and `server` writable.
    let error = unsafe { verbatim_world_open(world.as_ptr(), world.len(), &raw mut server) };
    (server, take(error))
}

/// A replay open through both interfaces.
struct Both {
    rust: Server,
    c: *mut Handle,
    read: BTreeSet<&'static str>,
}

impl Drop for Both {
    fn drop(&mut self) {
        // SAFETY: `open` opened it, and nothing calls it after this.
        unsafe { verbatim_world_close(self.c) };
    }
}

impl Both {
    fn new() -> Self {
        let (c, error) = open(WORLD);
        assert_eq!(error, "");
        Self {
            rust: Server::new(World::load(WORLD).expect("the world loads")),
            c,
            read: BTreeSet::new(),
        }
    }

    fn call(&self, call: &str) -> Json {
        // SAFETY: the server is open, and `call` is readable.
        let reply = unsafe { verbatim_world_call(self.c, call.as_ptr(), call.len()) };
        serde_json::from_str(&take(reply)).expect("JSON")
    }

    /// Makes `call` through C, and requires what Rust answered.
    #[track_caller]
    fn same(&self, call: &Json, rust: &impl serde::Serialize) {
        let rust = serde_json::to_value(rust).expect("an answer is JSON");
        assert_eq!(
            self.call(&call.to_string()),
            json!({ "answer": rust }),
            "{call}"
        );
    }
}

/// Makes each read through both: its method, then its name and arguments.
macro_rules! both {
    ($both:ident, $now:expr; $($name:ident($($arg:ident: $value:expr),*);)*) => {$(
        let read = json!({ stringify!($name): { $(stringify!($arg): $value),* } });
        let rust = $both.rust.$name(SimTime($now), $($value),*);
        $both.read.insert(stringify!($name));
        $both.same(&json!({ "read": [$now, read] }), &rust);
    )*};
}

fn id(name: &str) -> ElementId {
    ElementId(name.to_owned())
}

fn text(text: &str) -> String {
    text.to_owned()
}

fn read_everything(both: &mut Both, now: u64) {
    let range = |from, to| Range {
        element: id("document"),
        text: ReadTimes(WorldTime(0), WorldTime(0)),
        span: Span(from, to),
    };
    let request = || CacheRequest {
        properties: BTreeSet::from([text("Name")]),
        patterns: BTreeSet::from([text("Text")]),
    };
    let cached = || Cached {
        element: id("document"),
        from: CachedFrom::Read(ReadTimes(WorldTime(0), WorldTime(0))),
        request: request(),
    };
    let dialog = || ObjectId {
        hwnd: Hwnd(32),
        object: -4,
        child: 0,
    };
    let in_window = || {
        Condition::Not(Box::new(Condition::Property {
            name: text("NativeWindowHandle"),
            value: Value::I4(31),
        }))
    };
    both! { both, now;
        header();
        root();
        focused();
        element_from_window(hwnd: Hwnd(31));
        element_read_ends(element: id("document"));
        runtime_id(element: id("document"));
        same_element(one: id("document"), other: id("link"));
        property(element: id("document"), name: text("Name"), access: Access::Plain);
        property(element: id("link"), name: text("Name"), access: Access::Remote);
        property(element: id("link"), name: text("HelpText"), access: Access::IgnoreDefault);
        pattern(element: id("link"), name: text("Text"));
        build_cache(element: id("document"), request: request());
        event_sender(event: 0, request: request());
        cached_property(cached: cached(), name: text("Name"), access: Access::IgnoreDefault);
        cached_pattern(cached: cached(), name: text("Text"));
        walk(element: id("link"), to: Walk::Parent, view: in_window());
        document_range(element: id("document"));
        selection(element: id("document"));
        supported_text_selection(element: id("document"));
        visible_ranges(element: id("document"));
        caret(element: id("document"));
        text(range: range(8, 15), most: None::<u32>);
        text(range: range(8, 15), most: Some(3));
        compare_endpoints(range: range(0, 4), end: Endpoint::Start,
            other: range(4, 7), other_end: Endpoint::End);
        expand(range: range(5, 5), unit: Unit::Word);
        expand(range: range(9, 9), unit: Unit::Page);
        expand(range: range(5, 5), unit: Unit::Page);
        move_range(range: range(5, 5), unit: Unit::Line, count: 1);
        move_endpoint(range: range(5, 5), end: Endpoint::End, unit: Unit::Character, count: -1);
        set_endpoint(range: range(0, 4), end: Endpoint::Start,
            other: range(4, 7), other_end: Endpoint::End);
        attribute(range: range(7, 9), name: text("FontWeight"));
        enclosing_element(range: range(8, 9));
        range_children(range: range(0, 15));
        window(hwnd: Hwnd(31));
        is_window(hwnd: Hwnd(31));
        desktop_window();
        foreground_window();
        gui_thread(tid: 604);
        window_parent(hwnd: Hwnd(32));
        window_ancestor(hwnd: Hwnd(32), which: Ancestor::RootOwner);
        is_child(parent: Hwnd(30), hwnd: Hwnd(31));
        message(hwnd: Hwnd(31), msg: 176, wparam: 0, lparam: 0, sent: None::<Vec<u8>>);
        process(pid: 8120);
        input_desktop();
        clipboard();
        object(object: dialog());
        object_read_ends(object: dialog());
        object_parent(object: dialog());
        object_children(object: dialog());
        object_focus(object: dialog());
    }
}

#[test]
fn both_interfaces_answer_alike() {
    let mut both = Both::new();
    read_everything(&mut both, 0);
    for (at, released) in [(1_000_400, false), (1_001_200, true)] {
        let key = || Deed::Pass {
            vk: 40,
            extended: true,
            released,
        };
        let rust = both.rust.did(SimTime(at), key());
        both.same(&json!({ "did": [at, key()] }), &rust);
    }
    // After the key's reaction.
    read_everything(&mut both, 1_999_999);
    assert_eq!(both.read, Read::NAMES.iter().copied().collect());

    let now = SimTime(6_000_000);
    let wrong = || Deed::Act(Action::Invoke(Subject::Element(id("link"))));
    let rust = both.rust.did(now, wrong());
    both.same(&json!({ "did": [now, wrong()] }), &rust);
    loop {
        let rust = both.rust.next_due(now);
        both.same(&json!({ "next_due": now }), &rust);
        let rust = both.rust.next(now);
        both.same(&json!({ "next": now }), &rust);
        if rust.is_none() {
            break;
        }
    }
    both.rust.finish(now);
    both.same(&json!({ "finish": now }), &Json::Null);
    assert_ne!(both.rust.misses(), []);
    both.same(&json!("misses"), &both.rust.misses());
}

#[test]
fn a_bad_world_and_a_bad_call_say_why() {
    let (server, error) = open("{}");
    assert!(server.is_null());
    assert_eq!(
        error,
        "the first line is not a header: missing field `header` at line 1 column 2"
    );

    let reply = Both::new().call(r#"{"read":[0,{"colour":{}}]}"#);
    let why = reply["bad_call"].as_str().expect("a bad call");
    // Every call the world answers is named.
    let unknown = "unknown variant `colour`, expected one of `header`, `root`, `focused`, `element_from_window`, `element_read_ends`, `runtime_id`, `same_element`, `property`, `pattern`, `build_cache`, `event_sender`, `cached_property`, `cached_pattern`, `walk`, `document_range`, `selection`, `supported_text_selection`, `visible_ranges`, `caret`, `text`, `compare_endpoints`, `expand`, `move_range`, `move_endpoint`, `set_endpoint`, `attribute`, `enclosing_element`, `range_children`, `window`, `is_window`, `desktop_window`, `foreground_window`, `gui_thread`, `window_parent`, `window_ancestor`, `is_child`, `message`, `process`, `input_desktop`, `clipboard`, `object`, `object_read_ends`, `object_parent`, `object_children`, `object_focus` at line 1 column 20";
    assert_eq!(why, unknown);
}
