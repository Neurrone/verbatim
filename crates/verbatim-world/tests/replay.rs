//! The server over small worlds written by hand: focus in File Explorer, a
//! caret key, a review key and say-all in Notepad, and console output.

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

use verbatim_world::format::{Action, ElementId, Hwnd, Line, Span, Unit, Value, WorldTime};
use verbatim_world::{
    Access, Ancestor, CacheRequest, Condition, Deed, Endpoint, LoadError, Missed, Range, ReadTimes,
    Refusal, Server, SimTime, Walk, What, Why, World,
};

const EXPLORER: &str = include_str!("worlds/explorer.jsonl");
const NOTEPAD: &str = include_str!("worlds/notepad.jsonl");
const CONSOLE: &str = include_str!("worlds/console.jsonl");

fn open(world: &str) -> Server {
    Server::new(World::load(world).expect("the world loads"))
}

fn id(name: &str) -> ElementId {
    ElementId(name.to_owned())
}

fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

fn miss<T>(why: Why) -> Result<T, Refusal> {
    Err(Refusal::Miss(why))
}

fn pass(vk: u16, extended: bool, released: bool) -> Deed {
    Deed::Pass {
        vk,
        extended,
        released,
    }
}

fn caret_to(at: u32) -> Deed {
    Deed::Act(Action::SelectText {
        element: id("document"),
        span: Span(at, at),
    })
}

/// Everything released by `now`: when, and its line's kind.
fn released(server: &mut Server, now: u64) -> Vec<(u64, &'static str)> {
    std::iter::from_fn(|| server.next(SimTime(now)))
        .map(|due| {
            let kind = match due.what {
                What::Event(..) => "event",
                What::Key(_) => "key",
                What::Step(_) => "step",
                What::End(_) => "end",
                What::Reader(_) => "reader",
            };
            (due.at.0, kind)
        })
        .collect()
}

/// Each miss's step and reason.
fn misses(server: &Server) -> Vec<(Option<u32>, Why)> {
    let misses = server.misses().iter();
    misses.map(|miss| (miss.step, miss.why.clone())).collect()
}

#[test]
fn focus_in_explorer_is_read_as_the_event_found_it() {
    let mut server = open(EXPLORER);
    assert_eq!(server.focused(SimTime(1_000_000)), Ok(id("more")));
    assert_eq!(
        released(&mut server, 1_000_000),
        [(1_000_000, "step"), (1_000_000, "key")]
    );
    assert_eq!(
        server.did(SimTime(1_000_100), pass(9, false, false)),
        Ok(())
    );
    let due = server.next_due(SimTime(1_000_100));
    assert_eq!(due, Some(SimTime(1_010_000)));

    let now = SimTime(1_010_000);
    let event = server.next(now).expect("the focus event is due");
    let What::Event(number, _) = event.what else {
        panic!("{event:?} is no event");
    };
    let request = CacheRequest {
        properties: BTreeSet::from(["Name", "HasKeyboardFocus"].map(str::to_owned)),
        patterns: BTreeSet::from(["Text".to_owned()]),
    };
    let sender = server.event_sender(now, number, request).expect("a sender");
    let mut cached =
        |name: &str| server.cached_property(now, sender.clone(), name.to_owned(), Access::Plain);
    // Only what came with the event, never the recorder's later read.
    assert_eq!(cached("Name"), Ok(text("Details (arriving)")));
    assert_eq!(cached("HasKeyboardFocus"), miss(Why::PropertyNotRecorded));
    assert_eq!(cached("ToggleToggleState"), miss(Why::NotCached));
    assert_eq!(
        server.cached_pattern(now, sender.clone(), "Text".to_owned()),
        Ok(false)
    );
    assert_eq!(server.focused(now), Ok(id("details")));
    let name = server.property(now, id("details"), "Name".to_owned(), Access::Plain);
    assert_eq!(name, Ok(text("Details")));
    // The recorder took 2 ms to read it, and so does the reader.
    let mut ends = |now| server.element_read_ends(SimTime(now), id("details"));
    assert_eq!(ends(1_010_000), Ok(SimTime(1_012_000)));
    assert_eq!(ends(1_013_000), Ok(SimTime(1_013_000)));

    // A cache never changes, not even when its element goes.
    let now = SimTime(2_001_000);
    let name = server.cached_property(now, sender, "Name".to_owned(), Access::Plain);
    assert_eq!(name, Ok(text("Details (arriving)")));
    let name = server.property(now, id("details"), "Name".to_owned(), Access::Plain);
    assert_eq!(name, Err(Refusal::Gone));
    assert_eq!(server.is_window(now, Hwnd(20)), Ok(false));
    let expected = [Why::PropertyNotRecorded, Why::NotCached];
    assert_eq!(misses(&server), expected.map(|why| (Some(1), why)));
}

