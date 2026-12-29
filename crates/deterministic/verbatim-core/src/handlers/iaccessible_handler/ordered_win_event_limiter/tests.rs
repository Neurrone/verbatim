//! The limiter's add and flush, each against `orderedWinEventLimiter.py`'s
//! rule.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use std::num::{NonZeroU32, NonZeroU64};

use verbatim_model::objects::{MsaaIds, objid};
use verbatim_model::{Origin, TraceId, WindowHandle};
use verbatim_protocol::cause::{Began, Cause};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::{EventThread, Time, WinEvent, WinEventTell, fixtures};

use super::{Heard, Limiter, MAX_FOCUS_ITEMS, MAX_PER_THREAD};
use crate::machinery::rules::Generations;

/// The event of `kind` on window `window`'s object `object`, child `child`,
/// on thread 41, heard on trace `trace`.
fn heard(kind: EventKind, place: (u64, i32, i32), trace: u64) -> Heard {
    heard_on(EventThread::of(41), kind, place, trace)
}

/// The event of `kind` on window `window`'s object `object`, child `child`,
/// on `thread`, heard on trace `trace`.
fn heard_on(
    thread: EventThread,
    kind: EventKind,
    (window, object, child): (u64, i32, i32),
    trace: u64,
) -> Heard {
    let ids = MsaaIds {
        window: WindowHandle::try_from(window).expect("a window"),
        object,
        child,
    };
    let event = WinEvent::example(kind).expect("a hook hears it");
    let tell = WinEventTell {
        thread,
        ..fixtures::win(event, ids)
    };
    let rules = Generations::first(BTreeMap::new());
    Heard::new(tell, Arc::clone(rules.newest()), cause(trace))
}

/// Trace `trace`'s cause.
fn cause(trace: u64) -> Cause {
    let number = NonZeroU64::new(trace).expect("a number");
    let trace = TraceId::new(Origin::Core(NonZeroU32::MIN), number);
    Cause::new(trace, Began::Core(Time(0)), Time(0))
}

/// The traces of `events`, in their order.
fn traces(events: &[Rc<Heard>]) -> Vec<Cause> {
    events.iter().map(|heard| heard.cause).collect()
}

/// A client object's ids in window 9.
const CLIENT: (u64, i32, i32) = (9, objid::CLIENT, 0);

/// An event of a key takes the newest place, and the older is replaced
/// (`addEvent`, 79; `flushEvents` orders by the counter).
#[test]
fn a_keys_newer_event_takes_the_newest_place() {
    let mut limiter = Limiter::default();
    let first = limiter.add(heard(EventKind::NameChange, CLIENT, 1));
    assert_eq!(first.replaced, Vec::<Cause>::new());
    limiter.add(heard(EventKind::ValueChange, CLIENT, 2));
    let added = limiter.add(heard(EventKind::NameChange, CLIENT, 3));
    assert_eq!(added.replaced, [cause(1)]);
    let flushed = limiter.flush(None);
    assert_eq!(traces(&flushed.events), [cause(2), cause(3)]);
    assert_eq!(flushed.capped, Vec::<Cause>::new());
}

/// A foreground has two copies, one among the focus events and one among
/// the generic ones, each with its own place, and it replaces a focus on
/// its object (61 to 63).
#[test]
fn a_foreground_replaces_its_objects_focus_and_comes_out_twice() {
    let mut limiter = Limiter::default();
    limiter.add(heard(EventKind::MsaaFocus, CLIENT, 1));
    let added = limiter.add(heard(EventKind::Foreground, CLIENT, 2));
    assert_eq!(added.replaced, [cause(1)]);
    let flushed = limiter.flush(None);
    assert_eq!(traces(&flushed.events), [cause(2), cause(2)]);
    assert!(Rc::ptr_eq(&flushed.events[0], &flushed.events[1]));
    // A newer foreground on the object replaces both copies, logged once.
    let mut limiter = Limiter::default();
    limiter.add(heard(EventKind::Foreground, CLIENT, 1));
    let added = limiter.add(heard(EventKind::Foreground, CLIENT, 2));
    assert_eq!(added.replaced, [cause(1)]);
    assert_eq!(traces(&limiter.flush(None).events), [cause(2), cause(2)]);
}

/// A show removes the object's hide, and a hide its show (64 to 71).
#[test]
fn a_show_and_a_hide_of_one_object_cancel_the_older() {
    for (first, then) in [
        (EventKind::Show, EventKind::Hide),
        (EventKind::Hide, EventKind::Show),
    ] {
        let mut limiter = Limiter::default();
        limiter.add(heard(first, CLIENT, 1));
        let added = limiter.add(heard(then, CLIENT, 2));
        assert_eq!(added.replaced, [cause(1)], "{first:?}");
        assert_eq!(traces(&limiter.flush(None).events), [cause(2)], "{first:?}");
    }
}

