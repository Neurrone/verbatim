//! The rewrite's cached reads by property id: a request of the ids a step
//! asks ([`IdRequest`]), and an element it filled ([`ById`]), which reads
//! only the ids its request held, so that no read takes UI Automation's
//! expensive path for a property not cached (section 2.1 of
//! `books/dev/src/explanation/design/uia-shapes.md`). The ids are the
//! reader logic's, chosen per step, where a shape's are fixed at compile
//! time; the guarantee is the same, checked as each read is made.

use std::sync::Arc;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomationCacheRequest, IUIAutomationElement, IUIAutomationTreeWalker, UIA_PROPERTY_ID,
};

use verbatim_model::CallKind;
use verbatim_win32::calls::{count, count_connection};

use crate::Uia;
use crate::element::{ElementExt, WalkerExt};

/// A cache request of property ids, for the element alone, in full mode.
#[derive(Clone, Debug)]
pub struct IdRequest {
    request: IUIAutomationCacheRequest,
    ids: Arc<[i32]>,
}

/// An element whose cache an [`IdRequest`] filled, read by those ids alone.
#[derive(Clone, Debug)]
pub struct ById {
    element: IUIAutomationElement,
    ids: Arc<[i32]>,
}

/// A step of a tree walker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// To the parent.
    Parent,
    /// To the first child.
    FirstChild,
    /// To the last child.
    LastChild,
    /// To the next sibling.
    Next,
    /// To the previous sibling.
    Previous,
    /// To the element, or its nearest ancestor the walker's view holds.
    Normalize,
}

impl Uia {
    /// A request of `ids`. Local.
    ///
    /// # Errors
    ///
    /// The COM error when the request cannot be made or an id is not one
    /// UI Automation knows.
    pub fn id_request(&self, ids: &[i32]) -> windows::core::Result<IdRequest> {
        // SAFETY: a local call on a live client.
        let request = unsafe { self.client().CreateCacheRequest() }?;
        for id in ids {
            // SAFETY: a local call on the request just made; an unknown id
            // fails the call.
            unsafe { request.AddProperty(UIA_PROPERTY_ID(*id)) }?;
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
    /// The COM error when there is none or the call fails.
    pub fn focused_by(&self, request: &IdRequest) -> windows::core::Result<ById> {
        count(CallKind::Uia)?;
        count_connection();
        // SAFETY: a live client and cache request.
        let element = unsafe { self.client().GetFocusedElementBuildCache(&request.request) }?;
        Ok(request.filled(element))
    }

    /// A window's element, filled by `request` (`ElementFromHandleBuildCache`).
    /// Cross-process, and a new connection to the window's application.
    ///
    /// # Errors
    ///
    /// The COM error when the window has none or the call fails.
    pub fn window_element_by(
        &self,
        hwnd: isize,
        request: &IdRequest,
    ) -> windows::core::Result<ById> {
        count(CallKind::Uia)?;
        count_connection();
        // SAFETY: a live client and cache request; an invalid handle fails
        // the call.
        let element = unsafe {
            self.client()
                .ElementFromHandleBuildCache(HWND(hwnd as *mut _), &request.request)
        }?;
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

    fn filled(&self, element: IUIAutomationElement) -> ById {
        ById {
            element,
            ids: Arc::clone(&self.ids),
        }
    }

    /// `element` filled by this request (`BuildUpdatedCache`).
    /// Cross-process.
    ///
    /// # Errors
    ///
    /// The COM error when the element is gone or the provider fails.
    pub fn fill(&self, element: &IUIAutomationElement) -> windows::core::Result<ById> {
        Ok(self.filled(element.build_updated_cache(&self.request)?))
    }

    /// `walker`'s step from `from`, the element reached filled by this
    /// request, `None` at an edge. Cross-process.
    ///
    /// # Errors
    ///
    /// The COM error when the step fails.
    pub fn walk(
        &self,
        walker: &IUIAutomationTreeWalker,
        from: &IUIAutomationElement,
        step: Step,
    ) -> windows::core::Result<Option<ById>> {
        let cache = &self.request;
        let stepped = match step {
            Step::Parent => walker.parent(from, cache),
            Step::FirstChild => walker.first_child(from, cache),
            Step::LastChild => walker.last_child(from, cache),
            Step::Next => walker.next_sibling(from, cache),
            Step::Previous => walker.previous_sibling(from, cache),
            Step::Normalize => walker.normalize(from, cache),
        };
        match stepped {
            Ok(element) => Ok(Some(self.filled(element))),
            // A step that reaches nothing answers a null element, an error
            // with no failure code.
            Err(error) if error.code().is_ok() => Ok(None),
            Err(error) => Err(error),
        }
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
        // SAFETY: a live element; the id is a plain value.
        unsafe {
            self.element
                .GetCachedPropertyValueEx(UIA_PROPERTY_ID(id), ignore_default)
        }
        .map_err(CachedRead::Failed)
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
    Failed(windows::core::Error),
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