#[test]
fn each_access_path_gets_its_own_value() {
    let mut server = open(EXPLORER);
    let mut read = |access| {
        let name = "ToggleToggleState".to_owned();
        server.property(SimTime(0), id("details"), name, access)
    };
    assert_eq!(read(Access::Plain), Ok(Value::I4(0)));
    assert_eq!(read(Access::IgnoreDefault), Ok(Value::NotSupported));
    assert_eq!(read(Access::Remote), Ok(Value::Empty));
}

#[test]
fn the_views_leave_out_what_windows_does() {
    let mut server = open(EXPLORER);
    let mut walk = |from, to, view: &Condition| {
        let found = server.walk(SimTime(0), id(from), to, view.clone());
        found.map(|found| found.map(|found| found.0))
    };
    let found = |name: &str| Ok(Some(name.to_owned()));
    let (raw, control, content) = (Condition::All, Condition::Control, Condition::Content);
    assert_eq!(walk("cabinet", Walk::FirstChild, &raw), found("layout"));
    assert_eq!(walk("cabinet", Walk::FirstChild, &control), found("more"));
    assert_eq!(walk("cabinet", Walk::LastChild, &control), found("status"));
    assert_eq!(walk("cabinet", Walk::LastChild, &content), found("details"));
    assert_eq!(walk("details", Walk::Next, &raw), Ok(None));
    assert_eq!(walk("details", Walk::Next, &control), found("status"));
    assert_eq!(walk("details", Walk::Next, &content), Ok(None));
    assert_eq!(walk("status", Walk::Previous, &control), found("details"));
    assert_eq!(walk("more", Walk::Parent, &raw), found("layout"));
    assert_eq!(walk("more", Walk::Parent, &content), found("cabinet"));
    assert_eq!(walk("layout", Walk::Normalize, &control), found("cabinet"));
    assert_eq!(walk("more", Walk::Normalize, &control), found("more"));

    let property = |value| Condition::Property {
        name: "NativeWindowHandle".to_owned(),
        value: Value::I4(value),
    };
    let window = Condition::Not(Box::new(property(0)));
    assert_eq!(walk("more", Walk::Normalize, &window), found("cabinet"));
    let either = Condition::Or(vec![property(10), property(99)]);
    assert_eq!(walk("more", Walk::Parent, &either), found("desktop"));
    let both = Condition::And(vec![window, property(99)]);
    assert_eq!(walk("more", Walk::Parent, &both), Ok(None));
    assert_eq!(walk("more", Walk::Normalize, &both), Err(Refusal::Gone));
}

#[test]
fn what_was_not_recorded_is_a_miss_that_names_the_read() {
    let mut server = open(EXPLORER);
    let now = SimTime(5);
    let read = server.property(now, id("more"), "HelpText".to_owned(), Access::Plain);
    assert_eq!(read, miss(Why::PropertyNotRecorded));
    let children = server.walk(now, id("desktop"), Walk::FirstChild, Condition::All);
    assert_eq!(children, miss(Why::ListIncomplete));
    assert_eq!(
        server.runtime_id(now, id("nobody")),
        miss(Why::NeverRecorded)
    );
    assert_eq!(
        server.pattern(now, id("more"), "Value".to_owned()),
        miss(Why::PatternNotRecorded)
    );
    assert_eq!(server.window(now, Hwnd(99)), miss(Why::NeverRecorded));
    let names: Vec<_> = (server.misses().iter())
        .map(|miss| serde_json::to_value(&miss.what).expect("a miss is JSON"))
        .collect();
    assert_eq!(
        names,
        [
            serde_json::json!({"read": {"property":
                {"element": "more", "name": "HelpText", "access": "plain"}}}),
            serde_json::json!({"read": {"walk":
                {"element": "desktop", "to": "first_child", "view": "all"}}}),
            serde_json::json!({"read": {"runtime_id": {"element": "nobody"}}}),
            serde_json::json!({"read": {"pattern": {"element": "more", "name": "Value"}}}),
            serde_json::json!({"read": {"window": {"hwnd": 99}}}),
        ]
    );
}