/// One menu slot for the whole desktop, never capped (72 to 74, 95 to 97).
#[test]
fn the_menu_slot_keeps_the_newest_menu_event_of_any_window() {
    let mut limiter = Limiter::default();
    limiter.add(heard(EventKind::MenuStart, CLIENT, 1));
    let added = limiter.add(heard(EventKind::PopupStart, (10, objid::CLIENT, 0), 2));
    assert_eq!(added.replaced, [cause(1)]);
    for trace in 3..20 {
        limiter.add(heard(
            EventKind::NameChange,
            (9, objid::CLIENT, i32::try_from(trace).expect("small")),
            trace,
        ));
    }
    let flushed = limiter.flush(None);
    assert!(flushed.events.iter().any(|heard| heard.cause == cause(2)));
}

/// A focus on a menu bar's own object is refused (55 to 57).
#[test]
fn a_focus_on_a_menu_bar_is_refused() {
    for object in [-1, -3] {
        let mut limiter = Limiter::default();
        assert!(
            limiter
                .add(heard(EventKind::MsaaFocus, (9, object, 0), 1))
                .menu_bar
        );
        assert!(limiter.flush(None).events.is_empty());
        // Its child is a focus like any other.
        let mut limiter = Limiter::default();
        assert!(
            !limiter
                .add(heard(EventKind::MsaaFocus, (9, object, 1), 1))
                .menu_bar
        );
        assert_eq!(limiter.flush(None).events.len(), 1);
    }
}

/// The newest four focus events are kept, the older capped (118 to 120).
#[test]
fn the_newest_four_focus_events_are_kept() {
    let mut limiter = Limiter::default();
    for child in 1..=6 {
        limiter.add(heard(
            EventKind::MsaaFocus,
            (9, objid::CLIENT, child),
            u64::try_from(child).expect("small"),
        ));
    }
    let flushed = limiter.flush(None);
    assert_eq!(MAX_FOCUS_ITEMS, 4);
    assert_eq!(
        traces(&flushed.events),
        [cause(3), cause(4), cause(5), cause(6)]
    );
    assert_eq!(flushed.capped, [cause(1), cause(2)]);
}

/// The newest ten generic events of a thread are kept, but for the last
/// focus's object, whose events always are (99 to 116).
#[test]
fn the_newest_ten_generic_events_of_a_thread_are_kept_but_for_the_focuss() {
    let names = |limiter: &mut Limiter| {
        for child in 1..=12 {
            let trace = u64::try_from(child).expect("small");
            limiter.add(heard(
                EventKind::NameChange,
                (9, objid::CLIENT, child),
                trace,
            ));
        }
    };
    let mut limiter = Limiter::default();
    names(&mut limiter);
    let flushed = limiter.flush(None);
    assert_eq!(MAX_PER_THREAD, 10);
    assert_eq!(
        traces(&flushed.events),
        (3..=12).map(cause).collect::<Vec<_>>()
    );
    assert_eq!(flushed.capped, [cause(2), cause(1)]);
    // The focus is child 1: its event is kept, past the cap.
    let mut limiter = Limiter::default();
    names(&mut limiter);
    let flushed = limiter.flush(Some(
        MsaaIds {
            window: verbatim_model::WindowHandle::of::<9>(),
            object: objid::CLIENT,
            child: 1,
        }
        .event_ids(),
    ));
    let kept = [cause(1)].into_iter().chain((3..=12).map(cause));
    assert_eq!(traces(&flushed.events), kept.collect::<Vec<_>>());
    assert_eq!(flushed.capped, [cause(2)]);
}

/// Focus and menu events do not count against a thread's ten.
#[test]
fn focus_and_menu_events_do_not_count_against_the_cap() {
    let mut limiter = Limiter::default();
    limiter.add(heard(EventKind::MsaaFocus, (9, objid::CLIENT, 20), 20));
    limiter.add(heard(EventKind::MenuStart, (9, objid::CLIENT, 21), 21));
    for child in 1..=10 {
        let trace = u64::try_from(child).expect("small");
        limiter.add(heard(
            EventKind::NameChange,
            (9, objid::CLIENT, child),
            trace,
        ));
    }
    let flushed = limiter.flush(None);
    assert_eq!(flushed.events.len(), 12);
    assert_eq!(flushed.capped, Vec::<Cause>::new());
}

