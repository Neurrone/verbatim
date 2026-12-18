//! The per-thread UIA client wrapper.
//!
//! Every outpost thread that talks to UIA — the process's registering
//! thread and the outpost's worker — owns its own [`Uia`]. Construction joins the
//! multithreaded apartment (decision D1) and creates a fresh
//! `IUIAutomation`; the in-process client library gives each thread an
//! independent object, so nothing is shared across threads and there is no COM
//! marshaling hazard.

mod setup;

use verbatim_model::CallKind;
use verbatim_win32::calls::count;
use verbatim_windows_calls::failure::{AppFailure, Call, CallError};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationCacheRequest, IUIAutomationCondition, IUIAutomationElement,
    IUIAutomationTreeWalker, TreeScope_Children, UIA_NativeWindowHandlePropertyId, UIA_PROPERTY_ID,
};

use crate::com::Called as _;
use crate::element::ElementExt;
use crate::shape::{Cached, Live, Request, Shape};
pub use setup::release_mta_usage;
pub(crate) use setup::{create_client, ensure_ready};

/// A UIA client bound to the current thread's multithreaded apartment.
pub struct Uia {
    client: IUIAutomation,
}

/// How long UIA waits to connect to an application's provider before it
/// ends the call with `UIA_E_TIMEOUT`: UIA's connection timeout, which
/// bounds a lookup by handle (`ElementFromHandle`), the focused element's
/// lookup, the first call on an element, a new connection, and the
/// window-message wait inside a search, and which UIA's own focus tracking
/// waits on twice for a hung window named in a focus `WinEvent`. Two
/// seconds, UIA's own default and NVDA's
/// (`books/dev/src/explanation/design/listener-without-connections.md`, section 5): a hung
/// window named in a focus `WinEvent` holds every UIA event of the
/// listener for twice it. Like [`UIA_TRANSACTION_TIMEOUT`] it is a setting
/// of the process, not of a client, so it is set once per process, by
/// UIA's first-time setup ([`ensure_ready`]), and creating a client leaves
/// it as it is (measured 2026-10-11).
pub const UIA_CONNECTION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// How long one UI Automation request may take: the transaction timeout
/// set here, in every Verbatim process, as the readers' call limit
/// (`verbatim_model::READER_CALL_LIMIT`), which Core's handling deadline
/// nests over.
pub const UIA_TRANSACTION_TIMEOUT: std::time::Duration = verbatim_model::READER_CALL_LIMIT;

impl Uia {
    /// Joins the multithreaded apartment and creates a UIA client on the
    /// current thread. Each of its calls waits up to [`UIA_CONNECTION_TIMEOUT`]
    /// to connect to an application's provider and [`UIA_TRANSACTION_TIMEOUT`]
    /// for it to answer.
    ///
    /// # Errors
    ///
    /// Returns the COM error if apartment initialization or client creation
    /// fails.
    pub fn new() -> windows::core::Result<Self> {
        Ok(Self {
            client: create_client()?,
        })
    }

    /// Borrows the underlying client for registration modules that need it.
    #[must_use]
    pub fn client(&self) -> &IUIAutomation {
        &self.client
    }

    /// The cache request of `S`, a shape with no gates
    /// (`books/dev/src/explanation/design/uia-shapes.md`). Local.
    ///
    /// # Errors
    ///
    /// Returns the call's error if the cache request cannot be built.
    pub fn request_fixed<S: crate::Ungated>(&self) -> Call<crate::Request<S>> {
        crate::Request::build(&self.client, ())
    }

    /// The cache request of `S` for `gates`, which every element it fills
    /// carries (`books/dev/src/explanation/design/uia-shapes.md`). Local.
    ///
    /// # Errors
    ///
    /// Returns the call's error if the cache request cannot be built.
    pub fn request<S: Shape>(&self, gates: S::Gates) -> Call<Request<S>> {
        Request::build(&self.client, gates)
    }

    /// The raw-view tree walker, the full tree NVDA's own walker uses.
    /// Local.
    ///
    /// # Errors
    ///
    /// Returns the call's error if the walker cannot be created.
    pub fn raw_view_walker(&self) -> Call<IUIAutomationTreeWalker> {
        // SAFETY: `self.client` is a live IUIAutomation; creating a walker
        // takes no arguments.
        unsafe { self.client.RawViewWalker() }.called()
    }

