//! A handler's invocation routed to what its root is handed: an event and
//! a focus heard from the sender's cache, a followed property's change
//! with its value, and nothing for a property no follow asks, a kind no
//! handler is added for, or a sender whose runtime id is not read.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::fixtures::{TRACE, element_key};
use verbatim_protocol::peer::{AppName, ProcessKey, ProcessRun, Program, Time};
use verbatim_windows_calls::api::callback::UiaCallback;
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::raw::{Raw, RawAnswer};
use verbatim_windows_calls::utf16::Utf16;

use super::{Desktop, heard};
use crate::event::{Heard, Listened, Said, uia_cache};
use crate::platform::{CallError, GoneBy, Value};
use crate::scripted::{Scripted, el, scripted};
use crate::values::uia::{
    CLASS_NAME, DRAG_DROP_EFFECT, DROP_TARGET_EFFECT, NAME, RANGE_VALUE, RUNTIME_ID,
};
use verbatim_protocol::peer::{AppFailure, UiaEvent};
use verbatim_windows_calls::object::ObjectId;

const NOTEPAD: Pid = Pid::of::<8120>();

/// A platform whose sender, Notepad's, answers from its cache each id an
/// event of `kind` telling `changed` caches, `runtime_id` its runtime id.
fn cached_sender(kind: EventKind, changed: Option<PropertyId>, runtime_id: &Value) -> Scripted {
    let mut script = scripted();
    for property in uia_cache(kind, changed) {
        script.world().caches("sender", property, &Value::Absent);
    }
    script
        .world()
        .caches("sender", UiaPropertyId(30002), &Value::I4(8120));
    script
        .world()
        .caches("sender", UiaPropertyId(30020), &Value::I4(31));
    script.world().caches("sender", RUNTIME_ID, runtime_id);
    script
}

/// [`cached_sender`] with a runtime id, and its window's and process's
/// facts.
fn sender(kind: EventKind, changed: Option<PropertyId>) -> Scripted {
    let mut script = cached_sender(kind, changed, &Value::I4s(vec![42, 1]));
    let notepad = Program {
        key: ProcessKey::Run(ProcessRun {
            pid: NOTEPAD,
            created: 1,
        }),
        name: AppName::of("notepad"),
    };
    script.world().program(NOTEPAD, Some(notepad));
    script.world().hung(WindowHandle::of::<31>(), false);
    script.world().now(Time(0));
    script
}

fn delivered(
    platform: &mut Scripted,
    kind: EventKind,
    callback: UiaCallback<ObjectId>,
) -> Option<Heard<ObjectId>> {
    match heard(platform.api(), Desktop, kind, callback, TRACE)? {
        Listened::Uia(heard) => Some(heard),
        Listened::WinEvent(tell) => panic!("a UI Automation handler heard {tell:?}"),
    }
}

/// A focus and an event are heard from the sender's cache, as their kind,
/// of the sender's process, with every call the platform answers made.
#[test]
fn a_focus_and_an_event_are_heard_from_the_senders_cache() {
    for (kind, callback) in [
        (
            EventKind::UiaFocus,
            UiaCallback::Focus {
                sender: el("sender"),
            },
        ),
        (
            EventKind::UiaMenuOpened,
            UiaCallback::Event {
                sender: el("sender"),
                event: 20003,
            },
        ),
    ] {
        let mut platform = sender(kind, None);
        let heard = delivered(&mut platform, kind, callback).expect("heard");
        assert_eq!((heard.about.kind(), heard.about.process), (kind, NOTEPAD));
        assert_eq!(heard.object.runtime_id, element_key(&[42, 1]));
        assert!(platform.world().done(), "{kind:?}: {platform:?}");
    }
}

/// A followed property's change is heard with what the sender's cache holds, not
/// the value the event brings, as the property the follow tells Core of.
#[test]
fn a_followed_propertys_change_is_heard_with_its_value() {
    let kind = EventKind::UiaPropertyChanged;
    let mut platform = sender(kind, Some(PropertyId::Name));
    let now = Value::Text("Saved".to_owned());
    platform.world().caches("sender", NAME, &now);
    let heard = delivered(
        &mut platform,
        kind,
        UiaCallback::Property {
            sender: el("sender"),
            property: NAME,
            // A `VT_BSTR`, as UI Automation hands the new value.
            value: Raw::Variant(Box::new(RawAnswer {
                vt: 8,
                v: Raw::Str(Utf16::from("Saving")),
            })),
        },
    )
    .expect("heard");
    let Said::Uia(UiaEvent::PropertyChanged(change)) = &heard.about.said else {
        panic!("{:?}", heard.about.said);
    };
    assert_eq!(change.changed().id(), PropertyId::Name);
    assert_eq!(
        change.value(),
        &Ok(Some(PropertyValue::Text("Saved".to_owned())))
    );
    assert!(platform.world().done(), "{platform:?}");
}

