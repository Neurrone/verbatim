//! UI Automation's calls by its own ids, as the readers' Windows
//! `Platform` makes them: the live read of one property by its id, the
//! conditions and the tree walker of one, and the cached reads: a request
//! of the ids a step asks ([`IdRequest`]), and an element it filled
//! ([`ById`]), which reads only the ids its request held. A read of a
//! property the request did not hold makes UI Automation raise and report
//! an error inside itself, which cost a quarter of a processor in a
//! terminal flood, so none is made: [`ById::cached`] is the only cached
//! read in the workspace (`cargo xtask ci`, `xtask/src/cached_reads.rs`).
//! The reader's logic chooses the ids and judges what they answer.
//!
//! An element whose cache a remote program filled ([`ById::answered`]) reads
//! like one that a call filled: a property it lacks is "not supported", though
//! its cache holds the property's default ([`lack_told`]).
//!
//! Every method that reaches the application's process counts one call on
//! this thread (`verbatim_win32::calls`), as [`crate::ElementExt`]'s do.

use std::sync::Arc;

use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomationCacheRequest, IUIAutomationCondition, IUIAutomationElement,
    IUIAutomationTextRange, IUIAutomationTextRange3, IUIAutomationTreeWalker, UIA_PROPERTY_ID,
};
use windows::core::Interface as _;

use verbatim_model::CallKind;
use verbatim_win32::calls::{count, count_connection};
use verbatim_windows_calls::api::uia::TreeStep;
use verbatim_windows_calls::failure::{Call, CallError};

use crate::Uia;
use crate::com::{Called as _, not_supported, variant_optional_bool};
use crate::defaults::{LackTold, lack_told};
use crate::element::{ElementExt, WalkerExt};

/// A cache request of property ids, for the element alone, in full mode.
#[derive(Clone, Debug)]
pub struct IdRequest {
    request: IUIAutomationCacheRequest,
    ids: Arc<[i32]>,
}

/// An element whose cache an [`IdRequest`] or a remote program filled, read by
/// those ids alone.
#[derive(Clone, Debug)]
pub struct ById {
    element: IUIAutomationElement,
    ids: Arc<[i32]>,
    filled: Filled,
}

/// What filled an element's cache.
#[derive(Clone, Debug)]
enum Filled {
    /// A call, or UI Automation for an event: a property it lacks is cached so.
    ByCall,
    /// A remote program, which found that it lacks these of the properties
    /// that the program alone tells ([`LackTold::ByProgram`]).
    ByProgram(Arc<[i32]>),
}

impl Uia {
    /// A request of `ids`. Local.
    ///
    /// # Errors
    ///
    /// The call's error when the request cannot be made or an id is not one
    /// UI Automation knows.
    pub fn id_request(&self, ids: &[i32]) -> Call<IdRequest> {
        // SAFETY: a local call on a live client.
        let request = unsafe { self.client().CreateCacheRequest() }.called()?;
        for id in ids {
            // SAFETY: a local call on the request just made; an unknown id
            // fails the call.
            unsafe { request.AddProperty(UIA_PROPERTY_ID(*id)) }.called()?;
        }
        Ok(IdRequest {
            request,
            ids: ids.into(),
        })
    }

    /// The element with the keyboard focus, filled by `request`
    /// (`GetFocusedElementBuildCache`). Cross-process, and a new connection
    /// to the focused application.
    ///
    /// # Errors
    ///
    /// The call's error when there is none or the call fails.
    pub fn focused_by(&self, request: &IdRequest) -> Call<ById> {
        count(CallKind::Uia);
        count_connection();
        // SAFETY: a live client and cache request.
        let element =
            unsafe { self.client().GetFocusedElementBuildCache(&request.request) }.called()?;
        Ok(request.filled(element))
    }

    /// A window's element, filled by `request` (`ElementFromHandleBuildCache`).
    /// Cross-process, and a new connection to the window's application.
    ///
    /// # Errors
    ///
    /// The call's error when the window has none or the call fails.
    pub fn window_element_by(&self, hwnd: isize, request: &IdRequest) -> Call<ById> {
        count(CallKind::Uia);
        count_connection();
        // SAFETY: a live client and cache request; an invalid handle fails
        // the call.
        let element = unsafe {
            self.client()
                .ElementFromHandleBuildCache(verbatim_win32::window::hwnd(hwnd), &request.request)
        }
        .called()?;
        Ok(request.filled(element))
    }
}

