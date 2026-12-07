//! The dating of what a round reads, over applications held here, which
//! raise what real ones do.

use verbatim_world::format::{Link, List, Msaa, MsaaProps, Part, Span, Step, StepEnd};
use verbatim_world::{Refusal, Server, SimTime, Why};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_CREATE, EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_REORDER, EVENT_OBJECT_SHOW,
    EVENT_OBJECT_TEXTSELECTIONCHANGED,
};

use super::*;
use crate::elements::Failure;
use crate::elements::tests::{self as elements, named};
use crate::testing::{Desktop, Time, world};
use crate::text::tests as text;

/// Objects that all say the same, with those asked for in order.
struct Same(Time, Vec<ObjectId>);

impl Objects for Same {
    fn read(&mut self, id: ObjectId) -> std::result::Result<Msaa, Failure> {
        self.0.tick();
        self.1.push(id);
        Ok(Msaa {
            t0: WorldTime(0),
            began: None,
            t1: self.0.now(),
            id,
            props: MsaaProps {
                role: Value::I4(10),
                states: Value::I4(0),
                name: Value::Empty,
                value: Value::Empty,
                description: Value::Empty,
                help: Value::Empty,
                shortcut: Value::Empty,
                default_action: Value::Empty,
                location: Value::Empty,
            },
            parent: Link::None,
            children: List {
                complete: true,
                items: Vec::new(),
            },
            focus: Link::None,
        })
    }
}

/// A desktop in front at 50, with another program's window, 3, whose box `b`
/// has text.
fn started() -> (Capture<elements::Fake, Same, Desktop>, Vec<Line>) {
    let mut api = Desktop::new(50);
    api.windows.push((3, "Notepad"));
    let time = api.time.clone();
    let mut tree = elements::desktop();
    tree.time = time.clone();
    tree.focus = "icon";
    tree.window = "other";
    let mut text = text::fake("one two");
    text.time = time.clone();
    tree.texts.insert("b", text);
    let root = tree.found("desktop", false);
    let mut capture = Capture::new(tree, Same(time, Vec::new()), api, &root);
    let lines = capture.start();
    (capture, lines)
}

fn win(t: u64, event: u32, hwnd: isize, object: i32) -> Arrival<&'static str> {
    let raw = RawEvent {
        hook: 0,
        event,
        hwnd,
        object,
        child: 0,
        thread: 9,
        time: 0,
    };
    Arrival::Win(WorldTime(t), raw)
}

/// Window 3 comes forward at 1000 and raises what Notepad does, which is
/// read a while later.
fn forward(capture: &mut Capture<elements::Fake, Same, Desktop>) -> Vec<Line> {
    capture.api.time.0.set(2000);
    capture.api.front = 3;
    capture.tree.focus = "b";
    capture.tree.window = "folder";
    let sender = capture.tree.found("b", false);
    capture.round(vec![
        win(1000, EVENT_SYSTEM_FOREGROUND, 3, OBJID_WINDOW.0),
        win(1004, EVENT_OBJECT_FOCUS, 3, OBJID_CLIENT.0),
        Arrival::Uia {
            t: WorldTime(1010),
            signal: Signal::Event("AutomationFocusChanged".to_owned()),
            sender,
        },
    ])
}

fn server(capture: &Capture<elements::Fake, Same, Desktop>, lines: &[Line]) -> Server {
    Server::new(world(capture.defaults(), lines))
}

#[test]
fn a_window_that_comes_forward_is_read_as_of_its_event() {
    let (mut capture, mut lines) = started();
    lines.extend(forward(&mut capture));
    let mut server = server(&capture, &lines);
    let (before, at) = (SimTime(999), SimTime(1000));
    assert_eq!(server.foreground_window(before), Ok(Some(Hwnd(2))));
    assert_eq!(server.foreground_window(at), Ok(Some(Hwnd(3))));
    let class = server.window(at, Hwnd(3)).map(|window| window.class);
    assert_eq!(class, Ok("Notepad".to_owned()));
    // The window's own object, which no event named, the client's and the
    // desktop's.
    for (hwnd, object) in [
        (3, OBJID_CLIENT.0),
        (3, OBJID_WINDOW.0),
        (1, OBJID_CLIENT.0),
    ] {
        let id = ObjectId {
            hwnd: Hwnd(hwnd),
            object,
            child: 0,
        };
        assert!(server.object(at, id).is_ok(), "{id:?}");
    }
    assert_eq!(server.focused(before), Ok(named("icon")));
    assert_eq!(server.focused(at), Ok(named("b")));
    let caret = server.caret(at, named("b"));
    assert_eq!(caret.map(|caret| caret.map(|caret| caret.at)), Ok(Some(0)));
    assert_eq!(server.misses(), []);
}

