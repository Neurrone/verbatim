//! The plan of a move, the moves that are skipped, and a queued release.

use verbatim_win32::threads::MayBlock;

use super::Scope;
use super::follower::plan_move;
use super::thread::{Command, superseded};

/// An element the registering thread has registered on, by name, with
/// whether over its subtree, for the plan's tests.
#[derive(Debug)]
struct Registered(&'static str, bool);

/// The plan [`super::follower::Follower::move_to`] makes of a move from
/// `previous` to `elements`, over their subtrees if `subtree`: the elements
/// it adds the group to and those it removes it from.
fn plan(
    previous: Vec<Registered>,
    elements: &[&'static str],
    subtree: bool,
) -> (Vec<&'static str>, Vec<&'static str>) {
    let (each, removed) = plan_move(previous, elements.to_vec(), |registered, element| {
        registered.0 == *element && registered.1 == subtree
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
fn a_move_to_the_same_element_over_another_tree_scope_replaces_the_group() {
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
        scope: Scope::Nothing,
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