/// A change of the states says which of the three followed properties it is of.
#[test]
fn a_changed_state_says_by_which_property() {
    use crate::values::uia::{EXPAND_STATE, IS_ENABLED, TOGGLE_STATE};
    use verbatim_protocol::peer::{Changed, StateBy};
    for (property, by) in [
        (TOGGLE_STATE, StateBy::ToggleState),
        (IS_ENABLED, StateBy::IsEnabled),
        (EXPAND_STATE, StateBy::ExpandState),
    ] {
        let kind = EventKind::UiaPropertyChanged;
        let mut platform = sender(kind, Some(PropertyId::States));
        let callback = UiaCallback::Property {
            sender: el("sender"),
            property,
            value: Raw::Variant(Box::new(RawAnswer {
                vt: 3,
                v: Raw::Int(1),
            })),
        };
        let heard = delivered(&mut platform, kind, callback).expect("heard");
        let Said::Uia(UiaEvent::PropertyChanged(change)) = heard.about.said else {
            panic!("{:?}", heard.about.said);
        };
        assert_eq!(change.changed(), Changed::States(by));
    }
}

/// A changed help text tells the description as NVDA reads it again, the full
/// one first, and each one's failure taken as empty
/// (`NVDAObjects/UIA/__init__.py` 1919 to 1932).
#[test]
fn a_changed_help_text_tells_the_full_description_first() {
    use crate::values::uia::{FULL_DESCRIPTION, HELP_TEXT};
    let told = |full: Option<&str>, failing: Option<UiaPropertyId>| {
        let kind = EventKind::UiaPropertyChanged;
        let mut platform = sender(kind, Some(PropertyId::Description));
        let help = Value::Text("Opens settings".to_owned());
        platform.world().caches("sender", HELP_TEXT, &help);
        if let Some(full) = full {
            let full = Value::Text(full.to_owned());
            platform.world().caches("sender", FULL_DESCRIPTION, &full);
        }
        if let Some(failing) = failing {
            platform.world().cached_gone_if_read("sender", failing);
        }
        let callback = UiaCallback::Property {
            sender: el("sender"),
            property: HELP_TEXT,
            value: Raw::Variant(Box::new(RawAnswer {
                vt: 8,
                v: Raw::Str(Utf16::from("Opens settings")),
            })),
        };
        let heard = delivered(&mut platform, kind, callback).expect("heard");
        let Said::Uia(UiaEvent::PropertyChanged(change)) = heard.about.said else {
            panic!("{:?}", heard.about.said);
        };
        change.value().clone().ok()
    };
    let text = |text: &str| Some(Some(PropertyValue::Text(text.to_owned())));
    assert_eq!(told(None, None), text("Opens settings"));
    assert_eq!(told(Some("In full"), None), text("In full"));
    assert_eq!(told(Some("In full"), Some(HELP_TEXT)), text("In full"));
    assert_eq!(
        told(Some("In full"), Some(FULL_DESCRIPTION)),
        text("Opens settings")
    );
    assert_eq!(told(None, Some(HELP_TEXT)), None);
}

/// What a handler for `kind`, whose sender has each value of `cached` in its
/// event's cache, hears of `callback`, with every call answered made.
fn heard_of(
    kind: EventKind,
    cached: &[(UiaPropertyId, Value)],
    callback: UiaCallback<ObjectId>,
) -> Option<Said> {
    let mut platform = sender(kind, None);
    for (id, value) in cached {
        platform.world().caches("sender", *id, value);
    }
    let heard = delivered(&mut platform, kind, callback)?;
    assert!(platform.world().done(), "{kind:?}: {platform:?}");
    Some(heard.about.said)
}

/// Whether a handler for `kind` drops `callback`, whose sender is
/// [`heard_of`]'s: with no more than the cache read, since the platform
/// answers nothing else.
fn is_dropped(
    kind: EventKind,
    cached: &[(UiaPropertyId, Value)],
    callback: UiaCallback<ObjectId>,
) -> bool {
    let mut platform = cached_sender(kind, None, &Value::I4s(vec![42, 1]));
    for (id, value) in cached {
        platform.world().caches("sender", *id, value);
    }
    delivered(&mut platform, kind, callback).is_none()
}