    /// A tree walker over UIA's control view, which leaves out elements
    /// that are only layout. Local.
    ///
    /// # Errors
    ///
    /// Returns the call's error if the walker cannot be created.
    pub fn control_view_walker(&self) -> Call<IUIAutomationTreeWalker> {
        // SAFETY: `self.client` is a live IUIAutomation; creating a walker
        // takes no arguments.
        unsafe { self.client.ControlViewWalker() }.called()
    }

    /// The desktop's root element, which UIA serves in this process, so the
    /// call is local.
    ///
    /// # Errors
    ///
    /// Returns the call's error if the root cannot be read.
    pub fn root_element(&self) -> Call<IUIAutomationElement> {
        // SAFETY: `self.client` is a live IUIAutomation; the call takes no
        // arguments.
        unsafe { self.client.GetRootElement() }.called()
    }

    /// Whether UI Automation counts `first` and `second` as one element
    /// (`CompareElements`), as NVDA compares a focus event's sender with
    /// its last focus. Counted as one cross-process call: UI Automation can
    /// ask the providers for their runtime ids.
    ///
    /// # Errors
    ///
    /// Returns the call's error if the comparison fails.
    pub fn compare_elements(
        &self,
        first: &IUIAutomationElement,
        second: &IUIAutomationElement,
    ) -> Call<bool> {
        count(CallKind::Uia);
        // SAFETY: `self.client` is a live IUIAutomation, and both elements
        // are live elements.
        unsafe { self.client.CompareElements(first, second) }
            .called()
            .map(windows_core::BOOL::as_bool)
    }

    /// A condition matching elements whose `property` equals `value`.
    /// Local.
    ///
    /// # Errors
    ///
    /// Returns the call's error if the condition cannot be built.
    pub fn property_condition(
        &self,
        property: UIA_PROPERTY_ID,
        value: &VARIANT,
    ) -> Call<IUIAutomationCondition> {
        // SAFETY: `self.client` is a live IUIAutomation and `value` a VARIANT
        // the caller owns, which the condition copies.
        unsafe { self.client.CreatePropertyCondition(property, value) }.called()
    }

    /// Fetches the currently focused element with the M1 properties prefetched.
    /// Runs a cross-process call, so callers must invoke it only on a
    /// deadline-guarded worker. An element served only by UIA's own proxies
    /// is refused (`crate::answered`, the proxy rule).
    ///
    /// # Errors
    ///
    /// Returns the call's error if there is no focused element or the call
    /// fails, and an error when the proxy rule refuses the element.
    fn focused_element(&self, cache: &IUIAutomationCacheRequest) -> Call<IUIAutomationElement> {
        count(CallKind::Uia);
        verbatim_win32::calls::count_connection();
        // A new connection to the focused application, made only by that
        // application's outpost (`books/dev/src/explanation/design/listener-without-connections.md`,
        // section 2).
        // SAFETY: `cache` is a live cache request from this client; the
        // call is a normal cross-process fetch.
        let element = unsafe { self.client.GetFocusedElementBuildCache(cache) }.called()?;
        crate::answered::checked(None, element)
    }

    /// The element that has the keyboard focus, its cache filled by
    /// `request`. Cross-process.
    ///
    /// # Errors
    ///
    /// Returns the call's error if there is no focused element or the call fails.
    pub fn focused<S: Shape>(&self, request: &Request<S>) -> Call<Cached<S>> {
        Ok(Cached::filled(
            self.focused_element(request.described()?)?,
            request.gates(),
        ))
    }

    /// `parent`'s children in the raw view, in order, each with its cache
    /// filled by `request`, in one call: `parent`'s cache is rebuilt
    /// through a copy of `request` scoped to its children alone, as NVDA
    /// fetches children, so `parent` itself is filled with nothing, and the
    /// children are read from it. Cross-process; the outpost's worker only.
    ///
    /// # Errors
    ///
    /// Returns the call's error if the cache request cannot be copied or the
    /// element does not answer.
    pub fn children<S: Shape>(&self, parent: &Live, request: &Request<S>) -> Call<Vec<Cached<S>>> {
        let (cache, gates) = request.parts();
        // SAFETY: `cache` is a live cache request; the copy is this call's.
        let scoped = unsafe { cache.Clone() }.called()?;
        Ok(self
            .children_from(parent.element(), &scoped)?
            .into_iter()
            .map(|child| Cached::filled(child, gates))
            .collect())
    }

