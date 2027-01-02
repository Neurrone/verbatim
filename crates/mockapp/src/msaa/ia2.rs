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
use crate::hits::Node;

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
    /// The node, whose `ia2` is what the interface answers.
    node: Node,
}

impl Ia2Node_Impl {
    /// Begins a call, and gives what `answer` does with what the interface answers;
    /// the failure of a call on a node that is gone.
    fn answered(&self, answer: impl FnOnce(&FixtureIa2) -> HRESULT) -> HRESULT {
        let call = match self.node.plain_call() {
            Ok(call) => call,
            Err(gone) => return gone.code(),
        };
        let guard = call
            .tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let answers = guard.nodes[call.index].ia2.as_deref();
        // Only a node with one is given this object ([`with`]).
        answers.map_or(E_NOINTERFACE, answer)
    }
}

/// `plain`, the object of `node`, with the `IAccessible2` that its fixture gives.
pub(super) fn with(plain: IAccessible, node: Node) -> IAccessible {
    let object: IAccessible2 = Ia2Node { inner: plain, node }.into();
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
        self.node.plain_call()?;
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
        self.answered(|_| E_NOTIMPL)
    }
    unsafe fn relation(&self, _index: i32, _relation: *mut *mut c_void) -> HRESULT {
        self.answered(|_| E_NOTIMPL)
    }
    unsafe fn relations(
        &self,
        _most: i32,
        _relations: *mut *mut c_void,
        _count: *mut i32,
    ) -> HRESULT {
        self.answered(|_| E_NOTIMPL)
    }
    unsafe fn role(&self, role: *mut i32) -> HRESULT {
        self.answered(|answers| give(role, answers.role, S_OK))
    }
    unsafe fn scroll_to(&self, _scroll_type: i32) -> HRESULT {
        self.answered(|_| E_NOTIMPL)
    }
    unsafe fn scroll_to_point(&self, _coordinates: i32, _x: i32, _y: i32) -> HRESULT {
        self.answered(|_| E_NOTIMPL)
    }
    unsafe fn group_position(
        &self,
        level: *mut i32,
        similar: *mut i32,
        position: *mut i32,
    ) -> HRESULT {
        self.answered(|answers| {
            let answer = match answers.group_position {
                Some(_) => S_OK,
                None => S_FALSE,
            };
            let [at_level, of, at] = answers.group_position.unwrap_or_default();
            for (place, value) in [(level, at_level), (similar, of), (position, at)] {
                if give(place, value, answer) == E_POINTER {
                    return E_POINTER;
                }
            }
            answer
        })
    }
    unsafe fn states(&self, states: *mut i32) -> HRESULT {
        self.answered(|answers| give(states, answers.states, S_OK))
    }
    unsafe fn extended_role(&self, _role: *mut *mut u16) -> HRESULT {
        self.answered(|_| E_NOTIMPL)
    }
    unsafe fn localized_extended_role(&self, _role: *mut *mut u16) -> HRESULT {
        self.answered(|_| E_NOTIMPL)
    }
    unsafe fn n_extended_states(&self, _count: *mut i32) -> HRESULT {
        self.answered(|_| E_NOTIMPL)
    }
    unsafe fn extended_states(
        &self,
        _most: i32,
        _states: *mut *mut *mut u16,
        _count: *mut i32,
    ) -> HRESULT {
        self.answered(|_| E_NOTIMPL)
    }
    unsafe fn localized_extended_states(
        &self,
        _most: i32,
        _states: *mut *mut *mut u16,
        _count: *mut i32,
    ) -> HRESULT {
        self.answered(|_| E_NOTIMPL)
    }
    unsafe fn unique_id(&self, id: *mut i32) -> HRESULT {
        self.answered(|answers| give(id, answers.unique_id, S_OK))
    }
    unsafe fn window_handle(&self, _window: *mut *mut c_void) -> HRESULT {
        self.answered(|_| E_NOTIMPL)
    }
    unsafe fn index_in_parent(&self, _index: *mut i32) -> HRESULT {
        self.answered(|_| E_NOTIMPL)
    }
    unsafe fn locale(&self, _locale: *mut c_void) -> HRESULT {
        self.answered(|_| E_NOTIMPL)
    }
    unsafe fn attributes(&self, attributes: *mut *mut u16) -> HRESULT {
        self.answered(|answers| match &answers.attributes {
            Some(text) => give(
                attributes,
                BSTR::from(text.as_str()).into_raw().cast_mut(),
                S_OK,
            ),
            None => give(attributes, std::ptr::null_mut(), S_FALSE),
        })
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

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use windows::Win32::Foundation::{HWND, RPC_E_DISCONNECTED};

    use super::*;

    /// A call on a node's `IAccessible2` fails once the node is gone, one that no read
    /// calls and the way to the interface included.
    #[test]
    #[expect(
        unsafe_code,
        clippy::multiple_unsafe_ops_per_block,
        reason = "raw COM calls on this test's own object"
    )]
    fn the_interface_of_a_gone_node_fails() {
        let fixture = r#"{"id": "root", "role": "window", "children": [
            {"id": "a", "role": "button", "ia2": {"role": 43, "states": 1, "unique_id": 7}}
        ]}"#;
        let fixture = crate::fixture::parse(fixture).expect("the fixture parses");
        let tree = Arc::new(Mutex::new(crate::tree::Tree::build(fixture)));
        let object = super::super::node_accessible(&tree, HWND::default(), 1);
        let more = object.cast::<IAccessible2>().expect("its IAccessible2");
        let services = object.cast::<IServiceProvider>().expect("its services");
        // SAFETY: live objects of this thread's own, and locals that outlive the calls.
        let calls = || unsafe {
            let (mut states, mut level, mut similar, mut position) = (0, 0, 0, 0);
            [
                more.states(&raw mut states),
                more.group_position(&raw mut level, &raw mut similar, &raw mut position),
                more.n_relations(&raw mut states),
                services
                    .QueryService::<IAccessible>(&IAccessible::IID)
                    .map_or_else(|error| error.code(), |_| S_OK),
                more.GetTypeInfoCount()
                    .map_or_else(|error| error.code(), |_| S_OK),
            ]
        };
        assert_eq!(calls(), [S_OK, S_FALSE, E_NOTIMPL, S_OK, S_OK]);
        tree.lock().unwrap().disconnect("a").expect("it goes");
        assert_eq!(calls(), [RPC_E_DISCONNECTED; 5]);
    }
}