#[test]
fn a_caret_sampled_before_its_event_is_dated_by_the_event() {
    let (mut capture, mut lines) = started();
    lines.extend(forward(&mut capture));
    let focused = capture.texts.get_mut(&named("b")).expect("its text");
    focused.0.caret = 4;
    capture.api.time.0.set(3000);
    lines.extend(capture.sample());
    let caret = win(2995, EVENT_OBJECT_LOCATIONCHANGE, 3, OBJID_CARET.0);
    lines.extend(capture.round(vec![caret]));
    let mut server = server(&capture, &lines);
    let mut selected = |t| {
        let ranges = server.selection(SimTime(t), named("b"));
        ranges.map(|ranges| ranges[0].span)
    };
    assert_eq!(selected(2994), Ok(Span(0, 0)));
    assert_eq!(selected(2995), Ok(Span(4, 4)));
}

#[test]
fn a_window_that_went_before_it_was_read_is_gone() {
    let (mut capture, mut lines) = started();
    capture.api.time.0.set(2000);
    lines.extend(capture.round(vec![
        win(1000, EVENT_OBJECT_CREATE, 7, OBJID_WINDOW.0),
        win(1001, EVENT_OBJECT_DESTROY, 7, OBJID_WINDOW.0),
    ]));
    let mut server = server(&capture, &lines);
    let window = server.window(SimTime(1000), Hwnd(7));
    assert_eq!(window, Err(Refusal::Gone));
    assert_eq!(server.misses(), []);
}

/// A step that holds Down Arrow from 900, in which window 3 comes forward,
/// and which ends at 4990.
#[test]
fn a_held_key_is_read_for_once_its_step_ends() {
    let (mut capture, mut lines) = started();
    let step = Step {
        t: WorldTime(900),
        n: 1,
        part: Part::Body,
        action: "hold".to_owned(),
        target: "downarrow 3".to_owned(),
        until: Some("focus b".to_owned()),
    };
    assert!(step.reads_nothing());
    lines.push(Line::Step(step));
    capture.hold(1);
    assert!(capture.holding());
    let reads = capture.tree.reads;
    let held = forward(&mut capture);
    let events = held.iter().all(|line| matches!(line, Line::Event(_)));
    assert!(events, "{held:?}");
    assert!(capture.sample().is_empty());
    // The one read is the sender's, which its event brings.
    assert_eq!(capture.tree.reads, reads + 1);
    lines.extend(held);
    capture.api.time.0.set(5000);
    lines.push(Line::End(StepEnd {
        t: WorldTime(4990),
        n: 1,
        evidence_t: WorldTime(1010),
        handled_t: WorldTime(1100),
    }));
    let ended = capture.step_ended();
    let resumed = Resumed {
        t: WorldTime(5000),
        n: 1,
    };
    assert!(
        matches!(&ended[0], Line::Resumed(line) if *line == resumed),
        "{ended:?}"
    );
    lines.extend(ended);
    assert!(!capture.holding());
    let mut server = server(&capture, &lines);
    // What the step changed is known from the read at its end, and not
    // before it: the focus and the foreground had moved since their reads,
    // and b's text was never read.
    for t in [1010, 4989] {
        let stale = Err(Refusal::Miss(Why::Stale));
        assert_eq!(server.focused(SimTime(t)), stale, "{t}");
        let stale = Err(Refusal::Miss(Why::Stale));
        assert_eq!(server.foreground_window(SimTime(t)), stale, "{t}");
    }
    let caret = server.caret(SimTime(4999), named("b"));
    assert!(matches!(caret, Err(Refusal::Miss(_))), "{caret:?}");
    assert_eq!(server.focused(SimTime(5000)), Ok(named("b")));
    assert_eq!(server.foreground_window(SimTime(5000)), Ok(Some(Hwnd(3))));
    let caret = server.caret(SimTime(5000), named("b"));
    assert_eq!(caret.map(|caret| caret.map(|caret| caret.at)), Ok(Some(0)));
}

