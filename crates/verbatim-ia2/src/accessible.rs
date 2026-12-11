//! Safe wrappers over MSAA: [`Accessible`], an `IAccessible` with the child id
//! it addresses, and [`Related`], what an MSAA method that names another
//! object answers.
//!
//! The `IAccessible` methods and the `oleacc` acquisition functions are
//! `unsafe` in the `windows` bindings only because the bindings are
//! generated: given a live interface pointer, which the smart pointer
//! guarantees, and out-parameters owned by the caller, they cannot cause
//! undefined behavior. Each method here holds one such call with its
//! `SAFETY` comment, so the code above it (`acquire`) is safe code. The
//! `VARIANT` union reads stay here too, applied only to `VARIANT`s that
//! `oleacc` or an `IAccessible` method filled in, whose type tag matches
//! their contents.
//!
//! Every method that reaches the application's process counts itself as one
//! MSAA call ([`crate::calls`]), exactly once per underlying API call, so
//! a caller counts nothing itself.

use std::ffi::c_void;

use windows::Win32::Foundation::{E_FAIL, E_NOINTERFACE, HWND};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IDispatch, IServiceProvider,
};
use windows::Win32::System::Variant::{VARIANT, VT_DISPATCH, VT_EMPTY, VT_I4};
use windows::Win32::UI::Accessibility::{
    AccessibleChildren, AccessibleObjectFromEvent, AccessibleObjectFromWindow,
    CLSID_AccPropServices, IAccIdentity, IAccPropServices, IAccessible, WindowFromAccessibleObject,
};
use windows::Win32::UI::WindowsAndMessaging::OBJID_CLIENT;
use windows::core::{AgileReference, GUID, IUnknown, Interface};

use verbatim_model::{CallKind, Rect};

use crate::com::{CHILDID_SELF, child_variant};
use verbatim_win32::calls::count;
use verbatim_win32::window::handle_value;

/// The most children [`Accessible::children`] asks for in one call, far
/// more than any real container presents at once.
pub(crate) const MAX_CHILDREN: usize = 10_000;

/// `IID_IAccessible2` (`nvda/include/ia2/api/Accessible2.idl` 383).
const IID_IACCESSIBLE2: GUID = GUID::from_u128(0xE89F_726E_C4F4_4C19_BB19_B647_D7FA_8478);

/// An object's `IAccessible2`, which only [`Accessible::ia2`] gives. It is
/// held as the `IUnknown` the service handed over for `IAccessible2`'s
/// interface id: no `IAccessible2` call is ported yet, so its methods are
/// not bound, and the object is held only so that it lives as long as the
/// reader's object, as NVDA holds it.
#[derive(Clone, Debug)]
pub struct Ia2 {
    /// The interface, an `IAccessible2` pointer.
    #[expect(dead_code, reason = "no IAccessible2 call is ported yet")]
    object: IUnknown,
}

/// An `IAccessible` and the child id it is read at: `CHILDID_SELF` for the
/// object itself, or a simple child addressed by id on it.
///
/// The methods named after an `IAccessible` property (`name`, `role`, and
/// so on) read it for this child id. The ones about the object as a whole,
/// [`parent`](Self::parent), [`child_count`](Self::child_count),
/// [`children`](Self::children), [`focus`](Self::focus),
/// [`selection`](Self::selection), [`window`](Self::window), and
/// [`identity_string`](Self::identity_string)'s interface, ignore the child
/// id, as MSAA does. Every method is a blocking cross-process call, worker
/// only, and counts itself.
#[derive(Clone, Debug)]
pub struct Accessible {
    /// The object.
    object: IAccessible,
    /// The child id the property reads address.
    child: i32,
}

impl Accessible {
    /// `object` read at `child`. Any child id is safe: one the object does
    /// not have makes its reads fail.
    pub(crate) fn new(object: IAccessible, child: i32) -> Self {
        Self { object, child }
    }

