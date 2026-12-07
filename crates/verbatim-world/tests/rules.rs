//! The server's rules for overlapping reads, a reader's own actions and
//! facts that went stale, each over a world of a few lines. Times are in
//! microseconds.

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
use std::fmt::Write;

use serde_json::{Value as Json, json};
use verbatim_world::format::{Action, ElementId, Hwnd, ObjectId, Span, Subject};
use verbatim_world::{
    Access, Ancestor, CacheRequest, Condition, Deed, Server, SimTime, Walk, What, World,
};

const EXPLORER: &str = include_str!("worlds/explorer.jsonl");

/// A replay of these lines after a header.
fn open(lines: &[Json]) -> Server {
    let mut world = EXPLORER.lines().next().expect("a header").to_owned();
    for line in lines {
        world.push('\n');
        world.push_str(&line.to_string());
    }
    Server::new(World::load(&world).expect("the world loads"))
}

/// A read of `box` that found `value`.
fn element(t0: u64, t1: u64, value: &str) -> Json {
    json!({"element": {"t0": t0, "t1": t1, "id": "box", "runtime_id": [1],
        "view": {"control": true, "content": true}, "raw_parent": "none",
        "raw_children": {"complete": true, "items": []}, "patterns": {},
        "props": {"Name": {"plain": {"text": value}, "ex": {"text": value}}}}})
}

fn text(t0: u64, t1: u64, content: &str) -> Json {
    json!({"text": {"t0": t0, "t1": t1, "element": "box", "model": "uia",
        "content": content, "runs": [], "selection": {"complete": false, "items": []},
        "caret": "unrecorded", "visible": {"complete": false, "items": []},
        "boundaries": {}, "end": "reachable", "embedded": {"complete": true, "items": []}}})
}

fn step(t: u64, n: u32, until: &str) -> Json {
    json!({"step": {"t": t, "n": n, "part": "body", "action": "press", "target": "x",
        "until": until}})
}

/// A key's press, or its release for flags 0x80.
fn key(t: u64, passed: u64, vk: u16, flags: u32) -> Json {
    json!({"key": {"t": t, "vk": vk, "scan": 0, "flags": flags, "injected": true, "chars": "",
        "toggled": null, "passed": passed}})
}

/// The recorded reader set the focus to `box`, which reported it at `event`.
fn set_focus(t: u64, event: u64) -> Json {
    json!({"act": {"t": t, "action": {"set_focus": {"element": "box"}}, "event": event}})
}

fn event(t: u64, sender: &str) -> Json {
    json!({"event": {"t": t, "kind": {"uia": {"signal": {"event": "AutomationFocusChanged"},
        "sender": sender, "cached": {}, "patterns": {}}}}})
}

fn pass(server: &mut Server, now: u64, vk: u16, released: bool) -> Json {
    let deed = Deed::Pass {
        vk,
        extended: false,
        released,
    };
    json!(server.did(SimTime(now), deed))
}

fn focus(server: &mut Server, now: u64) -> Json {
    let subject = Subject::Element(ElementId("box".to_owned()));
    json!(server.did(SimTime(now), Deed::Act(Action::SetFocus(subject))))
}

fn name(server: &mut Server, now: u64) -> Json {
    let id = ElementId("box".to_owned());
    json!(server.property(SimTime(now), id, "Name".to_owned(), Access::Plain))
}

/// When each event by `now` was due.
fn events(server: &mut Server, now: u64) -> Vec<u64> {
    std::iter::from_fn(|| server.next(SimTime(now)))
        .filter(|due| matches!(due.what, What::Event(..)))
        .map(|due| due.at.0)
        .collect()
}

fn ok() -> Json {
    json!({"Ok": null})
}

#[test]
fn of_overlapping_reads_the_one_that_ended_last_answers() {
    let mut server = open(&[
        element(100, 200, "new"),
        element(110, 120, "old"),
        text(110, 120, "old"),
        text(100, 200, "new"),
    ]);
    for now in [105, 110, 115, 120, 200, 500] {
        assert_eq!(
            name(&mut server, now),
            json!({"Ok": {"text": "new"}}),
            "{now}"
        );
        let id = ElementId("box".to_owned());
        let range = server.document_range(SimTime(now), id).expect("a text");
        let text = server.text(SimTime(now), range, None);
        assert_eq!(json!(text), json!({"Ok": "new"}), "{now}");
    }
}