/// Window 3 is Notepad's, with no UI Automation provider of its own; 4 has
/// one; 5 does not answer; 7 is not there.
fn windows() -> Capture<elements::Fake, Same, Desktop> {
    let (mut capture, _) = started();
    capture
        .api
        .windows
        .extend([(4, "DirectUIHWND"), (5, "Frozen")]);
    capture.api.served.push(4);
    capture.api.hung.push(5);
    capture
}

/// The objects a round of these events reads, each as its window and its
/// object.
fn read_for(events: &[(u32, isize, i32)]) -> Vec<(u64, i32)> {
    let mut capture = windows();
    capture.msaa.1.clear();
    capture.api.time.0.set(2000);
    let arrived = events.iter().enumerate();
    let arrived =
        arrived.map(|(n, (event, hwnd, object))| win(1000 + n as u64, *event, *hwnd, *object));
    capture.round(arrived.collect());
    let asked = capture.msaa.1.iter();
    asked.map(|id| (id.hwnd.0, id.object)).collect()
}

#[test]
fn no_object_is_read_for_an_event_nvda_does_not_hook() {
    let client = OBJID_CLIENT.0;
    let events = [
        (EVENT_OBJECT_TEXTSELECTIONCHANGED, 3, client),
        (EVENT_OBJECT_REORDER, 3, client),
    ];
    assert_eq!(read_for(&events), []);
}

#[test]
fn an_object_is_read_whole_only_in_a_window_with_no_provider() {
    let client = OBJID_CLIENT.0;
    assert_eq!(
        read_for(&[(EVENT_OBJECT_NAMECHANGE, 3, client)]),
        [(3, client)]
    );
    assert_eq!(read_for(&[(EVENT_OBJECT_NAMECHANGE, 4, client)]), []);
    let capture = windows();
    let reach = |hwnd, object| {
        let id = ObjectId {
            hwnd: Hwnd(hwnd),
            object,
            child: 0,
        };
        capture.facts.window(id.hwnd).map(|_| capture.reach(id))
    };
    // Each as the first round read its window: only 1 and 2.
    assert_eq!(reach(2, client), Some(Some(Reach::Whole)));
    assert_eq!(reach(4, client), None);
}

#[test]
fn the_caret_is_read_alone_in_a_window_with_a_provider() {
    let caret = OBJID_CARET.0;
    for event in [
        EVENT_OBJECT_SHOW,
        EVENT_OBJECT_HIDE,
        EVENT_OBJECT_LOCATIONCHANGE,
    ] {
        assert_eq!(read_for(&[(event, 4, caret)]), [(4, caret)], "{event:#x}");
        assert_eq!(read_for(&[(event, 3, caret)]), [(3, caret)], "{event:#x}");
    }
    let mut capture = windows();
    capture.api.time.0.set(2000);
    capture.round(vec![win(1000, EVENT_OBJECT_SHOW, 4, caret)]);
    let id = ObjectId {
        hwnd: Hwnd(4),
        object: caret,
        child: 0,
    };
    assert_eq!(capture.reach(id), Some(Reach::Alone));
}

#[test]
fn a_show_is_read_only_in_a_window_with_no_provider() {
    let client = OBJID_CLIENT.0;
    assert_eq!(read_for(&[(EVENT_OBJECT_SHOW, 3, client)]), [(3, client)]);
    assert_eq!(read_for(&[(EVENT_OBJECT_SHOW, 4, client)]), []);
}

#[test]
fn no_object_is_read_that_nvda_forgets_or_drops() {
    let client = OBJID_CLIENT.0;
    let events = [
        (EVENT_OBJECT_DESTROY, 3, client),
        (EVENT_OBJECT_LOCATIONCHANGE, 3, client),
        (EVENT_OBJECT_HIDE, 3, client),
        // A hung window's and one that is not there.
        (EVENT_OBJECT_NAMECHANGE, 5, client),
        (EVENT_OBJECT_NAMECHANGE, 7, client),
    ];
    assert_eq!(read_for(&events), []);
}

#[test]
fn a_clipboard_that_was_never_read_refuses_the_recording() {
    let (mut capture, _) = started();
    capture.api.clipboard = (2, Some("one"));
    capture.api.held = true;
    capture.round(vec![Arrival::Clipboard(WorldTime(90))]);
    assert_eq!(capture.api.opened, 1, "a change opened the clipboard");
    assert!(capture.step_ended().is_empty());
    assert_eq!(capture.faults, Vec::<String>::new());
    capture.end();
    assert_eq!(capture.faults, ["the clipboard's last text"]);
}
