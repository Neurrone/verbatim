//! UI Automation's registration calls, one call each, for a caller that
//! keeps what it registered itself: the readers' registration thread, whose
//! plan is the readers' own. An event handler
//! group is built locally, a handler at a time, each with its cache request,
//! and registered on an element in one call, as [`crate::Registration`]
//! registers its groups; the focus handler goes on the client.

use windows::Win32::UI::Accessibility::{
    IUIAutomation6, IUIAutomationElement, IUIAutomationEventHandlerGroup,
    IUIAutomationFocusChangedEventHandler, TreeScope,
};
#[cfg(feature = "test-support")]
use windows_core::AgileReference;
use windows_core::Interface;

use verbatim_windows_calls::failure::Call;

use crate::com::Called as _;
use crate::focus::{FocusCallback, FocusHandler};
use crate::{ById, IdRequest, Subscription, Uia};

/// An event handler group (`IUIAutomationEventHandlerGroup`), local until
/// it is registered on an element.
#[derive(Clone, Debug)]
pub struct HandlerGroup(IUIAutomationEventHandlerGroup);

/// A focus handler registered on a client, which its removal names.
#[derive(Clone, Debug)]
pub struct FocusHandle(IUIAutomationFocusChangedEventHandler);

#[cfg(feature = "test-support")]
impl FocusHandle {
    /// Calls the handler with `sender` on this thread, a panic in it caught,
    /// for a test that gives it a focus as UI Automation would. Local.
    ///
    /// # Errors
    ///
    /// The call's error the handler gives.
    pub fn call(&self, sender: &ById) -> Call<()> {
        // SAFETY: a live handler of this process, given a live element.
        unsafe { self.0.HandleFocusChangedEvent(sender.element()) }.called()
    }

    /// [`FocusHandle::call`] for another thread to make, as UI Automation
    /// calls the handler outside the registration.
    ///
    /// # Errors
    ///
    /// The handler or the element cannot be handed to another thread.
    pub fn call_elsewhere(
        &self,
        sender: &ById,
    ) -> Call<impl FnOnce() -> Call<()> + Send + 'static> {
        let handler = AgileReference::new(&self.0).called()?;
        let sender = AgileReference::new(sender.element()).called()?;
        Ok(move || {
            crate::init_mta().called()?;
            let handler = handler.resolve().called()?;
            let sender = sender.resolve().called()?;
            // SAFETY: a live handler of this process, given a live element.
            unsafe { handler.HandleFocusChangedEvent(&sender) }.called()
        })
    }
}

impl Uia {
    /// `CreateEventHandlerGroup`. Local.
    ///
    /// # Errors
    ///
    /// The call's error when the client is not `IUIAutomation6` or the group
    /// cannot be made.
    pub fn create_event_handler_group(&self) -> Call<HandlerGroup> {
        let client: IUIAutomation6 = self.client().cast().called()?;
        // SAFETY: a local call on a live client.
        Ok(HandlerGroup(
            unsafe { client.CreateEventHandlerGroup() }.called()?,
        ))
    }

    /// `AddEventHandlerGroup` of `group` on `element`. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error the call gives.
    pub fn add_event_handler_group(
        &self,
        element: &IUIAutomationElement,
        group: &HandlerGroup,
    ) -> Call<()> {
        let client: IUIAutomation6 = self.client().cast().called()?;
        // SAFETY: the element and the group are live.
        unsafe { client.AddEventHandlerGroup(element, &group.0) }.called()
    }

    /// `RemoveEventHandlerGroup` of `group` from `element`. Cross-process.
    ///
    /// # Errors
    ///
    /// The call's error the call gives.
    pub fn remove_event_handler_group(
        &self,
        element: &IUIAutomationElement,
        group: &HandlerGroup,
    ) -> Call<()> {
        let client: IUIAutomation6 = self.client().cast().called()?;
        // SAFETY: the element and the group are live.
        unsafe { client.RemoveEventHandlerGroup(element, &group.0) }.called()
    }

    /// `AddFocusChangedEventHandler`, the focus's elements filled by
    /// `request`, each invocation handed to `callback`; `registration`
    /// names it in the log.
    ///
    /// # Errors
    ///
    /// The call's error the call gives.
    pub fn add_focus_handler(
        &self,
        request: &IdRequest,
        callback: FocusCallback,
        registration: u64,
    ) -> Call<FocusHandle> {
        let handler: IUIAutomationFocusChangedEventHandler = FocusHandler {
            callback,
            registration,
        }
        .into();
        // SAFETY: the cache request and the handler are live; the client
        // keeps its own references to both.
        unsafe {
            self.client()
                .AddFocusChangedEventHandler(request.cache_request(), &handler)
        }
        .called()?;
        Ok(FocusHandle(handler))
    }

    /// `RemoveFocusChangedEventHandler`.
    ///
    /// # Errors
    ///
    /// The call's error the call gives.
    pub fn remove_focus_handler(&self, focus: &FocusHandle) -> Call<()> {
        // SAFETY: the handler is live.
        unsafe { self.client().RemoveFocusChangedEventHandler(&focus.0) }.called()
    }

    /// `GetRootElementBuildCache`: the desktop's root, filled by `request`,
    /// which UI Automation serves in this process.
    ///
    /// # Errors
    ///
    /// The call's error the call gives.
    pub fn root_element_by(&self, request: &IdRequest) -> Call<ById> {
        // SAFETY: a live client and cache request.
        let root = unsafe {
            self.client()
                .GetRootElementBuildCache(request.cache_request())
        }
        .called()?;
        Ok(ById::delivered(root, request.ids()))
    }

    /// `RemoveAllEventHandlers`.
    ///
    /// # Errors
    ///
    /// The call's error the call gives.
    pub fn remove_all_event_handlers(&self) -> Call<()> {
        // SAFETY: a live client.
        unsafe { self.client().RemoveAllEventHandlers() }.called()
    }
}

impl HandlerGroup {
    /// Adds to it a handler of `subscription`, over `tree_scope`, its
    /// events' senders filled by `request`; `registration` names it in the
    /// log. Local.
    ///
    /// # Errors
    ///
    /// The call's error the add gives.
    pub fn add(
        &self,
        subscription: Subscription,
        tree_scope: TreeScope,
        request: &IdRequest,
        registration: u64,
    ) -> Call<()> {
        crate::subscribe::add_to_group(
            &self.0,
            subscription,
            tree_scope,
            request.cache_request(),
            registration,
        )
    }
}