/// Notepad's world with another read of the document over this time, which
/// found the caret at 8.
fn notepad(t0: u64, t1: u64) -> Server {
    let notepad = include_str!("worlds/notepad.jsonl");
    let mut world = notepad.to_owned();
    for line in notepad.lines() {
        let mut line: Json = serde_json::from_str(line).expect("a line");
        for kind in ["element", "text"] {
            let of = if kind == "text" { "element" } else { "id" };
            if line[kind][of] == "document" && line[kind]["t0"] == 0 {
                line[kind]["t0"] = json!(t0);
                line[kind]["t1"] = json!(t1);
                // What the recorder read at say-all's first event.
                let mut first = line.clone();
                first[kind]["t0"] = json!(3_102_000);
                first[kind]["t1"] = json!(3_102_000);
                writeln!(world, "{first}").expect("a string takes it");
                if kind == "text" {
                    line[kind]["caret"]["is"]["at"] = json!(8);
                }
                writeln!(world, "{line}").expect("a string takes it");
            }
        }
    }
    Server::new(World::load(&world).expect("the world loads"))
}

fn caret(server: &mut Server, now: u64) -> Json {
    let caret = server.caret(SimTime(now), ElementId("document".to_owned()));
    json!(caret.map(|caret| caret.map(|caret| caret.at)))
}

#[test]
fn a_caret_read_before_its_key_is_passed_has_the_caret_before_it() {
    let mut server = notepad(1_000_000, 1_000_500);
    assert_eq!(caret(&mut server, 1_000_100), json!({"Ok": 0}));
    let down = Deed::Pass {
        vk: 40,
        extended: true,
        released: false,
    };
    assert_eq!(server.did(SimTime(1_000_400), down), Ok(()));
    assert_eq!(caret(&mut server, 1_000_400), json!({"Ok": 8}));
    assert_eq!(server.misses(), []);
}

#[test]
fn another_windows_event_before_a_key_hides_nothing() {
    let mut server = notepad(999_500, 1_001_000);
    let document = ElementId("document".to_owned());
    let name = server.property(
        SimTime(1_000_100),
        document,
        "Name".to_owned(),
        Access::Plain,
    );
    assert_eq!(json!(name), json!({"Ok": {"text": "Text editor"}}));
    assert_eq!(caret(&mut server, 1_000_100), json!({"Ok": 0}));
}

#[test]
fn a_read_before_say_all_moves_the_caret_has_the_caret_before_it() {
    let mut server = notepad(3_999_800, 4_000_300);
    let first = Action::SelectText {
        element: ElementId("document".to_owned()),
        span: Span(0, 0),
    };
    assert_eq!(server.did(SimTime(3_100_000), Deed::Act(first)), Ok(()));
    assert_eq!(caret(&mut server, 3_999_900), json!({"Ok": 0}));
}

/// Typing "he": the read that found "he" began before the second key.
#[test]
fn a_value_older_than_its_elements_event_is_a_miss() {
    let mut server = open(&[
        element(0, 0, ""),
        key(90, 100, 72, 0),
        event(150, "box"),
        key(190, 200, 69, 0),
        element(150, 300, "he"),
    ]);
    assert_eq!(pass(&mut server, 100, 72, false), ok());
    assert_eq!(name(&mut server, 149), json!({"Ok": {"text": ""}}));
    assert_eq!(name(&mut server, 180), json!({"Err": {"miss": "stale"}}));
    let root = json!(server.root(SimTime(180)));
    assert_eq!(root, json!({"Err": {"miss": "stale"}}));
    assert_eq!(pass(&mut server, 200, 69, false), ok());
    assert_eq!(name(&mut server, 200), json!({"Ok": {"text": "he"}}));
}

