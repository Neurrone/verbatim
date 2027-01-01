//! The output devices Windows has, for the user to choose from.

use std::marker::PhantomData;

use verbatim_audio::{AudioError, ListedOutput, ListedOutputs};
use verbatim_log::{self as log, Category};
use verbatim_recording::recorder::Recorder;
use verbatim_windows_calls::api::passed::DeviceApi as _;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{ERROR_NOT_FOUND, PROPERTYKEY, RPC_E_CHANGED_MODE};
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, STGM_READ,
};
use windows::core::{BSTR, GUID};

use crate::device_error;

/// `System.Devices.AudioDevice.RawProcessingSupported`, a boolean of a device's property
/// store, by the value that Windows' `propkey.h` gives it.
const RAW_PROCESSING_SUPPORTED: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x8943_b373_388c_4395_b557_bc6d_baff_afdb),
    pid: 2,
};

/// That this thread is in COM's apartments until this is dropped.
struct Joined {
    _this_thread: PhantomData<*const ()>,
}

impl Joined {
    /// Joins COM; none where the thread is in an apartment of the other kind, which
    /// serves as well, and is not this one's to leave.
    fn join() -> Result<Option<Self>, AudioError> {
        // SAFETY: no reserved parameter; a success is balanced by the drop.
        let joined = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if joined == RPC_E_CHANGED_MODE {
            return Ok(None);
        }
        joined
            .ok()
            .map_err(|error| device_error("join COM", &error))?;
        Ok(Some(Self {
            _this_thread: PhantomData,
        }))
    }
}

impl Drop for Joined {
    fn drop(&mut self) {
        // SAFETY: balances `join`'s success on this thread, which this is bound to.
        unsafe { CoUninitialize() };
    }
}

/// The output devices that can be played on now, in Windows' order, as NVDA lists
/// them (`nvda/source/utils/mmdevice.py`, `getOutputDevices`). It waits for Windows on
/// the calling thread, and leaves nothing of COM behind on it. With them goes whether
/// each, and the default one, can play without effects. `recorder` writes it.
///
/// # Errors
///
/// Windows' reason, where it gives no list or no ID of one in it: with one left out,
/// the device in use could look unplugged.
pub fn list_outputs(recorder: &'static Recorder) -> Result<ListedOutputs, AudioError> {
    let listed = crate::calls(recorder).list();
    listed.map(|outputs| outputs.0).map_err(|refused| refused.0)
}

/// [`list_outputs`], as the live call it is.
pub(crate) fn outputs() -> Result<ListedOutputs, AudioError> {
    // Left once every object below is released.
    let _joined = Joined::join()?;
    // SAFETY: standard activation of the system device enumerator.
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(|error| device_error("create device enumerator", &error))?;
    // SAFETY: a plain COM call on an object this thread owns.
    let devices = unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }
        .map_err(|error| device_error("list the output devices", &error))?;
    // SAFETY: as above.
    let count = unsafe { devices.GetCount() }
        .map_err(|error| device_error("count the output devices", &error))?;
    let listed = (0..count).map(|index| {
        // SAFETY: as above.
        let device = unsafe { devices.Item(index) }
            .map_err(|error| device_error("get an output device", &error))?;
        let id = id(&device).map_err(|error| device_error("get a device's ID", &error))?;
        let name = name(&device).unwrap_or_else(|error| {
            log::warning!(Category::Audio, %id, %error, "an output device's name could not be read");
            String::new()
        });
        let name = Some(name).filter(|name| !name.is_empty());
        let skips_effects = skips_effects(&device);
        Ok(ListedOutput {
            id,
            name,
            skips_effects,
        })
    });
    let devices = listed.collect::<Result<Vec<_>, AudioError>>()?;
    // SAFETY: as above.
    let default = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) };
    let default_skips_effects = match default {
        Ok(device) => skips_effects(&device),
        Err(error) => {
            // There is none where no device is.
            if !devices.is_empty() {
                log::info!(
                    Category::Audio,
                    %error, "whether the default output device can play without effects could not be read; it is taken as one that cannot"
                );
            }
            false
        }
    };
    Ok(ListedOutputs {
        devices,
        default_skips_effects,
    })
}

/// Whether a stream on `device` can play without the effects that Windows or the driver
/// adds: false too where that cannot be read, which is logged.
pub(crate) fn skips_effects(device: &IMMDevice) -> bool {
    let read = || {
        // SAFETY: a plain COM call on an object this thread owns.
        let properties = unsafe { device.OpenPropertyStore(STGM_READ) }?;
        let key = RAW_PROCESSING_SUPPORTED;
        // SAFETY: as above; the key outlives the call.
        let value = unsafe { properties.GetValue(&raw const key) }?;
        // Windows gives an empty value, and no error, where the store has none.
        if value.is_empty() {
            return Err(ERROR_NOT_FOUND.into());
        }
        bool::try_from(&value)
    };
    read().unwrap_or_else(|error| {
        log::info!(
            Category::Audio,
            %error, "whether an output device can play without effects could not be read; it is taken as one that cannot"
        );
        false
    })
}

fn id(device: &IMMDevice) -> windows::core::Result<String> {
    // SAFETY: a plain COM call on an object this thread owns.
    let text = unsafe { device.GetId() }?;
    // SAFETY: Windows' own text, which ends in a null.
    let id = unsafe { text.to_string() };
    // SAFETY: `GetId` gives it to the caller to free, and nothing uses it after.
    unsafe { CoTaskMemFree(Some(text.as_ptr().cast_const().cast())) };
    Ok(id?)
}

fn name(device: &IMMDevice) -> windows::core::Result<String> {
    // SAFETY: a plain COM call on an object this thread owns.
    let properties = unsafe { device.OpenPropertyStore(STGM_READ) }?;
    let key = PKEY_Device_FriendlyName;
    // SAFETY: as above; the key outlives the call.
    let name = unsafe { properties.GetValue(&raw const key) }?;
    Ok(BSTR::try_from(&name)?.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows gives a list and no error, an empty one on a machine without any device,
    /// as GitHub's, and the listing is a line of the recording.
    #[test]
    fn the_outputs_are_listed_by_a_recorded_call() {
        let memory = verbatim_recording::memory::Memory::of_core().expect("a recorder");
        list_outputs(memory.recorder).expect("a list");
        let written = memory.written().expect("its lines");
        let typed = written.iter().filter(|(kind, _)| *kind == "typed");
        let typed: Vec<_> = typed.map(|(_, line)| line.as_str()).collect();
        assert_eq!(typed, [r#"["outside device list"]"#]);
    }

    /// Each device listed is one the audio thread finds by its ID, and no two are the
    /// same.
    #[test]
    fn each_output_listed_is_found_by_its_id() {
        let recorder = verbatim_recording::recorder::unrecorded();
        let listed = list_outputs(recorder).expect("a list");
        let listed = listed.devices;
        if listed.is_empty() {
            verbatim_test_temp::not_run::not_run("it needs a sound device");
            return;
        }
        // SAFETY: this thread has left COM, and is a test's own.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .expect("COM");
        // SAFETY: standard activation.
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.expect("made");
        for (at, output) in listed.iter().enumerate() {
            let before = &listed[..at];
            assert!(before.iter().all(|one| one.id != output.id), "{listed:?}");
            assert!(crate::there(&enumerator, &output.id).is_ok(), "{output:?}");
        }
    }
}