/// Passes the Down key and its release at `at` and `at + 800`, the recorded
/// 1,000,400 moved.
fn press_down(server: &mut Server, at: u64) {
    assert_eq!(server.did(SimTime(at), pass(40, true, false)), Ok(()));
    assert_eq!(server.did(SimTime(at + 800), pass(40, true, true)), Ok(()));
}

#[test]
fn a_caret_key_moves_the_caret_at_its_recorded_delay_from_the_pass() {
    // As recorded, held 5 ms longer, and passed at once.
    for at in [1_000_400, 1_005_400, 1_000_000] {
        let mut server = open(NOTEPAD);
        released(&mut server, 1_000_000);
        press_down(&mut server, at);
        let moved = at + 4_600;
        let mut caret = |now| {
            let caret = server.caret(SimTime(now), id("document"));
            caret.map(|caret| caret.expect("a caret").at)
        };
        assert_eq!((caret(moved - 1), caret(moved)), (Ok(0), Ok(8)));
        let events = released(&mut server, 1_999_999);
        let events: Vec<_> = events.into_iter().filter(|due| due.1 == "event").collect();
        assert_eq!(events, [(moved + 200, "event"), (moved + 300, "event")]);
        assert_eq!(misses(&server), []);
    }
}

#[test]
fn a_key_never_passed_holds_its_reaction_and_fails_its_step() {
    let mut server = open(NOTEPAD);
    released(&mut server, 1_999_999);
    let caret = server.caret(SimTime(1_999_999), id("document"));
    assert_eq!(caret.map(|caret| caret.expect("a caret").at), Ok(0));
    assert_eq!(
        server.next_due(SimTime(1_999_999)),
        Some(SimTime(2_000_000))
    );
    // The next step goes on without the events, and with the state after
    // them.
    assert_eq!(
        released(&mut server, 2_000_000),
        [(2_000_000, "step"), (2_000_000, "key")]
    );
    let caret = server.caret(SimTime(2_000_000), id("document"));
    assert_eq!(caret.map(|caret| caret.expect("a caret").at), Ok(8));
    assert_eq!(
        misses(&server),
        [(Some(1), Why::NotDone), (Some(1), Why::NotDone)]
    );
    assert_eq!(server.misses()[0].what, Missed::Deed(pass(40, true, false)));
}

#[test]
fn a_deed_the_recording_does_not_have_next_is_a_miss() {
    let mut server = open(NOTEPAD);
    let expected = Why::NotExpected(Some(pass(40, true, false)));
    let now = SimTime(1_000_000);
    assert_eq!(server.did(now, caret_to(0)), Err(expected.clone()));
    // The review key was kept, so the recording has nothing next.
    let now = SimTime(2_000_000);
    assert_eq!(
        server.did(now, pass(38, false, false)),
        Err(Why::NotExpected(None))
    );
    assert_eq!(
        misses(&server),
        [(Some(1), expected), (Some(2), Why::NotExpected(None))]
    );
}

#[test]
fn say_all_moves_the_caret_where_the_reader_does() {
    let mut server = open(NOTEPAD);
    press_down(&mut server, 1_000_400);
    released(&mut server, 3_000_000);
    // Earlier and later than recorded, each before its first event was due,
    // which comes its recorded 2 ms after.
    assert_eq!(server.did(SimTime(3_050_000), caret_to(0)), Ok(()));
    assert_eq!(released(&mut server, 3_999_999), [(3_052_000, "event")]);
    assert_eq!(server.did(SimTime(4_001_999), caret_to(8)), Ok(()));
    assert_eq!(released(&mut server, 4_999_999), [(4_003_999, "event")]);
    server.finish(SimTime(6_000_000));
    assert_eq!(misses(&server), []);
}

#[test]
fn a_reader_that_acts_late_or_not_at_all_fails_the_step() {
    let mut server = open(NOTEPAD);
    press_down(&mut server, 1_000_400);
    released(&mut server, 3_000_000);
    let late = server.did(SimTime(3_102_000), caret_to(0));
    assert_eq!(late, Err(Why::TooLate));
    assert_eq!(released(&mut server, 4_999_999), []);
    server.finish(SimTime(4_999_999));
    assert_eq!(
        misses(&server),
        [
            (Some(3), Why::TooLate),
            (Some(3), Why::NotDone),
            (Some(3), Why::NotDone)
        ]
    );
}