#[test]
fn a_press_has_its_reaction_whenever_its_release_comes() {
    let mut server = open(&[
        key(1000, 1000, 40, 0),
        key(1500, 1500, 40, 0x80),
        event(5000, "box"),
    ]);
    assert_eq!(pass(&mut server, 1000, 40, false), ok());
    assert_eq!(events(&mut server, 59_999), [5000]);
    assert_eq!(pass(&mut server, 60_000, 40, true), ok());
    server.finish(SimTime(60_000));
    assert_eq!(server.misses(), []);
}

#[test]
fn an_action_and_a_key_may_come_in_either_order() {
    let mut server = open(&[
        key(1000, 1000, 40, 0),
        set_focus(1400, 5000),
        key(1500, 1500, 40, 0x80),
        event(5000, "box"),
    ]);
    assert_eq!(pass(&mut server, 1000, 40, false), ok());
    assert_eq!(pass(&mut server, 1500, 40, true), ok());
    assert_eq!(focus(&mut server, 1600), ok());
    assert_eq!(events(&mut server, 9999), [5200]);
}

#[test]
fn a_key_passed_after_the_next_step_began_may_be_passed_before() {
    let mut server = open(&[
        step(1000, 1, "next"),
        key(1000, 1400, 65, 0),
        step(1200, 2, "handled"),
        key(1200, 1600, 66, 0),
        event(2000, "box"),
    ]);
    assert_eq!(pass(&mut server, 1100, 65, false), ok());
    assert_eq!(pass(&mut server, 1250, 66, false), ok());
    // 400 after the second key as recorded, and 600 after the first.
    assert_eq!(events(&mut server, 9999), [1700]);
}

#[test]
fn only_its_own_event_makes_an_action_late() {
    let lines = [
        set_focus(1000, 5000),
        event(1050, "other"),
        event(5000, "box"),
    ];
    let mut server = open(&lines);
    assert_eq!(focus(&mut server, 1060), ok());
    assert_eq!(events(&mut server, 9999), [1110, 5060]);

    let mut server = open(&lines);
    assert_eq!(focus(&mut server, 5000), json!({"Err": "too_late"}));
}

#[test]
fn a_second_key_leaves_the_first_ones_reaction_its_delay() {
    let mut server = open(&[
        key(1000, 1000, 65, 0),
        event(5000, "box"),
        key(6000, 6000, 66, 0),
        event(7000, "box"),
    ]);
    assert_eq!(pass(&mut server, 19_990, 65, false), ok());
    assert_eq!(pass(&mut server, 20_000, 66, false), ok());
    assert_eq!(events(&mut server, 99_999), [23_990, 25_990]);
}

#[test]
fn a_child_list_older_than_a_childs_going_is_a_miss() {
    let mut server = Server::new(World::load(EXPLORER).expect("the world loads"));
    for view in [Condition::All, Condition::Control] {
        let more = ElementId("more".to_owned());
        let next = server.walk(SimTime(2_001_500), more, Walk::Next, view);
        assert_eq!(json!(next), json!({"Err": {"miss": "stale"}}));
    }
}

