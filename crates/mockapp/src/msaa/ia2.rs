//! A node's `IAccessible2`, found as an application's is: the object's
//! `IServiceProvider` gives it for `IAccessible`'s service.
//!
//! `IAccessible2` is no Microsoft interface, so its methods are declared here in
//! the order of `nvda/include/ia2/api/Accessible2.idl`. A client in another
//! process reaches it through whatever marshalling code is registered there.
//! The methods that no read calls fail as not implemented.

#![allow(
    clippy::inline_always,
    clippy::ref_as_ptr,
    clippy::transmute_ptr_to_ptr,
    clippy::used_underscore_binding,
    clippy::too_many_arguments
)]

use std::ffi::c_void;

use windows::Win32::Foundation::{E_NOINTERFACE, E_NOTIMPL, E_POINTER, S_FALSE, S_OK};
use windows::Win32::System::Com::{
    DISPATCH_FLAGS, DISPPARAMS, EXCEPINFO, IDispatch, IServiceProvider, IServiceProvider_Impl,
    ITypeInfo,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{IAccessible, IAccessible_Impl, IAccessible_Vtbl};
use windows::core::{BSTR, GUID, HRESULT, Interface as _, Result as WinResult};
use windows_core::{IUnknownImpl as _, implement, interface};

use super::passed_on::passed_on;
use crate::fixture::FixtureIa2;

/// `IAccessible2`, up to its last method.
#[interface("E89F726E-C4F4-4C19-BB19-B647D7FA8478")]
unsafe trait IAccessible2: IAccessible {
    fn n_relations(&self, count: *mut i32) -> HRESULT;
    fn relation(&self, index: i32, relation: *mut *mut c_void) -> HRESULT;
    fn relations(&self, most: i32, relations: *mut *mut c_void, count: *mut i32) -> HRESULT;
    fn role(&self, role: *mut i32) -> HRESULT;
    fn scroll_to(&self, scroll_type: i32) -> HRESULT;
    fn scroll_to_point(&self, coordinates: i32, x: i32, y: i32) -> HRESULT;
    fn group_position(&self, level: *mut i32, similar: *mut i32, position: *mut i32) -> HRESULT;
    fn states(&self, states: *mut i32) -> HRESULT;
    fn extended_role(&self, role: *mut *mut u16) -> HRESULT;
    fn localized_extended_role(&self, role: *mut *mut u16) -> HRESULT;
    fn n_extended_states(&self, count: *mut i32) -> HRESULT;
    fn extended_states(&self, most: i32, states: *mut *mut *mut u16, count: *mut i32) -> HRESULT;
    fn localized_extended_states(
        &self,
        most: i32,
        states: *mut *mut *mut u16,
        count: *mut i32,
    ) -> HRESULT;
    fn unique_id(&self, id: *mut i32) -> HRESULT;
    fn window_handle(&self, window: *mut *mut c_void) -> HRESULT;
    fn index_in_parent(&self, index: *mut i32) -> HRESULT;
    fn locale(&self, locale: *mut c_void) -> HRESULT;
    fn attributes(&self, attributes: *mut *mut u16) -> HRESULT;
}

/// A node's object with `IAccessible2`.
#[implement(IAccessible2, IServiceProvider, Agile = false)]
struct Ia2Node {
    /// The node's plain object, which answers MSAA's calls.
    inner: IAccessible,
    /// What the interface answers.
    answers: FixtureIa2,
}

/// `plain`, with an `IAccessible2` that gives `answers`.
pub(super) fn with(plain: IAccessible, answers: FixtureIa2) -> IAccessible {
    let object: IAccessible2 = Ia2Node {
        inner: plain,
        answers,
    }
    .into();
    (*object).clone()
}

/// Writes `value` where the caller asked for it.
fn give<T>(place: *mut T, value: T, answer: HRESULT) -> HRESULT {
    if place.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's out-parameter, not null, of the method's own type.
    unsafe { place.write(value) };
    answer
}

impl IServiceProvider_Impl for Ia2Node_Impl {
    fn QueryService(
        &self,
        service: *const GUID,
        interface: *const GUID,
        answer: *mut *mut c_void,
    ) -> WinResult<()> {
        // SAFETY: null, or an identifier of the caller's.
        let service = unsafe { service.as_ref() };
        // SAFETY: the same.
        let interface = unsafe { interface.as_ref() };
        let (Some(service), Some(interface)) = (service, interface) else {
            return Err(E_POINTER.into());
        };
        if *service != IAccessible::IID {
            return Err(E_NOINTERFACE.into());
        }
        let object: IAccessible2 = self.to_interface();
        // SAFETY: a live interface, and the caller's arguments.
        unsafe { object.query(interface, answer) }.ok()
    }
}

impl IAccessible2_Impl for Ia2Node_Impl {
    unsafe fn n_relations(&self, _count: *mut i32) -> HRESULT {
        E_NOTIMPL
    }
    unsafe fn relation(&self, _index: i32, _relation: *mut *mut c_void) -> HRESULT {
        E_NOTIMPL
    }
    unsafe fn relations(
        &self,
        _most: i32,
        _relations: *mut *mut c_void,
        _count: *mut i32,
    ) -> HRESULT {
        E_NOTIMPL
    }
    unsafe fn role(&self, role: *mut i32) -> HRESULT {
        give(role, self.answers.role, S_OK)
    }
    unsafe fn scroll_to(&self, _scroll_type: i32) -> HRESULT {
        E_NOTIMPL
    }
    unsafe fn scroll_to_point(&self, _coordinates: i32, _x: i32, _y: i32) -> HRESULT {
        E_NOTIMPL
    }
    unsafe fn group_position(
        &self,
        level: *mut i32,
        similar: *mut i32,
        position: *mut i32,
    ) -> HRESULT {
        let answer = match self.answers.group_position {
            Some(_) => S_OK,
            None => S_FALSE,
        };
        let [at_level, of, at] = self.answers.group_position.unwrap_or_default();
        for (place, value) in [(level, at_level), (similar, of), (position, at)] {
            if give(place, value, answer) == E_POINTER {
                return E_POINTER;
            }
        }
        answer
    }
    unsafe fn states(&self, states: *mut i32) -> HRESULT {
        give(states, self.answers.states, S_OK)
    }
    unsafe fn extended_role(&self, _role: *mut *mut u16) -> HRESULT {
        E_NOTIMPL
    }
    unsafe fn localized_extended_role(&self, _role: *mut *mut u16) -> HRESULT {
        E_NOTIMPL
    }
    unsafe fn n_extended_states(&self, _count: *mut i32) -> HRESULT {
        E_NOTIMPL
    }
    unsafe fn extended_states(
        &self,
        _most: i32,
        _states: *mut *mut *mut u16,
        _count: *mut i32,
    ) -> HRESULT {
        E_NOTIMPL
    }
    unsafe fn localized_extended_states(
        &self,
        _most: i32,
        _states: *mut *mut *mut u16,
        _count: *mut i32,
    ) -> HRESULT {
        E_NOTIMPL
    }
    unsafe fn unique_id(&self, id: *mut i32) -> HRESULT {
        give(id, self.answers.unique_id, S_OK)
    }
    unsafe fn window_handle(&self, _window: *mut *mut c_void) -> HRESULT {
        E_NOTIMPL
    }
    unsafe fn index_in_parent(&self, _index: *mut i32) -> HRESULT {
        E_NOTIMPL
    }
    unsafe fn locale(&self, _locale: *mut c_void) -> HRESULT {
        E_NOTIMPL
    }
    unsafe fn attributes(&self, attributes: *mut *mut u16) -> HRESULT {
        match &self.answers.attributes {
            Some(text) => give(
                attributes,
                BSTR::from(text.as_str()).into_raw().cast_mut(),
                S_OK,
            ),
            None => give(attributes, std::ptr::null_mut(), S_FALSE),
        }
    }
}

impl IAccessible_Impl for Ia2Node_Impl {
    fn accParent(&self) -> WinResult<IDispatch> {
        // SAFETY: a live interface.
        unsafe { self.inner.accParent() }
    }
    passed_on!(accessible);
}

impl windows::Win32::System::Com::IDispatch_Impl for Ia2Node_Impl {
    passed_on!(dispatch);
}
