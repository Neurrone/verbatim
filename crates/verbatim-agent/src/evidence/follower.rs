//! The focus and the focused texts a connection's requests read, followed by
//! one client from the scenario's start.
//!
//! The focus handler is registered once, before the screen reader starts, and
//! the focused element is the one its latest event brought, never looked up
//! by a new connection. A text's handlers are registered when it is first
//! read and removed only as the connection ends. Reason: a new connection of
//! the agent's to an application the reader is connecting to made UI
//! Automation answer the reader wrongly after 2 seconds, and removing a
//! handler makes UI Automation connect to other applications
//! (`books/dev/src/reference/uia-bugs.md`, "A new connection fails while
//! another process's remote operation is queued").

use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation2, IUIAutomationElement, IUIAutomationTextPattern,
    TreeScope_Subtree, UIA_NamePropertyId, UIA_NativeWindowHandlePropertyId, UIA_PROPERTY_ID,
    UIA_ProcessIdPropertyId, UIA_Text_TextChangedEventId, UIA_Text_TextSelectionChangedEventId,
    UIA_TextPatternId,
};

use verbatim_uia::{ById, variant_string};

use super::unless_gone;
use crate::focus::{ProcessWatch, focused_text_now, present, process_of};

/// What every focus event's element brings in its cache: its name, its process
/// and the window it is.
const CACHED: [UIA_PROPERTY_ID; 3] = [
    UIA_NamePropertyId,
    UIA_ProcessIdPropertyId,
    UIA_NativeWindowHandlePropertyId,
];

/// What wakes a wait.
enum Wake {
    /// The focus moved to this element, with what came cached with it.
    Focus(ById),
    /// A followed text or its caret changed, or its process ended.
    Text,
}

// SAFETY: UI Automation's client objects are free-threaded, and both the
// thread an event comes on and the follower's are in the multithreaded
// apartment, so an element is used and released as it is on either.
unsafe impl Send for Wake {}

/// The focus, and each text that had it while a request read a text.
pub(crate) struct Follower {
    /// The element of the latest focus event, or of the focus as this began, with
    /// what came cached with it.
    focus: Option<ById>,
    texts: Vec<Text>,
    wakes: Receiver<Wake>,
    /// What each new handler sends its wakes to.
    sender: Sender<Wake>,
    client: IUIAutomation2,
}

/// A text that a request read, with what tells of its changes.
pub(crate) struct Text {
    pub(crate) element: IUIAutomationElement,
    pub(crate) pattern: IUIAutomationTextPattern,
    process: ProcessWatch,
}

/// `element`, its cache filled with [`CACHED`].
fn delivered(element: IUIAutomationElement) -> ById {
    ById::delivered(element, &CACHED.map(|id| id.0))
}

impl Follower {
    /// Follows the focus from now on, on a thread that keeps its COM
    /// apartment until this is dropped on it.
    ///
    /// # Errors
    ///
    /// Returns an error if UI Automation cannot be reached.
    pub(crate) fn new() -> io::Result<Self> {
        // SAFETY: initializes COM on this thread; a thread already in another
        // apartment keeps it.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // SAFETY: a plain in-process activation. This client's calls into a
        // program that hangs end at its timeouts.
        let client: IUIAutomation2 =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }
                .map_err(io::Error::other)?;
        let (sender, wakes) = mpsc::channel();
        // SAFETY: plain COM calls on live interfaces, here and below.
        let cached = unsafe { client.CreateCacheRequest() }.map_err(io::Error::other)?;
        for property in CACHED {
            // SAFETY: as above.
            unsafe { cached.AddProperty(property) }.map_err(io::Error::other)?;
        }
        let handler = handlers::focus(sender.clone());
        // SAFETY: as above.
        unsafe { client.AddFocusChangedEventHandler(&cached, &handler) }
            .map_err(io::Error::other)?;
        // Dropped from here on, it removes the handler.
        let mut follower = Self {
            focus: None,
            texts: Vec::new(),
            wakes,
            sender,
            client,
        };
        // SAFETY: as above.
        follower.focus =
            unless_gone(unsafe { follower.client.GetFocusedElementBuildCache(&cached) })?
                .map(delivered);
        Ok(follower)
    }

    /// Waits up to `timeout` for `read` to find what it looks for: reads once
    /// now and again after each burst of wakes, and returns what it found, or
    /// `None` once `timeout` has passed with nothing found.
    pub(crate) fn until<T>(
        &mut self,
        timeout: Duration,
        mut read: impl FnMut(&mut Self) -> io::Result<Option<T>>,
    ) -> io::Result<Option<T>> {
        let deadline = Instant::now() + timeout;
        loop {
            while let Ok(wake) = self.wakes.try_recv() {
                self.take(wake);
            }
            if let Some(found) = read(self)? {
                return Ok(Some(found));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            match self.wakes.recv_timeout(left) {
                Ok(wake) => self.take(wake),
                Err(RecvTimeoutError::Timeout) => return Ok(None),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(io::Error::other("the event handlers are gone"));
                }
            }
        }
    }

    fn take(&mut self, wake: Wake) {
        match wake {
            Wake::Focus(focus) => self.focus = Some(focus),
            Wake::Text => {}
        }
    }

    /// The shorter of the client's two timeouts, before which no call of its own
    /// times out; none where they cannot be read. That holds with connection recovery
    /// off, and nothing in this crate turns it on: with it on, a client adjusts its
    /// timeouts for a provider that does not respond (Microsoft's documentation of
    /// `IUIAutomation6::get_ConnectionRecoveryBehavior`).
    pub(crate) fn least_timeout(&self) -> Duration {
        // SAFETY: plain reads of the client's settings, here and below.
        let connection = unsafe { self.client.ConnectionTimeout() };
        // SAFETY: as above.
        let transaction = unsafe { self.client.TransactionTimeout() };
        let least = connection.and_then(|one| Ok(one.min(transaction?)));
        least.map_or(Duration::ZERO, |least| Duration::from_millis(least.into()))
    }

    pub(crate) const fn focus(&self) -> Option<&ById> {
        self.focus.as_ref()
    }

    /// The focused element's text, followed from its first read on, or
    /// `None` of a focus with no text pattern.
    pub(crate) fn text(&mut self) -> io::Result<Option<&Text>> {
        let Some(focus) = self.focus.as_ref().map(|focus| focus.element().clone()) else {
            return Ok(None);
        };
        for (index, text) in self.texts.iter().enumerate() {
            // SAFETY: a plain COM call on live interfaces, here and below.
            let same = unsafe { self.client.CompareElements(&text.element, &focus) };
            if same.is_ok_and(windows::core::BOOL::as_bool) {
                return Ok(self.texts.get(index));
            }
        }
        // SAFETY: as above.
        let pattern = unsafe { focus.GetCurrentPatternAs(UIA_TextPatternId) };
        match present(pattern, "GetCurrentPatternAs for the text pattern")? {
            Some(pattern) => self.follow(focus, pattern).map(Some),
            None => Ok(None),
        }
    }

    /// As [`Self::text`], but a focus without one is looked up again by a
    /// new connection, and fails if that has none either.
    pub(crate) fn text_now(&mut self) -> io::Result<&Text> {
        if self.text()?.is_none() {
            let (focus, pattern) = focused_text_now(&self.client)?;
            tracing::warn!("the focused text came by no focus event: the focus was looked up");
            // Looked up with no cache request, so nothing came with it.
            self.focus = Some(ById::delivered(focus.clone(), &[]));
            return self.follow(focus, pattern);
        }
        self.text()?
            .ok_or_else(|| io::Error::other("the focused text went as it was read"))
    }

    fn follow(
        &mut self,
        element: IUIAutomationElement,
        pattern: IUIAutomationTextPattern,
    ) -> io::Result<&Text> {
        let handler = handlers::text(self.sender.clone());
        for event in [
            UIA_Text_TextChangedEventId,
            UIA_Text_TextSelectionChangedEventId,
        ] {
            // SAFETY: a plain COM call on live interfaces.
            unsafe {
                self.client.AddAutomationEventHandler(
                    event,
                    &element,
                    TreeScope_Subtree,
                    None,
                    &handler,
                )
            }
            .map_err(io::Error::other)?;
        }
        let (ended, sender) = (process_of(&element)?, self.sender.clone());
        let process = ProcessWatch::new(ended, move || {
            // The follower may be gone, with every wait over.
            let _ = sender.send(Wake::Text);
        })?;
        self.texts.push(Text {
            element,
            pattern,
            process,
        });
        self.texts
            .last()
            .ok_or_else(|| io::Error::other("the text just followed is gone"))
    }
}

