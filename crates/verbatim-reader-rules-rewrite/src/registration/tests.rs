//! The registration plan's calls, made through a replayed API whose source
//! answers each registration call as a test says, and keeps the calls.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::rc::Rc;
use verbatim_windows_calls::api::uia::UiaPropertyId;

use verbatim_model::WindowHandle;
use verbatim_model::event_kind::EventKind;
use verbatim_model::objects::FollowGroup;
use verbatim_protocol::peer::RequestNumber;
use verbatim_windows_calls::api::uia::UiaCall;
use verbatim_windows_calls::api::{
    Call, Handled, Registration, Replayed, ReplayedSink, Route, Source, TreeScope, WinEventSink,
};
use verbatim_windows_calls::json::Json;
use verbatim_windows_calls::object::{ObjectId, ThreadNo};

use super::{Following, Registrar, desktop_parts, follow_parts};
use crate::platform::{CallError, ReplayMayBlock, UnopenedElement};
use crate::run::FollowedElement;

/// A source that answers every registration call made, but adds a group
/// to an element of `refused`, which it answers `E_FAIL`, and keeps each
/// call, named shortly, and each sink's handler.
#[derive(Debug, Default)]
struct Plan {
    minted: u32,
    refused: BTreeSet<ObjectId>,
    calls: Rc<RefCell<Vec<String>>>,
    handlers: Vec<ObjectId>,
}

/// An id of thread 1.
fn id(n: u32) -> ObjectId {
    ObjectId {
        thread: ThreadNo(NonZeroU32::MIN),
        n: NonZeroU32::new(n).unwrap(),
    }
}

const E_FAIL: i32 = 0x8000_4005_u32.cast_signed();

impl Plan {
    fn mint(&mut self) -> Json {
        self.minted += 1;
        Json::of(&Ok::<_, i32>(id(self.minted))).unwrap()
    }
}

/// A route named shortly.
fn route(route: Route) -> String {
    match route {
        Route::Desktop => "desktop".to_owned(),
        Route::Follow { number, window } => format!("follow {number} in {window}"),
    }
}

impl Source for Plan {
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "the plan's source answers the registration's calls alone, and fails the test at any other"
    )]
    fn answer(&mut self, call: &Call) -> Option<Json> {
        let done = Json::of(&Ok::<(), i32>(())).unwrap();
        let (name, answer) = match call {
            Call::Uia(UiaCall::CacheRequest { properties }) => {
                (format!("cache of {}", properties.len()), self.mint())
            }
            Call::Uia(UiaCall::RootElement { .. }) => ("root".to_owned(), self.mint()),
            Call::Uia(UiaCall::RemoveAllEventHandlers {}) => ("remove all".to_owned(), done),
            Call::Registration(Registration::UiaFocus { .. }) => ("focus".to_owned(), self.mint()),
            Call::Registration(Registration::UiaGroup {}) => ("group".to_owned(), self.mint()),
            Call::Registration(Registration::UiaHandler {
                handled, route: to, ..
            }) => {
                let handled = match handled {
                    Handled::Event { event, scope } => format!("event {event} {scope:?}"),
                    Handled::Properties { properties, scope } => {
                        format!("{} properties {scope:?}", properties.len())
                    }
                    Handled::Structure { .. } | Handled::Notification { .. } => {
                        panic!("the plan adds none")
                    }
                };
                (format!("handler {handled} for {}", route(*to)), self.mint())
            }
            Call::Registration(Registration::UiaAddGroup { element, group }) => {
                let answer = if self.refused.contains(element) {
                    Json::of(&Err::<(), i32>(E_FAIL)).unwrap()
                } else {
                    done
                };
                (format!("add {group} to {element}"), answer)
            }
            Call::Registration(Registration::UiaRemoveGroup { element, group }) => {
                (format!("remove {group} from {element}"), done)
            }
            Call::Registration(Registration::UiaRemoveFocus { handler }) => {
                (format!("remove focus {handler}"), done)
            }
            other => panic!("a call the plan makes none of: {other:?}"),
        };
        self.calls.borrow_mut().push(name);
        Some(answer)
    }

    fn unparsed(&mut self, call: &Call, error: &serde_json::Error) {
        panic!("{call:?}: {error}");
    }

    fn now(&mut self) -> u64 {
        panic!("the plan reads no clock");
    }

    fn hooked(&mut self, _: ObjectId, _: WinEventSink) {
        panic!("the plan sets no hook");
    }

    fn handled(&mut self, handler: ObjectId, _: ReplayedSink) {
        self.handlers.push(handler);
    }

    fn refused(&mut self) -> bool {
        panic!("a registration is no counted call; the gate is never asked");
    }

    fn blob(
        &mut self,
        call: &Call,
        hash: verbatim_windows_calls::blob::Hash,
    ) -> Option<std::sync::Arc<[u8]>> {
        panic!("{call:?}: a registration's answer names no blob, yet named {hash}");
    }
}

/// A sink for the tests, which no invocation reaches.
fn sink() -> ReplayedSink {
    ReplayedSink::new(|_| panic!("no invocation"))
}

