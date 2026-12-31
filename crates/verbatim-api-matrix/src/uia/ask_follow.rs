//! `ask Follow` through UI Automation: the follow of a node of mockapp's
//! fixture, its registration made by the follow's number on the
//! registration thread, as the shell asks for it, and what its callbacks
//! hand the root.

use std::sync::{Arc, Mutex, mpsc};

use verbatim_live::core_shell::Shell;
use verbatim_live::reader::platform::end;
use verbatim_live::{CallbackCalls, Charge, Live};
use verbatim_model::objects::ElementKey;
use verbatim_model::property::PropertyId;
use verbatim_model::stroke::{SentTransition, Stroke};
use verbatim_protocol::peer::batch::{Done, StepOutcome, StepPlace};
use verbatim_protocol::peer::fixtures::{focus_subject, request};
use verbatim_protocol::peer::walk::StepMove;
use verbatim_protocol::peer::{EventKind, NodeRef, UiaEvent};
use verbatim_reader_rules::event::Said;
use verbatim_reader_rules::platform::{
    Access, Call, CallError, GoneBy, Platform, Runs, Value, cached,
};
use verbatim_reader_rules::registration::FollowHeard;
use verbatim_reader_rules::role::FollowRegistered;
use verbatim_reader_rules::values::uia;
use verbatim_recording::recorder::unrecorded;
use verbatim_win32::threads::{MayBlock, Mta};
use verbatim_windows_calls::api::others::ShellApi as _;
use verbatim_windows_calls::api::{
    Handled, Injected, Recorded, Route, TreeScope, UiaApi as _, UiaCallback, UiaEventApi as _,
    UiaSink,
};

use crate::common::{
    Api, Child, FOLLOW, Listener, MockApp, Reached, Reader, WAIT, follow, menu, node_of, path,
    property, reached, read, text, window,
};

/// The follow's registration is made, and a change of the node's name
/// reaches the root as the follow's, with its window's facts, and is then read;
/// it is closed by the follow's number.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let mut app = MockApp::start_shown(Api::Uia);
    let _own = app.in_front();
    app.focus_child(Child::Notes);
    let (sent, heard) = mpsc::channel();
    let mut reader = Reader::delivering(Arc::new(move |delivered| {
        // The test may have stopped waiting; a later event goes nowhere.
        let _ = sent.send(delivered);
    }));
    let (subject, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let (node, _) = node_of(&mut |steps| reader.keep(steps), &subject);
    let opened = reader.run(follow(&node));
    let registered = reader.register(opened);
    assert_eq!(
        registered,
        FollowRegistered {
            number: request(FOLLOW),
            made: Ok(())
        }
    );
    app.apply("set-name notes Renamed");
    let delivered = heard
        .recv_timeout(WAIT)
        .expect("the change reaches the root");
    let FollowHeard {
        number,
        window,
        heard,
    } = delivered;
    assert_eq!(number, request(FOLLOW));
    let Ok(Some(facts)) = window else {
        panic!("the node's window was not found: {window:?}");
    };
    assert_eq!(facts.window.handle, app.window());
    assert_eq!(heard.about.kind(), EventKind::UiaPropertyChanged);
    let Said::Uia(UiaEvent::PropertyChanged(changed)) = &heard.about.said else {
        panic!("{:?}", heard.about.said);
    };
    assert_eq!(changed.id(), PropertyId::Name);
    assert_eq!(
        property(&app, Child::Notes, PropertyId::Name),
        text("Renamed")
    );
    reader.unregister(request(FOLLOW));
    reader.release_all(&mut [&mut kept]);
    drop(app);
    the_senders_runtime_id_is_read_with_no_call();
}

/// What the callback below read of its event's sender.
struct Sender {
    /// The runtime id its cache holds.
    cached: Call<Value>,
    /// What `GetRuntimeId` answers.
    live: Call<ElementKey>,
}