#[test]
fn whatever_names_something_that_went_or_moved_is_a_miss() {
    let child = |t: u64, id: &str, parent: &str| {
        let mut line = element(t, t, "");
        line["element"]["id"] = json!(id);
        line["element"]["raw_parent"] = json!({"is": parent});
        line
    };
    let mut list = element(1, 1, "");
    list["element"]["raw_children"]["items"] = json!(["one"]);
    let mut server = open(&[
        list,
        child(1, "one", "box"),
        // Read after the list, which lacks it.
        child(10, "two", "box"),
        json!({"gone": {"t": 20, "what": {"element": "two"}}}),
        child(30, "one", "elsewhere"),
        json!({"focus": {"t": 40, "id": "one"}}),
        json!({"gone": {"t": 50, "what": {"element": "one"}}}),
        child(60, "one", "box"),
        json!({"gone": {"t": 70, "what": {"element": "box"}}}),
    ]);
    let stale = json!({"Err": {"miss": "stale"}});
    let mut walk = |now, from: &str, to| {
        let from = ElementId(from.to_owned());
        json!(server.walk(SimTime(now), from, to, Condition::All))
    };
    assert_eq!(walk(9, "box", Walk::FirstChild), json!({"Ok": "one"}));
    assert_eq!(walk(10, "box", Walk::FirstChild), stale);
    assert_eq!(walk(20, "box", Walk::FirstChild), json!({"Ok": "one"}));
    assert_eq!(walk(30, "box", Walk::FirstChild), stale);
    assert_eq!(walk(69, "one", Walk::Parent), json!({"Ok": "box"}));
    assert_eq!(walk(70, "one", Walk::Parent), stale);
    assert_eq!(json!(server.focused(SimTime(49))), json!({"Ok": "one"}));
    assert_eq!(json!(server.focused(SimTime(50))), stale);

    let dialog = |object| ObjectId {
        hwnd: Hwnd(32),
        object,
        child: 0,
    };
    let button = ObjectId {
        child: 1,
        ..dialog(-4)
    };
    let button = json!({"gone": {"t": 5, "what": {"object": button}}});
    let gone = json!({"gone": {"t": 5, "what": {"object": dialog(0)}}});
    let window = json!({"gone": {"t": 5, "what": {"window": 30}}});
    let world = format!(
        "{}{gone}\n{button}\n{window}\n",
        include_str!("worlds/notepad.jsonl")
    );
    let mut server = Server::new(World::load(&world).expect("the world loads"));
    let now = SimTime(5);
    assert_eq!(json!(server.object_parent(now, dialog(-4))), stale);
    assert_eq!(json!(server.object_children(now, dialog(-4))), stale);
    assert_eq!(json!(server.window_parent(now, Hwnd(31))), stale);
    let root = server.window_ancestor(now, Hwnd(31), Ancestor::Root);
    assert_eq!(json!(root), stale);
    assert_eq!(json!(server.is_child(now, Hwnd(10), Hwnd(31))), stale);
    assert_eq!(json!(server.foreground_window(now)), stale);
}

#[test]
fn a_thread_is_judged_by_itself_once_the_foreground_window_went() {
    let mut server = Server::new(World::load(EXPLORER).expect("the world loads"));
    let mut thread = |tid| json!(server.gui_thread(SimTime(2_001_500), tid));
    assert_eq!(thread(604), json!({"Err": {"miss": "never_recorded"}}));
    assert_eq!(thread(4400), json!({"Err": {"miss": "stale"}}));
}

#[test]
fn a_message_is_told_apart_by_the_structure_it_sends() {
    let message = |t, item: u8, text: u8| {
        json!({"message": {"t": t, "hwnd": 1, "msg": 4414, "wparam": 0, "lparam": 0,
            "sent": [item], "answer": 1, "buffer": [text]}})
    };
    let mut server = open(&[message(0, 1, 65), message(1, 2, 66)]);
    let mut read = |item: u8| {
        let answer = server.message(SimTime(9), Hwnd(1), 4414, 0, 0, Some(vec![item]));
        answer.map(|answer| answer.buffer)
    };
    assert_eq!(read(1), Ok(Some(vec![65])));
    assert_eq!(read(2), Ok(Some(vec![66])));
}

/// An edit control's selection read before its window told the selection
/// moved is stale from that event on, since the control can close before
/// it is read again; its other messages stand.
#[test]
fn a_selection_read_before_its_windows_selection_event_is_stale() {
    const EM_GETSEL: u32 = 176;
    const WM_GETTEXT: u32 = 13;
    let message = |msg: u32, answer: u64| {
        json!({"message": {"t": 0, "ended": 10, "hwnd": 1, "msg": msg, "wparam": 0,
            "lparam": 0, "sent": null, "answer": answer, "buffer": null}})
    };
    let selected = json!({"event": {"t": 50, "kind": {"win": {"event": 0x8014,
        "object": {"hwnd": 1, "object": -4, "child": 0}, "thread": 2, "time": 0}}}});
    let world = [message(EM_GETSEL, 7), message(WM_GETTEXT, 90), selected];
    let ask = |now, msg| {
        let mut server = open(&world);
        let answer = server.message(SimTime(now), Hwnd(1), msg, 0, 0, None);
        json!(answer.map(|answer| answer.answer))
    };
    assert_eq!(ask(40, EM_GETSEL), json!({"Ok": 7}));
    assert_eq!(ask(60, EM_GETSEL), json!({"Err": {"miss": "stale"}}));
    assert_eq!(ask(60, WM_GETTEXT), json!({"Ok": 90}));
}

