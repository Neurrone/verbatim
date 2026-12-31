//! The per-thread UIA client wrapper.
//!
//! Every outpost thread that talks to UIA — the process's registering
//! thread and the outpost's worker — owns its own [`Uia`], made in the apartment it
//! has joined, a fresh `IUIAutomation`; the in-process client library gives each thread an
//! independent object, so nothing is shared across threads and there is no COM
//! marshaling hazard.

mod setup;

use verbatim_recording::recorder::Recorder;
use verbatim_win32::calls::count;
use verbatim_windows_calls::api::passed::ClientApi;
use verbatim_windows_calls::api::{Live, Misses, Recorded, Told};
use verbatim_windows_calls::counts::CallKind;
use verbatim_windows_calls::failure::{AppFailure, Call, CallError};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationCondition, IUIAutomationElement, IUIAutomationTreeWalker,
    TreeScope_Children, UIA_NativeWindowHandlePropertyId, UIA_PROPERTY_ID,
};

use crate::com::Called as _;
use crate::element::ElementExt;
use crate::{ById, IdRequest};
pub(crate) use setup::{create_client, ensure_ready};

/// A UIA client bound to the current thread's multithreaded apartment.
pub struct Uia {
    client: IUIAutomation,
}

/// The calls that make a thread's client and let go of it, each written by `recorder`.
fn calls(recorder: &'static Recorder) -> impl ClientApi<Client = Uia> {
    Recorded::new(Raw, recorder)
}

/// The live calls.
struct Raw;

impl Misses for Raw {
    type Miss = std::convert::Infallible;
}

impl Live for Raw {}

/// A thread has one client, so its line holds nothing that tells it from another.
impl Told for Uia {
    fn told(&self) -> serde_json::Value {
        ().told()
    }
}

impl ClientApi for Raw {
    type Client = Uia;

    fn make(&mut self) -> std::io::Result<Uia> {
        let client = create_client()?;
        Ok(Uia { client })
    }

    fn end(&mut self, client: Uia) {
        drop(client);
    }
}

/// How long UIA waits to connect to an application's provider before it
/// ends the call with `UIA_E_TIMEOUT`: UIA's connection timeout, which
/// bounds a lookup by handle (`ElementFromHandle`), the focused element's
/// lookup, the first call on an element, a new connection, and the
/// window-message wait inside a search, and which UIA's own focus tracking
/// waits on twice for a hung window named in a focus `WinEvent`. Two
/// seconds, UIA's own default and NVDA's: a hung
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
    /// current thread, with no line written of either: a tool's or a test's.
    ///
    /// # Errors
    ///
    /// Returns the COM error if apartment initialization or client creation
    /// fails.
    #[cfg(any(test, feature = "test-support"))]
    pub fn new() -> std::io::Result<Self> {
        Self::joined(&verbatim_win32::threads::Mta::join()?)
    }

    /// A client for this thread, whose apartment `by` proves, which it does
    /// not change, its making written by what records the thread's COM set-up. Each of
    /// its calls waits up to [`UIA_CONNECTION_TIMEOUT`] to connect to an application's
    /// provider and [`UIA_TRANSACTION_TIMEOUT`] for it to answer.
    ///
    /// # Errors
    ///
    /// Returns the COM error if client creation fails.
    pub fn joined(by: &impl crate::Opens<ById>) -> std::io::Result<Self> {
        calls(by.recorder()).make()
    }

    /// Lets go of the client on its thread, whose apartment `by` proves, as a line of
    /// what records the thread's COM set-up.
    pub fn end(self, by: &impl crate::Opens<ById>) {
        calls(by.recorder()).end(self);
    }

    /// Borrows the underlying client for registration modules that need it.
    #[must_use]
    pub fn client(&self) -> &IUIAutomation {
        &self.client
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

    /// The element for the top-level window `hwnd`, its cache filled by
    /// `request`, found by descending its owner chain from the desktop's
    /// root in the raw view, since the raw view puts an owned window under
    /// its visible owner ([`verbatim_win32::provider::raw_view_parent_window`]). No
    /// connection by handle: a new connection by handle while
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
    pub fn window_element_from_root(&self, hwnd: isize, request: &IdRequest) -> Call<Option<ById>> {
        // SAFETY: `request` holds a live cache request; the copy is this call's.
        let raw_scoped = unsafe { request.cache_request().Clone() }.called()?;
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
        Ok(found.map(|element| request.filled(element)))
    }

    /// The element for a top-level window handle, with no cache: for a
    /// caller that reads nothing of it, and only searches under it or
    /// calls into it. Cross-process.
    ///
    /// # Errors
    ///
    /// Returns the call's error if the handle has no UIA element or the call fails.
    pub fn window_live(&self, hwnd: isize) -> Call<IUIAutomationElement> {
        count(CallKind::Uia);
        verbatim_win32::calls::count_connection();
        // SAFETY: HWND wraps a caller-supplied handle; ElementFromHandle
        // tolerates an invalid handle by returning an error.
        unsafe {
            self.client
                .ElementFromHandle(verbatim_win32::window::hwnd(hwnd))
        }
        .called()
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
        let set = [
            super::UIA_CONNECTION_TIMEOUT,
            super::UIA_TRANSACTION_TIMEOUT,
        ]
        .map(|limit| limit.as_millis());
        assert_eq!([connection, transaction].map(u128::from), set);
    }
}
