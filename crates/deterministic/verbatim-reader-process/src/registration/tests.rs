//! The registration plan's calls, made through a replayed API whose source
//! answers each registration call as a test says, and keeps the calls.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::rc::Rc;
use verbatim_reading::values::uia;
use verbatim_windows_calls::api::uia::numbers::event as uia_event;
use verbatim_windows_calls::api::uia::{TreeStep, UiaPropertyId};

use verbatim_model::objects::FollowGroup;
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::peer::{
    DesktopKind, EVENT_KINDS, EventKind, FollowedEvent, FollowedKind, RequestNumber, Teller,
};
use verbatim_reading::event::{DesktopHears, FollowSaid};
use verbatim_windows_calls::api::uia::{CachedFailure, UiaCall};
use verbatim_windows_calls::api::{
    Answers, Asked, Call, Handled, Registration, Replayed, ReplayedSink, Route, TreeScope,
};
use verbatim_windows_calls::api::{ProcessCall, UiaCacheCall, UiaCallback, WindowsCall};
use verbatim_windows_calls::json::Json;
use verbatim_windows_calls::object::{ObjectId, ThreadNo};
use verbatim_windows_calls::raw::{Raw, RawAnswer};

use super::{
    Desktop, Follow, Following, Handler, RegisteredKind, Registrar, desktop_parts, follow_parts,
    heard,
};
use verbatim_reading::platform::{CallError, GoneBy};
use verbatim_reading::run::{Followed, FollowedElement};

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

/// The desktop's root: the second id minted, after the focus's cache request.
const ROOT: ObjectId = ObjectId {
    thread: ThreadNo(NonZeroU32::MIN),
    n: NonZeroU32::MIN.saturating_add(1),
};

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

/// What a handler listens over; none for one of a structure's, which the plan adds none of.
fn scope(handled: &Handled) -> Option<TreeScope> {
    match handled {
        Handled::Event { scope, .. }
        | Handled::Properties { scope, .. }
        | Handled::Notification { scope }
        | Handled::ActiveTextPosition { scope } => Some(*scope),
        Handled::Structure { .. } => None,
    }
}

/// A route named shortly.
fn route(route: Route) -> String {
    match route {
        Route::Desktop => "desktop".to_owned(),
        Route::Follow { number, window } => format!("follow {number} in {window}"),
    }
}

impl Answers for Plan {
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

    fn handled(&mut self, handler: ObjectId, _: ReplayedSink) {
        self.handlers.push(handler);
    }