#[test]
fn an_events_cache_holds_only_what_arrived_with_it() {
    let mut server = open(&[element(100, 200, "later"), event(100, "box")]);
    let request = CacheRequest {
        properties: BTreeSet::from(["Name".to_owned()]),
        patterns: BTreeSet::from(["Text".to_owned()]),
    };
    let now = SimTime(100);
    let sender = server.event_sender(now, 0, request).expect("a sender");
    let text = server.cached_pattern(now, sender.clone(), "Text".to_owned());
    assert_eq!(
        json!(text),
        json!({"Err": {"miss": "pattern_not_recorded"}})
    );
    let name = server.cached_property(now, sender, "Name".to_owned(), Access::Plain);
    assert_eq!(
        json!(name),
        json!({"Err": {"miss": "property_not_recorded"}})
    );
}

#[test]
fn a_text_read_without_its_ranges_misses_them() {
    let mut server = open(&[element(0, 0, ""), text(0, 0, "words")]);
    let id = || ElementId("box".to_owned());
    let unread = json!({"Err": {"miss": "list_incomplete"}});
    assert_eq!(json!(server.visible_ranges(SimTime(0), id())), unread);
    assert_eq!(json!(server.selection(SimTime(0), id())), unread);
    let caret = server.caret(SimTime(0), id());
    assert_eq!(json!(caret), json!({"Err": {"miss": "link_not_recorded"}}));
}

#[test]
fn caches_and_ranges_keep_the_read_they_were_made_from() {
    let mut server = open(&[
        element(0, 0, "old"),
        text(20, 20, "old"),
        element(10, 300, "new"),
        text(10, 300, "new"),
        key(190, 200, 69, 0),
    ]);
    let id = || ElementId("box".to_owned());
    let request = CacheRequest {
        properties: BTreeSet::from(["Name".to_owned()]),
        patterns: BTreeSet::new(),
    };
    let now = SimTime(100);
    let cached = server.build_cache(now, id(), request).expect("a cache");
    let range = server.document_range(now, id()).expect("a text");
    assert_eq!(pass(&mut server, 200, 69, false), ok());
    assert_eq!(name(&mut server, 200), json!({"Ok": {"text": "new"}}));
    let now = SimTime(200);
    let name = server.cached_property(now, cached, "Name".to_owned(), Access::Plain);
    assert_eq!(json!(name), json!({"Ok": {"text": "old"}}));
    let text = server.text(now, range, None);
    assert_eq!(json!(text), json!({"Err": {"miss": "text_changed"}}));
}

/// A fact with one time has its read's end too: the window's title and the
/// focus were read after the second key.
#[test]
fn a_window_or_a_focus_read_after_the_next_key_is_not_served_before_it() {
    let window = |t: u64, ended: u64, text: &str| {
        json!({"window": {"t": t, "ended": ended,
        "hwnd": 7, "class": "a", "text": text, "style": 0, "exstyle": 0, "control_id": 0,
        "parent": null, "owner": null, "pid": 9, "tid": 9, "visible": true, "enabled": true,
        "rect": [0, 0, 0, 0], "hung": false, "uia_server_side": false, "ghost": null}})
    };
    let focus = |t: u64, ended: u64, id: &str| json!({"focus": {"t": t, "ended": ended, "id": id}});
    let mut server = open(&[
        element(0, 0, "one"),
        window(0, 0, "first"),
        focus(0, 0, "box"),
        key(90, 100, 72, 0),
        key(190, 200, 69, 0),
        window(150, 300, "second"),
        focus(150, 300, "other"),
    ]);
    assert_eq!(pass(&mut server, 100, 72, false), ok());
    let mut title = |now| {
        server
            .window(SimTime(now), Hwnd(7))
            .map(|window| window.text)
    };
    assert_eq!(title(180), Ok("first".to_owned()));
    assert_eq!(json!(server.focused(SimTime(180))), json!({"Ok": "box"}));
    assert_eq!(pass(&mut server, 200, 69, false), ok());
    let title = server
        .window(SimTime(200), Hwnd(7))
        .map(|window| window.text);
    assert_eq!(title, Ok("second".to_owned()));
}

