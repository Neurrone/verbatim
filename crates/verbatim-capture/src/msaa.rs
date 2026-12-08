//! MSAA's objects, by raw calls.

use crate::called::NoObject;
use verbatim_world::format::{Hwnd, Link, List, Msaa, MsaaProps, ObjectId, Value, WorldTime};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IDispatch,
};
use windows::Win32::System::Variant::{VARIANT, VT_DISPATCH, VT_EMPTY, VT_I4};
use windows::Win32::UI::Accessibility::{
    AccessibleChildren, AccessibleObjectFromEvent, AccessibleObjectFromWindow, CAccPropServices,
    IAccIdentity, IAccPropServices, IAccessible, ROLE_SYSTEM_WINDOW, WindowFromAccessibleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetDesktopWindow, IsHungAppWindow, IsWindow, OBJID_CLIENT, OBJID_WINDOW,
};
use windows::core::{BSTR, Interface, Result};

use crate::clock::Clock;
use crate::desktop::{handle, owner, window};
use crate::elements::Failure;
use crate::objects::Objects;
use crate::variant::value;

/// MSAA, on a thread that has joined COM.
pub struct Live {
    /// Says which object of which window a standard object is.
    services: IAccPropServices,
    clock: Clock,
}

impl Live {
    /// MSAA's objects.
    ///
    /// # Errors
    ///
    /// When COM refuses its helper.
    pub fn new(clock: Clock) -> Result<Self> {
        Ok(Self {
            // SAFETY: creates a system class in this process.
            services: unsafe { CoCreateInstance(&CAccPropServices, None, CLSCTX_INPROC_SERVER) }?,
            clock,
        })
    }

    /// The address of an object that a call answered, none for one only its
    /// application knows.
    fn address(&self, object: &IDispatch) -> Option<ObjectId> {
        self.identified(object).or_else(|| standard(object))
    }

    fn identified(&self, object: &IDispatch) -> Option<ObjectId> {
        let identity: IAccIdentity = object.cast().ok()?;
        let (mut data, mut length) = (std::ptr::null_mut(), 0);
        // SAFETY: a live interface and two local out-parameters.
        unsafe { identity.GetIdentityString(0, &raw mut data, &raw mut length) }.ok()?;
        if data.is_null() {
            return None;
        }
        // SAFETY: the call allocated `length` bytes there.
        let bytes = unsafe { std::slice::from_raw_parts(data, crate::widths::count(length)) };
        let (mut hwnd, mut object, mut child) = (HWND::default(), 0, 0);
        // SAFETY: the identity string and three local out-parameters.
        let named = unsafe {
            self.services.DecomposeHwndIdentityString(
                bytes,
                &raw mut hwnd,
                &raw mut object,
                &raw mut child,
            )
        };
        // SAFETY: from COM's allocator, freed once, after its last use.
        unsafe { CoTaskMemFree(Some(data.cast())) };
        named.ok().map(|()| ObjectId {
            hwnd: Hwnd(crate::widths::wide(hwnd.0.addr())),
            object: object.cast_signed(),
            child: child.cast_signed(),
        })
    }

    /// What a variant that names an object of `of`'s names.
    fn link(&self, of: ObjectId, named: &VARIANT) -> Link<ObjectId> {
        match named.vt() {
            VT_EMPTY => Link::None,
            VT_I4 => i32::try_from(named)
                .map_or(Link::Unrecorded, |child| Link::Is(ObjectId { child, ..of })),
            VT_DISPATCH => {
                let object = IDispatch::try_from(named).ok();
                let address = object.and_then(|object| self.address(&object));
                address.map_or(Link::Unrecorded, Link::Is)
            }
            _ => Link::Unrecorded,
        }
    }

