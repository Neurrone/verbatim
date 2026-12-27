//! The COM object Windows tells of its audio endpoints. It has a module of its own
//! so that the allow covers the glue `#[implement]` makes (`#[inline(always)]` and
//! casts of references to raw pointers) and no hand-written code elsewhere.

#![allow(clippy::inline_always, clippy::ref_as_ptr)]

use std::sync::Arc;

use super::notices::Notices;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    DEVICE_STATE, DEVICE_STATE_ACTIVE, EDataFlow, ERole, IMMNotificationClient,
    IMMNotificationClient_Impl, eConsole, eRender,
};
use windows::core::PCWSTR;
use windows_core::implement;

/// Counts the default render device's changes and the chosen one's returns and
/// losses, of all that Windows tells of its endpoints.
#[implement(IMMNotificationClient)]
pub(super) struct DeviceWatcher {
    pub(super) notices: Arc<Notices>,
}

impl IMMNotificationClient_Impl for DeviceWatcher_Impl {
    fn OnDeviceStateChanged(
        &self,
        device: &PCWSTR,
        state: DEVICE_STATE,
    ) -> windows::core::Result<()> {
        if !device.is_null() {
            // SAFETY: Windows gives the device's ID, which ends in a zero and
            // lasts as long as this call.
            let id = unsafe { device.to_string() }?;
            if state == DEVICE_STATE_ACTIVE {
                self.notices.available(&id);
            } else {
                self.notices.unavailable(&id);
            }
        }
        Ok(())
    }

    fn OnDeviceAdded(&self, _device: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _device: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _device: &PCWSTR,
    ) -> windows::core::Result<()> {
        if flow == eRender && role == eConsole {
            self.notices.default_changed();
        }
        Ok(())
    }

    fn OnPropertyValueChanged(
        &self,
        _device: &PCWSTR,
        _key: &PROPERTYKEY,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}