impl Text {
    /// Fails once the text's process has ended.
    pub(crate) fn require_running(&self) -> io::Result<()> {
        self.process.require_running("the focused text")
    }
}

impl Drop for Follower {
    fn drop(&mut self) {
        // SAFETY: a plain COM call removing the handlers this value added.
        if let Err(error) = unsafe { self.client.RemoveAllEventHandlers() } {
            tracing::warn!(%error, "removing the evidence's event handlers failed");
        }
    }
}

/// The handlers, each sending a wake at each event. A send fails only of an
/// event delivered as the follower goes.
mod handlers {
    // The `implement` macro's expansion.
    #![allow(clippy::inline_always, clippy::ref_as_ptr)]

    use std::sync::mpsc::Sender;

    use windows::Win32::UI::Accessibility::{
        IUIAutomationElement, IUIAutomationEventHandler, IUIAutomationEventHandler_Impl,
        IUIAutomationFocusChangedEventHandler, IUIAutomationFocusChangedEventHandler_Impl,
        UIA_EVENT_ID, UIA_NamePropertyId,
    };

    use super::{Wake, delivered, variant_string};

    pub(super) fn focus(sender: Sender<Wake>) -> IUIAutomationFocusChangedEventHandler {
        OnFocus { sender }.into()
    }

    pub(super) fn text(sender: Sender<Wake>) -> IUIAutomationEventHandler {
        OnText { sender }.into()
    }

    #[windows_core::implement(IUIAutomationFocusChangedEventHandler)]
    struct OnFocus {
        sender: Sender<Wake>,
    }

    impl IUIAutomationFocusChangedEventHandler_Impl for OnFocus_Impl {
        fn HandleFocusChangedEvent(
            &self,
            element: windows_core::Ref<IUIAutomationElement>,
        ) -> windows_core::Result<()> {
            let element = element.ok().inspect_err(|_| {
                tracing::warn!("a focus event came with no element, and is dropped");
            })?;
            let focus = delivered(element.clone());
            match focus.cached_or_default(UIA_NamePropertyId.0) {
                Ok(name) => tracing::info!(name = ?variant_string(&name), "a focus event"),
                Err(error) => tracing::info!(?error, "a focus event whose name did not come"),
            }
            let _ = self.sender.send(Wake::Focus(focus));
            Ok(())
        }
    }

    #[windows_core::implement(IUIAutomationEventHandler)]
    struct OnText {
        sender: Sender<Wake>,
    }

    impl IUIAutomationEventHandler_Impl for OnText_Impl {
        fn HandleAutomationEvent(
            &self,
            _sender: windows_core::Ref<IUIAutomationElement>,
            _event: UIA_EVENT_ID,
        ) -> windows_core::Result<()> {
            let _ = self.sender.send(Wake::Text);
            Ok(())
        }
    }
}