    /// The object named by a `WinEvent` address, at the child id
    /// `AccessibleObjectFromEvent` answers, or `None` if it cannot be
    /// acquired.
    ///
    /// `AccessibleObjectFromEvent` always answers the child as a `VT_I4`; any
    /// other form would be read as `CHILDID_SELF`.
    pub(crate) fn from_event(hwnd: isize, id_object: i32, id_child: i32) -> Option<Self> {
        let mut object: Option<IAccessible> = None;
        let mut child = VARIANT::default();
        count(CallKind::Msaa).ok()?;
        // SAFETY: both out-parameters are locals this call initializes; a
        // stale or invalid address makes it fail rather than misbehave.
        unsafe {
            AccessibleObjectFromEvent(
                verbatim_win32::window::hwnd(hwnd),
                id_object.cast_unsigned(),
                id_child.cast_unsigned(),
                &raw mut object,
                &raw mut child,
            )
        }
        .ok()?;
        let child = match related(&child) {
            Related::Child(child) => child,
            Related::Nothing | Related::Object(_) | Related::Other => CHILDID_SELF,
        };
        Some(Self::new(object?, child))
    }

    /// The client object of the window `hwnd` (`OBJID_CLIENT`), at
    /// `CHILDID_SELF`, or `None` if it cannot be acquired.
    pub(crate) fn client_of_window(hwnd: isize) -> Option<Self> {
        let mut object: Option<IAccessible> = None;
        count(CallKind::Msaa).ok()?;
        // SAFETY: the out-pointer is a local `Option<IAccessible>`, which is
        // null-pointer-optimized, so it has the layout of the interface
        // pointer the call writes for `IAccessible::IID`, or leaves null; an
        // invalid handle makes the call fail.
        unsafe {
            AccessibleObjectFromWindow(
                verbatim_win32::window::hwnd(hwnd),
                OBJID_CLIENT.0.cast_unsigned(),
                &IAccessible::IID,
                (&raw mut object).cast::<*mut c_void>(),
            )
        }
        .ok()?;
        object.map(|object| Self::new(object, CHILDID_SELF))
    }

    /// The same object at another child id.
    #[must_use]
    pub fn with_child(&self, child: i32) -> Self {
        Self::new(self.object.clone(), child)
    }

    /// The child id this reads at.
    #[must_use]
    pub fn child(&self) -> i32 {
        self.child
    }

    /// An agile reference to the object, for the registry to keep. Not a
    /// counted call.
    #[track_caller]
    pub(crate) fn agile(&self) -> Option<AgileReference<IAccessible>> {
        // Making one can call into the object's process.
        verbatim_win32::held_locks::check("an agile reference");
        AgileReference::new(&self.object).ok()
    }

    /// The address of the object's canonical `IUnknown`, which identifies
    /// the COM object while a reference to it is held. Not a counted call:
    /// COM answers `IUnknown` locally.
    #[must_use]
    pub fn canonical(&self) -> Option<usize> {
        self.object
            .cast::<IUnknown>()
            .ok()
            .map(|unknown| unknown.as_raw().addr())
    }

    /// `accName`, or `None` when the read fails.
    pub(crate) fn name(&self) -> Option<String> {
        count(CallKind::Msaa).ok()?;
        // SAFETY: a live interface and an integer child `VARIANT`.
        unsafe { self.object.get_accName(&child_variant(self.child)) }
            .ok()
            .map(|text| text.to_string())
    }

    /// `accValue`, or `None` when the read fails.
    pub(crate) fn value(&self) -> Option<String> {
        count(CallKind::Msaa).ok()?;
        // SAFETY: a live interface and an integer child `VARIANT`.
        unsafe { self.object.get_accValue(&child_variant(self.child)) }
            .ok()
            .map(|text| text.to_string())
    }

    /// `accDescription`, or `None` when the read fails.
    pub(crate) fn description(&self) -> Option<String> {
        count(CallKind::Msaa).ok()?;
        // SAFETY: a live interface and an integer child `VARIANT`.
        unsafe { self.object.get_accDescription(&child_variant(self.child)) }
            .ok()
            .map(|text| text.to_string())
    }

    /// `accKeyboardShortcut`, or `None` when the read fails.
    pub(crate) fn keyboard_shortcut(&self) -> Option<String> {
        count(CallKind::Msaa).ok()?;
        // SAFETY: a live interface and an integer child `VARIANT`.
        unsafe {
            self.object
                .get_accKeyboardShortcut(&child_variant(self.child))
        }
        .ok()
        .map(|text| text.to_string())
    }

    /// `accDefaultAction`, the default action's name, or `None` when the
    /// read fails.
    pub(crate) fn default_action(&self) -> Option<String> {
        count(CallKind::Msaa).ok()?;
        // SAFETY: a live interface and an integer child `VARIANT`.
        unsafe { self.object.get_accDefaultAction(&child_variant(self.child)) }
            .ok()
            .map(|text| text.to_string())
    }