    /// `element`'s raw-view children, read by rebuilding its cache with
    /// `request` set to its children alone in the raw view.
    fn children_from(
        &self,
        element: &IUIAutomationElement,
        request: &IUIAutomationCacheRequest,
    ) -> Call<Vec<IUIAutomationElement>> {
        // SAFETY: `request` is a live cache request; the scope is a plain
        // value.
        unsafe { request.SetTreeScope(TreeScope_Children) }.called()?;
        // SAFETY: `self.client` is a live IUIAutomation; the call takes no
        // arguments.
        let raw_view = unsafe { self.client.RawViewCondition() }.called()?;
        // SAFETY: `request` is a live cache request and `raw_view` a live
        // condition from the same client.
        unsafe { request.SetTreeFilter(&raw_view) }.called()?;
        let fresh = element.build_updated_cache(request)?;
        // SAFETY: `fresh` is a live element whose cache was just built; an
        // element with no children answers a null array, which `windows`
        // reports as an error carrying no failure code.
        match unsafe { fresh.GetCachedChildren() } {
            Ok(array) => Ok(crate::element::elements_of(&array)),
            Err(error) if error.code().is_ok() => Ok(Vec::new()),
            Err(error) => {
                crate::calls::count_failed_read();
                Err(error).called()
            }
        }
    }

    /// Fetches the element for a top-level window handle with properties
    /// prefetched. Cross-process; the outpost's worker only, for its own
    /// application's windows that have a provider, so an element served
    /// only by UIA's own proxies is refused (`crate::answered`, the proxy
    /// rule).
    ///
    /// # Errors
    ///
    /// Returns the call's error if the handle has no UIA element or the call
    /// fails, and an error when the proxy rule refuses the element.
    pub(crate) fn element_from_handle(
        &self,
        hwnd: isize,
        cache: &IUIAutomationCacheRequest,
    ) -> Call<IUIAutomationElement> {
        crate::answered::checked(Some(hwnd), self.any_element_from_handle(hwnd, cache)?)
    }

    /// The element for a window handle as UIA serves it, by its own proxies
    /// for a window with no provider, with no proxy rule. Cross-process.
    fn any_element_from_handle(
        &self,
        hwnd: isize,
        cache: &IUIAutomationCacheRequest,
    ) -> Call<IUIAutomationElement> {
        count(CallKind::Uia);
        verbatim_win32::calls::count_connection();
        // A new connection to the window by its handle, which returns UIA's
        // client-side window proxy in place of the application's element
        // when it arrives while a remote operation from another process
        // waits to be evaluated there; only the window's own application's
        // outpost makes it (`books/dev/src/explanation/design/listener-without-connections.md`,
        // section 2).
        // SAFETY: HWND wraps a caller-supplied handle;
        // ElementFromHandleBuildCache tolerates an invalid handle by
        // returning an error.
        unsafe {
            self.client
                .ElementFromHandleBuildCache(verbatim_win32::window::hwnd(hwnd), cache)
        }
        .called()
    }

    /// [`element_from_handle`](Self::element_from_handle), the element's
    /// cache filled by `request`. Cross-process.
    ///
    /// # Errors
    ///
    /// Returns the call's error if the handle has no UIA element or the call fails.
    pub fn window_element<S: crate::Shape>(
        &self,
        hwnd: isize,
        request: &crate::Request<S>,
    ) -> Call<crate::Cached<S>> {
        Ok(crate::Cached::filled(
            self.element_from_handle(hwnd, request.described()?)?,
            request.gates(),
        ))
    }