/// A notification of these numbers for its kind and processing.
fn notification((kind, processing): (i32, i32)) -> UiaCallback<ObjectId> {
    UiaCallback::Notification {
        sender: el("sender"),
        kind,
        processing,
        display: Utf16::from("Saved"),
        activity: Utf16::from("save"),
    }
}

/// A notification is heard with its text, activity, kind and processing, a
/// number of either that UI Automation does not name being any other kind and
/// one to say in full; a terminal's is dropped by its class.
#[test]
fn a_notification_is_heard_but_a_terminals_is_dropped() {
    use verbatim_model::{NotificationKind as Kind, NotificationProcessing as Processing};
    let said = |kind, processing| {
        Some(Said::Uia(UiaEvent::Notification {
            text: "Saved".to_owned(),
            kind,
            processing,
            activity: "save".to_owned(),
        }))
    };
    let named = [
        ((0, 0), Kind::ItemAdded, Processing::ImportantAll),
        ((1, 1), Kind::ItemRemoved, Processing::ImportantMostRecent),
        ((2, 2), Kind::ActionCompleted, Processing::All),
        ((3, 3), Kind::ActionAborted, Processing::MostRecent),
        ((4, 4), Kind::Other, Processing::CurrentThenMostRecent),
        ((9, 9), Kind::Other, Processing::All),
    ];
    for (numbers, kind, processing) in named {
        let heard = heard_of(EventKind::UiaNotification, &[], notification(numbers));
        assert_eq!(heard, said(kind, processing));
    }
    for terminal in ["TermControl", "WPFTermControl"] {
        let class = [(CLASS_NAME, Value::Text(terminal.to_owned()))];
        let kind = EventKind::UiaNotification;
        assert!(is_dropped(kind, &class, notification((0, 0))), "{terminal}");
    }
}

/// A change of the property `property`, which its own handler hears.
fn changes(property: UiaPropertyId) -> UiaCallback<ObjectId> {
    UiaCallback::Property {
        sender: el("sender"),
        property,
        // As some providers give a new value, which no read takes.
        value: Raw::Null,
    }
}

/// A progress bar's change is heard as its percentage along its range and
/// its centre, from the event's cache; one with no range value, and any other
/// control's, a scroll bar's here, is dropped.
#[test]
fn a_range_value_is_heard_of_a_progress_bar_alone() {
    let bar = |control: i32, range: &[(i32, f64)], place: &Value| {
        let mut cached = vec![
            (UiaPropertyId(30003), Value::I4(control)),
            (UiaPropertyId(30001), place.clone()),
        ];
        let range = range.iter();
        cached.extend(range.map(|(id, value)| (UiaPropertyId(*id), Value::R8(*value))));
        cached
    };
    let kind = EventKind::UiaProgress;
    let heard = |cached: &[_]| heard_of(kind, cached, changes(RANGE_VALUE));
    let dropped = |cached: &[_]| is_dropped(kind, cached, changes(RANGE_VALUE));
    let progress = |hundredths: u16, place| {
        Some(Said::Uia(UiaEvent::Progress {
            percent: hundredths.try_into().expect("in range"),
            place,
        }))
    };
    let half = [(30047, 15.0), (30049, 10.0), (30050, 20.0)];
    let place = Value::R8s(vec![100.0, 200.0, 50.0, 20.0]);
    assert_eq!(
        heard(&bar(50012, &half, &place)),
        progress(5_000, Some((125, 210)))
    );
    // With no range, the value itself.
    let bare = [(30047, 42.0)];
    let unplaced = bar(50012, &bare, &Value::Absent);
    assert_eq!(heard(&unplaced), progress(4_200, None));
    assert!(dropped(&bar(50012, &[], &place)));
    assert!(dropped(&bar(50014, &half, &place)));
}

/// A drag's effects are heard with the text of the event's cache, empty when
/// the element gives none.
#[test]
fn a_drags_effects_are_heard_with_their_text() {
    let text = Value::Text("Move".to_owned());
    for (value, effect) in [(text, "Move"), (Value::Absent, "")] {
        let effect = Ok(effect.to_owned());
        assert_eq!(
            heard_of(
                EventKind::UiaDragEffect,
                &[(DRAG_DROP_EFFECT, value.clone())],
                changes(DRAG_DROP_EFFECT)
            ),
            Some(Said::Uia(UiaEvent::DragEffect {
                effect: effect.clone()
            }))
        );
        assert_eq!(
            heard_of(
                EventKind::UiaDropTargetEffect,
                &[(DROP_TARGET_EFFECT, value)],
                changes(DROP_TARGET_EFFECT)
            ),
            Some(Said::Uia(UiaEvent::DropTargetEffect { effect }))
        );
    }
}