    /// `accDoDefaultAction`.
    pub(crate) fn do_default_action(&self) -> windows::core::Result<()> {
        count(CallKind::Msaa)?;
        // SAFETY: a live interface and an integer child `VARIANT`.
        unsafe { self.object.accDoDefaultAction(&child_variant(self.child)) }
    }

    /// `accRole` as the raw MSAA role number, or `None` when the read fails
    /// or answers a string role.
    pub(crate) fn role(&self) -> Option<i32> {
        count(CallKind::Msaa).ok()?;
        // SAFETY: a live interface and an integer child `VARIANT`.
        let role = unsafe { self.object.get_accRole(&child_variant(self.child)) }.ok()?;
        // A string role does not convert; the `VARIANT`'s own `Drop`
        // (`VariantClear`) frees it.
        i32::try_from(&role).ok()
    }

    /// `accState` as the raw MSAA state word, or `None` when the read fails.
    pub(crate) fn state(&self) -> Option<i32> {
        count(CallKind::Msaa).ok()?;
        // SAFETY: a live interface and an integer child `VARIANT`.
        let state = unsafe { self.object.get_accState(&child_variant(self.child)) }.ok()?;
        i32::try_from(&state).ok()
    }

    /// `accLocation`, in screen coordinates, or `None` when the call fails.
    pub(crate) fn location(&self) -> Option<Rect> {
        self.location_read().ok()
    }

