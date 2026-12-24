//! What an object that adds an interface to another passes on to it, its
//! `inner`: every method of `IAccessible` but `accParent`, and of `IDispatch`.

/// The methods of one interface's `_Impl`, each `self.inner`'s.
macro_rules! passed_on {
    (accessible) => {
        fn accChildCount(&self) -> WinResult<i32> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.accChildCount() }
        }
        fn get_accChild(&self, varchild: &VARIANT) -> WinResult<IDispatch> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accChild(varchild) }
        }
        fn get_accName(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accName(varchild) }
        }
        fn get_accValue(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accValue(varchild) }
        }
        fn get_accDescription(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accDescription(varchild) }
        }
        fn get_accRole(&self, varchild: &VARIANT) -> WinResult<VARIANT> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accRole(varchild) }
        }
        fn get_accState(&self, varchild: &VARIANT) -> WinResult<VARIANT> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accState(varchild) }
        }
        fn get_accHelp(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accHelp(varchild) }
        }
        fn get_accHelpTopic(&self, pszhelpfile: *mut BSTR, varchild: &VARIANT) -> WinResult<i32> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accHelpTopic(pszhelpfile, varchild) }
        }
        fn get_accKeyboardShortcut(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accKeyboardShortcut(varchild) }
        }
        fn accFocus(&self) -> WinResult<VARIANT> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.accFocus() }
        }
        fn accSelection(&self) -> WinResult<VARIANT> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.accSelection() }
        }
        fn get_accDefaultAction(&self, varchild: &VARIANT) -> WinResult<BSTR> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.get_accDefaultAction(varchild) }
        }
        fn accSelect(&self, flagsselect: i32, varchild: &VARIANT) -> WinResult<()> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.accSelect(flagsselect, varchild) }
        }
        fn accLocation(
            &self,
            pxleft: *mut i32,
            pytop: *mut i32,
            pcxwidth: *mut i32,
            pcyheight: *mut i32,
            varchild: &VARIANT,
        ) -> WinResult<()> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe {
                self.inner
                    .accLocation(pxleft, pytop, pcxwidth, pcyheight, varchild)
            }
        }
        fn accNavigate(&self, navdir: i32, varstart: &VARIANT) -> WinResult<VARIANT> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.accNavigate(navdir, varstart) }
        }
        fn accHitTest(&self, xleft: i32, ytop: i32) -> WinResult<VARIANT> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.accHitTest(xleft, ytop) }
        }
        fn accDoDefaultAction(&self, varchild: &VARIANT) -> WinResult<()> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.accDoDefaultAction(varchild) }
        }
        fn put_accName(&self, varchild: &VARIANT, szname: &BSTR) -> WinResult<()> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.put_accName(varchild, szname) }
        }
        fn put_accValue(&self, varchild: &VARIANT, szvalue: &BSTR) -> WinResult<()> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.put_accValue(varchild, szvalue) }
        }
    };
    (dispatch) => {
        fn GetTypeInfoCount(&self) -> WinResult<u32> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.GetTypeInfoCount() }
        }
        fn GetTypeInfo(&self, itinfo: u32, lcid: u32) -> WinResult<ITypeInfo> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe { self.inner.GetTypeInfo(itinfo, lcid) }
        }
        fn GetIDsOfNames(
            &self,
            riid: *const windows_core::GUID,
            rgsznames: *const windows_core::PCWSTR,
            cnames: u32,
            lcid: u32,
            rgdispid: *mut i32,
        ) -> WinResult<()> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe {
                self.inner
                    .GetIDsOfNames(riid, rgsznames, cnames, lcid, rgdispid)
            }
        }
        fn Invoke(
            &self,
            dispidmember: i32,
            riid: *const windows_core::GUID,
            lcid: u32,
            wflags: DISPATCH_FLAGS,
            pdispparams: *const DISPPARAMS,
            pvarresult: *mut VARIANT,
            pexcepinfo: *mut EXCEPINFO,
            puargerr: *mut u32,
        ) -> WinResult<()> {
            // SAFETY: a live interface, passed the caller's arguments unchanged.
            unsafe {
                self.inner.Invoke(
                    dispidmember,
                    riid,
                    lcid,
                    wflags,
                    pdispparams,
                    Some(pvarresult),
                    Some(pexcepinfo),
                    Some(puargerr),
                )
            }
        }
    };
}
pub(super) use passed_on;