/// The desktop's registration fetches the root with the focus's cache
/// request, adds the focus handler, then builds the global group, each of
/// its handlers over the desktop's subtree, and registers it on the root;
/// each handler's sink is kept under its id.
#[test]
fn the_desktop_registers_its_root_then_its_focus_then_its_group() {
    let mut api = Replayed::new(Plan::default());
    let mut registrar = Registrar::default();
    let mut kinds = Vec::new();
    let made = registrar.desktop(&mut api, |kind| {
        kinds.push(kind);
        sink()
    });
    assert_eq!(made, Ok(()));
    let parts = desktop_parts();
    let mut expected = vec![
        format!("cache of {}", super::focus_cache().len()),
        "root".to_owned(),
        "focus".to_owned(),
        "group".to_owned(),
    ];
    let mut caches: Vec<&[UiaPropertyId]> = Vec::new();
    for part in &parts {
        if !caches.contains(&part.cache.as_slice()) {
            caches.push(&part.cache);
            expected.push(format!("cache of {}", part.cache.len()));
        }
        let Handled::Event { event, scope } = &part.handled else {
            panic!("the desktop's group has events alone");
        };
        assert_eq!(*scope, TreeScope::Subtree);
        expected.push(format!("handler event {event} Subtree for desktop"));
    }
    expected.push("add o1.4 to o1.2".to_owned());
    assert_eq!(*api.source().calls.borrow(), expected);
    let mut heard = vec![EventKind::UiaFocus];
    heard.extend(parts.iter().map(|part| part.kind));
    assert_eq!(kinds, heard);
    assert_eq!(api.source().handlers.len(), parts.len() + 1);
}

/// A failed group on the desktop's root answers the failure and removes
/// the focus handler it added.
#[test]
fn a_failed_desktop_group_removes_its_focus_handler() {
    let mut plan = Plan::default();
    // The root is the second id minted, after the focus's cache request.
    plan.refused.insert(id(2));
    let mut api = Replayed::new(plan);
    let mut registrar = Registrar::default();
    let made = registrar.desktop(&mut api, |_| sink());
    assert!(matches!(made, Err(CallError::Failed(_))), "{made:?}");
    let calls = api.source().calls.borrow().clone();
    assert_eq!(calls.last().map(String::as_str), Some("remove focus o1.3"));
}

/// A follow's element, on its way to the registration thread.
fn followed(element: ObjectId, window: isize) -> FollowedElement<ObjectId> {
    FollowedElement {
        element: UnopenedElement::of::<Replayed<Plan>>(element),
        window: WindowHandle::from(window),
    }
}

/// A follow registers each element's group in order and stops at the first
/// that fails, answering its failure; the elements before stay registered
/// until the follow is removed, which removes each once.
#[test]
fn a_follow_stops_at_its_first_failed_element_and_keeps_those_before() {
    let (first, second, third) = (id(101), id(102), id(103));
    let mut plan = Plan::default();
    plan.refused.insert(second);
    let mut api = Replayed::new(plan);
    let mut registrar = Registrar::default();
    let number = RequestNumber(std::num::NonZeroU64::new(9).unwrap());
    let following = Following {
        number,
        elements: vec![followed(first, 5), followed(second, 6), followed(third, 7)],
        group: FollowGroup::Base,
    };
    let mut routed = Vec::new();
    let registered = registrar.follow(&mut api, &ReplayMayBlock, following, |of, kind| {
        routed.push((of.1, kind));
        sink()
    });
    assert_eq!(registered.number, number);
    assert!(matches!(registered.made, Err(CallError::Failed(_))));
    let calls = std::mem::take(&mut *api.source().calls.borrow_mut());
    let adds: Vec<_> = calls
        .iter()
        .filter(|call| call.starts_with("add "))
        .collect();
    assert_eq!(adds, ["add o1.1 to o1.101", "add o1.6 to o1.102"]);
    assert!(calls.iter().any(|call| call.ends_with("for follow 9 in 6")));
    assert!(!calls.iter().any(|call| call.ends_with("for follow 9 in 7")));
    let kinds = [
        EventKind::UiaPropertyChanged,
        EventKind::UiaTextSelectionChanged,
    ];
    let windows = [5, 5, 6, 6].map(WindowHandle::from);
    let expected: Vec<_> = windows.into_iter().zip(kinds.into_iter().cycle()).collect();
    assert_eq!(routed, expected);
    registrar.unfollow(&mut api, number);
    registrar.unfollow(&mut api, number);
    assert_eq!(*api.source().calls.borrow(), ["remove o1.1 from o1.101"]);
}

/// Each follow group holds the followed properties; the caret's changes in
/// all but a console's; and the text's only in the extended groups.
#[test]
fn each_follow_group_holds_its_parts() {
    let kinds = |group| -> Vec<EventKind> {
        follow_parts(group)
            .into_iter()
            .map(|part| part.kind)
            .collect()
    };
    let (properties, caret, text) = (
        EventKind::UiaPropertyChanged,
        EventKind::UiaTextSelectionChanged,
        EventKind::UiaTextChanged,
    );
    assert_eq!(kinds(FollowGroup::Base), [properties, caret]);
    assert_eq!(kinds(FollowGroup::Extended), [properties, caret, text]);
    assert_eq!(
        kinds(FollowGroup::Terminal { console: false }),
        [properties, caret, text]
    );
    assert_eq!(kinds(FollowGroup::Terminal { console: true }), [properties]);
}