    /// `accLocation`, in screen coordinates, or the error the call
    /// answered, which tells an object gone from one that cannot say.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn location_read(&self) -> windows::core::Result<Rect> {
        let (mut left, mut top, mut width, mut height) = (0i32, 0i32, 0i32, 0i32);
        count(CallKind::Msaa)?;
        // SAFETY: a live interface, an integer child `VARIANT`, and four
        // local out-parameters.
        unsafe {
            self.object.accLocation(
                &raw mut left,
                &raw mut top,
                &raw mut width,
                &raw mut height,
                &child_variant(self.child),
            )
        }?;
        Ok(Rect {
            left,
            top,
            width,
            height,
        })
    }

    /// `accParent` as an `IAccessible` at `CHILDID_SELF`: `None` when the
    /// parent it answers is not an `IAccessible`. Two calls when `accParent`
    /// succeeds, since asking the parent for `IAccessible` is a counted
    /// `QueryInterface`.
    ///
    /// # Errors
    ///
    /// The error of `accParent`, or of the query for another reason than
    /// the parent's not being an `IAccessible`, the gate's refusal included.
    pub fn parent(&self) -> windows::core::Result<Option<Self>> {
        count(CallKind::Msaa)?;
        // SAFETY: a live interface; the method takes no other arguments.
        let parent = unsafe { self.object.accParent() }?;
        Ok(cast_remote::<IAccessible>(&parent)
            .answer()?
            .map(|parent| Self::new(parent, CHILDID_SELF)))
    }

    /// `accChildCount`. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn child_count(&self) -> windows::core::Result<i32> {
        count(CallKind::Msaa)?;
        // SAFETY: a live interface; the method takes no other arguments.
        unsafe { self.object.accChildCount() }
    }

    /// Up to `max` of the object's children from the first, never more
    /// than [`MAX_CHILDREN`], through `AccessibleChildren`, or the call's
    /// error when it fails.
    pub(crate) fn children(&self, max: usize) -> windows::core::Result<Vec<Related>> {
        self.children_from(0, max)
    }

    /// Up to `max` of the object's children from place `start`, never more
    /// than [`MAX_CHILDREN`], through `AccessibleChildren`, or the call's
    /// error when it fails.
    pub(crate) fn children_from(
        &self,
        start: i32,
        max: usize,
    ) -> windows::core::Result<Vec<Related>> {
        // `max` usually comes from the application's own `accChildCount`;
        // an absurd count must not size an allocation that aborts.
        let max = max.min(MAX_CHILDREN);
        let mut buffer: Vec<VARIANT> = (0..max).map(|_| VARIANT::default()).collect();
        let mut obtained = 0i32;
        count(CallKind::Msaa)?;
        // SAFETY: a live interface; `buffer` is a local slice of `max` empty
        // `VARIANT`s, which the call fills no further than its length, and
        // `obtained` a local it writes the count to.
        unsafe { AccessibleChildren(&self.object, start, &mut buffer, &raw mut obtained) }?;
        let obtained = usize::try_from(obtained).unwrap_or(0);
        buffer.truncate(obtained);
        Ok(buffer.iter().map(related).collect())
    }

    /// `accNavigate` in the MSAA direction `navdir`, from this child id.
    pub(crate) fn navigate(&self, navdir: i32) -> windows::core::Result<Related> {
        count(CallKind::Msaa)?;
        // SAFETY: a live interface and an integer child `VARIANT`.
        let result = unsafe { self.object.accNavigate(navdir, &child_variant(self.child)) }?;
        Ok(related(&result))
    }

    /// `accFocus`: the child or object within this one that has the focus.
    pub(crate) fn focus(&self) -> windows::core::Result<Related> {
        count(CallKind::Msaa)?;
        // SAFETY: a live interface; the method takes no other arguments.
        let focus = unsafe { self.object.accFocus() }?;
        Ok(related(&focus))
    }

    /// `accChild`: the object of its own that child `child` of this object
    /// has, or `None` when it has none, as a simple child has not, or the
    /// call fails. Two calls when it answers one: the call and the
    /// counted `QueryInterface` for `IAccessible`.
    pub(crate) fn child_object(&self, child: i32) -> Option<Self> {
        count(CallKind::Msaa).ok()?;
        // SAFETY: a live interface and an integer child `VARIANT`.
        let dispatch = unsafe { self.object.get_accChild(&child_variant(child)) }.ok()?;
        Related::Object(Some(dispatch)).object()
    }

    /// The window that owns the object (`WindowFromAccessibleObject`), or
    /// `None` when the call fails or finds no window, as it does for an
    /// object none of whose ancestors says which window it is in.
    pub(crate) fn window(&self) -> Option<isize> {
        let mut hwnd = HWND::default();
        count(CallKind::Msaa).ok()?;
        // SAFETY: a live interface and a local out-parameter, read only on
        // success.
        unsafe { WindowFromAccessibleObject(&self.object, Some(&raw mut hwnd)) }.ok()?;
        (!hwnd.0.is_null()).then_some(handle_value(hwnd))
    }

    /// The object's `IAccessible2`, as NVDA's `normalizeIAccessible` asks
    /// for it (`nvda/source/IAccessibleHandler/__init__.py` 326 to 348): a
    /// `QueryInterface` for `IServiceProvider`, then its `QueryService` for
    /// `IAccessible2` under `IAccessible`'s service, each counted as a
    /// cross-process call. `Ok(None)` when the object has no
    /// `IServiceProvider`, or the service answers success with a null
    /// pointer, which NVDA treats as no `IAccessible2`. The object's child
    /// id is not asked: only an object at `CHILDID_SELF` is asked, which
    /// the reader keeps to (#2558).
    ///
    /// # Errors
    ///
    /// The error of a query or service that failed otherwise, or of the
    /// gate's count.
    pub fn ia2(&self) -> windows::core::Result<Option<Ia2>> {
        let Some(provider) = cast_remote::<IServiceProvider>(&self.object).answer()? else {
            return Ok(None);
        };
        count(CallKind::Msaa)?;
        let mut answer: *mut c_void = std::ptr::null_mut();
        // SAFETY: a live interface, two GUIDs that outlive the call, and a
        // local out-parameter, which a success fills with an owned
        // reference or leaves null.
        unsafe {
            (Interface::vtable(&provider).QueryService)(
                Interface::as_raw(&provider),
                &IAccessible::IID,
                &IID_IACCESSIBLE2,
                &raw mut answer,
            )
        }
        .ok()?;
        if answer.is_null() {
            return Ok(None);
        }
        // SAFETY: a non-null `IAccessible2` the service handed over, an
        // `IUnknown` like every interface, whose one reference this takes.
        let object = unsafe { IUnknown::from_raw(answer) };
        Ok(Some(Ia2 { object }))
    }

    /// Whether the object has an `IAccIdentity` interface: the
    /// `QueryInterface` alone, which crosses into the object's process the
    /// first time its proxy is asked, as `GetIdentityString` does, and is
    /// answered by the proxy after that
    /// (`books/dev/src/reference/performance.md`, "What counts as a call").
    ///
    /// # Errors
    ///
    /// The error of the query for another reason than the interface's
    /// absence, the gate's count included.
    pub fn has_identity(&self) -> windows::core::Result<bool> {
        cast_remote::<IAccIdentity>(&self.object)
            .answer()
            .map(|identity| identity.is_some())
    }

    /// The object's MSAA identity string for this child id
    /// (`IAccIdentity::GetIdentityString`), `Ok(None)` when it offers none:
    /// it has no `IAccIdentity` interface, or the call gives no data. Two
    /// calls when the object has the interface, since asking for it is a
    /// counted `QueryInterface`.
    ///
    /// # Errors
    ///
    /// The error of a call that failed: the interface's query for another
    /// reason than its absence, the gate's count, or `GetIdentityString`.
    pub fn identity_string(&self) -> windows::core::Result<Option<Vec<u8>>> {
        let Some(identity) = cast_remote::<IAccIdentity>(&self.object).answer()? else {
            return Ok(None);
        };
        let mut data: *mut u8 = std::ptr::null_mut();
        let mut length = 0u32;
        count(CallKind::Msaa)?;
        // SAFETY: a live interface and two local out-parameters.
        unsafe {
            identity.GetIdentityString(self.child.cast_unsigned(), &raw mut data, &raw mut length)
        }?;
        if data.is_null() {
            return Ok(None);
        }
        let bytes = usize::try_from(length).ok().map(|length| {
            // SAFETY: on success `data` points to `length` bytes the call
            // allocated with the COM allocator, alive until freed below.
            unsafe { std::slice::from_raw_parts(data, length) }.to_vec()
        });
        // SAFETY: `data` came from the COM allocator and is freed once.
        unsafe { CoTaskMemFree(Some(data.cast_const().cast())) };
        Ok(bytes)
    }
}