/// The events of a thread Windows did not name are capped as one thread's
/// of their own, apart from each named thread's.
#[test]
fn events_of_no_reported_thread_are_capped_as_their_own_thread() {
    let mut limiter = Limiter::default();
    for child in 1..=12 {
        let trace = u64::try_from(child).expect("small");
        let place = (9, objid::CLIENT, child);
        limiter.add(heard_on(
            EventThread::NotReported,
            EventKind::NameChange,
            place,
            trace,
        ));
    }
    for child in 13..=22 {
        let trace = u64::try_from(child).expect("small");
        limiter.add(heard(
            EventKind::NameChange,
            (9, objid::CLIENT, child),
            trace,
        ));
    }
    let flushed = limiter.flush(None);
    assert_eq!(flushed.events.len(), 20);
    assert_eq!(flushed.capped, [cause(2), cause(1)]);
}

/// A foreground whose focus copy the cap of four drops while its generic
/// copy is kept comes out once and is not logged as capped; capped in both
/// caches, it is logged once (`flushEvents`, 99 to 120).
#[test]
fn a_foreground_is_capped_only_when_both_copies_are() {
    let mut limiter = Limiter::default();
    limiter.add(heard(EventKind::Foreground, CLIENT, 1));
    for child in 1..=4 {
        let trace = u64::try_from(child).expect("small").saturating_add(1);
        limiter.add(heard(
            EventKind::MsaaFocus,
            (9, objid::CLIENT, child),
            trace,
        ));
    }
    let flushed = limiter.flush(None);
    assert_eq!(
        traces(&flushed.events),
        [cause(1), cause(2), cause(3), cause(4), cause(5)]
    );
    assert_eq!(flushed.capped, Vec::<Cause>::new());
    // Ten newer generic events of its thread cap its generic copy too.
    let mut limiter = Limiter::default();
    limiter.add(heard(EventKind::Foreground, CLIENT, 1));
    for child in 1..=4 {
        let trace = u64::try_from(child).expect("small").saturating_add(1);
        limiter.add(heard(
            EventKind::MsaaFocus,
            (9, objid::CLIENT, child),
            trace,
        ));
    }
    for child in 1..=10 {
        let trace = u64::try_from(child).expect("small").saturating_add(5);
        limiter.add(heard(
            EventKind::NameChange,
            (9, objid::CLIENT, child),
            trace,
        ));
    }
    let flushed = limiter.flush(None);
    assert_eq!(flushed.events.len(), 14);
    assert_eq!(flushed.capped, [cause(1)]);
}

/// A foreground's two places hold one event: a newer foreground of its key
/// takes its focus place first, which leaves its generic place holding it,
/// and it is replaced once, when the generic insert takes that place too
/// (`addEvent`, 61 to 64 and 79).
#[test]
fn a_foreground_is_replaced_once_both_its_places_are_gone() {
    let mut limiter = Limiter::default();
    limiter.add(heard(EventKind::Foreground, CLIENT, 1));
    let added = limiter.add(heard(EventKind::Foreground, CLIENT, 2));
    assert_eq!(added.replaced, [cause(1)]);
    assert!(!added.lost);
    assert_eq!(limiter.oldest(), Some(cause(2)));
    assert_eq!(limiter.causes(), [cause(2)]);
    let flushed = limiter.flush(None);
    assert_eq!(traces(&flushed.events), [cause(2), cause(2)]);
    assert!(!flushed.lost);
}

/// A place that leaves naming an event not held is a defect the add
/// reports, as the flush reports one, rather than a miss passed over.
#[test]
fn a_place_that_leaves_naming_no_event_held_is_reported_lost() {
    let mut limiter = Limiter::default();
    limiter.add(heard(EventKind::MsaaFocus, CLIENT, 1));
    limiter.held.clear();
    let added = limiter.add(heard(EventKind::MsaaFocus, CLIENT, 2));
    assert!(added.lost());
    assert_eq!(added.replaced, []);
    let added = limiter.add(heard(EventKind::MsaaFocus, CLIENT, 3));
    assert!(!added.lost());
    assert_eq!(added.replaced, [cause(2)]);
}

/// A limiter holding events in each cache, saved and restored, flushes as
/// the one it was saved from.
#[test]
fn a_limiter_restored_holds_each_cache_as_it_was_saved() {
    let mut kept = Limiter::default();
    kept.add(heard(EventKind::MsaaFocus, CLIENT, 1));
    kept.add(heard(EventKind::Foreground, (10, objid::CLIENT, 0), 2));
    kept.add(heard(EventKind::MenuStart, (11, objid::CLIENT, 0), 3));
    kept.add(heard(EventKind::NameChange, CLIENT, 4));
    let restored = crate::machinery::saved::round_trip(&kept);
    assert_eq!(restored.causes(), kept.causes());
    let restored = restored.flush(None);
    let kept = kept.flush(None);
    assert_eq!(traces(&restored.events), traces(&kept.events));
    assert_eq!(
        traces(&kept.events),
        [cause(1), cause(2), cause(2), cause(3), cause(4)]
    );
}
