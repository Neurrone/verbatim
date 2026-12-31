//! The registration plan's calls, made through a replayed API whose source
//! answers each registration call as a test says, and keeps the calls.

use crate::values::uia;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::rc::Rc;
use verbatim_windows_calls::api::uia::numbers::event as uia_event;
use verbatim_windows_calls::api::uia::{TreeStep, UiaPropertyId};

use verbatim_model::WindowHandle;
use verbatim_model::objects::FollowGroup;
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::RequestNumber;
use verbatim_windows_calls::api::uia::UiaCall;
use verbatim_windows_calls::api::{
    Asked, Call, Handled, Registration, Replayed, ReplayedSink, Route, Source, TreeScope,
    WinEventSink,
};
use verbatim_windows_calls::json::Json;
use verbatim_windows_calls::object::{ObjectId, ThreadNo};

use super::{Following, Handler, Registrar, desktop_parts, follow_parts};
use crate::platform::{CallError, GoneBy};
use crate::run::{Followed, FollowedElement};

/// A source that answers every registration call made, but adds a group
/// to an element of `refused`, which it answers `E_FAIL`, and keeps each
/// call, named shortly, and each sink's handler.
#[derive(Debug, Default)]
struct Plan {
    minted: u32,
    /// The focused element, and the parent of each element that has one.
    focused: Cell<Option<ObjectId>>,
    parents: BTreeMap<ObjectId, ObjectId>,
    refused: BTreeSet<ObjectId>,
    /// Elements whose group's removal it answers `E_FAIL`, and whether it
    /// answers a focus handler's removal so.
    unremovable: BTreeSet<ObjectId>,
    focus_unremovable: bool,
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

/// The runtime id every element of `id` has here.
fn runtime_id(id: ObjectId) -> Vec<i32> {
    vec![42, i32::try_from(id.n.get()).unwrap()]
}

const E_FAIL: i32 = 0x8000_4005_u32.cast_signed();

impl Plan {
    fn mint(&mut self) -> Json {
        Json::of(&Ok::<_, i32>(self.minted())).unwrap()
    }