impl IdRequest {
    /// The ids it asks.
    #[must_use]
    pub fn ids(&self) -> &[i32] {
        &self.ids
    }

    /// The cache request, for a registration's call.
    pub(crate) const fn cache_request(&self) -> &IUIAutomationCacheRequest {
        &self.request
    }

    /// `element`, whose cache this request filled.
    pub(crate) fn filled(&self, element: IUIAutomationElement) -> ById {
        ById {
            element,
            ids: Arc::clone(&self.ids),
            filled: Filled::ByCall,
        }
    }

    /// `element` filled by this request (`BuildUpdatedCache`).
    /// Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error when the element is gone or the provider fails.
    pub fn fill(&self, element: &IUIAutomationElement) -> Call<ById> {
        Ok(self.filled(element.build_updated_cache(&self.request)?))
    }

    /// `walker`'s step from `from`, the element reached filled by this
    /// request, `None` at an edge. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error when the step fails.
    pub fn walk(
        &self,
        walker: &IUIAutomationTreeWalker,
        from: &IUIAutomationElement,
        step: TreeStep,
    ) -> Call<Option<ById>> {
        let cache = &self.request;
        let reached = match step {
            TreeStep::Parent => walker.parent(from, cache),
            TreeStep::FirstChild => walker.first_child(from, cache),
            TreeStep::LastChild => walker.last_child(from, cache),
            TreeStep::Next => walker.next_sibling(from, cache),
            TreeStep::Previous => walker.previous_sibling(from, cache),
            TreeStep::Normalize => walker.normalize(from, cache),
        }?;
        Ok(reached.map(|element| self.filled(element)))
    }

    /// The innermost element around all of `range`, filled by this request
    /// (`IUIAutomationTextRange3::GetEnclosingElementBuildCache`), `None` when
    /// the provider names none. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error when the provider fails.
    pub fn enclosing_element(&self, range: &IUIAutomationTextRange) -> Call<Option<ById>> {
        // A local query of the client's range object.
        let range = range.cast::<IUIAutomationTextRange3>().called()?;
        count(CallKind::Uia);
        // SAFETY: a live range and cache request.
        let element = unsafe { range.GetEnclosingElementBuildCache(&self.request) }.found()?;
        Ok(element.map(|element| self.filled(element)))
    }
}

impl ById {
    /// `element` as an event handler receives it, UI Automation having
    /// filled its cache with `ids`, the handler's own cache request
    /// ([`crate::Part::by_ids`]).
    #[must_use]
    pub fn delivered(element: IUIAutomationElement, ids: &[i32]) -> Self {
        Self {
            element,
            ids: ids.into(),
            filled: Filled::ByCall,
        }
    }

    /// `element` as a remote program answers it, its cache filled with `ids`
    /// and with the patterns that [`lack_told`] names for them, `lacks` those
    /// that the program told it lacks.
    #[must_use]
    pub fn answered(element: IUIAutomationElement, ids: &Arc<[i32]>, lacks: Vec<i32>) -> Self {
        Self {
            element,
            ids: Arc::clone(ids),
            filled: Filled::ByProgram(lacks.into()),
        }
    }

    /// The element, for its live calls.
    #[must_use]
    pub const fn element(&self) -> &IUIAutomationElement {
        &self.element
    }

    /// Property `id` as it was cached (`GetCachedPropertyValueEx`), UI
    /// Automation's "not supported" sentinel in place of its default when
    /// `ignore_default`. Local.
    ///
    /// # Errors
    ///
    /// [`CachedRead::NotRequested`], with no read made, for an id its
    /// request did not hold; else the COM error of the read.
    pub fn cached(&self, id: i32, ignore_default: bool) -> Result<VARIANT, CachedRead> {
        if !self.ids.contains(&id) {
            return Err(CachedRead::NotRequested);
        }
        if ignore_default && self.lacks(id)? {
            return not_supported().map_err(CachedRead::Failed);
        }
        self.held(id, ignore_default)
    }

    /// Whether its cache, which a program filled, holds a default for `id`.
    fn lacks(&self, id: i32) -> Result<bool, CachedRead> {
        let Filled::ByProgram(lacks) = &self.filled else {
            return Ok(false);
        };
        let absent = |available| {
            let there = self.held(available, false)?;
            Ok(variant_optional_bool(&there) != Some(true))
        };
        match lack_told(id) {
            LackTold::ByPattern(available) => absent(available),
            LackTold::ByItself => absent(id),
            LackTold::AsNone => Ok(false),
            LackTold::ByProgram => Ok(lacks.contains(&id)),
        }
    }