/// What an object's read of another object found.
pub type Reached = verbatim_windows_calls::api::msaa::Reached<Accessible>;

pub use verbatim_windows_calls::api::msaa::TextField;

/// The rewrite's reads of an object, each its one call's answer with its
/// error, so the Windows `Platform` tells a gone object from a failed read
/// (`books/dev/src/reference/crates/verbatim-reader-windows.md`).
impl Accessible {
    /// The object a `WinEvent` names (`AccessibleObjectFromEvent`), at the
    /// child id it answers. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error, or `E_FAIL` when it answers no object.
    pub fn of_event(hwnd: isize, id_object: i32, id_child: i32) -> windows::core::Result<Self> {
        let mut object: Option<IAccessible> = None;
        let mut child = VARIANT::default();
        count(CallKind::Msaa)?;
        // SAFETY: as in `from_event`.
        unsafe {
            AccessibleObjectFromEvent(
                verbatim_win32::window::hwnd(hwnd),
                id_object.cast_unsigned(),
                id_child.cast_unsigned(),
                &raw mut object,
                &raw mut child,
            )
        }?;
        let child = match related(&child) {
            Related::Child(child) => child,
            Related::Nothing | Related::Object(_) | Related::Other => CHILDID_SELF,
        };
        let object = object.ok_or_else(|| windows::core::Error::from(E_FAIL))?;
        Ok(Self::new(object, child))
    }

