//! The plan of a move, the moves that are skipped, a queued release, and whose
//! a property event's value stays.

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::Arc;

use verbatim_win32::threads::MayBlock;
use windows::Win32::System::Variant::{VARIANT, VT_BSTR};
use windows::Win32::UI::Accessibility::{UIA_ControllerForPropertyId, UIA_PROPERTY_ID};
use windows::core::{BSTR, HRESULT, IUnknown, Interface as _};

use super::follower::plan_move;
use super::handler::Handler;
use super::thread::{Command, superseded};
use super::{Scope, Subscription};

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

/// Both subscriptions to a property's changes.
fn property_subscriptions() -> [Subscription; 2] {
    let properties = vec![UIA_ControllerForPropertyId];
    [
        Subscription::Properties {
            properties: properties.clone(),
            callback: Arc::new(|_, _| {}),
        },
        Subscription::PropertyValues {
            properties,
            callback: Arc::new(|_, _, _| {}),
        },
    ]
}

/// Calls the handler of `subscription` through its table, as UI Automation
/// does, with `value` in the place of the caller's own copy.
#[expect(unsafe_code, reason = "the call goes through the raw table")]
fn call_as_windows_does(subscription: Subscription, value: &mut VARIANT) {
    /// The method, its last parameter declared as it is passed on x64 and on
    /// ARM64: a structure over 16 bytes goes by the address of the caller's
    /// copy, which the method may change.
    type Handle = unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        UIA_PROPERTY_ID,
        *mut VARIANT,
    ) -> HRESULT;
    let Handler::Properties(handler, _) = Handler::of(subscription, 0) else {
        panic!("not a property handler");
    };
    let this = handler.as_raw();
    // SAFETY: a live object's first field is its table's address.
    let table = unsafe { *this.cast::<*const [*const c_void; 4]>() };
    // SAFETY: the interface's one method follows `IUnknown`'s three.
    let table = unsafe { *table };
    // SAFETY: that method, declared as it is called.
    let handle = unsafe { std::mem::transmute::<*const c_void, Handle>(table[3]) };
    // SAFETY: the method's own arguments; it takes no sender as no event.
    let answer = unsafe {
        handle(
            this,
            std::ptr::null_mut(),
            UIA_ControllerForPropertyId,
            &raw mut *value,
        )
    };
    assert_eq!(answer, HRESULT(0));
}

/// The references held to `object`.
#[expect(unsafe_code, reason = "only the raw calls give the count")]
fn references(object: &IUnknown) -> u32 {
    let table = object.vtable();
    // SAFETY: a live object's own table, and its reference released below.
    unsafe { (table.AddRef)(object.as_raw()) };
    // SAFETY: the same; the reference just added.
    unsafe { (table.Release)(object.as_raw()) }
}

/// The value of a property's event stays its caller's, which frees it once the
/// handler returns: an object keeps its references, and a string its text.
#[test]
fn a_property_events_value_stays_its_callers() {
    for subscription in property_subscriptions() {
        let Handler::Properties(object, _) = Handler::of(subscription.clone(), 0) else {
            panic!("not a property handler");
        };
        let object: IUnknown = object.cast().expect("an object");
        // Never freed here, since a handler that frees it leaves nothing to free.
        let mut value = ManuallyDrop::new(VARIANT::from(object.clone()));
        let before = references(&object);
        call_as_windows_does(subscription.clone(), &mut value);
        let after = references(&object);
        assert_eq!(after, before, "the value's reference was released");

        let mut value = ManuallyDrop::new(VARIANT::from(BSTR::from("Notes")));
        call_as_windows_does(subscription, &mut value);
        assert_eq!(value.vt(), VT_BSTR, "the string was freed");
        assert_eq!(value.to_string(), "Notes");
    }
}
