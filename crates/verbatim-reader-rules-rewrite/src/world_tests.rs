//! The world's platform answers each call from a recorded world as Windows
//! answers the call it stands for: over the hand-written Notepad world of
//! `verbatim-world`'s tests, every answer asserted against its record.

use std::cell::RefCell;
use std::rc::Rc;
use verbatim_model::peer::window::ServingProcess;

use verbatim_model::peer::{AppName, ProcessKey, ProcessRun, Program, ThreadId, Time};
use verbatim_model::peer::{HeldIds, MsaaIds, ProviderAnswer};
use verbatim_model::{Pid, WindowHandle};
use verbatim_world::format::Span;
use verbatim_world::{Server, SimTime, World};

use super::{Element, Object, WorldPlatform};
use crate::platform::{
    Access, Ancestor, CallError, Condition, End, Field, Platform, RangeUnit, TextLength,
    ThreadWindows, Value, Walk, WindowFacts, Windows,
};
use crate::values::uia;

const NOTEPAD: &str = include_str!("../../verbatim-world/tests/worlds/notepad.jsonl");

/// The Notepad world's platform, at time 0.
fn notepad() -> (WorldPlatform, Rc<RefCell<Server>>) {
    let world = World::load(NOTEPAD).expect("the world loads");
    let server = Rc::new(RefCell::new(Server::new(world)));
    (WorldPlatform::new(Rc::clone(&server)), server)
}

/// The focus, the document, cached with its name, window and text pattern.
fn document(platform: &mut WorldPlatform) -> Element {
    let cache = [uia::NAME, uia::NATIVE_WINDOW, uia::HAS_TEXT];
    platform.focused(&cache).expect("the focus")
}

fn text(platform: &mut WorldPlatform, range: &verbatim_world::Range) -> String {
    let units = platform.text(range, TextLength::Whole).expect("its text");
    String::from_utf16(&units).expect("UTF-16")
}

/// The Find dialog's client object, by an event's ids.
fn find_client(platform: &mut WorldPlatform) -> Object {
    let ids = MsaaIds {
        window: WindowHandle(32),
        object: -4,
        child: 0,
    };
    platform.object(ids).expect("the client object")
}

#[test]
fn the_focus_is_held_with_the_cache_it_was_asked_with() {
    let (mut platform, server) = notepad();
    let document = document(&mut platform);
    assert_eq!(
        platform.runtime_id(&document),
        Ok(verbatim_model::peer::fixtures::element_key(&[42, 31]))
    );
    assert_eq!(
        platform.cached(&document, uia::NAME, Access::IgnoreDefault),
        Ok(Value::Text("Text editor".to_owned()))
    );
    assert_eq!(
        platform.cached(&document, uia::NATIVE_WINDOW, Access::IgnoreDefault),
        Ok(Value::I4(31))
    );
    assert_eq!(
        platform.cached(&document, uia::HAS_TEXT, Access::IgnoreDefault),
        Ok(Value::Bool(true))
    );
    assert_eq!(platform.now(), Time(0));
    assert_eq!(server.borrow().misses(), []);
}

#[test]
fn a_windows_element_is_a_new_connection() {
    let (mut platform, _server) = notepad();
    let notepad = platform
        .window_element(WindowHandle(30), &[uia::NATIVE_WINDOW])
        .expect("the window's element");
    assert_eq!(platform.connections.get(), 1);
    assert_eq!(
        platform.runtime_id(&notepad),
        Ok(verbatim_model::peer::fixtures::element_key(&[42, 30]))
    );
    let document = document(&mut platform);
    assert_eq!(platform.same(&notepad, &document), Ok(false));
    assert_eq!(platform.same(&document, &document), Ok(true));
}

