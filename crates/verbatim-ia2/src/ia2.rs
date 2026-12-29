//! [`Ia2`], an object's `IAccessible2`: the reads of what it adds to MSAA.
//!
//! The `windows` crate has no `IAccessible2`, which is no Microsoft
//! interface, so [`Ia2Table`] declares its methods in the order of
//! `nvda/include/ia2/api/Accessible2.idl`, after `IAccessible`'s. Every read
//! is a blocking cross-process call and counts itself as one MSAA call.

use std::ffi::c_void;

use windows::Win32::Foundation::S_FALSE;
use windows::Win32::UI::Accessibility::IAccessible_Vtbl;
use windows::core::{BSTR, GUID, HRESULT, IUnknown, Interface as _};

use verbatim_win32::calls::count;
use verbatim_windows_calls::counts::CallKind;
use verbatim_windows_calls::failure::Call;

use crate::com::Called as _;

/// `IID_IAccessible2` (`nvda/include/ia2/api/Accessible2.idl` 383).
pub(crate) const IID_IACCESSIBLE2: GUID =
    GUID::from_u128(0xE89F_726E_C4F4_4C19_BB19_B647_D7FA_8478);

/// A method that only gives one `long`.
type GetLong = unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT;

/// A method no read here calls: it holds its place in the table.
type Unused = unsafe extern "system" fn();

/// `IAccessible2`'s methods, in the IDL's order.
#[repr(C)]
struct Ia2Table {
    /// `IAccessible`'s.
    base: IAccessible_Vtbl,
    /// `nRelations`, `relation` and `relations`.
    relations: [Unused; 3],
    /// `role`.
    role: GetLong,
    /// `scrollTo` and `scrollToPoint`.
    scrolling: [Unused; 2],
    /// `groupPosition`: the level, the size of the set and the place in it.
    group_position: unsafe extern "system" fn(*mut c_void, *mut i32, *mut i32, *mut i32) -> HRESULT,
    /// `states`.
    states: GetLong,
    /// `extendedRole`, `localizedExtendedRole`, `nExtendedStates`,
    /// `extendedStates` and `localizedExtendedStates`.
    extended: [Unused; 5],
    /// `uniqueID`.
    unique_id: GetLong,
    /// `windowHandle`, `indexInParent` and `locale`.
    place: [Unused; 3],
    /// `attributes`.
    attributes: unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> HRESULT,
}

/// Where an object stands in its group, each number 0 where the
/// application has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupPosition {
    /// Its level, from 1.
    pub level: i32,
    /// How many alike are in the group.
    pub similar: i32,
    /// Its place among them, from 1.
    pub position: i32,
}

/// An object's `IAccessible2`, which only
/// [`Accessible::ia2`](crate::Accessible::ia2) gives.
#[derive(Clone, Debug)]
pub struct Ia2 {
    /// The interface, an `IAccessible2` pointer.
    object: IUnknown,
}

impl Ia2 {
    /// `object`, which the service handed over for [`IID_IACCESSIBLE2`].
    pub(crate) fn new(object: IUnknown) -> Self {
        Self { object }
    }

    /// The interface's methods.
    fn table(&self) -> &Ia2Table {
        let object = self.object.as_raw().cast::<*const Ia2Table>();
        // SAFETY: `object` is the pointer a service answered for
        // `IID_IACCESSIBLE2`, alive while `self` holds its reference, and a
        // COM object's first field points to its table of methods.
        let table = unsafe { *object };
        // SAFETY: the table is laid out as `Ia2Table`, by the interface's
        // definition, and lives as long as the object.
        unsafe { &*table }
    }

    /// What `method` gives.
    fn long(&self, method: GetLong) -> Call<i32> {
        let mut value = 0i32;
        count(CallKind::Msaa);
        // SAFETY: a method of this live interface's own table, and a local
        // out-parameter.
        unsafe { method(self.object.as_raw(), &raw mut value) }
            .ok()
            .called()?;
        Ok(value)
    }

    /// `role`: an MSAA role, or one of `IA2_ROLE_*`. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn role(&self) -> Call<i32> {
        self.long(self.table().role)
    }

    /// `states`: the `IA2_STATE_*` bits. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn states(&self) -> Call<i32> {
        self.long(self.table().states)
    }

    /// `uniqueID`: the object's number in its window. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn unique_id(&self) -> Call<i32> {
        self.long(self.table().unique_id)
    }

    /// `groupPosition`, `None` when the application says no value is valid
    /// (`S_FALSE`). Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn group_position(&self) -> Call<Option<GroupPosition>> {
        let (mut level, mut similar, mut position) = (0i32, 0i32, 0i32);
        count(CallKind::Msaa);
        // SAFETY: a method of this live interface's own table, and three
        // local out-parameters.
        let answer = unsafe {
            (self.table().group_position)(
                self.object.as_raw(),
                &raw mut level,
                &raw mut similar,
                &raw mut position,
            )
        };
        answer.ok().called()?;
        Ok((answer != S_FALSE).then_some(GroupPosition {
            level,
            similar,
            position,
        }))
    }

    /// `attributes`, as the application wrote them (`name:value;` each),
    /// empty for none. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error.
    pub fn attributes(&self) -> Call<String> {
        let mut text: *mut u16 = std::ptr::null_mut();
        count(CallKind::Msaa);
        // SAFETY: a method of this live interface's own table, and a local
        // out-parameter.
        let answer = unsafe { (self.table().attributes)(self.object.as_raw(), &raw mut text) };
        // SAFETY: the out-parameter is null or a `BSTR` that is now the
        // caller's, whose one owner this is, a failure's included.
        let text = unsafe { BSTR::from_raw(text) };
        answer.ok().called()?;
        Ok(text.to_string())
    }
}

/// The table is as long as the marshalling code's, whose last method is the
/// 46th (`ia2comproxy.dll` and NVDA's own proxy): a method too many here
/// put `attributes` past its end, and calling it jumped to address 0.
const _: () = assert!(size_of::<Ia2Table>() == 46 * size_of::<usize>());