#[test]
fn review_reads_units_by_the_providers_boundaries() {
    let mut server = open(NOTEPAD);
    let now = SimTime(0);
    let document = server.document_range(now, id("document")).expect("a text");
    let at = |start, end| Range {
        span: Span(start, end),
        ..document.clone()
    };
    let mut moved = |from, unit, count| {
        let moved = server.move_range(now, from, unit, count);
        moved.map(|moved| (moved.range.span, moved.moved))
    };
    assert_eq!(moved(at(0, 4), Unit::Word, 1), Ok((Span(4, 7), 1)));
    // From inside a word a move counts from the word's start.
    assert_eq!(moved(at(5, 6), Unit::Word, -1), Ok((Span(0, 4), -1)));
    assert_eq!(moved(at(0, 4), Unit::Word, -1), Ok((Span(0, 4), 0)));
    assert_eq!(moved(at(0, 8), Unit::Line, 5), Ok((Span(8, 15), 1)));
    // The emoji is one character, and no caret passes the final mark.
    assert_eq!(moved(at(12, 12), Unit::Character, 9), Ok((Span(14, 14), 1)));
    assert_eq!(
        moved(at(0, 0), Unit::Paragraph, 1),
        miss(Why::UnitNotRecorded)
    );

    let mut expanded = |from, unit| server.expand(now, from, unit).map(|range| range.span);
    assert_eq!(expanded(at(5, 5), Unit::Word), Ok(Span(4, 7)));
    assert_eq!(expanded(at(15, 15), Unit::Line), Ok(Span(8, 15)));
    assert_eq!(expanded(at(2, 12), Unit::Word), Ok(Span(0, 4)));
    assert_eq!(expanded(at(0, 7), Unit::Word), miss(Why::ProviderDecides));

    let mut end = |end, unit, count| {
        let moved = server.move_endpoint(now, at(4, 7), end, unit, count);
        moved.map(|moved| (moved.range.span, moved.moved))
    };
    assert_eq!(end(Endpoint::End, Unit::Line, 9), Ok((Span(4, 15), 2)));
    assert_eq!(end(Endpoint::End, Unit::Word, -3), Ok((Span(0, 0), -2)));
    assert_eq!(end(Endpoint::Start, Unit::Line, 1), Ok((Span(8, 8), 1)));

    let mut read = |from, most| server.text(now, from, most);
    assert_eq!(read(at(8, 15), None), Ok("red 😀\r".to_owned()));
    assert_eq!(read(at(8, 15), Some(3)), Ok("red".to_owned()));
    assert_eq!(read(at(8, 15), Some(5)), miss(Why::SplitsCharacter));

    let mut weight = |from| server.attribute(now, from, "FontWeight".to_owned());
    assert_eq!(weight(at(0, 8)), Ok(Value::I4(400)));
    assert_eq!(weight(at(7, 9)), Ok(Value::Mixed));
    assert_eq!(weight(at(15, 15)), Ok(Value::I4(700)));
    let style = server.attribute(now, at(0, 8), "StyleId".to_owned());
    assert_eq!(style, miss(Why::AttributeNotRecorded));

    let mut enclosing = |from| server.enclosing_element(now, from);
    assert_eq!(enclosing(at(8, 10)), Ok(id("link")));
    assert_eq!(enclosing(at(8, 12)), Ok(id("document")));
    let mut children = |from| server.range_children(now, from);
    assert_eq!(children(at(0, 15)), Ok(vec![id("link")]));
    assert_eq!(children(at(8, 10)), Ok(vec![]));
}