    fn children(&self, of: ObjectId, object: &IAccessible) -> List<ObjectId> {
        let unread = List {
            complete: false,
            items: Vec::new(),
        };
        // The desktop's are every application's windows, and those of the
        // parent of message-only windows, which is the system's as well, are
        // asked one by one: 1.7 seconds for 152 of them on 2026-12-04.
        // SAFETY: a local call with no arguments.
        if owner(handle(of.hwnd)) == owner(unsafe { GetDesktopWindow() }) {
            return unread;
        }
        // SAFETY: a call on a live object.
        let Ok(count) = (unsafe { object.accChildCount() }) else {
            return unread;
        };
        let mut found = vec![VARIANT::default(); usize::try_from(count).unwrap_or(0)];
        let mut held = 0;
        if !found.is_empty() {
            // SAFETY: a live object, and a buffer and count that outlive the
            // call.
            let read = unsafe { AccessibleChildren(object, 0, &mut found, &raw mut held) };
            if read.is_err() {
                return unread;
            }
        }
        found.truncate(usize::try_from(held).unwrap_or(0));
        let items = found.iter().map(|child| match self.link(of, child) {
            Link::Is(child) => Some(child),
            Link::None | Link::Gone | Link::Unrecorded => None,
        });
        let items: Option<Vec<_>> = items.collect();
        items.map_or(unread, |items| List {
            complete: true,
            items,
        })
    }
}

impl Objects for Live {
    fn read(&mut self, id: ObjectId) -> std::result::Result<Msaa, Failure> {
        let hwnd = handle(id.hwnd);
        let began = Some(self.clock.now());
        // SAFETY: any handle is tolerated.
        if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            return Err(Failure::Gone(self.clock.now()));
        }
        // SAFETY: as above.
        if unsafe { IsHungAppWindow(hwnd) }.as_bool() {
            return Err(Failure::Failed);
        }
        let mut object = None;
        let mut child = VARIANT::default();
        let (number, part) = (id.object.cast_unsigned(), id.child.cast_unsigned());
        // SAFETY: two local out-parameters; a stale address fails.
        failed(unsafe {
            AccessibleObjectFromEvent(hwnd, number, part, &raw mut object, &raw mut child)
        })?;
        let object = object.ok_or(Failure::Failed)?;
        let own = failed(i32::try_from(&child))?;
        let props = props(&object, &child);
        // SAFETY: a call on a live object.
        let focus = unsafe { object.accFocus() };
        // A part of an object has the object as its parent.
        let parent = if own == 0 {
            // SAFETY: as above.
            match crate::called::object(unsafe { object.accParent() }) {
                Ok(parent) => self.address(&parent).map_or(Link::Unrecorded, Link::Is),
                Err(NoObject::Absent) => Link::None,
                Err(NoObject::Failed) => Link::Unrecorded,
            }
        } else {
            Link::Is(ObjectId { child: 0, ..id })
        };
        let children = if own == 0 {
            self.children(id, &object)
        } else {
            List {
                complete: true,
                items: Vec::new(),
            }
        };
        Ok(Msaa {
            t0: WorldTime(0),
            began,
            t1: self.clock.now(),
            id,
            props,
            parent,
            children,
            focus: focus.map_or(Link::Unrecorded, |focus| self.link(id, &focus)),
        })
    }
}

/// The address of an object whose framework wraps the window's own, as
/// Windows Forms does: the window's object or its client area's, whichever it
/// has the role and the place of.
fn standard(object: &IDispatch) -> Option<ObjectId> {
    let object: IAccessible = object.cast().ok()?;
    let mut hwnd = HWND::default();
    // SAFETY: a call on a live object, with a local out-parameter.
    unsafe { WindowFromAccessibleObject(&object, Some(&raw mut hwnd)) }.ok()?;
    let named = window(hwnd)?;
    let like = looks(&object)?;
    let number = if like.0 == ROLE_SYSTEM_WINDOW {
        OBJID_WINDOW
    } else {
        OBJID_CLIENT
    };
    let mut own = std::ptr::null_mut();
    let iid = &IAccessible::IID;
    // SAFETY: any handle is tolerated; the interface asked for is the one
    // that is taken from the local out-parameter.
    unsafe { AccessibleObjectFromWindow(hwnd, number.0.cast_unsigned(), iid, &raw mut own) }
        .ok()?;
    // SAFETY: the reference the call just gave, owned here.
    let own = unsafe { IAccessible::from_raw(own) };
    (looks(&own)? == like).then_some(ObjectId {
        hwnd: named,
        object: number.0,
        child: 0,
    })
}

/// An object's role, left, top, width and height.
fn looks(object: &IAccessible) -> Option<(u32, [i32; 4])> {
    let itself = VARIANT::from(0);
    // SAFETY: a call on a live object.
    let role = unsafe { object.get_accRole(&itself) }.ok()?;
    let role = u32::try_from(&role).ok()?;
    let mut place = [0; 4];
    let [left, top, width, height] = &mut place;
    // SAFETY: a call on a live object, with four local out-parameters.
    unsafe { object.accLocation(left, top, width, height, &itself) }.ok()?;
    Some((role, place))
}

