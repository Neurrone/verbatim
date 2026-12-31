//! The `#[implement]`-generated COM objects live in their own module so the
//! module-level allow covers the macro's generated glue without loosening the
//! lint elsewhere.

#![allow(
    clippy::inline_always,
    clippy::ref_as_ptr,
    clippy::transmute_ptr_to_ptr
)]

use std::mem::ManuallyDrop;

use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomationActiveTextPositionChangedEventHandler_Impl, IUIAutomationElement,
    IUIAutomationEventHandler_Impl, IUIAutomationNotificationEventHandler_Impl,
    IUIAutomationStructureChangedEventHandler_Impl, IUIAutomationTextRange, NotificationKind,
    NotificationProcessing, StructureChangeType, UIA_EVENT_ID, UIA_PROPERTY_ID,
};
use windows_core::{IUnknown, IUnknown_Vtbl, Ref, implement, interface};

use super::{
    ActiveTextPositionCallback, EventCallback, NotificationCallback, PropertyCallback,
    PropertyValueCallback, StructureCallback,
};

/// The active text position handler.
#[implement(windows::Win32::UI::Accessibility::IUIAutomationActiveTextPositionChangedEventHandler)]
pub struct ActiveTextPositionHandler {
    pub callback: ActiveTextPositionCallback,
    /// The registration it was made for, which its `callback` line names.
    pub registration: u64,
}

impl IUIAutomationActiveTextPositionChangedEventHandler_Impl for ActiveTextPositionHandler_Impl {
    fn HandleActiveTextPositionChangedEvent(
        &self,
        sender: windows_core::Ref<IUIAutomationElement>,
        range: windows_core::Ref<IUIAutomationTextRange>,
    ) -> windows_core::Result<()> {
        if let Some(element) = sender.as_ref() {
            crate::com::log_arrival(
                &crate::com::Arrival {
                    event: "active text position",
                    registration: self.registration,
                    id: 0,
                },
                element,
            );
            crate::com::guarded("active text position", || {
                (self.callback)(element, range.as_ref());
            });
        } else {
            crate::com::log_no_sender(&crate::com::Arrival {
                event: "active text position",
                registration: self.registration,
                id: 0,
            });
        }
        Ok(())
    }
}

/// `IUIAutomationPropertyChangedEventHandler`, declared here with the new value
/// lent, as COM lends every parameter that is only passed in: the caller frees
/// it once the handler returns. The `windows` crate declares it owned, so its
/// glue frees it as well.
///
/// A registration takes this one alone ([`super::handler::Handler`]), so a
/// handler of the crate's own does not compile there.
#[interface("40cd37d4-c756-4b0c-8c6f-bddfeeb13b50")]
pub unsafe trait IPropertyChangedHandler: IUnknown {
    fn handle_property_changed_event(
        &self,
        sender: Ref<'_, IUIAutomationElement>,
        propertyid: UIA_PROPERTY_ID,
        newvalue: ManuallyDrop<VARIANT>,
    ) -> windows_core::Result<()>;
}

/// The property-change handler.
#[implement(IPropertyChangedHandler)]
pub struct PropertyHandler {
    pub callback: PropertyCallback,
    /// The registration it was made for, which its `callback` line names.
    pub registration: u64,
}

impl IPropertyChangedHandler_Impl for PropertyHandler_Impl {
    unsafe fn handle_property_changed_event(
        &self,
        sender: Ref<'_, IUIAutomationElement>,
        propertyid: UIA_PROPERTY_ID,
        _newvalue: ManuallyDrop<VARIANT>,
    ) -> windows_core::Result<()> {
        if let Some(element) = sender.as_ref() {
            crate::com::log_arrival(
                &crate::com::Arrival {
                    event: "property",
                    registration: self.registration,
                    id: propertyid.0,
                },
                element,
            );
            crate::com::guarded("property", || (self.callback)(element, propertyid.0));
        } else {
            crate::com::log_no_sender(&crate::com::Arrival {
                event: "property",
                registration: self.registration,
                id: propertyid.0,
            });
        }
        Ok(())
    }
}

/// The property-change handler that passes on the new value.
#[implement(IPropertyChangedHandler)]
pub struct PropertyValueHandler {
    pub callback: PropertyValueCallback,
    /// The registration it was made for, which its `callback` line names.
    pub registration: u64,
}