    /// The element for the top-level window `hwnd`, its cache filled by
    /// `request`, found by descending its owner chain from the desktop's
    /// root in the raw view, since the raw view puts an owned window under
    /// its visible owner ([`verbatim_win32::provider::raw_view_parent_window`]). No proxy
    /// rule, and no connection by handle: a new connection by handle while
    /// another process's remote operation waits can answer UIA's window
    /// proxy, and a walk down from the root is not affected. `Ok(None)`
    /// when the root or an owner on the way has no such child.
    /// Cross-process.
    ///
    /// # Errors
    ///
    /// Returns the call's error if the request cannot be copied or a search
    /// fails.
    #[expect(
        clippy::map_err_ignore,
        reason = "a TryFromIntError's whole content is that the handle is wider than 32 bits, no argument a window handle takes"
    )]
    pub fn window_element_from_root<S: crate::Shape>(
        &self,
        hwnd: isize,
        request: &crate::Request<S>,
    ) -> Call<Option<crate::Cached<S>>> {
        let (cache, gates) = request.parts();
        // SAFETY: `cache` is a live cache request; the copy is this call's.
        let raw_scoped = unsafe { cache.Clone() }.called()?;
        // SAFETY: `self.client` is a live IUIAutomation; the call takes no
        // arguments.
        let raw_view = unsafe { self.client.RawViewCondition() }.called()?;
        // SAFETY: `raw_scoped` is a live cache request and `raw_view` a
        // live condition from the same client: the search is in the raw
        // view, as the owner chain is.
        unsafe { raw_scoped.SetTreeFilter(&raw_view) }.called()?;
        let mut chain = vec![hwnd];
        while let Some(owner) = chain
            .last()
            .copied()
            .and_then(verbatim_win32::provider::raw_view_parent_window)
        {
            chain.push(owner);
        }
        let mut found: Option<IUIAutomationElement> = None;
        for window in chain.into_iter().rev() {
            let handle = i32::try_from(window)
                .map_err(|_| CallError::Failed(AppFailure::of_code(E_INVALIDARG.0)))?;
            let condition =
                self.property_condition(UIA_NativeWindowHandlePropertyId, &VARIANT::from(handle))?;
            let parent = match found.take() {
                Some(parent) => parent,
                None => self.root_element()?,
            };
            match parent.find_first_build_cache(TreeScope_Children, &condition, &raw_scoped)? {
                Some(element) => found = Some(element),
                None => return Ok(None),
            }
        }
        Ok(found.map(|element| crate::Cached::filled(element, gates)))
    }

    /// The element for a top-level window handle, with no cache: for a
    /// caller that reads nothing of it, and only searches under it or
    /// calls into it. Cross-process.
    ///
    /// # Errors
    ///
    /// Returns the call's error if the handle has no UIA element or the call fails.
    pub fn window_live(&self, hwnd: isize) -> Call<Live> {
        count(CallKind::Uia);
        verbatim_win32::calls::count_connection();
        // SAFETY: HWND wraps a caller-supplied handle; ElementFromHandle
        // tolerates an invalid handle by returning an error.
        unsafe {
            self.client
                .ElementFromHandle(verbatim_win32::window::hwnd(hwnd))
        }
        .called()
        .map(Live::new)
    }
}

#[cfg(test)]
mod client_tests {
    use windows::Win32::UI::Accessibility::{
        CoalesceEventsOptions_Enabled, ConnectionRecoveryBehaviorOptions_Enabled, IUIAutomation2,
        IUIAutomation6,
    };
    use windows::core::Interface;

    #[test]
    fn a_client_coalesces_events_and_recovers_connections() {
        let uia = super::Uia::new().expect("a client");
        let client: IUIAutomation6 = uia.client().cast().expect("IUIAutomation6");
        // SAFETY: reading a local setting of a live client.
        let coalesce = unsafe { client.CoalesceEvents() }.expect("the coalescing setting");
        // SAFETY: as above.
        let recovery =
            unsafe { client.ConnectionRecoveryBehavior() }.expect("the recovery setting");
        assert_eq!(coalesce, CoalesceEventsOptions_Enabled);
        assert_eq!(recovery, ConnectionRecoveryBehaviorOptions_Enabled);
    }

    #[test]
    fn a_client_waits_the_connection_and_transaction_timeouts() {
        let uia = super::Uia::new().expect("a client");
        let client: IUIAutomation2 = uia.client().cast().expect("IUIAutomation2");
        // SAFETY: reading the process's settings through a live client.
        let connection = unsafe { client.ConnectionTimeout() }.expect("the connection timeout");
        // SAFETY: as above.
        let transaction = unsafe { client.TransactionTimeout() }.expect("the transaction timeout");
        assert_eq!((connection, transaction), (2000, 10_000));
    }
}