    /// A text field at this child id; empty for none. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn text_field(&self, field: TextField) -> windows::core::Result<String> {
        count(CallKind::Msaa)?;
        let child = child_variant(self.child);
        let object = &self.object;
        let text = match field {
            // SAFETY: a live interface and an integer child `VARIANT`.
            TextField::Name => unsafe { object.get_accName(&child) },
            // SAFETY: as above.
            TextField::Value => unsafe { object.get_accValue(&child) },
            // SAFETY: as above.
            TextField::Description => unsafe { object.get_accDescription(&child) },
            // SAFETY: as above.
            TextField::Shortcut => unsafe { object.get_accKeyboardShortcut(&child) },
        }?;
        Ok(text.to_string())
    }

    /// `accRole` at this child id, as it answered: a number, or a string
    /// for a role of the application's own. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn role_value(&self) -> windows::core::Result<VARIANT> {
        count(CallKind::Msaa)?;
        // SAFETY: a live interface and an integer child `VARIANT`.
        unsafe { self.object.get_accRole(&child_variant(self.child)) }
    }

    /// `accState` at this child id, as it answered. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn state_value(&self) -> windows::core::Result<VARIANT> {
        count(CallKind::Msaa)?;
        // SAFETY: a live interface and an integer child `VARIANT`.
        unsafe { self.object.get_accState(&child_variant(self.child)) }
    }

    /// Up to `count` of the object's children from place `start`
    /// (`AccessibleChildren`), never more than [`MAX_CHILDREN`], each object
    /// of its own asked for `IAccessible`: one call into the application,
    /// since the call brings the interface with it. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error, or a query's for another reason than the child's
    /// not being an `IAccessible`: a child whose query fails fails the
    /// list, as NVDA's `accessibleChildren` does, and is never left out.
    pub fn children_reached(
        &self,
        start: i32,
        count: usize,
    ) -> windows::core::Result<Vec<Reached>> {
        let children = self.children_from(start, count)?;
        children.iter().map(Related::reached).collect()
    }

    /// `accFocus`: what within the object has the focus. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn focus_reached(&self) -> windows::core::Result<Reached> {
        self.focus()?.reached()
    }

    /// `accNavigate` in the MSAA direction `navdir` from this child id:
    /// what it names. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn navigate_reached(&self, navdir: i32) -> windows::core::Result<Reached> {
        self.navigate(navdir)?.reached()
    }

    /// The window that owns the object (`WindowFromAccessibleObject`),
    /// `None` when it names none. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn window_read(&self) -> windows::core::Result<Option<isize>> {
        let mut hwnd = HWND::default();
        count(CallKind::Msaa)?;
        // SAFETY: as in `window`.
        unsafe { WindowFromAccessibleObject(&self.object, Some(&raw mut hwnd)) }?;
        Ok((!hwnd.0.is_null()).then_some(handle_value(hwnd)))
    }

    /// Gives this child id the keyboard focus (`accSelect` with
    /// `SELFLAG_TAKEFOCUS`). Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn take_focus(&self) -> windows::core::Result<()> {
        const SELFLAG_TAKEFOCUS: i32 = 0x1;
        count(CallKind::Msaa)?;
        // SAFETY: a live interface, a flag and an integer child `VARIANT`.
        unsafe {
            self.object
                .accSelect(SELFLAG_TAKEFOCUS, &child_variant(self.child))
        }
    }
}

/// Whether `error` says the object or its process has gone.
#[must_use]
pub fn is_gone(error: &windows::core::Error) -> bool {
    crate::acquire::disconnected(error)
}

/// The window, object id and child id `identity`, an identity string,
/// names, for one of oleacc's standard objects of a window, `None` for an
/// identity of no such object. In-process.
///
/// # Errors
///
/// The error of making oleacc's `IAccPropServices`, which only a thread
/// with no COM could meet: a defect of the caller's.
pub fn address_of(identity: &[u8]) -> windows::core::Result<Option<(isize, i32, i32)>> {
    // SAFETY: creates an in-process COM object on this thread, which the
    // worker initialized COM on.
    let services: IAccPropServices =
        unsafe { CoCreateInstance(&CLSID_AccPropServices, None, CLSCTX_INPROC_SERVER) }?;
    let mut hwnd = HWND::default();
    let mut object = 0u32;
    let mut child = 0u32;
    // SAFETY: the identity string outlives the call, and the three
    // out-parameters are locals, read only on success.
    let decomposed = unsafe {
        services.DecomposeHwndIdentityString(
            identity,
            &raw mut hwnd,
            &raw mut object,
            &raw mut child,
        )
    };
    // An identity oleacc did not make for a window is no standard object's.
    Ok(decomposed.is_ok().then(|| {
        (
            handle_value(hwnd),
            object.cast_signed(),
            child.cast_signed(),
        )
    }))
}

/// [`address_of`] in the old acquire's form, `None` also when oleacc's
/// services could not be made: it goes with the old crates.
pub(crate) fn decompose(identity: &[u8]) -> Option<(isize, i32, i32)> {
    address_of(identity).ok().flatten()
}

/// What an MSAA method that names another object answered (`accNavigate`,
/// `accFocus`, and each entry of `AccessibleChildren`).
#[derive(Debug)]
pub(crate) enum Related {
    /// Nothing (`VT_EMPTY`).
    Nothing,
    /// A child by id on the object asked (`VT_I4`).
    Child(i32),
    /// An object of its own (`VT_DISPATCH`), `None` for a null pointer. It
    /// is asked for `IAccessible` only by [`Related::object`].
    Object(Option<IDispatch>),
    /// Any other form.
    Other,
}

