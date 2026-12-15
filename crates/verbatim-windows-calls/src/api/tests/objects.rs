//! The objects a call and its answer name, by their shapes.

use std::num::NonZeroU32;

use super::callbacks::UIA_SINKS;
use super::{Fake, Lines, TestApi, TestCall, Written};
use crate::api::callback::{ReplayedSink, UiaCallback, UiaEventApi, UiaSink};
use crate::api::{Recorded, Replayed};
use crate::object::{ObjectId, ThreadNo};

/// A call is written `[kind, args...]` and read back as it was; a call
/// whose kind names no method, or whose arguments are one too few or too
/// many, is refused.
#[test]
fn a_call_is_its_kind_then_its_arguments() {
    let calls = [
        crate::api::Call::Test(TestCall::ElementOf { window: 1 }),
        crate::api::Call::Registration(crate::api::Registration::WinEvent {
            event: 0x8005,
            process: crate::api::HookScope::One(verbatim_model::Pid(7)),
        }),
        crate::api::Call::Registration(crate::api::Registration::UiaGroup {}),
    ];
    let texts: Vec<String> = calls
        .iter()
        .map(|call| serde_json::to_string(call).unwrap())
        .collect();
    assert_eq!(
        texts,
        [
            r#"["test element_of",1]"#,
            r#"["registration win_event",32773,{"one":7}]"#,
            r#"["registration uia_group"]"#,
        ]
    );
    for (call, text) in calls.iter().zip(&texts) {
        assert_eq!(
            &serde_json::from_str::<crate::api::Call>(text).unwrap(),
            call
        );
    }
    for bad in [
        r#"["test element_of"]"#,
        r#"["test element_of",1,2]"#,
        r#"["test elements",1]"#,
        r#"["testelement_of",1]"#,
        r#"["registration win_event",32773]"#,
        r#"["registration uia_group",1]"#,
        r"[]",
    ] {
        assert!(
            serde_json::from_str::<crate::api::Call>(bad).is_err(),
            "{bad}"
        );
    }
}

/// The focus handler's call names its cache request and answers its id;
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
        .add_focus_handler(&request, UiaSink::new(|_| {}))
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
            r#"["registration uia_focus","o1.1"]"#,
            r#"[3,{"Ok":"o1.2"}]"#,
            r#"{"to":"o1.2","callback":{"uia":{"focus":{"sender":"o1.3"}}}}"#,
            r#"{"object":"o1.3"}"#,
            r#"["registration uia_remove_focus","o1.2"]"#,
            r#"[7,{"Ok":null}]"#,
            r#"{"object":"o1.2"}"#,
            r#"{"object":"o1.1"}"#,
        ]
    );
    let mut replayed = Replayed::new(Lines::of(written));
    assert_eq!(replayed.element_of(&1), Ok(Ok(request_id)));
    let added = replayed.add_focus_handler(&request_id, ReplayedSink::new(|_| {}));
    assert_eq!(added, Ok(Ok(focus_id)));
    let handlers = &replayed.source().handlers;
    assert_eq!(
        handlers.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        [focus_id]
    );
}

/// The object `n` of the first thread.
pub(super) fn object(n: u32) -> ObjectId {
    ObjectId {
        thread: ThreadNo(NonZeroU32::MIN),
        n: NonZeroU32::new(n).unwrap(),
    }
}

/// The ids an answer of `S` names, in order, then renumbered by ten.
pub(super) fn ids_of<S: crate::api::Shape>(at: &mut S::At<crate::api::Ids>) -> Vec<ObjectId> {
    let mut named = Vec::new();
    S::ids(at, &mut named);
    S::ids_mut(at, &mut |id| *id = object(id.n.get() + 10));
    let mut blobs = Vec::new();
    S::blobs(at, &mut blobs);
    assert_eq!(blobs, [], "an answer of objects names no blob");
    named
}
