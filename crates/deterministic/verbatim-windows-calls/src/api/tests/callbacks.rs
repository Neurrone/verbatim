//! The registrations: each hook and handler recorded and replayed by its id.

use std::sync::{Mutex, PoisonError};

use super::{Fake, Lines, TestApi, Written};
use crate::api::callback::{
    Handled, MsaaCallback, ReplayedSink, Route, TreeScope, UiaCallback, UiaEventApi, UiaSink,
    WinEventApi, WinEventSink,
};
use crate::api::uia::numbers::property;
use crate::api::{Recorded, Replayed};
use verbatim_model::objects::objid;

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
        if process == crate::api::HookScope::One(verbatim_model::Pid::of::<7>()) {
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
    object: objid::CLIENT,
    child: 0,
    thread: 3,
    time: 99,
};

/// A hook's registration writes its call, which holds the hook's id, and
/// whether it was made, and each callback its sink receives a `delivered` line naming that id
/// before the callback is handed on; a refused one answers so; the
/// hook's drop writes its release.
#[test]
fn a_recorded_hook_writes_its_registration_and_each_delivery() {
    SINKS.with(|sinks| sinks.borrow_mut().clear());
    let written = Written::new();
    let mut recorded = Recorded::new(Fake, written);
    let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let into = std::rc::Rc::clone(&heard);
    let sink = WinEventSink::new(std::sync::Arc::default(), move |callback, _| {
        into.borrow_mut().push(callback);
        Ok(())
    });
    let hook = recorded
        .set_win_event_hook(0x8005, crate::api::HookScope::AllProcesses, sink)
        .unwrap()
        .unwrap();
    let failed = recorded.set_win_event_hook(
        0x8005,
        crate::api::HookScope::One(verbatim_model::Pid::of::<7>()),
        WinEventSink::new(std::sync::Arc::default(), |_, _| Ok(())),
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
            r#"["registration win_event",32773,"all_processes","o1.1"]"#,
            r"[1,true]",
            r#"["registration win_event",32773,{"one":7},"o1.2"]"#,
            r"[3,false]",
            r#"{"to":"o1.1","callback":{"msaa":{"win_event":{"event":32773,"window":12,"object":-4,"child":0,"thread":3,"time":99}}},"trace":1}"#,
            r#"{"reference":"r1.1","object":"o1.1"}"#,
            "6",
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
            WinEventSink::new(std::sync::Arc::default(), |_, _| Ok(())),
        )
        .unwrap()
        .unwrap();
    let id = hook.id().unwrap();
    let mut replayed = Replayed::new(Lines::of(written));
    let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let into = std::rc::Rc::clone(&heard);
    let sink = WinEventSink::new(std::sync::Arc::default(), move |callback, _| {
        into.borrow_mut().push(callback);
        Ok(())
    });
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
        WinEventSink::new(std::sync::Arc::default(), |_, _| Ok(())),
    );
    assert!(missed.is_err());
    assert_eq!(replayed.source().hooks.len(), 1);
}

thread_local! {
    /// The UI Automation handlers [`Fake`] was given, in order.
    static UIA_SINKS: std::cell::RefCell<Vec<UiaSink<String>>> = const { std::cell::RefCell::new(Vec::new()) };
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
fn names() -> Handled {
    Handled::Properties {
        properties: vec![property::NAME],
        scope: TreeScope::Element,
    }
}

/// The follow the handler tests register for.
const FOLLOW: Route = Route::Follow {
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
        .add_handler(
            &group,
            &names(),
            &request,
            FOLLOW,
            UiaSink::new(std::sync::Arc::default(), |_, _| Ok(())),
        )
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
    let sink = ReplayedSink::new(move |callback, _| {
        into.borrow_mut().push(callback);
        Ok(())
    });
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
        ReplayedSink::new(|_, _| Ok(())),
    );
    assert!(missed.is_err());
    let handlers = &replayed.source().handlers;
    assert_eq!(handlers.len(), 1);
    assert_eq!(handlers[0].0, handler_id);
    let focus = UiaCallback::Focus { sender: request_id };
    handlers[0]
        .1
        .deliver(focus.clone(), std::num::NonZeroU64::MIN);
    assert_eq!(*heard.borrow(), [focus]);
}

/// The focus handler's call names its cache request and its own id;
/// a focus its sink receives is written naming that id and its sender by
/// a new id; its removal names the handler. The replay answers both as
/// recorded and keeps the sink under the recorded id.
#[test]
fn a_focus_handler_is_recorded_and_replayed_by_its_id() {
    UIA_SINKS.with(|sinks| sinks.borrow_mut().clear());
    let written = Written::new();
    let mut recorded = Recorded::new(Fake, written);
    let request = recorded.element_of(&1).unwrap().unwrap();
    let focus = recorded
        .add_focus_handler(
            &request,
            UiaSink::new(std::sync::Arc::default(), |_, _| Ok(())),
        )
        .unwrap()
        .unwrap();
    let sender = UiaCallback::Focus {
        sender: "edit".to_owned(),
    };
    UIA_SINKS.with(|sinks| sinks.borrow()[0].deliver(sender));
    assert_eq!(recorded.remove_focus_handler(&focus), Ok(Ok(())));
    let (request_id, focus_id) = (request.id().unwrap(), focus.id().unwrap());
    drop((focus, request));
    let content: Vec<String> = written
        .lines()
        .iter()
        .map(|line| line.content().unwrap())
        .collect();
    assert_eq!(
        content,
        [
            r#"["test element_of",1]"#,
            r#"[1,{"Ok":"o1.1"}]"#,
            r#"["registration uia_focus","o1.1","o1.2"]"#,
            r#"[3,{"Ok":null}]"#,
            r#"{"to":"o1.2","callback":{"uia":{"focus":{"sender":"o1.3"}}},"trace":1}"#,
            r#"{"reference":"r1.3","object":"o1.3"}"#,
            "6",
            r#"["registration uia_remove_focus","o1.2"]"#,
            r#"[8,{"Ok":null}]"#,
            r#"{"reference":"r1.2","object":"o1.2"}"#,
            "10",
            r#"{"reference":"r1.1","object":"o1.1"}"#,
            "12",
        ]
    );
    let mut replayed = Replayed::new(Lines::of(written));
    assert_eq!(replayed.element_of(&1), Ok(Ok(request_id)));
    let added = replayed.add_focus_handler(&request_id, ReplayedSink::new(|_, _| Ok(())));
    assert_eq!(added, Ok(Ok(focus_id)));
    let handlers = &replayed.source().handlers;
    assert_eq!(
        handlers.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        [focus_id]
    );
}