    fn registering(&mut self, _: &Asked) -> Option<ObjectId> {
        Some(self.minted())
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
    let mut heard = vec![DesktopHears::Focus];
    heard.extend(parts.iter().map(|part| DesktopHears::Uia(part.kind)));
    assert_eq!(kinds, heard);
    assert_eq!(api.source().handlers.len(), parts.len() + 1);
}

/// The desktop's registrations are NVDA's selective global group
/// (`UIAHandler/__init__.py` 241 to 285, 599 to 640): each kind the global
/// group tells has its handler, over the desktop's subtree. One row for each
/// shape of handler: each event's sender is cached with its control's facts, a
/// progress bar's with what it tells too, and any property's with its value.
#[test]
fn the_desktops_registrations_are_nvdas() {
    let parts = desktop_parts();
    let told = |kind: &&EventKind| kind.entry().teller == Teller::ListenerGlobalGroup;
    let kinds: Vec<_> = parts
        .iter()
        .map(|part| EventKind::from(part.kind))
        .collect();
    assert_eq!(
        kinds,
        Vec::from_iter(EVENT_KINDS.iter().filter(told).copied())
    );
    for part in &parts {
        assert_eq!(scope(&part.handled), Some(TreeScope::Subtree), "{part:?}");
        if let Handled::Properties { properties, .. } = &part.handled {
            let cached = |property| part.cache.contains(property);
            assert!(properties.iter().all(cached), "{part:?}");
        }
    }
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
    let scope = TreeScope::Subtree;
    let event = uia_event::MENU_OPENED;
    let properties = vec![uia::RANGE_VALUE];
    let progress = [
        uia::BOUNDING_RECTANGLE,
        uia::IS_OFFSCREEN,
        uia::RANGE_VALUE,
        uia::RANGE_MINIMUM,
        uia::RANGE_MAXIMUM,
    ];
    let rows: [(DesktopKind, Handled, &[UiaPropertyId]); 4] = [
        (
            DesktopKind::UiaMenuOpened,
            Handled::Event { event, scope },
            &[],
        ),
        (
            DesktopKind::UiaProgress,
            Handled::Properties { properties, scope },
            &progress,
        ),
        (
            DesktopKind::UiaNotification,
            Handled::Notification { scope },
            &[],
        ),
        (
            DesktopKind::UiaActiveTextPosition,
            Handled::ActiveTextPosition { scope },
            &[],
        ),
    ];
    for (kind, handled, brings) in rows {
        let part = parts.iter().find(|part| part.kind == kind).expect("a part");
        let mut cache = [&facts[..], brings].concat();
        cache.sort_unstable();
        assert_eq!((&part.handled, &part.cache), (&handled, &cache), "{kind:?}");
    }
}

/// A failed group on the desktop's root answers the failure and removes
/// the focus handler it added.
#[test]
fn a_failed_desktop_group_removes_its_focus_handler() {
    let mut api = Replayed::new(Plan {
        refused: BTreeSet::from([ROOT]),
        ..Plan::default()
    });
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
        FollowedKind::UiaPropertyChanged,
        FollowedKind::UiaTextSelectionChanged,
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
/// all but a console's; and the text's only in the extended groups. Each
/// listens over the element alone, not what is below it.
#[test]
fn each_follow_group_holds_its_parts() {
    let kinds = |group| -> Vec<FollowedKind> {
        let parts = follow_parts(group);
        for part in &parts {
            assert_eq!(scope(&part.handled), Some(TreeScope::Element), "{part:?}");
        }
        parts.into_iter().map(|part| part.kind).collect()
    };
    let (properties, caret, text) = (
        FollowedKind::UiaPropertyChanged,
        FollowedKind::UiaTextSelectionChanged,
        FollowedKind::UiaTextChanged,
    );
    assert_eq!(kinds(FollowGroup::Base), [properties, caret]);
    assert_eq!(kinds(FollowGroup::Extended), [properties, caret, text]);
    assert_eq!(
        kinds(FollowGroup::Terminal { console: false }),
        [properties, caret, text]
    );
    assert_eq!(kinds(FollowGroup::Terminal { console: true }), [properties]);
}

/// Each live handler `registrar` lists, by its kind, its route and what it is on.
fn listed(registrar: &Registrar<Replayed<Plan>>) -> Vec<String> {
    let registrations = registrar.registrations();
    let each = registrations.iter().map(|each| {
        let handler = match each.handler {
            Handler::Group { on, handler } => format!("{handler} on {on}"),
            Handler::Focus(focus) => format!("focus {focus}"),
        };
        let (of, kind) = match each.kind {
            RegisteredKind::Desktop(hears) => (Desktop.into(), EventKind::from(hears)),
            RegisteredKind::Followed(follow, kind) => (follow.into(), kind.into()),
        };
        format!("{kind:?} {} {handler}", route(of))
    });
    each.collect()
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

/// A removal that fails is tried once and its registration kept live and
/// listed, a group's and the focus handler's alike, until the end's removal
/// of every handler takes them.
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
    let live = listed(&registrar);
    registrar.unfollow(&mut api, number);
    assert_eq!((registrar.follows.len(), registrar.unremoved.len()), (0, 1));
    assert_eq!(listed(&registrar), live);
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

/// A desktop whose group fails, and then its focus handler's removal, keeps
/// that handler live and listed, since Windows still calls it.
#[test]
fn a_focus_handler_that_is_not_removed_is_listed() {
    let mut api = Replayed::new(Plan {
        refused: BTreeSet::from([ROOT]),
        focus_unremovable: true,
        ..Plan::default()
    });
    let mut registrar = Registrar::default();
    let made = registrar.desktop(&mut api, |_| sink());
    assert!(matches!(made, Err(CallError::Failed(_))), "{made:?}");
    assert_eq!(listed(&registrar), ["UiaFocus desktop focus o1.3"]);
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

/// A registration part whose follow routes to the desktop, as none is written, restores
/// to nothing: a handler's invocations go where its own registration says.
#[test]
fn a_part_whose_registration_routes_to_another_kind_does_not_restore() {
    let mut api = Replayed::new(Plan::default());
    let mut registrar = Registrar::default();
    desktop_and_follow(&mut api, &mut registrar, id(101));
    let saved = registrar.save().expect("saved");
    let part = saved.as_str();
    let number = RequestNumber(std::num::NonZeroU64::new(4).unwrap());
    let follow = Route::from(Follow(number, WindowHandle::of::<5>()));
    let follow = serde_json::to_string(&follow).expect("its route");
    let desktop = serde_json::to_string(&Route::Desktop).expect("its route");
    for (own, other) in [(&follow, &desktop), (&desktop, &follow)] {
        let of = |route: &str| format!(r#""route":{route}"#);
        let wrong = part.replace(&of(own), &of(other));
        assert_ne!(wrong, part);
        let wrong = verbatim_reading::saved::Saved::from_text(wrong);
        let restored = Registrar::<Replayed<Plan>>::restore(&wrong);
        assert!(restored.is_err(), "{own} as {other}");
    }
}

/// What a callback of Notepad's sender in window 31 reads: its event's cache, which
/// holds its runtime id, process and window; that window, which has gone; and its
/// process, which Windows does not open.
struct Notepad;

impl Answers for Notepad {
    fn answer(&mut self, call: &Call) -> Option<Json> {
        let value = |vt, v| Raw::Variant(Box::new(RawAnswer { vt, v }));
        let answer =
            match call {
                Call::UiaCache(UiaCacheCall::Cached { property, .. }) => {
                    let cached = match *property {
                        // A `VT_I4 | VT_ARRAY`, two `VT_I4`s, and a `VT_EMPTY`.
                        uia::RUNTIME_ID => value(
                            0x2003,
                            Raw::List([42, 1].into_iter().map(Raw::Int).collect()),
                        ),
                        uia::PROCESS_ID => value(3, Raw::Int(8120)),
                        uia::NATIVE_WINDOW => value(3, Raw::Int(31)),
                        _ => value(0, Raw::Null),
                    };
                    Json::of(&Ok::<_, CachedFailure>(cached))
                }
                Call::Windows(
                    WindowsCall::IsWindow { window } | WindowsCall::HungApp { window },
                ) if *window == WindowHandle::of::<31>() => Json::of(&false),
                Call::Windows(WindowsCall::GhostOf { window })
                    if *window == WindowHandle::of::<31>() =>
                {
                    Json::of(&None::<WindowHandle>)
                }
                Call::Process(ProcessCall::Open { .. }) => Json::of(&Err::<ObjectId, _>(E_FAIL)),
                other => panic!("a callback makes no such call: {other:?}"),
            };
        Some(answer.unwrap())
    }

    fn now(&mut self) -> Option<u64> {
        Some(0)
    }
}

/// A follow's event is handed the root under the follow's own request, with the facts
/// of the window it was registered with.
#[test]
fn a_follows_event_carries_its_follows_request_and_its_windows_facts() {
    let number = request(6);
    let callback = UiaCallback::Event {
        sender: id(1),
        event: uia_event::TEXT_CHANGED,
    };
    let heard = heard(
        &mut Replayed::new(Notepad),
        Follow(number, WindowHandle::of::<31>()),
        FollowedKind::UiaTextChanged,
        callback,
        TRACE,
    )
    .expect("heard");
    assert_eq!(heard.number, number);
    assert!(matches!(heard.window, Ok(None)), "{:?}", heard.window);
    let about = heard.heard.about;
    assert_eq!(
        (about.said, about.process),
        (
            FollowSaid::Uia(FollowedEvent::TextChanged),
            Pid::of::<8120>()
        )
    );
}