#[test]
fn a_walk_follows_the_recorded_tree() {
    let (mut platform, _server) = notepad();
    let document = document(&mut platform);
    let cache = [uia::NATIVE_WINDOW];
    let parent = platform
        .walk(&document, Walk::Parent, &Condition::Raw, &cache)
        .expect("a walk")
        .expect("a parent");
    assert_eq!(
        platform.runtime_id(&parent),
        Ok(verbatim_model::peer::fixtures::element_key(&[42, 30]))
    );
    let child = platform
        .walk(&parent, Walk::FirstChild, &Condition::Raw, &cache)
        .expect("a walk")
        .expect("a child");
    assert_eq!(platform.same(&child, &document), Ok(true));
    let link = platform
        .walk(&document, Walk::LastChild, &Condition::Control, &cache)
        .expect("a walk")
        .expect("the link");
    assert_eq!(
        platform.runtime_id(&link),
        Ok(verbatim_model::peer::fixtures::element_key(&[42, 31, 1]))
    );
    assert_eq!(
        platform.current(&link, uia::NATIVE_WINDOW, Access::Plain),
        Ok(Value::I4(0))
    );
    assert_eq!(
        platform.current(&link, uia::HAS_TEXT, Access::Plain),
        Ok(Value::Bool(false))
    );
    let desktop = platform
        .walk(&parent, Walk::Parent, &Condition::Raw, &cache)
        .expect("a walk")
        .expect("the desktop");
    let above = platform.walk(&desktop, Walk::Parent, &Condition::Raw, &cache);
    assert!(matches!(above, Ok(None)), "{above:?}");
}

#[test]
fn a_documents_text_is_read_whole_or_cut() {
    let (mut platform, _server) = notepad();
    let document = document(&mut platform);
    let range = platform
        .document(&document)
        .expect("a text")
        .expect("a document");
    assert_eq!(text(&mut platform, &range), "one two\rred \u{1f600}\r");
    let cut = platform
        .text(&range, TextLength::most(3).expect("a count"))
        .expect("its text");
    assert_eq!(String::from_utf16(&cut).expect("UTF-16"), "one");
    let visible = platform
        .visible(&document)
        .expect("a read")
        .expect("visible ranges");
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].span, Span(0, 15));
    assert_eq!(
        platform.attribute(&range, uia::CULTURE),
        Ok(Value::I4(2057))
    );
    assert_eq!(platform.locale(0x809).as_deref(), Some("en-GB"));
}

#[test]
fn a_range_moves_expands_and_extends_by_the_recorded_boundaries() {
    let (mut platform, _server) = notepad();
    let document = document(&mut platform);
    let selection = platform
        .selection(&document)
        .expect("a read")
        .expect("a selection");
    assert_eq!(selection.len(), 1);
    let caret = &selection[0];
    assert_eq!(caret.span, Span(0, 0));
    let whole = platform
        .document(&document)
        .expect("a text")
        .expect("a document");
    assert_eq!(
        platform.compare(caret, End::Start, &whole, End::Start),
        Ok(0)
    );
    let (line, moved) = platform.move_by(caret, RangeUnit::Line, 1).expect("a move");
    assert_eq!(moved, 1);
    assert_eq!(line.span, Span(8, 8));
    let expanded = platform
        .expand(&line, RangeUnit::Line)
        .expect("an expansion");
    assert_eq!(text(&mut platform, &expanded), "red \u{1f600}\r");
    let extended = platform.extend(caret, 3).expect("an extension");
    assert_eq!(text(&mut platform, &extended), "one");
    let to_line = platform
        .set_end(caret, End::Finish, &line, End::Start)
        .expect("a moved end");
    assert_eq!(text(&mut platform, &to_line), "one two\r");
}

#[test]
fn a_windows_facts_are_its_record_and_a_window_not_recorded_has_none() {
    let (mut platform, _server) = notepad();
    assert_eq!(
        format!("{:?}", platform.window(WindowHandle(30))),
        format!(
            "{:?}",
            Some(WindowFacts {
                class: "Notepad".to_owned(),
                process: ServingProcess::Process(Pid(8120)),
                program: Pid(8120),
                thread: ThreadId::new(8124).expect("a thread"),
                visible: true,
                topmost: false,
                style: crate::platform::Style(0x0008_0000),
            })
        )
    );
    assert_eq!(format!("{:?}", platform.window(WindowHandle(99))), "None");
    assert!(!platform.hung(WindowHandle(30)));
    assert!(!platform.hung(WindowHandle(99)));
    assert_eq!(
        platform.ancestor(WindowHandle(31), Ancestor::Parent),
        Some(WindowHandle(30))
    );
    assert_eq!(
        platform.ancestor(WindowHandle(31), Ancestor::Root),
        Some(WindowHandle(30))
    );
    assert_eq!(
        platform.ancestor(WindowHandle(32), Ancestor::RootOwner),
        Some(WindowHandle(30))
    );
    assert_eq!(platform.desktop(), Some(WindowHandle(10)));
    assert_eq!(platform.foreground(), Some(WindowHandle(30)));
    assert_eq!(
        platform.foreground_thread(),
        Some(ThreadWindows {
            active: Some(WindowHandle(30)),
            focus: Some(WindowHandle(31)),
        })
    );
    assert_eq!(platform.message(WindowHandle(31), 176, 0, 0), Ok(0));
}

