//! The desktop-wide UIA focus-change handler.
//!
//! The handler is registered by a [`crate::Registration`] holding a
//! [`crate::Subscription::Focus`], on the same client as that
//! registration's event handler group, as NVDA registers its focus handler
//! on the client that holds its global group. Under decision D13 the one
//! process that holds it is the focus listener, which watches every
//! application at once and forwards each focus fact to the target's own
//! outpost.

use std::sync::Arc;

use windows::Win32::UI::Accessibility::IUIAutomationElement;

pub(crate) use handler::FocusHandler;

/// Invoked on the UIA callback thread for each desktop-wide focus change.
/// Receives the cached element; the listener reads its cached process id,
/// window handle, and snapshot parts and forwards a focus fact. Must be
/// `Send + Sync` because UIA delivers on library-managed apartment threads.
pub type FocusCallback<E = IUIAutomationElement> = Arc<dyn Fn(&E) + Send + Sync>;

/// The `#[implement]`-generated COM object lives in its own module so the
/// module-level allow covers the macro's generated glue (which uses
/// `#[inline(always)]` and reference-to-raw-pointer casts the pedantic group
/// flags) without loosening the lint for hand-written code.
mod handler {
    #![allow(clippy::inline_always, clippy::ref_as_ptr)]

    use windows::Win32::UI::Accessibility::{
        IUIAutomationElement, IUIAutomationFocusChangedEventHandler_Impl,
    };
    use windows_core::implement;

    use super::FocusCallback;

    /// The COM object implementing the desktop-wide focus handler.
    #[implement(windows::Win32::UI::Accessibility::IUIAutomationFocusChangedEventHandler)]
    pub struct FocusHandler {
        pub callback: FocusCallback,
        /// The registration it was made for, which its `callback` line names.
        pub registration: u64,
    }

    impl IUIAutomationFocusChangedEventHandler_Impl for FocusHandler_Impl {
        fn HandleFocusChangedEvent(
            &self,
            sender: windows_core::Ref<IUIAutomationElement>,
        ) -> windows_core::Result<()> {
            if let Some(element) = sender.as_ref() {
                crate::com::log_arrival(
                    &crate::com::Arrival {
                        event: "focus",
                        registration: self.registration,
                        id: 0,
                    },
                    element,
                );
                crate::com::guarded("focus", || (self.callback)(element));
            } else {
                crate::com::log_no_sender(&crate::com::Arrival {
                    event: "focus",
                    registration: self.registration,
                    id: 0,
                });
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use windows::Win32::UI::Accessibility::IUIAutomationFocusChangedEventHandler;

    use super::FocusHandler;

    /// A callback's panic is caught in the handler, through `catching`:
    /// its event is dropped, the handler answers UI Automation, and the
    /// next event reaches the callback.
    #[test]
    fn a_callbacks_panic_drops_its_event_and_the_next_is_heard() {
        let uia = crate::Uia::new().expect("a client");
        let root = uia.root_element().expect("the desktop's root");
        let calls = Arc::new(AtomicU32::new(0));
        let counted = Arc::clone(&calls);
        let handler: IUIAutomationFocusChangedEventHandler = FocusHandler {
            callback: Arc::new(move |_| {
                let before = counted.fetch_add(1, Ordering::SeqCst);
                assert_ne!(before, 0, "a callback's panic, on purpose");
            }),
            registration: 0,
        }
        .into();
        for _ in 0..2 {
            // SAFETY: a live handler of this process, given a live element.
            let answered = unsafe { handler.HandleFocusChangedEvent(&root) };
            assert!(answered.is_ok(), "{answered:?}");
        }
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }
}