impl Related {
    /// What this names, its object asked for `IAccessible`.
    ///
    /// # Errors
    ///
    /// The query's error for another reason than the object's not being an
    /// `IAccessible`, the gate's refusal included.
    fn reached(&self) -> windows::core::Result<Reached> {
        Ok(match self {
            Self::Nothing | Self::Object(None) => Reached::Nothing,
            Self::Child(child) => Reached::Child(*child),
            Self::Object(Some(dispatch)) => match cast_remote::<IAccessible>(dispatch).answer()? {
                Some(object) => Reached::Object(Accessible::new(object, CHILDID_SELF)),
                None => Reached::Other,
            },
            Self::Other => Reached::Other,
        })
    }

    /// The object this names as an `IAccessible` at `CHILDID_SELF`, or
    /// `None` when it names no object, a null one, or one that is not an
    /// `IAccessible`, or the query failed: the old acquire's form, which
    /// goes with the old crates. Asking for `IAccessible` is a counted
    /// `QueryInterface`, made only for a non-null object.
    pub(crate) fn object(&self) -> Option<Accessible> {
        let Self::Object(Some(dispatch)) = self else {
            return None;
        };
        match cast_remote::<IAccessible>(dispatch) {
            Cast::Is(object) => Some(Accessible::new(object, CHILDID_SELF)),
            Cast::IsNot | Cast::Failed(_) => None,
        }
    }
}

/// What a `QueryInterface` for `T` answered.
enum Cast<T> {
    /// The object is a `T`.
    Is(T),
    /// The object is no `T` (`E_NOINTERFACE`).
    IsNot,
    /// The query failed for another reason, or the gate refused it.
    Failed(windows::core::Error),
}

impl<T> Cast<T> {
    /// The object as a `T`, `None` when it is none.
    ///
    /// # Errors
    ///
    /// The query's failure.
    fn answer(self) -> windows::core::Result<Option<T>> {
        match self {
            Self::Is(object) => Ok(Some(object)),
            Self::IsNot => Ok(None),
            Self::Failed(error) => Err(error),
        }
    }
}

/// `object` as interface `T`, by a `QueryInterface` counted as a
/// cross-process call: on an object from another process, COM answers it
/// locally only when its proxy already holds `T` (see [`crate::calls`]).
fn cast_remote<T: Interface>(object: &impl Interface) -> Cast<T> {
    if let Err(refused) = count(CallKind::Msaa) {
        return Cast::Failed(refused.into());
    }
    match object.cast::<T>() {
        Ok(object) => Cast::Is(object),
        Err(error) if error.code() == E_NOINTERFACE => Cast::IsNot,
        Err(error) => Cast::Failed(error),
    }
}

/// Reads a `VARIANT` that `oleacc` or an `IAccessible` method filled in as a
/// [`Related`]. Private to this module, which applies it only to such
/// `VARIANT`s: their type tag always matches the union field they set.
fn related(value: &VARIANT) -> Related {
    let vt = value.vt();
    // SAFETY: every `VARIANT` holds the tagged form, not a `DECIMAL`, whose
    // layout overlaps the tag; `vt` was just read from it.
    let tagged = unsafe { &value.Anonymous.Anonymous };
    if vt == VT_EMPTY {
        Related::Nothing
    } else if vt == VT_I4 {
        // SAFETY: the tag says the union holds `lVal`.
        Related::Child(unsafe { tagged.Anonymous.lVal })
    } else if vt == VT_DISPATCH {
        // SAFETY: the tag says the union holds `pdispVal`, an interface
        // pointer or null.
        let dispatch = unsafe { &tagged.Anonymous.pdispVal };
        // Cloning it adds a reference, and the `VARIANT`'s own reference is
        // released by its `Drop` (`VariantClear`).
        Related::Object((**dispatch).clone())
    } else {
        Related::Other
    }
}

/// Joins this thread to the multithreaded apartment, for a test that holds
/// MSAA objects.
#[cfg(test)]
pub(crate) fn join_mta() {
    // SAFETY: the reserved argument is none; a thread already in an
    // apartment gets an error, which leaves it where it is.
    let _ = unsafe {
        windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_MULTITHREADED,
        )
    };
}