/// An event's handler, with no API but a callback's, reads its sender's
/// runtime id from the event's cache with no call into the application:
/// with mockapp holding its next provider call, the read answers, and
/// the call held is the one made after it, a live read of the name. The id
/// is the one `GetRuntimeId` answers.
fn the_senders_runtime_id_is_read_with_no_call() {
    let mut app = MockApp::start(Api::Uia);
    let window = app.window();
    let (arrived, arrival) = mpsc::channel();
    let (holding, held) = mpsc::channel::<()>();
    let (read, sender) = mpsc::channel();
    let (control, controlled) = mpsc::channel();
    let (registered, registration) = mpsc::channel();
    let (finish, finished) = mpsc::channel::<()>();
    let held = Mutex::new(held);
    let sink = UiaSink::new(std::sync::Arc::default(), move |callback, _| {
        let UiaCallback::Property { sender, .. } = callback else {
            panic!("a property's handler heard {callback:?}");
        };
        let mta = Mta::join().expect("the callback's thread joins the apartment");
        arrived.send(()).expect("the test waits");
        let wait = held.lock().expect("one event");
        wait.recv().expect("mockapp holds its next call");
        let mut calls = Recorded::new(CallbackCalls::new(mta), unrecorded());
        let cached = cached(
            &mut calls,
            &sender,
            uia::RUNTIME_ID,
            Access::AbsentIfLacking,
        )
        .or_fail();
        let mta = calls.into_api().end();
        let live = Live::new(Charge::Unleased(mta)).expect("a client");
        let mut platform = Platform::new(Recorded::new(live, unrecorded()), Runs::Listener);
        let live = platform.runtime_id(&sender);
        read.send(Sender { cached, live }).expect("the test waits");
        let name = platform.current(&sender, uia::NAME, Access::AbsentIfLacking);
        control.send(name).expect("the test waits");
        end(platform).leave();
        Ok(())
    });
    let registering = MayBlock::spawn("verbatim-matrix-registering", move |_| {
        let mta = Mta::join().expect("the thread joins the apartment");
        let live = Live::new(Charge::Unleased(mta)).expect("a client");
        let mut api = Recorded::new(live, unrecorded());
        let request = api.cache_request(&vec![uia::RUNTIME_ID]);
        let request = request.expect("a live call").expect("a request");
        let element = api.element_from_handle(&window, &request);
        let element = element.expect("a live call").expect("the window");
        let group = api.create_event_handler_group();
        let group = group.expect("a live call").expect("a group");
        let names = Handled::Properties {
            properties: vec![uia::NAME],
            scope: TreeScope::Subtree,
        };
        let handler = api.add_handler(&group, &names, &request, Route::Desktop, sink);
        let _handler = handler.expect("a live call").expect("a handler");
        let added = api.add_event_handler_group(&element, &group);
        added.expect("a live call").expect("registered");
        registered.send(()).expect("the test waits");
        finished.recv().expect("the test finishes");
        let removed = api.remove_event_handler_group(&element, &group);
        removed.expect("a live call").expect("removed");
    })
    .expect("the registration's thread");
    registration.recv_timeout(WAIT).expect("registered");
    app.apply("set-name notes Renamed");
    arrival.recv_timeout(WAIT).expect("the event arrives");
    app.hold();
    holding.send(()).expect("the callback waits");
    let Sender { cached, live } = sender
        .recv_timeout(WAIT)
        .expect("the sender is read while mockapp holds its next call");
    let call = app.held();
    app.release();
    let name = controlled.recv_timeout(WAIT).expect("the control answers");
    finish.send(()).expect("the registration waits");
    registering.join().expect("the registration's thread");
    let live = live.expect("a runtime id");
    assert_eq!(cached, Ok(Value::I4s(live.runtime_id().0.clone())));
    assert_eq!(name, Ok(Value::Text("Renamed".to_owned())));
    assert_eq!(call, "FragmentRoot", "the call held is the control's");
}

/// `VK_MENU`, Alt.
const ALT: u16 = 0x12;
/// `OBJID_SYSMENU`, a window's system menu.
const SYSTEM_MENU: i32 = -1;

