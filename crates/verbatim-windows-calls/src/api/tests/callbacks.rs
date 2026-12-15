//! The registrations: each hook and handler recorded and replayed by its id.

use super::objects::{ids_of, object};
use super::{Fake, Lines, TestApi, Written, session};
use crate::api::callback::{
    Handled, MsaaCallback, ReplayedSink, Route, TreeScope, UiaCallback, UiaEventApi, UiaSink,
    WinEventApi, WinEventSink,
};
use crate::api::uia::UiaPropertyId;
use crate::api::{Missed, Recorded, Replayed};

/// The replay answers every call of the same session as it was recorded,
/// with no miss.
#[test]
fn a_replayed_api_answers_as_recorded() {
    let written = Written::new();
    let recorded = session(&mut Recorded::new(Fake, written)).unwrap();
    let mut replayed = Replayed::new(Lines::of(written));
    assert_eq!(session(&mut replayed), Ok(recorded));
    assert_eq!(replayed.source().misses, Vec::<String>::new());
}

/// A call the recording lacks is a miss, listed, and the caller stops.
#[test]
fn a_call_the_recording_lacks_is_a_miss() {
    let written = Written::new();
    let mut recorded = Recorded::new(Fake, written);
    recorded.element_of(&1).unwrap().unwrap();
    let mut replayed = Replayed::new(Lines::of(written));
    assert_eq!(replayed.element_of(&7), Err(Missed));
    assert_eq!(replayed.source().misses.len(), 1);
}