#[test]
fn a_process_is_named_as_recorded_and_one_not_recorded_is_none() {
    let (mut platform, _server) = notepad();
    assert_eq!(
        platform.program(Pid(8120)),
        Some(Program {
            key: ProcessKey::Run(ProcessRun {
                pid: Pid(8120),
                created: 1,
            }),
            name: AppName::of("notepad"),
        })
    );
    assert_eq!(platform.program(Pid(4)), None);
}

#[test]
fn a_provider_is_the_windows_server_side_provider_and_a_busy_window_times_out() {
    let (mut platform, _server) = notepad();
    assert_eq!(
        platform.provider(WindowHandle(30)),
        Ok(ProviderAnswer::Provider)
    );
    assert_eq!(
        platform.provider(WindowHandle(32)),
        Ok(ProviderAnswer::NoProvider)
    );
    platform.busy.insert(WindowHandle(30));
    assert_eq!(
        platform.provider(WindowHandle(30)),
        Ok(ProviderAnswer::TimedOut)
    );
}

#[test]
fn an_msaa_objects_fields_and_relatives_are_its_record() {
    let (mut platform, _server) = notepad();
    let client = find_client(&mut platform);
    assert_eq!(platform.field(&client, Field::Role), Ok(Value::I4(18)));
    assert_eq!(platform.field(&client, Field::State), Ok(Value::I4(0)));
    assert_eq!(
        platform.field(&client, Field::Name),
        Ok(Value::Text("Find".to_owned()))
    );
    assert_eq!(platform.field(&client, Field::Value), Ok(Value::Absent));
    assert_eq!(
        platform.field(&client, Field::Location),
        Ok(Value::I4s(vec![100, 130, 200, 70]))
    );
    let ids = MsaaIds {
        window: WindowHandle(32),
        object: -4,
        child: 0,
    };
    assert_eq!(
        platform.object_ids(&client),
        HeldIds {
            event: Some(ids),
            held_child: 0
        }
    );
    assert_eq!(platform.object_window(&client), Ok(WindowHandle(32)));
    assert_eq!(platform.object_address(&client), Some(ids));
    assert_eq!(platform.object_identity(&client), None);
    assert!(platform.same_object(&client, &client));
    let parent = platform
        .object_parent(&client)
        .expect("a read")
        .expect("a parent");
    assert_eq!(platform.field(&parent, Field::Role), Ok(Value::I4(9)));
    // An object reached from another is named by its identity's address,
    // which a capture records it by.
    assert_eq!(
        platform.object_ids(&parent),
        HeldIds {
            event: platform.object_address(&parent),
            held_child: 0
        }
    );
    let children = platform.object_children(&client).expect("a read");
    let child = MsaaIds { child: 1, ..ids };
    let addresses: Vec<_> = children
        .iter()
        .map(|child| platform.object_address(child))
        .collect();
    assert_eq!(addresses, [Some(child)]);
    let focus = platform
        .object_focus(&client)
        .expect("a read")
        .expect("a focus");
    assert_eq!(platform.object_address(&focus), Some(child));
    let third = platform.object_child(&client, 3);
    assert_eq!(
        platform.object_ids(&third),
        HeldIds {
            event: Some(MsaaIds { child: 3, ..ids }),
            held_child: 3
        }
    );
}

#[test]
fn a_reader_act_the_recording_holds_is_done_and_one_it_lacks_is_a_defect() {
    let (mut platform, server) = notepad();
    let document = document(&mut platform);
    let selection = platform
        .selection(&document)
        .expect("a read")
        .expect("a selection");
    platform.now = SimTime(3_100_000);
    assert_eq!(platform.select(&selection[0]), Ok(()));
    assert_eq!(server.borrow().misses(), []);
    assert_eq!(platform.set_focus(&document), Err(CallError::Defect));
    assert_eq!(server.borrow().misses().len(), 1);
}

#[test]
fn a_read_the_recording_lacks_is_a_defect_and_logged_as_a_miss() {
    let (mut platform, server) = notepad();
    let document = document(&mut platform);
    assert_eq!(
        platform.cached(&document, uia::CLASS_NAME, Access::IgnoreDefault),
        Err(CallError::Defect)
    );
    assert_eq!(server.borrow().misses().len(), 1);
}
