//! The registering thread's life, the groups, and the plan of a move.

use verbatim_win32::threads::MayBlock;

use super::follower::plan_move;
use super::subscription::Holders;
use super::thread::{Command, Target, superseded};
use super::{Group, Scope};

/// While the registering thread ends, which is waited for without the slot's
/// lock, a registration asked for is not
/// sent and starts no second thread. A slot of the test's own, so no
/// other test's registering thread is touched.
#[test]
fn nothing_starts_a_registering_thread_while_one_ends() {
    use super::thread::{Slot, running_registrar};

    let mut slot = Slot::Ending;
    assert!(running_registrar(&mut slot).is_err(), "refused");
    assert!(matches!(slot, Slot::Ending), "no thread started");
}

/// Each group holds the parts it should, as (extended only, text
/// events): the group without text events holds the base parts and the
/// extended ones but for the text and caret events, base or extended.
#[test]
fn the_group_without_text_events_holds_every_part_but_the_text_events() {
    let parts = [(false, false), (false, true), (true, false), (true, true)];
    let held = |group: Group, value_only: bool| -> Vec<bool> {
        parts
            .iter()
            .map(|&(extended_only, text_events)| {
                group.holds(if value_only {
                    Holders::ValueAlone
                } else {
                    Holders::Shared {
                        extended_only,
                        text_events,
                    }
                })
            })
            .collect()
    };
    assert_eq!(held(Group::Base, false), [true, true, false, false]);
    assert_eq!(held(Group::Extended, false), [true, true, true, true]);
    assert_eq!(
        held(Group::ExtendedWithoutTextEvents, false),
        [true, false, true, false]
    );
    assert_eq!(held(Group::Value, false), [false; 4]);
    for group in [
        Group::Base,
        Group::Extended,
        Group::ExtendedWithoutTextEvents,
    ] {
        assert_eq!(held(group, true), [false; 4], "{group:?} and a value part");
    }
    assert_eq!(held(Group::Value, true), [true; 4]);
}

/// An element the registering thread has registered on, by name, with
/// its group, for the plan's tests.
#[derive(Debug)]
struct Registered(&'static str, bool);

/// The plan [`super::follower::Follower::move_to`] makes of a move from
/// `previous` to `elements` with the group `extended`: the elements it
/// adds the group to and those it removes it from.
fn plan(
    previous: Vec<Registered>,
    elements: &[&'static str],
    extended: bool,
) -> (Vec<&'static str>, Vec<&'static str>) {
    let (each, removed) = plan_move(previous, elements.to_vec(), |registered, element| {
        registered.0 == *element && registered.1 == extended
    });
    let added = each
        .into_iter()
        .filter_map(|(element, kept)| kept.is_none().then_some(element))
        .collect();
    (
        added,
        removed.into_iter().map(|registered| registered.0).collect(),
    )
}

#[test]
fn a_move_to_the_element_already_followed_makes_no_call() {
    assert_eq!(
        plan(vec![Registered("doc", true)], &["doc"], true),
        (vec![], vec![])
    );
}

#[test]
fn a_move_to_a_new_element_adds_there_and_removes_from_the_old_one() {
    assert_eq!(
        plan(vec![Registered("doc", true)], &["ok"], false),
        (vec!["ok"], vec!["doc"])
    );
}

#[test]
fn a_move_to_the_same_element_with_the_other_group_replaces_the_group() {
    assert_eq!(
        plan(vec![Registered("doc", false)], &["doc"], true),
        (vec!["doc"], vec!["doc"])
    );
}

#[test]
fn a_move_to_nothing_removes_every_group() {
    assert_eq!(
        plan(
            vec![Registered("doc", false), Registered("ok", false)],
            &[],
            false
        ),
        (vec![], vec!["doc", "ok"])
    );
}

#[test]
fn each_previous_registration_is_kept_for_one_element_only() {
    assert_eq!(
        plan(
            vec![Registered("window", false)],
            &["window", "window"],
            false
        ),
        (vec!["window"], vec![])
    );
}

fn retarget(id: u64) -> Command {
    Command::Retarget {
        id,
        target: Target {
            scope: Scope::Nothing,
            group: Group::Base,
            also: Vec::new(),
        },
    }
}

/// A move queued on the registering thread is skipped for a later move
/// of the same registration, past other registrations' commands, but
/// not past a settle or close of its own, which waits for it.
#[test]
fn a_move_is_skipped_only_for_a_later_move_of_its_own_registration() {
    let (done, _) = std::sync::mpsc::channel();
    let settle = |id| Command::Settle {
        id,
        done: done.clone(),
    };
    let close = |id| Command::Close {
        id,
        done: done.clone(),
    };
    assert!(superseded(&[retarget(2), settle(2), retarget(1)], 1).is_some());
    assert!(superseded(&[retarget(2)], 1).is_none());
    assert!(superseded(&[settle(1), retarget(1)], 1).is_none());
    assert!(superseded(&[close(1), retarget(1)], 1).is_none());
    assert!(superseded(&[], 1).is_none());
}

/// What a thread's drop of it says: the thread's name.
struct Named(std::sync::mpsc::Sender<String>);

impl Drop for Named {
    fn drop(&mut self) {
        let name = std::thread::current().name().unwrap_or("").to_owned();
        let _ = self.0.send(name);
    }
}

/// A queued release is made on the registering thread.
#[test]
fn a_queued_release_is_made_on_the_registering_thread() {
    let (named, dropped) = std::sync::mpsc::channel();
    let named = Named(named);
    super::Registration::release_queued(Box::new(move |_: &MayBlock| drop(named)));
    assert_eq!(
        dropped.recv().as_deref(),
        Ok(verbatim_recording::threads::REGISTRATIONS)
    );
}