/// Alt in a window with no menu bar highlights its system menu in the title
/// bar. UI Automation's proxies of Windows' menus make those elements in the
/// client's own process, for the thread that asks. The focused element it
/// then gives, a menu bar with no items, is followed on the registration
/// thread, which is in another apartment than the worker that read it. The
/// "System" item, which its focus event names, is not that element, so its
/// follow is answered as gone, as NVDA registers nothing on it either
/// (`UIAHandler/__init__.py` 701 to 712).
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn system_menu() {
    let app = MockApp::start_events();
    let _own = app.in_front();
    let mut reader = Reader::new();
    let hooks = Listener::hooks();
    let alt = |pressed, sequence| SentTransition::Deferred {
        stroke: Stroke {
            vk: ALT,
            scan_code: 0,
            extended: false,
            sequence,
        },
        pressed,
    };
    let sent = Shell.send_keys(&vec![alt(true, 1), alt(false, 2)]);
    assert_eq!(sent.expect("a live call"), Injected::All(2));
    // The window's own focus may come first.
    while hooks.thread_events(app.window(), &[EventKind::MsaaFocus], 1)[0]
        .ids
        .object
        != SYSTEM_MENU
    {}
    let title_bar = StepMove::FirstChild;
    let item = [title_bar, StepMove::FirstChild, StepMove::FirstChild];
    let mut kept = reader.keep(vec![
        read(focus_subject::<NodeRef>(), &[PropertyId::Name]),
        path(window(&app), &item, &[]),
        read(Reached::Answered(StepPlace(1)), &[PropertyId::Name]),
    ]);
    let [
        StepOutcome::Done(Done::Read(focus)),
        _,
        StepOutcome::Done(Done::Read(item)),
    ] = kept.as_slice()
    else {
        panic!("not read: {kept:?}");
    };
    let [(bar, followed), (item, not_followed)] = [focus, item].map(|read| {
        let name = read.values.answer(PropertyId::Name);
        let name = name.expect("asked").value.clone();
        let opened = reader.run(follow(&read.node));
        let registered = reader.register(opened);
        reader.unregister(request(FOLLOW));
        (name, registered.made)
    });
    menu::close(&app);
    reader.release_all(&mut [&mut kept]);
    assert_eq!((bar, followed), (Ok(text("Application")), Ok(())));
    let gone = Err(CallError::Gone(GoneBy::Check));
    assert_eq!((item, not_followed), (Ok(text("System")), gone));
}

/// A focus gone where it stands is not followed: the registration thread
/// asks for the focused element itself, which UI Automation answers as gone,
/// and the follow is answered so.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start_shown(Api::Uia);
    let _own = app.in_front();
    app.focus_child(Child::Notes);
    let mut reader = Reader::new();
    let (subject, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let (node, _) = node_of(&mut |steps| reader.keep(steps), &subject);
    app.apply("disconnect notes");
    let opened = reader.run(follow(&node));
    let registered = reader.register(opened);
    reader.unregister(request(FOLLOW));
    reader.release_all(&mut [&mut kept]);
    assert_eq!(registered.number, request(FOLLOW));
    let gone = matches!(registered.made, Err(CallError::Gone(GoneBy::Answer(_))));
    assert!(gone, "{registered:?}");
}

/// The follow's registration is made on the registration thread, so the
/// thread that asked for it waits on no call: while mockapp holds the
/// registration's call it has no answer, and its one answer comes once the
/// call returns.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start_shown(Api::Uia);
    let _own = app.in_front();
    app.focus_child(Child::Notes);
    let mut reader = Reader::new();
    let (subject, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let (node, _) = node_of(&mut |steps| reader.keep(steps), &subject);
    let opened = reader.run(follow(&node));
    app.hold();
    reader.registers(opened);
    let held = app.held();
    let unanswered = reader.answers().try_recv();
    app.release();
    let registered = reader
        .answers()
        .recv_timeout(WAIT)
        .expect("the registration answers");
    reader.unregister(request(FOLLOW));
    reader.release_all(&mut [&mut kept]);
    // Its first call, by which it finds the focused element.
    assert_eq!(held, "GetObject");
    assert_eq!(unanswered, Err(mpsc::TryRecvError::Empty));
    assert_eq!(
        registered,
        FollowRegistered {
            number: request(FOLLOW),
            made: Ok(())
        }
    );
}