/// Every field of an object's child, each as its call answered.
fn props(object: &IAccessible, child: &VARIANT) -> MsaaProps {
    let held = |read: Result<VARIANT>| match read {
        Ok(read) => value(&read, &mut Vec::new()),
        Err(error) => Value::Failed(error.code().0),
    };
    let text = |read: Result<BSTR>| match read {
        Ok(read) => string(read),
        Err(error) => Value::Failed(error.code().0),
    };
    let mut place = [0; 4];
    let [left, top, width, height] = &mut place;
    // SAFETY: a call on a live object, with four local out-parameters.
    let located = unsafe { object.accLocation(left, top, width, height, child) };
    MsaaProps {
        // SAFETY: a call on a live object, as are those below.
        role: held(unsafe { object.get_accRole(child) }),
        // SAFETY: as above.
        states: held(unsafe { object.get_accState(child) }),
        // SAFETY: as above.
        name: text(unsafe { object.get_accName(child) }),
        // SAFETY: as above.
        value: text(unsafe { object.get_accValue(child) }),
        // SAFETY: as above.
        description: text(unsafe { object.get_accDescription(child) }),
        // SAFETY: as above.
        help: text(unsafe { object.get_accHelp(child) }),
        // SAFETY: as above.
        shortcut: text(unsafe { object.get_accKeyboardShortcut(child) }),
        // SAFETY: as above.
        default_action: text(unsafe { object.get_accDefaultAction(child) }),
        location: match located {
            Ok(()) => Value::I4s(place.to_vec()),
            Err(error) => Value::Failed(error.code().0),
        },
    }
}

/// A string a call answered: a null one is none.
fn string(text: BSTR) -> Value {
    let raw = text.into_raw();
    // SAFETY: what was just taken out of a string.
    let text = unsafe { BSTR::from_raw(raw) };
    if raw.is_null() {
        Value::Empty
    } else {
        Value::Text(String::from_utf16_lossy(&text))
    }
}

/// A read's failure as the world records it.
#[expect(
    clippy::map_err_ignore,
    reason = "a read that fails answers `Failure::Failed`, which carries no cause: the world \
              records only that the read failed, and the recorder logs no read's failure"
)]
fn failed<T, E>(read: std::result::Result<T, E>) -> std::result::Result<T, Failure> {
    read.map_err(|_| Failure::Failed)
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, GA_PARENT, GetAncestor};

    use super::*;
    use crate::testing::control;

    #[test]
    fn a_standard_control_is_named_by_its_window() {
        // SAFETY: joins this thread to COM; no pointer is passed.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .expect("COM");
        let mut live = Live::new(Clock::start().expect("a clock")).expect("MSAA");
        let control = control();
        let client = ObjectId {
            hwnd: window(control).expect("a handle"),
            object: -4,
            child: 0,
        };
        let read = live.read(client).expect("an answer");
        assert_eq!(read.props.role, Value::I4(42));
        assert_eq!(read.props.description, Value::Empty);
        assert_eq!(
            read.parent,
            Link::Is(ObjectId {
                object: 0,
                ..client
            })
        );
        assert!(read.children.complete);
        for number in [OBJID_CLIENT, OBJID_WINDOW] {
            let mut object = std::ptr::null_mut();
            let (iid, number) = (&IDispatch::IID, number.0);
            // SAFETY: a live window; the interface asked for is the one that
            // is taken below.
            unsafe {
                AccessibleObjectFromWindow(control, number.cast_unsigned(), iid, &raw mut object)
            }
            .expect("an object");
            // SAFETY: the reference the call just gave, owned here.
            let object = unsafe { IDispatch::from_raw(object) };
            let named = ObjectId {
                object: number,
                ..client
            };
            assert_eq!(standard(&object), Some(named));
        }
        // SAFETY: any handle is tolerated.
        let above = unsafe { GetAncestor(control, GA_PARENT) };
        let above = ObjectId {
            hwnd: window(above).expect("the parent of message-only windows"),
            ..client
        };
        // Every application's message-only windows are not asked.
        let above = live.read(above).expect("an answer");
        assert!(!above.children.complete);
        // SAFETY: the window made above, on its own thread.
        unsafe { DestroyWindow(control) }.expect("it goes");
        assert!(matches!(live.read(client), Err(Failure::Gone(_))));
    }
}