    /// What its cache holds of `id`.
    fn held(&self, id: i32, ignore_default: bool) -> Result<VARIANT, CachedRead> {
        // SAFETY: a live element; the id is a plain value.
        unsafe {
            self.element
                .GetCachedPropertyValueEx(UIA_PROPERTY_ID(id), ignore_default)
        }
        .called()
        .map_err(|error| {
            crate::calls::count_failed_read();
            CachedRead::Failed(error)
        })
    }
}

/// Why a cached read gave no value.
#[derive(Debug, PartialEq, Eq)]
pub enum CachedRead {
    /// Its request did not hold the id: the caller's defect, which UI
    /// Automation's own answer for an id not cached, `E_INVALIDARG`, would
    /// pass off as the application's failure.
    NotRequested,
    /// The read failed.
    Failed(CallError),
}

impl Uia {
    /// The condition every element meets: UI Automation's raw view. Local.
    ///
    /// # Errors
    ///
    /// The call's error when it cannot be made.
    pub fn raw_condition(&self) -> Call<IUIAutomationCondition> {
        // SAFETY: a local call on a live client.
        unsafe { self.client().RawViewCondition() }.called()
    }

    /// The control view's condition. Local.
    ///
    /// # Errors
    ///
    /// The call's error when it cannot be made.
    pub fn control_condition(&self) -> Call<IUIAutomationCondition> {
        // SAFETY: a local call on a live client.
        unsafe { self.client().ControlViewCondition() }.called()
    }

    /// The condition that holds where `condition` does not. Local.
    ///
    /// # Errors
    ///
    /// The call's error when it cannot be made.
    pub fn not_condition(
        &self,
        condition: &IUIAutomationCondition,
    ) -> Call<IUIAutomationCondition> {
        // SAFETY: a local call on a live client and condition.
        unsafe { self.client().CreateNotCondition(condition) }.called()
    }

    /// A tree walker over the elements `condition` holds for. Local.
    ///
    /// # Errors
    ///
    /// The call's error when it cannot be made.
    pub fn walker(&self, condition: &IUIAutomationCondition) -> Call<IUIAutomationTreeWalker> {
        // SAFETY: a local call on a live client and condition.
        unsafe { self.client().CreateTreeWalker(condition) }.called()
    }
}

/// An element's live read by property id, and its focus.
pub trait ByIdExt {
    /// A property now (`GetCurrentPropertyValueEx`), UI Automation's "not
    /// supported" sentinel in place of its default when `ignore_default`.
    /// Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error when the provider fails the read.
    fn current_value(&self, property: i32, ignore_default: bool) -> Call<VARIANT>;

    /// Gives the element the keyboard focus (`SetFocus`). Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error when the provider fails it.
    fn set_focus(&self) -> Call<()>;
}

impl ByIdExt for IUIAutomationElement {
    fn current_value(&self, property: i32, ignore_default: bool) -> Call<VARIANT> {
        count(CallKind::Uia);
        // SAFETY: a live element; the id is a plain value.
        unsafe { self.GetCurrentPropertyValueEx(UIA_PROPERTY_ID(property), ignore_default) }
            .called()
    }

    fn set_focus(&self) -> Call<()> {
        count(CallKind::Uia);
        // SAFETY: a live element.
        unsafe { self.SetFocus() }.called()
    }
}

#[cfg(test)]
mod tests {
    use super::CachedRead;
    use windows::Win32::System::Variant::VT_BSTR;

    use crate::Uia;
    use verbatim_win32::threads::Mta;

    const NAME: i32 = 30005;
    const NATIVE_WINDOW: i32 = 30020;

    /// An element reads the ids its request held from its cache, and an id
    /// it did not hold is refused with no read made.
    #[test]
    fn an_element_reads_only_the_ids_its_request_held() {
        std::thread::spawn(|| {
            let mta = Mta::join().expect("the apartment");
            let uia = Uia::new().expect("a client");
            let root = uia.root_element().expect("the desktop's root");
            let request = uia.id_request(&[NAME]).expect("a request");
            let filled = request.fill(&root).expect("the root, filled");
            let name = filled.cached(NAME, false).expect("its name");
            assert_eq!(name.vt(), VT_BSTR);
            let refused = filled.cached(NATIVE_WINDOW, false).map(drop);
            assert_eq!(refused, Err(CachedRead::NotRequested));
            drop((filled, root, uia));
            mta.leave();
        })
        .join()
        .expect("the test's thread");
    }
}