#[test]
fn a_unit_outside_the_part_its_starts_were_read_in_is_a_miss() {
    // Three lines at 0, 9 and 16, of which the last two were read.
    let part = r#""line":{"part":{"span":[9,23],"starts":[9,16]}}"#;
    let mut server = open(&CONSOLE.replace(r#""line":{"starts":[0,9,16]}"#, part));
    let now = SimTime(150_000);
    let document = server.document_range(now, id("buffer")).expect("a text");
    let at = |start, end| Range {
        span: Span(start, end),
        ..document.clone()
    };
    let mut expanded = |from| {
        let range = server.expand(now, from, Unit::Line);
        range.map(|range| range.span)
    };
    assert_eq!(expanded(at(10, 10)), Ok(Span(9, 16)));
    assert_eq!(expanded(at(23, 23)), Ok(Span(16, 23)));
    assert_eq!(expanded(at(8, 8)), miss(Why::UnitNotRecorded));
    let mut moved = |from, count| {
        let moved = server.move_range(now, from, Unit::Line, count);
        moved.map(|moved| (moved.range.span, moved.moved))
    };
    assert_eq!(moved(at(16, 23), -1), Ok((Span(9, 16), -1)));
    assert_eq!(moved(at(16, 23), -2), miss(Why::UnitNotRecorded));
    assert_eq!(moved(at(2, 2), 1), miss(Why::UnitNotRecorded));
    // The part ends where the text does, so there is no more to read.
    assert_eq!(moved(at(16, 23), 1), Ok((Span(16, 23), 0)));
}

#[test]
fn a_property_left_out_is_the_worlds_default() {
    let defaults = r#""custom_annotations":{},"defaults":{"HelpText":{"plain":{"text":""},"ex":"not_supported"}}"#;
    let mut server = open(&EXPLORER.replace(r#""custom_annotations":{}"#, defaults));
    let mut help = |access| {
        let name = "HelpText".to_owned();
        server.property(SimTime(0), id("more"), name, access)
    };
    assert_eq!(help(Access::Plain), Ok(text("")));
    assert_eq!(help(Access::IgnoreDefault), Ok(Value::NotSupported));
    let help = "HelpText".to_owned();
    let request = CacheRequest {
        properties: [help.clone()].into(),
        patterns: [].into(),
    };
    let more = server.build_cache(SimTime(0), id("more"), request);
    let more = more.expect("a cache");
    let cached = server.cached_property(SimTime(0), more, help, Access::Plain);
    assert_eq!(cached, Ok(text("")));
}

#[test]
fn console_output_is_read_and_a_range_before_it_still_holds() {
    let mut server = open(CONSOLE);
    let buffer = || id("buffer");
    let old = server.document_range(SimTime(0), buffer()).expect("a text");
    assert_eq!(released(&mut server, 100_000), [(100_000, "event")]);
    let now = SimTime(100_000);
    let new = server.document_range(now, buffer()).expect("a text");
    let added = server
        .set_endpoint(now, new, Endpoint::Start, old.clone(), Endpoint::End)
        .expect("both hold");
    let visible = server.visible_ranges(now, buffer());
    assert_eq!(visible, Ok(vec![added.clone()]));
    assert_eq!(
        server.text(now, added, None),
        Ok("a.txt\r\nb.txt\r\n".to_owned())
    );
    // Once the console is cleared, where the old range went is unknown.
    let cleared = server.text(SimTime(200_000), old, None);
    assert_eq!(cleared, miss(Why::TextChanged));
}

#[test]
fn window_functions_answer_as_documented() {
    let mut server = open(NOTEPAD);
    let now = SimTime(0);
    let mut ancestor = |hwnd, which| server.window_ancestor(now, Hwnd(hwnd), which);
    assert_eq!(ancestor(31, Ancestor::Parent), Ok(Some(Hwnd(30))));
    assert_eq!(ancestor(31, Ancestor::Root), Ok(Some(Hwnd(30))));
    assert_eq!(ancestor(32, Ancestor::Root), Ok(Some(Hwnd(32))));
    assert_eq!(ancestor(32, Ancestor::RootOwner), Ok(Some(Hwnd(30))));
    assert_eq!(ancestor(30, Ancestor::Parent), Ok(Some(Hwnd(10))));
    assert_eq!(ancestor(10, Ancestor::Root), Ok(None));
    let mut parent = |hwnd| server.window_parent(now, Hwnd(hwnd));
    assert_eq!(parent(31), Ok(Some(Hwnd(30))));
    assert_eq!(parent(32), Ok(Some(Hwnd(30))));
    assert_eq!(parent(30), Ok(None));
    let mut child = |parent, hwnd| server.is_child(now, Hwnd(parent), Hwnd(hwnd));
    assert_eq!(child(30, 31), Ok(true));
    assert_eq!(child(30, 32), Ok(false));
    assert_eq!(child(10, 30), Ok(false));
    assert_eq!(server.is_window(now, Hwnd(0)), Ok(false));
    assert_eq!(server.desktop_window(now), Ok(Hwnd(10)));
    let mut focus = |tid| server.gui_thread(now, tid).map(|thread| thread.focus);
    assert_eq!(focus(0), Ok(Some(Hwnd(31))));
    assert_eq!(focus(8124), Ok(Some(Hwnd(31))));
    assert_eq!(focus(604), Ok(None));
    assert_eq!(focus(5), miss(Why::NeverRecorded));
}

/// An element line with a name and, unless it was read as a child, whether
/// it is off screen.
fn read_as(t0: u64, t1: u64, name: &str, offscreen: Option<bool>) -> String {
    let both = |value: String| format!(r#"{{"plain":{value},"ex":{value}}}"#);
    let name = both(format!(r#"{{"text":"{name}"}}"#));
    let (offscreen, unread) = match offscreen {
        Some(offscreen) => {
            let offscreen = both(format!(r#"{{"bool":{offscreen}}}"#));
            (format!(r#","IsOffscreen":{offscreen}"#), String::new())
        }
        None => (String::new(), r#","unread":["IsOffscreen"]"#.to_owned()),
    };
    format!(
        r#"{{"element":{{"t0":{t0},"t1":{t1},"id":"c","runtime_id":[1],"view":{{"control":true,"content":true}},"raw_parent":"unrecorded","raw_children":{{"complete":false,"items":[]}},"props":{{"Name":{name}{offscreen}}}{unread},"patterns":{{}}}}}}"#
    )
}

/// The review's sequence: an element written at 10 is read whole at 80, and
/// as a child at 50 after that. From 50 the child's read answers, and what
/// it did not ask for is what the read that ended last before it found,
/// whatever its date.
#[test]
fn an_unread_property_is_the_one_the_read_before_found() {
    let header = CONSOLE.lines().next().expect("a header");
    let lines = [
        read_as(10, 12, "c.txt", Some(true)),
        read_as(80, 82, "d.txt", Some(false)),
        read_as(50, 90, "d.txt", None),
    ];
    let mut server = open(&format!("{header}\n{}\n", lines.join("\n")));
    let mut read =
        |t, name: &str| server.property(SimTime(t), id("c"), name.to_owned(), Access::Plain);
    assert_eq!(read(30, "Name"), Ok(text("c.txt")));
    assert_eq!(read(30, "IsOffscreen"), Ok(Value::Bool(true)));
    assert_eq!(read(65, "Name"), Ok(text("d.txt")));
    assert_eq!(read(65, "IsOffscreen"), Ok(Value::Bool(false)));
    assert_eq!(read(85, "IsOffscreen"), Ok(Value::Bool(false)));
    // A child's read that ended before the later whole read began takes the
    // earlier one's.
    let lines = [
        read_as(10, 12, "c.txt", Some(true)),
        read_as(50, 60, "d.txt", None),
        read_as(80, 82, "d.txt", Some(false)),
    ];
    let mut server = open(&format!("{header}\n{}\n", lines.join("\n")));
    let offscreen = |server: &mut Server, t| {
        server.property(SimTime(t), id("c"), "IsOffscreen".to_owned(), Access::Plain)
    };
    assert_eq!(offscreen(&mut server, 65), Ok(Value::Bool(true)));
    assert_eq!(offscreen(&mut server, 85), Ok(Value::Bool(false)));
    // With no read before it, what a read did not ask for is a miss.
    let mut alone = open(&format!("{header}\n{}\n", read_as(50, 90, "d.txt", None)));
    assert_eq!(offscreen(&mut alone, 65), miss(Why::PropertyNotRecorded));
}

#[test]
fn a_world_is_refused_rather_than_repaired() {
    let header = CONSOLE.lines().next().expect("a header");
    let refused = |line: &str| {
        let world = format!("{header}\n{line}");
        match World::load(&world) {
            Err(LoadError::Line(2, why)) => why,
            other => panic!("{line} gave {other:?}"),
        }
    };
    // A recorded "none" is written, never left out.
    let why = refused(r#"{"clipboard":{"t":0}}"#);
    assert_eq!(why, "missing field `text` at line 1 column 20");
    let why = refused(r#"{"clipboard":{"t":0,"text":"none","more":1}}"#);
    assert_eq!(
        why,
        "unknown field `more`, expected `t` or `text` at line 1 column 40"
    );
    let why = refused(r#"{"display":{"t":0}}"#);
    assert_eq!(
        why,
        "unknown variant `display`, expected one of `header`, `process`, `window`, `foreground`, `thread`, `desktop`, `element`, `focus`, `gone`, `msaa`, `text`, `message`, `event`, `key`, `act`, `step`, `end`, `resumed`, `reader`, `say`, `speech`, `clipboard` at line 1 column 10"
    );
    assert_eq!(refused(header), "a second header");
    let console = CONSOLE.lines().nth(2).expect("a text");
    let caret = console.replace(r#""at":7"#, r#""at":10"#);
    assert_eq!(refused(&caret), "Span(10, 10) is not in a text of length 9");
    let starts = console.replace(r#""starts":[0]"#, r#""starts":[2]"#);
    assert_eq!(refused(&starts), "its Line starts are not in order from 0");
    // An utterance is heard to its end after it was given, or cut off.
    let speech = r#"{"speech":{"t":20,"of":"no_say","text":"alpha","heard":10}}"#;
    assert_eq!(refused(speech), "it ends at 10 before it began, 20");
    let why = refused(r#"{"speech":{"t":20,"of":"no_say","text":"alpha"}}"#);
    assert_eq!(why, "missing field `heard` at line 1 column 47");
    // It names the request it was made from, or none, never by a number
    // that stands for none.
    let why = refused(r#"{"speech":{"t":20,"text":"alpha","heard":null}}"#);
    assert_eq!(why, "missing field `of` at line 1 column 46");
    let say = r#"{"say":{"t":10,"n":1,"text":"alpha."}}"#;
    let cut = r#"{"speech":{"t":20,"of":{"ends":1},"text":"alpha dot","heard":null}}"#;
    let world = World::load(&format!("{header}\n{say}\n{cut}")).expect("it loads");
    assert_eq!(world.says().len(), 1);
    assert_eq!(world.speech().len(), 1);
    let unknown = format!(
        "{header}\n{}",
        cut.replace(r#"{"ends":1}"#, r#"{"ends":2}"#)
    );
    let why = "an utterance of say 2, which no say line numbers".to_owned();
    assert_eq!(World::load(&unknown).err(), Some(LoadError::Speech(why)));
    let twice = format!("{header}\n{say}\n{say}");
    let why = "two says numbered 1".to_owned();
    assert_eq!(World::load(&twice).err(), Some(LoadError::Speech(why)));
    // A property a read left out is not also among what it read, nor a
    // default, which would say it was read.
    let both = read_as(10, 12, "c.txt", Some(true))
        .replace(r#","patterns""#, r#","unread":["IsOffscreen"],"patterns""#);
    assert_eq!(refused(&both), "IsOffscreen is both read and unread");
    let offscreen = r#"{"IsOffscreen":{"plain":{"bool":false},"ex":"not_supported"}}"#;
    let defaults = header.replace(
        r#""custom_annotations":{}"#,
        &format!(r#""custom_annotations":{{}},"defaults":{offscreen}"#),
    );
    let child = read_as(50, 90, "d.txt", None);
    let world = World::load(&format!("{defaults}\n{child}"));
    let why = "IsOffscreen is unread and a default".to_owned();
    assert_eq!(world.err(), Some(LoadError::Line(2, why)));

    let version = header.replace(r#""format":4"#, r#""format":3"#);
    assert_eq!(World::load(&version).err(), Some(LoadError::Version(3)));
    assert_eq!(
        World::load("").err(),
        Some(LoadError::NoHeader(
            "EOF while parsing a value at line 1 column 0".to_owned()
        ))
    );
}

#[test]
fn every_line_is_written_as_it_was_read() {
    for line in [EXPLORER, NOTEPAD, CONSOLE].iter().flat_map(|w| w.lines()) {
        let read: Line = serde_json::from_str(line).expect("a line");
        let written = serde_json::to_value(&read).expect("a line is JSON");
        let line: serde_json::Value = serde_json::from_str(line).expect("JSON");
        assert_eq!(written, line);
    }
}

#[test]
fn a_read_before_anything_was_recorded_says_so() {
    let world = CONSOLE.replace(r#""element":{"t0":0,"t1":0"#, r#""element":{"t0":9,"t1":9"#);
    let mut server = open(&world);
    let early = server.runtime_id(SimTime(8), id("buffer"));
    assert_eq!(early, miss(Why::NotYetRecorded));
    assert_eq!(
        server.runtime_id(SimTime(9), id("buffer")),
        Ok(vec![42, 40])
    );
    let range = server.document_range(SimTime(9), id("buffer"));
    let text = ReadTimes(WorldTime(0), WorldTime(0));
    assert_eq!(range.expect("a text").text, text);
}