#[test]
fn an_objects_own_event_makes_its_earlier_read_stale() {
    let notepad = include_str!("worlds/notepad.jsonl");
    let dialog = ObjectId {
        hwnd: Hwnd(32),
        object: 0,
        child: 0,
    };
    let old = notepad.lines().find(|line| line.starts_with(r#"{"msaa""#));
    let spanning = old
        .expect("the dialog")
        .replace(r#""t1":0"#, r#""t1":1000500"#);
    let event = json!({"event": {"t": 500, "kind": {"win": {"event": 32780, "object": dialog,
        "thread": 1, "time": 0}}}});
    let world = format!("{notepad}{spanning}\n{event}\n");
    let mut server = Server::new(World::load(&world).expect("the world loads"));
    let read = json!({"Ok": {"default_action": "empty", "description": "empty", "help": "empty",
        "location": {"i4s": [100, 100, 200, 100]}, "name": {"text": "Find"}, "role": {"i4": 9},
        "shortcut": "empty", "states": {"i4": 1_048_576}, "value": "empty"}});
    assert_eq!(json!(server.object(SimTime(499), dialog)), read);
    let object = json!(server.object(SimTime(500), dialog));
    assert_eq!(object, json!({"Err": {"miss": "stale"}}));
}

/// A read dated by an event before `box`'s focus event, whose calls began
/// at `began`, and a later read that spans a key not passed yet.
fn focused_box(began: u64, sender: &str) -> Server {
    let mut read = element(100, 310, "a");
    read["element"]["began"] = json!(began);
    open(&[
        read,
        json!({"focus": {"t": 100, "ended": 310, "id": "box"}}),
        event(200, sender),
        key(450, 500, 40, 0),
        element(400, 600, "b"),
        json!({"focus": {"t": 400, "ended": 600, "id": "box"}}),
    ])
}

/// File Explorer's item was read once it had the focus, with the calls after
/// its focus event.
#[test]
fn an_event_before_a_reads_calls_leaves_it_fresh() {
    let mut server = focused_box(300, "box");
    assert_eq!(name(&mut server, 550), json!({"Ok": {"text": "a"}}));
    let mut server = focused_box(150, "box");
    assert_eq!(name(&mut server, 550), json!({"Err": {"miss": "stale"}}));
}

#[test]
fn the_focus_is_still_where_its_own_event_says_it_is() {
    let mut server = focused_box(300, "box");
    assert_eq!(json!(server.focused(SimTime(550))), json!({"Ok": "box"}));
    let mut server = focused_box(300, "other");
    let focused = json!(server.focused(SimTime(550)));
    assert_eq!(focused, json!({"Err": {"miss": "stale"}}));
}

/// A step 1 that holds a key from 300 to 690.
fn held_step() -> [Json; 2] {
    let hold = json!({"step": {"t": 300, "n": 1, "part": "body", "action": "hold",
        "target": "downarrow 3", "until": "handled"}});
    let end = json!({"end": {"t": 690, "n": 1, "evidence_t": 400, "handled_t": 500}});
    [hold, end]
}

/// The recorder's read at step 1's end began at `t`.
fn resumed(t: u64) -> Json {
    json!({"resumed": {"t": t, "n": 1}})
}

/// The recorder reads nothing while a key is held, and reads `box` again
/// at the step's end, at 700.
#[test]
fn what_changed_in_a_held_step_is_known_only_from_its_end() {
    let [hold, end] = held_step();
    let (before, after) = (element(100, 110, "a"), element(700, 710, "b"));
    let mut server = open(&[before, hold, event(400, "box"), end, resumed(700), after]);
    assert_eq!(name(&mut server, 350), json!({"Ok": {"text": "a"}}));
    assert_eq!(name(&mut server, 450), json!({"Err": {"miss": "stale"}}));
    assert_eq!(name(&mut server, 700), json!({"Ok": {"text": "b"}}));
}

/// The step's `end` is written before the recorder's read at its end
/// begins, so what raised an event in the step, or after its `end` and
/// before that read, stays stale until the read begins. That read writes
/// nothing of what it found unchanged, whose read before the step answers
/// once it began. An event after it is no news of the step.
#[test]
fn what_changed_in_a_held_step_is_stale_until_the_read_at_its_end() {
    let [hold, end] = held_step();
    let (before, after) = (element(100, 110, "a"), element(700, 710, "b"));
    let lines = [
        before.clone(),
        hold.clone(),
        event(400, "box"),
        end.clone(),
        resumed(700),
        after,
    ];
    let mut server = open(&lines);
    assert_eq!(name(&mut server, 695), json!({"Err": {"miss": "stale"}}));
    assert_eq!(name(&mut server, 710), json!({"Ok": {"text": "b"}}));
    let unchanged = [
        before.clone(),
        hold.clone(),
        event(400, "box"),
        end.clone(),
        resumed(700),
    ];
    let mut server = open(&unchanged);
    assert_eq!(name(&mut server, 695), json!({"Err": {"miss": "stale"}}));
    assert_eq!(name(&mut server, 705), json!({"Ok": {"text": "a"}}));
    let late = [
        before.clone(),
        hold.clone(),
        end.clone(),
        event(692, "box"),
        resumed(700),
    ];
    let mut server = open(&late);
    assert_eq!(name(&mut server, 695), json!({"Err": {"miss": "stale"}}));
    let mut server = open(&[before, hold, end, resumed(700), event(705, "box")]);
    assert_eq!(name(&mut server, 706), json!({"Ok": {"text": "a"}}));
}

/// The review's sequence: the recorder samples a process's exit at 692,
/// after the held step's `end` at 690 and before its read at the end begins
/// at 700. The recorder writes the `end` and the read in one write, so the
/// exit comes before the `end` in the file. That line is no read of what the
/// step changed.
#[test]
fn a_line_written_between_a_held_steps_end_and_its_read_is_not_that_read() {
    let [hold, end] = held_step();
    let exited = json!({"process": {"t": 692, "pid": 8156, "created": 1,
        "image": "C:\\Windows\\System32\\AtBroker.exe", "identity": "atbroker",
        "event": "exit", "helper": "absent", "product": "Windows", "version": "10",
        "architecture": "x64"}});
    let after = element(700, 710, "b");
    let lines = [
        element(100, 110, "a"),
        hold,
        event(400, "box"),
        exited,
        end,
        resumed(700),
        after,
    ];
    let mut server = open(&lines);
    assert_eq!(name(&mut server, 695), json!({"Err": {"miss": "stale"}}));
    assert_eq!(name(&mut server, 710), json!({"Ok": {"text": "b"}}));
}

/// The driver begins the next step 24 µs after a held step's `end`, and the
/// recorder's read at that end can begin after it: what the held step
/// changed stays stale until that read, in the next step too.
#[test]
fn a_held_step_holds_until_its_read_once_the_next_step_has_begun() {
    let [hold, end] = held_step();
    let lines = [
        element(100, 110, "a"),
        hold,
        event(400, "box"),
        end,
        step(714, 2, "handled"),
        resumed(790),
        element(790, 800, "b"),
    ];
    let mut server = open(&lines);
    assert_eq!(name(&mut server, 740), json!({"Err": {"miss": "stale"}}));
    assert_eq!(name(&mut server, 800), json!({"Ok": {"text": "b"}}));
}

/// A step that held a key and has no read at its end held to the
/// recording's end; a `resumed` line of a step that held no key is refused.
#[test]
fn a_held_step_with_no_read_at_its_end_holds_to_the_recordings_end() {
    let [hold, end] = held_step();
    let lines = [element(100, 110, "a"), hold, event(400, "box"), end];
    let mut server = open(&lines);
    assert_eq!(name(&mut server, 9000), json!({"Err": {"miss": "stale"}}));
    let mut world = EXPLORER.lines().next().expect("a header").to_owned();
    for line in [step(300, 1, "handled"), resumed(700)] {
        world.push('\n');
        world.push_str(&line.to_string());
    }
    let refused = World::load(&world).expect_err("a read at a pressed key's end");
    assert_eq!(
        refused.to_string(),
        "steps: a read at the end of step 1, which held no key before it"
    );
}