    fn minted(&mut self) -> ObjectId {
        self.minted += 1;
        id(self.minted)
    }
}

/// What a handler is added for, named shortly.
fn handled(handled: &Handled) -> String {
    match handled {
        Handled::Event { event, scope } => format!("event {event} {scope:?}"),
        Handled::Properties { properties, scope } => {
            format!("{} properties {scope:?}", properties.len())
        }
        Handled::Notification { scope } => format!("notifications {scope:?}"),
        Handled::ActiveTextPosition { scope } => {
            format!("active text position {scope:?}")
        }
        Handled::Structure { .. } => panic!("the plan adds none"),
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
    fn answer(&mut self, call: &Call) -> Option<Json> {
        let done = Json::of(&Ok::<(), i32>(())).unwrap();
        let (name, answer) = match call {
            Call::Uia(UiaCall::CacheRequest { properties }) => {
                (format!("cache of {}", properties.len()), self.mint())
            }
            Call::Uia(UiaCall::RootElement { .. }) => ("root".to_owned(), self.mint()),
            Call::Uia(UiaCall::Focused { .. }) => {
                let focused = self.focused.get().ok_or(E_FAIL);
                return Some(Json::of(&focused).unwrap());
            }
            Call::Uia(UiaCall::RawViewWalker {}) => return Some(self.mint()),
            Call::Uia(UiaCall::Walk { from, step, .. }) => {
                assert_eq!(*step, TreeStep::Parent);
                let parent = Ok::<_, i32>(self.parents.get(from));
                return Some(Json::of(&parent).unwrap());
            }
            Call::Uia(UiaCall::RuntimeId { element }) => {
                return Some(Json::of(&Ok::<_, i32>(runtime_id(*element))).unwrap());
            }
            Call::Uia(UiaCall::RemoveAllEventHandlers {}) => ("remove all".to_owned(), done),
            Call::Registration(Registration::Sink {
                asked: Asked::UiaFocus { .. },
                ..
            }) => ("focus".to_owned(), done),
            Call::Registration(Registration::UiaGroup {}) => ("group".to_owned(), self.mint()),
            Call::Registration(Registration::Sink {
                asked:
                    Asked::UiaHandler {
                        handled, route: to, ..
                    },
                ..
            }) => {
                let handled = self::handled(handled);
                (format!("handler {handled} for {}", route(*to)), done)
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
                let answer = if self.unremovable.contains(element) {
                    Json::of(&Err::<(), i32>(E_FAIL)).unwrap()
                } else {
                    done
                };
                (format!("remove {group} from {element}"), answer)
            }
            Call::Registration(Registration::UiaRemoveFocus { handler }) => {
                let answer = if self.focus_unremovable {
                    Json::of(&Err::<(), i32>(E_FAIL)).unwrap()
                } else {
                    done
                };
                (format!("remove focus {handler}"), answer)
            }
            other => panic!("a call the plan makes none of: {other:?}"),
        };
        self.calls.borrow_mut().push(name);
        Some(answer)
    }

    fn unparsed(&mut self, call: &Call, error: &serde_json::Error) {
        panic!("{call:?}: {error}");
    }

    fn now(&mut self) -> Option<u64> {
        panic!("the plan reads no clock");
    }

    fn began(&mut self) -> Option<u64> {
        panic!("no turn");
    }

    fn timer(&mut self, due: u64) -> bool {
        panic!("no timer, due at {due}");
    }

    fn due(&mut self, _: Option<u64>) -> bool {
        false
    }

    fn dropped(&mut self) -> Option<verbatim_windows_calls::api::Refusal> {
        None
    }

    fn hooked(&mut self, _: ObjectId, _: WinEventSink) {
        panic!("the plan sets no hook");
    }

    fn handled(&mut self, handler: ObjectId, _: ReplayedSink) {
        self.handlers.push(handler);
    }

    fn registering(&mut self, _: &Asked) -> Option<ObjectId> {
        Some(self.minted())
    }

    fn handed(
        &self,
        _: verbatim_windows_calls::api::route::Route,
        _: &str,
    ) -> Option<std::num::NonZeroU64> {
        None
    }

    fn refused(&mut self) -> bool {
        panic!("a registration is no counted call; the gate is never asked");
    }

    fn unwritten(&mut self, _: std::num::NonZeroU32) -> Option<std::io::Error> {
        panic!("a registration writes nothing to Core");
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
    ReplayedSink::new(|_, _| panic!("no invocation"))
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
        expected.push(format!("handler {} for desktop", handled(&part.handled)));
    }
    expected.push("add o1.4 to o1.2".to_owned());
    assert_eq!(*api.source().calls.borrow(), expected);
    let mut heard = vec![EventKind::UiaFocus];
    heard.extend(parts.iter().map(|part| part.kind));
    assert_eq!(kinds, heard);
    assert_eq!(api.source().handlers.len(), parts.len() + 1);
}

/// The desktop's registrations, written out: NVDA's selective global group
/// (`UIAHandler/__init__.py` 241 to 285, 599 to 640), each over the
/// desktop's subtree, and each event's sender cached with its control's
/// facts, a progress bar's and a drag effect's with what they tell too.
#[test]
fn the_desktops_registrations_are_nvdas() {
    let facts = [
        uia::RUNTIME_ID,
        uia::PROCESS_ID,
        uia::CONTROL_TYPE,
        uia::NAME,
        uia::AUTOMATION_ID,
        uia::CLASS_NAME,
        uia::NATIVE_WINDOW,
        uia::FRAMEWORK_ID,
        uia::HAS_TEXT,
        uia::TOGGLE_STATE,
        uia::PROVIDER_DESCRIPTION,
        uia::IS_DIALOG,
    ];
    let event = |event| Handled::Event {
        event,
        scope: TreeScope::Subtree,
    };
    let property = |property| Handled::Properties {
        properties: vec![property],
        scope: TreeScope::Subtree,
    };
    let scope = TreeScope::Subtree;
    let expected: Vec<(EventKind, Handled, &[UiaPropertyId])> = vec![
        (EventKind::UiaMenuOpened, event(uia_event::MENU_OPENED), &[]),
        (
            EventKind::UiaElementSelected,
            event(uia_event::ELEMENT_SELECTED),
            &[],
        ),
        (
            EventKind::UiaWindowOpened,
            event(uia_event::WINDOW_OPENED),
            &[],
        ),
        (
            EventKind::UiaNotification,
            Handled::Notification { scope },
            &[],
        ),
        (
            EventKind::UiaProgress,
            property(uia::RANGE_VALUE),
            &[
                uia::BOUNDING_RECTANGLE,
                uia::IS_OFFSCREEN,
                uia::RANGE_VALUE,
                uia::RANGE_MINIMUM,
                uia::RANGE_MAXIMUM,
            ],
        ),
        (
            EventKind::UiaSelectionAdded,
            event(uia_event::ADDED_TO_SELECTION),
            &[],
        ),
        (
            EventKind::UiaSelectionRemoved,
            event(uia_event::REMOVED_FROM_SELECTION),
            &[],
        ),
        (
            EventKind::UiaLiveRegionChanged,
            event(uia_event::LIVE_REGION_CHANGED),
            &[uia::LIVE_SETTING],
        ),
        (
            EventKind::UiaToolTipOpened,
            event(uia_event::TOOL_TIP_OPENED),
            &[],
        ),
        (
            EventKind::UiaSystemAlert,
            event(uia_event::SYSTEM_ALERT),
            &[],
        ),
        (
            EventKind::UiaLayoutInvalidated,
            event(uia_event::LAYOUT_INVALIDATED),
            &[],
        ),
        (EventKind::UiaDragStarted, event(uia_event::DRAG_START), &[]),
        (
            EventKind::UiaDragCancelled,
            event(uia_event::DRAG_CANCEL),
            &[],
        ),
        (
            EventKind::UiaDragCompleted,
            event(uia_event::DRAG_COMPLETE),
            &[],
        ),
        (
            EventKind::UiaDragEffect,
            property(uia::DRAG_DROP_EFFECT),
            &[uia::DRAG_DROP_EFFECT],
        ),
        (
            EventKind::UiaDropTargetEffect,
            property(uia::DROP_TARGET_EFFECT),
            &[uia::DROP_TARGET_EFFECT],
        ),
        (
            EventKind::UiaActiveTextPosition,
            Handled::ActiveTextPosition { scope },
            &[],
        ),
    ];
    let expected: Vec<_> = expected
        .into_iter()
        .map(|(kind, handled, brings)| {
            let mut cache = [&facts[..], brings].concat();
            cache.sort_unstable();
            (kind, handled, cache)
        })
        .collect();
    let parts: Vec<_> = desktop_parts()
        .into_iter()
        .map(|part| {
            let cache = part.cache;
            (part.kind, part.handled, cache)
        })
        .collect();
    assert_eq!(parts, expected);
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

/// A follow's element, as its worker read it.
fn followed(element: ObjectId, window: isize) -> FollowedElement {
    FollowedElement {
        key: verbatim_protocol::peer::fixtures::element_key(&runtime_id(element)),
        window: WindowHandle::new(window).unwrap(),
    }
}

/// A focus followed with no parent.
fn alone(focus: FollowedElement) -> Followed {
    Followed {
        focus,
        parent: None,
    }
}

/// A follow registers its focus's group and then the parent's, and answers
/// the parent's failure; the focus stays registered until the follow is
/// removed, which removes it once.
#[test]
fn a_follow_whose_parent_fails_keeps_its_focus() {
    let (first, second) = (id(101), id(102));
    let mut plan = Plan {
        focused: Cell::new(Some(first)),
        parents: BTreeMap::from([(first, second)]),
        ..Plan::default()
    };
    plan.refused.insert(second);
    let mut api = Replayed::new(plan);
    let mut registrar = Registrar::default();
    let number = RequestNumber(std::num::NonZeroU64::new(9).unwrap());
    let following = Following {
        number,
        followed: Some(Followed {
            focus: followed(first, 5),
            parent: Some(followed(second, 6)),
        }),
        group: FollowGroup::Base,
        trace: verbatim_protocol::peer::fixtures::TRACE,
    };
    let mut routed = Vec::new();
    let registered = registrar.follow(&mut api, following, |of, kind| {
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
    assert_eq!(adds, ["add o1.2 to o1.101", "add o1.9 to o1.102"]);
    assert!(calls.iter().any(|call| call.ends_with("for follow 9 in 6")));
    let kinds = [
        EventKind::UiaPropertyChanged,
        EventKind::UiaTextSelectionChanged,
    ];
    let windows = [5, 5, 6, 6].map(|window| WindowHandle::new(window).unwrap());
    let expected: Vec<_> = windows.into_iter().zip(kinds.into_iter().cycle()).collect();
    assert_eq!(routed, expected);
    registrar.unfollow(&mut api, number);
    registrar.unfollow(&mut api, number);
    assert_eq!(*api.source().calls.borrow(), ["remove o1.2 from o1.101"]);
}

/// A follow is registered on the element this thread finds focused, never on
/// one that only has another key: it is answered as gone, with nothing
/// registered.
#[test]
fn a_follow_of_an_element_without_the_focus_registers_nothing() {
    let mut api = Replayed::new(Plan {
        focused: Cell::new(Some(id(102))),
        ..Plan::default()
    });
    let mut registrar = Registrar::default();
    let following = Following {
        number: RequestNumber(std::num::NonZeroU64::new(9).unwrap()),
        followed: Some(alone(followed(id(101), 5))),
        group: FollowGroup::Base,
        trace: verbatim_protocol::peer::fixtures::TRACE,
    };
    let registered = registrar.follow(&mut api, following, |_, _| sink());
    assert_eq!(registered.made, Err(CallError::Gone(GoneBy::Check)));
    assert_eq!(*api.source().calls.borrow(), ["cache of 0"]);
    assert!(registrar.registrations().is_empty());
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

/// Registers the desktop, then a follow of the one element `element`, and
/// gives the follow's group's id, from the call that added it, with the
/// calls made so far taken.
fn desktop_and_follow(
    api: &mut Replayed<Plan>,
    registrar: &mut Registrar<Replayed<Plan>>,
    element: ObjectId,
) -> String {
    assert_eq!(registrar.desktop(api, |_| sink()), Ok(()));
    api.source().focused.set(Some(element));
    let number = RequestNumber(std::num::NonZeroU64::new(4).unwrap());
    let following = Following {
        number,
        followed: Some(alone(followed(element, 5))),
        group: FollowGroup::Base,
        trace: verbatim_protocol::peer::fixtures::TRACE,
    };
    let registered = registrar.follow(api, following, |_, _| sink());
    assert_eq!(registered.made, Ok(()));
    let calls = std::mem::take(&mut *api.source().calls.borrow_mut());
    let add = calls.last().expect("the follow's group was added");
    let group = add
        .strip_prefix("add ")
        .and_then(|rest| rest.strip_suffix(&format!(" to {element}")))
        .expect("the last call adds the follow's group");
    group.to_owned()
}

/// The registration thread's end removes the desktop's group from its root
/// and its focus handler, then each follow's groups, then every handler of
/// the client's.
#[test]
fn the_end_removes_every_registration_then_every_handler() {
    let mut api = Replayed::new(Plan::default());
    let mut registrar = Registrar::default();
    let group = desktop_and_follow(&mut api, &mut registrar, id(101));
    registrar.end(&mut api);
    assert_eq!(
        *api.source().calls.borrow(),
        [
            "remove o1.4 from o1.2".to_owned(),
            "remove focus o1.3".to_owned(),
            format!("remove {group} from o1.101"),
            "remove all".to_owned(),
        ]
    );
}

/// A removal that fails is tried once and its registration kept live, a
/// group's and the focus handler's alike, until the end's removal of every
/// handler takes them.
#[test]
fn a_failed_removal_is_kept_live_until_the_end() {
    let plan = Plan {
        unremovable: BTreeSet::from([id(101)]),
        focus_unremovable: true,
        ..Plan::default()
    };
    let mut api = Replayed::new(plan);
    let mut registrar = Registrar::default();
    let group = desktop_and_follow(&mut api, &mut registrar, id(101));
    let number = RequestNumber(std::num::NonZeroU64::new(4).unwrap());
    registrar.unfollow(&mut api, number);
    assert_eq!((registrar.follows.len(), registrar.unremoved.len()), (0, 1));
    registrar.end(&mut api);
    assert_eq!(
        *api.source().calls.borrow(),
        [
            format!("remove {group} from o1.101"),
            "remove o1.4 from o1.2".to_owned(),
            "remove focus o1.3".to_owned(),
            "remove all".to_owned(),
        ]
    );
}

/// The registration part holds each live registration, its kind, its route,
/// and its element's and handler's recording ids, and restores to a
/// registrar that saves to the same bytes, names the same registrations and
/// removes them with the same calls.
#[test]
fn the_registration_part_restores_to_the_same_bytes_and_registrations() {
    let mut api = Replayed::new(Plan::default());
    let mut registrar = Registrar::default();
    let group = desktop_and_follow(&mut api, &mut registrar, id(101));
    let part = registrar.save().expect("saved");
    let restored = Registrar::<Replayed<Plan>>::restore(&part).expect("restored");
    assert_eq!(restored.save().expect("saved again"), part);
    let listed = |registrar: &Registrar<Replayed<Plan>>| {
        let registrations = registrar.registrations();
        let each = registrations.iter().map(|each| {
            let handler = match each.handler {
                Handler::Group { on, handler } => format!("{handler} on {on}"),
                Handler::Focus(focus) => format!("focus {focus}"),
            };
            format!("{:?} {} {handler}", each.kind, route(each.route))
        });
        each.collect::<Vec<_>>()
    };
    let names = listed(&registrar);
    assert_eq!(listed(&restored), names);
    assert!(
        names.iter().any(|name| name.starts_with("UiaFocus")),
        "{names:?}"
    );
    let follow = names.iter().filter(|name| name.contains("o1.101"));
    assert_eq!(follow.count(), 2, "{names:?}");
    let ended = |registrar: Registrar<Replayed<Plan>>| {
        let mut api = Replayed::new(Plan::default());
        registrar.end(&mut api);
        api.source().calls.borrow().clone()
    };
    let calls = ended(registrar);
    assert!(
        calls.contains(&format!("remove {group} from o1.101")),
        "{calls:?}"
    );
    assert_eq!(ended(restored), calls);
}