/// A handler's call names its group, its cache request and its plan's
/// route, and its own id; each invocation its sink receives writes a
/// `delivered` line naming that id and its sender by a new id before it is
/// handed on, the sender held under that id; a refused handler answers its
/// code; a group's removal answers its code.
#[test]
fn a_recorded_handler_writes_its_registration_and_each_invocation() {
    UIA_SINKS.with(|sinks| sinks.borrow_mut().clear());
    let written = Written::new();
    let mut recorded = Recorded::new(Fake, written);
    let element = recorded.element_of(&1).unwrap().unwrap();
    let request = recorded.element_of(&1).unwrap().unwrap();
    let group = recorded.create_event_handler_group().unwrap().unwrap();
    let heard = std::sync::Arc::new(Mutex::new(Vec::new()));
    let into = std::sync::Arc::clone(&heard);
    let sink = UiaSink::new(
        std::sync::Arc::default(),
        move |callback: UiaCallback<crate::api::Held<String>>, _| {
            let (callback, sender) = callback.with_sender(());
            into.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((callback, sender.id().unwrap()));
            Ok(())
        },
    );
    let handler = recorded
        .add_handler(&group, &names(), &request, FOLLOW, sink)
        .unwrap()
        .unwrap();
    let structure = Handled::Structure {
        scope: TreeScope::Element,
    };
    let refused = recorded.add_handler(
        &group,
        &structure,
        &request,
        FOLLOW,
        UiaSink::new(std::sync::Arc::default(), |_, _| Ok(())),
    );
    assert!(refused.unwrap().is_err());
    assert_eq!(
        recorded.add_event_handler_group(&element, &group),
        Ok(Ok(()))
    );
    let property = UiaCallback::Property {
        sender: "button".to_owned(),
        property: property::NAME,
        value: crate::raw::Raw::Bool(true),
    };
    UIA_SINKS.with(|sinks| {
        let sink = &sinks.borrow()[0];
        let property = sink.reading(|| property);
        sink.deliver(property);
    });
    assert_eq!(
        recorded.remove_event_handler_group(&element, &group),
        Ok(Err(-2))
    );
    drop((handler, group, request, element));
    let heard = heard.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let sender = heard[0].1;
    assert_eq!(
        heard,
        [(
            UiaCallback::Property {
                sender: (),
                property: property::NAME,
                value: crate::raw::Raw::Bool(true),
            },
            sender,
        )]
    );
    let content: Vec<String> = written
        .lines()
        .iter()
        .map(|line| line.content().unwrap())
        .collect();
    assert_eq!(
        content,
        [
            r#"["test element_of",1]"#,
            r#"[1,{"Ok":"o1.1"}]"#,
            r#"["test element_of",1]"#,
            r#"[3,{"Ok":"o1.2"}]"#,
            r#"["registration uia_group"]"#,
            r#"[5,{"Ok":"o1.3"}]"#,
            r#"["registration uia_handler","o1.3",{"properties":{"properties":[30005],"scope":"element"}},"o1.2",{"follow":{"number":4,"window":12}},"o1.4"]"#,
            r#"[7,{"Ok":null}]"#,
            r#"["registration uia_handler","o1.3",{"structure":{"scope":"element"}},"o1.2",{"follow":{"number":4,"window":12}},"o1.5"]"#,
            r#"[9,{"Err":-5}]"#,
            r#"["registration uia_add_group","o1.1","o1.3"]"#,
            r#"[11,{"Ok":null}]"#,
            r#"["outside event_value"]"#,
            r#"[13,{"Ok":null}]"#,
            r#"{"to":"o1.4","callback":{"uia":{"property":{"sender":"o1.6","property":30005,"value":{"bool":true}}}},"trace":1}"#,
            r#"{"reference":"r1.6","object":"o1.6"}"#,
            "16",
            r#"["registration uia_remove_group","o1.1","o1.3"]"#,
            r#"[18,{"Err":-2}]"#,
            r#"{"reference":"r1.4","object":"o1.4"}"#,
            "20",
            r#"{"reference":"r1.3","object":"o1.3"}"#,
            "22",
            r#"{"reference":"r1.2","object":"o1.2"}"#,
            "24",
            r#"{"reference":"r1.1","object":"o1.1"}"#,
            "26",
        ]
    );
}