/// A drag's effects are heard with their read's failure when the element went
/// as the event's cache was filled, and never dropped.
#[test]
fn a_drags_effect_of_an_element_that_has_gone_is_heard_as_unread() {
    let CallError::Gone(GoneBy::Answer(gone)) = crate::scripted::uia_gone() else {
        panic!("an element gone is told by its code");
    };
    let said = |kind, property| {
        let mut platform = sender(kind, None);
        platform.world().cached_gone("sender", property);
        let heard = delivered(&mut platform, kind, changes(property));
        heard.map(|heard| heard.about.said)
    };
    let effect = Err(AppFailure::Code(gone));
    assert_eq!(
        said(EventKind::UiaDragEffect, DRAG_DROP_EFFECT),
        Some(Said::Uia(UiaEvent::DragEffect {
            effect: effect.clone()
        }))
    );
    assert_eq!(
        said(EventKind::UiaDropTargetEffect, DROP_TARGET_EFFECT),
        Some(Said::Uia(UiaEvent::DropTargetEffect { effect }))
    );
}

/// An active text position's change is heard of its element.
#[test]
fn an_active_text_position_is_heard_of_its_element() {
    let sender = el("sender");
    assert_eq!(
        heard_of(
            EventKind::UiaActiveTextPosition,
            &[],
            UiaCallback::ActiveTextPosition { sender }
        ),
        Some(Said::Uia(UiaEvent::ActiveTextPosition))
    );
}

/// A change of a property no follow asks, and an invocation of a kind no
/// handler is added for, are dropped with no call made.
#[test]
fn an_invocation_no_handler_asks_is_dropped_unread() {
    let mut platform = scripted();
    let unasked = UiaCallback::Property {
        sender: el("sender"),
        // The control type, which no follow asks.
        property: UiaPropertyId(30003),
        value: Raw::Int(50004),
    };
    assert!(delivered(&mut platform, EventKind::UiaPropertyChanged, unasked).is_none());
    let structure = UiaCallback::Structure {
        sender: el("sender"),
        change: 0,
    };
    assert!(delivered(&mut platform, EventKind::UiaFocus, structure).is_none());
    assert!(platform.world().done(), "{platform:?}");
}

/// A sender with no runtime id is not heard: one UI Automation has none
/// for, whose cache answers that the property is not supported, as a simple
/// MSAA child whose parent cannot be read does
/// (`uia-facts/uia-answers-some-calls-in-the-client/`), and one whose id is
/// empty.
#[test]
fn a_sender_with_no_runtime_id_is_not_heard() {
    let kind = EventKind::UiaFocus;
    for none in [Value::Absent, Value::I4s(Vec::new())] {
        // Its process is known, so only the runtime id stops it.
        let mut platform = cached_sender(kind, None, &none);
        let focus = UiaCallback::Focus {
            sender: el("sender"),
        };
        let (heard, lines) =
            verbatim_test_log::logged(|| delivered(&mut platform, kind, focus).is_some());
        assert!(!heard, "{none:?}");
        assert!(
            !verbatim_test_log::kinds(&lines).contains(&verbatim_log::LineKind::Defect),
            "{none:?}: {lines:?}"
        );
    }
}

/// A follow's change is heard with its request and the facts of the
/// followed element's nearest window, read for it: here a window gone,
/// which has none.
#[test]
fn a_follows_event_is_heard_with_its_request_and_its_windows_facts() {
    let kind = EventKind::UiaPropertyChanged;
    let mut platform = sender(kind, Some(PropertyId::Name));
    platform.world().window(WindowHandle::of::<31>(), None);
    let number = verbatim_protocol::peer::fixtures::request(6);
    let callback = UiaCallback::Property {
        sender: el("sender"),
        property: NAME,
        value: Raw::Variant(Box::new(RawAnswer {
            vt: 8,
            v: Raw::Str(Utf16::from("Saved")),
        })),
    };
    let heard = heard(
        platform.api(),
        super::Follow(number, WindowHandle::of::<31>()),
        kind,
        callback,
        TRACE,
    )
    .expect("heard");
    assert_eq!(heard.number, number);
    assert!(matches!(heard.window, Ok(None)), "{:?}", heard.window);
    assert_eq!(
        (heard.heard.about.kind(), heard.heard.about.process),
        (kind, NOTEPAD)
    );
    assert!(platform.world().done(), "{platform:?}");
}