thread_local! {
    /// The sinks [`Fake`]'s hooks were given, in order.
    static SINKS: std::cell::RefCell<Vec<WinEventSink>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl WinEventApi for Fake {
    type Hook = u32;

    fn set_win_event_hook(
        &mut self,
        event: u32,
        process: crate::api::HookScope,
        sink: WinEventSink,
    ) -> Result<Option<u32>, Self::Miss> {
        if process == crate::api::HookScope::One(verbatim_model::Pid(7)) {
            return Ok(None);
        }
        SINKS.with(|sinks| sinks.borrow_mut().push(sink));
        Ok(Some(event))
    }
}

/// A `WinEvent` for the hook tests.
const EVENT: MsaaCallback = MsaaCallback::WinEvent {
    event: 0x8005,
    window: 12,
    object: -4,
    child: 0,
    thread: 3,
    time: 99,
};

/// A hook's registration writes its call and its answer, the hook's id,
/// and each callback its sink receives a `delivered` line naming that id
/// before the callback is handed on; a refused one answers none; the
/// hook's drop writes its release.
#[test]
fn a_recorded_hook_writes_its_registration_and_each_delivery() {
    SINKS.with(|sinks| sinks.borrow_mut().clear());
    let written = Written::new();
    let mut recorded = Recorded::new(Fake, written);
    let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let into = std::rc::Rc::clone(&heard);
    let sink = WinEventSink::new(move |callback| into.borrow_mut().push(callback));
    let hook = recorded
        .set_win_event_hook(0x8005, crate::api::HookScope::AllProcesses, sink)
        .unwrap()
        .unwrap();
    let failed = recorded.set_win_event_hook(
        0x8005,
        crate::api::HookScope::One(verbatim_model::Pid(7)),
        WinEventSink::new(|_| {}),
    );
    assert!(failed.unwrap().is_none());
    SINKS.with(|sinks| sinks.borrow()[0].deliver(EVENT));
    assert_eq!(*heard.borrow(), [EVENT]);
    drop(hook);
    let lines = written.lines();
    let content: Vec<String> = lines.iter().map(|line| line.content().unwrap()).collect();
    assert_eq!(
        content,
        [
            r#"["registration win_event",32773,"all_processes"]"#,
            r#"[1,"o1.1"]"#,
            r#"["registration win_event",32773,{"one":7}]"#,
            r"[3,null]",
            r#"{"to":"o1.1","callback":{"msaa":{"win_event":{"event":32773,"window":12,"object":-4,"child":0,"thread":3,"time":99}}}}"#,
            r#"{"object":"o1.1"}"#,
        ]
    );
}

/// The replay answers a hook's registration as recorded and keeps its sink
/// under the recorded hook's id; one the recording lacks is a miss.
#[test]
fn a_replayed_hook_keeps_its_sink_by_the_recorded_id() {
    SINKS.with(|sinks| sinks.borrow_mut().clear());
    let written = Written::new();
    let mut recorded = Recorded::new(Fake, written);
    let hook = recorded
        .set_win_event_hook(
            0x8005,
            crate::api::HookScope::AllProcesses,
            WinEventSink::new(|_| {}),
        )
        .unwrap()
        .unwrap();
    let id = hook.id().unwrap();
    let mut replayed = Replayed::new(Lines::of(written));
    let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let into = std::rc::Rc::clone(&heard);
    let sink = WinEventSink::new(move |callback| into.borrow_mut().push(callback));
    assert_eq!(
        replayed.set_win_event_hook(0x8005, crate::api::HookScope::AllProcesses, sink),
        Ok(Some(id))
    );
    let hooks = &replayed.source().hooks;
    assert_eq!(hooks.len(), 1);
    assert_eq!(hooks[0].0, id);
    hooks[0].1.deliver(EVENT);
    assert_eq!(*heard.borrow(), [EVENT]);
    let missed = replayed.set_win_event_hook(
        0x8006,
        crate::api::HookScope::AllProcesses,
        WinEventSink::new(|_| {}),
    );
    assert_eq!(missed, Err(Missed));
    assert_eq!(replayed.source().hooks.len(), 1);
}

thread_local! {
    /// The UI Automation handlers [`Fake`] was given, in order.
    pub(super) static UIA_SINKS: std::cell::RefCell<Vec<UiaSink<String>>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl UiaEventApi for Fake {
    type Group = String;
    type Handler = ();
    type Focus = String;
    type Sink = UiaSink<String>;

    fn create_event_handler_group(&mut self) -> Result<Result<String, i32>, Self::Miss> {
        Ok(Ok("group".to_owned()))
    }

    fn add_handler(
        &mut self,
        _: &String,
        handled: &Handled,
        _: &String,
        _: Route,
        sink: UiaSink<String>,
    ) -> Result<Result<(), i32>, Self::Miss> {
        if matches!(handled, Handled::Structure { .. }) {
            return Ok(Err(-5));
        }
        UIA_SINKS.with(|sinks| sinks.borrow_mut().push(sink));
        Ok(Ok(()))
    }

    fn add_event_handler_group(
        &mut self,
        _: &String,
        _: &String,
    ) -> Result<Result<(), i32>, Self::Miss> {
        Ok(Ok(()))
    }

    fn remove_event_handler_group(
        &mut self,
        _: &String,
        _: &String,
    ) -> Result<Result<(), i32>, Self::Miss> {
        Ok(Err(-2))
    }

    fn add_focus_handler(
        &mut self,
        _: &String,
        sink: UiaSink<String>,
    ) -> Result<Result<String, i32>, Self::Miss> {
        UIA_SINKS.with(|sinks| sinks.borrow_mut().push(sink));
        Ok(Ok("focus".to_owned()))
    }

    fn remove_focus_handler(&mut self, _: &String) -> Result<Result<(), i32>, Self::Miss> {
        Ok(Ok(()))
    }
}

/// The handler of a follow's name changes, for the handler tests.
pub(super) fn names() -> Handled {
    Handled::Properties {
        properties: vec![UiaPropertyId(30005)],
        scope: TreeScope::Element,
    }
}

/// The follow the handler tests register for.
pub(super) const FOLLOW: Route = Route::Follow {
    number: 4,
    window: 12,
};

/// The replay answers a handler's registration as recorded and keeps its
/// sink under the recorded handler's id, into which it delivers a recorded
/// invocation; a handler the recording lacks is a miss, and keeps no sink.
#[test]
fn a_replayed_handler_keeps_its_sink_by_the_recorded_id() {
    UIA_SINKS.with(|sinks| sinks.borrow_mut().clear());
    let written = Written::new();
    let mut recorded = Recorded::new(Fake, written);
    let request = recorded.element_of(&1).unwrap().unwrap();
    let group = recorded.create_event_handler_group().unwrap().unwrap();
    let handler = recorded
        .add_handler(&group, &names(), &request, FOLLOW, UiaSink::new(|_| {}))
        .unwrap()
        .unwrap();
    let (request_id, group_id, handler_id) = (
        request.id().unwrap(),
        group.id().unwrap(),
        handler.id().unwrap(),
    );
    let mut replayed = Replayed::new(Lines::of(written));
    assert_eq!(replayed.element_of(&1), Ok(Ok(request_id)));
    assert_eq!(replayed.create_event_handler_group(), Ok(Ok(group_id)));
    let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let into = std::rc::Rc::clone(&heard);
    let sink = ReplayedSink::new(move |callback| into.borrow_mut().push(callback));
    let added = replayed.add_handler(&group_id, &names(), &request_id, FOLLOW, sink);
    assert_eq!(added, Ok(Ok(handler_id)));
    let other = Route::Follow {
        number: 5,
        window: 12,
    };
    let missed = replayed.add_handler(
        &group_id,
        &names(),
        &request_id,
        other,
        ReplayedSink::new(|_| {}),
    );
    assert_eq!(missed, Err(Missed));
    let handlers = &replayed.source().handlers;
    assert_eq!(handlers.len(), 1);
    assert_eq!(handlers[0].0, handler_id);
    let focus = UiaCallback::Focus { sender: request_id };
    handlers[0].1.deliver(focus.clone());
    assert_eq!(*heard.borrow(), [focus]);
}

/// An answer names the objects it holds, in order, and renumbers each of
/// them, whatever its shape: an optional element, a pair, the elements a
/// property names (a value names none), and the object an MSAA move
/// reached (a child or nothing names none). Each is replayed as it is.
#[test]
fn an_answer_names_and_renumbers_its_objects_by_its_shape() {
    use crate::api::msaa::Reached;
    use crate::api::uia::ElementsOr;
    use crate::api::{El, Named, Ob, Reach, Shape};
    let mut some = Some(object(1));
    assert_eq!(ids_of::<Option<El>>(&mut some), [object(1)]);
    assert_eq!(some, Some(object(11)));
    assert_eq!(ids_of::<Option<El>>(&mut None), []);
    let mut pair = (object(2), Some(object(3)));
    assert_eq!(
        ids_of::<(El, Option<Ob>)>(&mut pair),
        [object(2), object(3)]
    );
    assert_eq!(pair, (object(12), Some(object(13))));
    let mut named = ElementsOr::Elements(vec![object(4), object(5)]);
    assert_eq!(ids_of::<Named>(&mut named), [object(4), object(5)]);
    assert_eq!(named, ElementsOr::Elements(vec![object(14), object(15)]));
    let mut value = ElementsOr::Value(crate::raw::Raw::Bool(true));
    assert_eq!(ids_of::<Named>(&mut value), []);
    let mut reached = Reached::Object(object(6));
    assert_eq!(ids_of::<Reach>(&mut reached), [object(6)]);
    assert_eq!(reached, Reached::Object(object(16)));
    for mut none in [Reached::Child(3), Reached::Nothing, Reached::Other] {
        let before = none.clone();
        assert_eq!(ids_of::<Reach>(&mut none), []);
        assert_eq!(none, before);
    }
    let mut no_blob = |_| None;
    assert_eq!(
        <(El, Option<Ob>)>::resolved::<()>(pair, &mut no_blob),
        Some((object(12), Some(object(13))))
    );
    assert_eq!(
        <Reach>::resolved::<()>(reached, &mut no_blob),
        Some(Reached::Object(object(16)))
    );
    assert_eq!(
        <Named>::resolved::<()>(named.clone(), &mut no_blob),
        Some(named)
    );
}