impl IPropertyChangedHandler_Impl for PropertyValueHandler_Impl {
    unsafe fn handle_property_changed_event(
        &self,
        sender: Ref<'_, IUIAutomationElement>,
        propertyid: UIA_PROPERTY_ID,
        newvalue: ManuallyDrop<VARIANT>,
    ) -> windows_core::Result<()> {
        if let Some(element) = sender.as_ref() {
            crate::com::log_arrival(
                &crate::com::Arrival {
                    event: "property",
                    registration: self.registration,
                    id: propertyid.0,
                },
                element,
            );
            crate::com::guarded("property", || {
                (self.callback)(element, propertyid.0, &newvalue);
            });
        } else {
            crate::com::log_no_sender(&crate::com::Arrival {
                event: "property",
                registration: self.registration,
                id: propertyid.0,
            });
        }
        Ok(())
    }
}

/// The structure-change handler.
#[implement(windows::Win32::UI::Accessibility::IUIAutomationStructureChangedEventHandler)]
pub struct StructureHandler {
    pub callback: StructureCallback,
    /// The registration it was made for, which its `callback` line names.
    pub registration: u64,
}

impl IUIAutomationStructureChangedEventHandler_Impl for StructureHandler_Impl {
    fn HandleStructureChangedEvent(
        &self,
        sender: windows_core::Ref<IUIAutomationElement>,
        changetype: StructureChangeType,
        _runtimeid: *const SAFEARRAY,
    ) -> windows_core::Result<()> {
        if let Some(element) = sender.as_ref() {
            crate::com::log_arrival(
                &crate::com::Arrival {
                    event: "structure",
                    registration: self.registration,
                    id: changetype.0,
                },
                element,
            );
            crate::com::guarded("structure", || (self.callback)(element, changetype));
        } else {
            crate::com::log_no_sender(&crate::com::Arrival {
                event: "structure",
                registration: self.registration,
                id: changetype.0,
            });
        }
        Ok(())
    }
}

/// The automation-event handler.
#[implement(windows::Win32::UI::Accessibility::IUIAutomationEventHandler)]
pub struct EventHandler {
    pub callback: EventCallback,
    /// The registration it was made for, which its `callback` line names.
    pub registration: u64,
}

impl IUIAutomationEventHandler_Impl for EventHandler_Impl {
    fn HandleAutomationEvent(
        &self,
        sender: windows_core::Ref<IUIAutomationElement>,
        eventid: UIA_EVENT_ID,
    ) -> windows_core::Result<()> {
        if let Some(element) = sender.as_ref() {
            crate::com::log_arrival(
                &crate::com::Arrival {
                    event: "event",
                    registration: self.registration,
                    id: eventid.0,
                },
                element,
            );
            crate::com::guarded("event", || (self.callback)(element, eventid.0));
        } else {
            crate::com::log_no_sender(&crate::com::Arrival {
                event: "event",
                registration: self.registration,
                id: eventid.0,
            });
        }
        Ok(())
    }
}

/// The notification handler.
#[implement(windows::Win32::UI::Accessibility::IUIAutomationNotificationEventHandler)]
pub struct NotificationHandler {
    pub callback: NotificationCallback,
    /// The registration it was made for, which its `callback` line names.
    pub registration: u64,
}

impl IUIAutomationNotificationEventHandler_Impl for NotificationHandler_Impl {
    fn HandleNotificationEvent(
        &self,
        sender: windows_core::Ref<IUIAutomationElement>,
        notificationkind: NotificationKind,
        notificationprocessing: NotificationProcessing,
        displaystring: &windows_core::BSTR,
        activityid: &windows_core::BSTR,
    ) -> windows_core::Result<()> {
        if let Some(element) = sender.as_ref() {
            crate::com::log_arrival(
                &crate::com::Arrival {
                    event: "notification",
                    registration: self.registration,
                    id: notificationkind.0,
                },
                element,
            );
            crate::com::guarded("notification", || {
                let display = (!displaystring.is_empty()).then(|| displaystring.to_string());
                let activity = (!activityid.is_empty()).then(|| activityid.to_string());
                (self.callback)(
                    element,
                    notificationkind,
                    notificationprocessing,
                    display,
                    activity,
                );
            });
        } else {
            crate::com::log_no_sender(&crate::com::Arrival {
                event: "notification",
                registration: self.registration,
                id: notificationkind.0,
            });
        }
        Ok(())
    }
}
