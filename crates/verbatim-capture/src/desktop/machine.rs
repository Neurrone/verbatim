//! The recording machine's facts, and a file's version.

use std::collections::BTreeMap;
use std::ffi::c_void;

use verbatim_world::format::{FORMAT, Header};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, LPARAM, RECT, WIN32_ERROR};
use windows::Win32::Globalization::{
    GetLocaleInfoEx, GetUserDefaultLocaleName, LOCALE_SSHORTDATE, LOCALE_SSHORTTIME,
};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
use windows::Win32::NetworkManagement::NetManagement::{
    NetApiBufferFree, NetUserGetInfo, USER_INFO_10,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, REG_ROUTINE_FLAGS, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::System::WindowsProgramming::GetUserNameW;
use windows::Win32::UI::Accessibility::{SKF_STICKYKEYSON, STICKYKEYS};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayoutNameW;
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETSTICKYKEYS, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, Error, HSTRING, PCWSTR, PWSTR, Result, w};

use crate::clock::Clock;

/// A world's header, with what UI Automation gives left empty. `recorder` is
/// the recorder's commit.
///
/// # Errors
///
/// When Windows does not answer.
pub fn header(recorder: String, clock: &Clock) -> Result<Header> {
    let build = registry_text(w!("CurrentBuildNumber"))?;
    let mut revision = 0_u32;
    registry(w!("UBR"), RRF_RT_REG_DWORD, as_bytes(&mut revision))?;
    let core = FileVersion::of(r"C:\Windows\System32\UIAutomationCore.dll");
    let core = core.and_then(|core| core.number());
    let mut layout = [0; 9];
    // SAFETY: a buffer of the length the call takes.
    unsafe { GetKeyboardLayoutNameW(&mut layout) }?;
    let mut locale = [0; 85];
    // SAFETY: as above.
    unsafe { GetUserDefaultLocaleName(&mut locale) };
    Ok(Header {
        format: FORMAT,
        windows_build: build.parse().map_err(|_| Error::empty())?,
        display_version: registry_text(w!("DisplayVersion"))?,
        revision,
        uia_core: core.ok_or_else(|| Error::from(ERROR_FILE_NOT_FOUND))?,
        recorder,
        clock_frequency: clock.frequency.cast_unsigned(),
        // SAFETY: a local call with no arguments.
        dpi: unsafe { GetDpiForSystem() },
        monitors: monitors()?,
        keyboard_layout: string(&layout),
        sticky_keys: sticky_keys()?,
        locale: string(&locale),
        time_format: locale_text(LOCALE_SSHORTTIME)?,
        date_format: locale_text(LOCALE_SSHORTDATE)?,
        custom_properties: BTreeMap::new(),
        custom_annotations: BTreeMap::new(),
        defaults: BTreeMap::new(),
    })
}

/// This account's name, and the full name of whoever it is, where it has one.
///
/// # Errors
///
/// When Windows does not say.
pub fn people() -> Result<Vec<String>> {
    let mut name = [0; 257];
    let mut length = 257;
    // SAFETY: a buffer of the length given.
    unsafe { GetUserNameW(Some(PWSTR(name.as_mut_ptr())), &raw mut length) }?;
    let mut info = std::ptr::null_mut();
    // SAFETY: a name that outlives the call, and a local out-parameter.
    let status =
        unsafe { NetUserGetInfo(PCWSTR::null(), PCWSTR(name.as_ptr()), 10, &raw mut info) };
    WIN32_ERROR(status).ok()?;
    // SAFETY: level 10 answers this structure.
    let full = unsafe { info.cast::<USER_INFO_10>().read_unaligned() }.usri10_full_name;
    let full = if full.is_null() {
        String::new()
    } else {
        // SAFETY: a string of the structure's, which ends in a null.
        String::from_utf16_lossy(unsafe { full.as_wide() })
    };
    // SAFETY: what the call allocated, freed once.
    unsafe { NetApiBufferFree(Some(info.cast())) };
    let people = [string(&name), full];
    Ok(people.into_iter().filter(|name| !name.is_empty()).collect())
}

/// A buffer up to its first null.
fn string(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|unit| *unit == 0);
    String::from_utf16_lossy(&buffer[..end.unwrap_or(buffer.len())])
}

/// Where a value that Windows writes goes.
fn as_bytes<T>(value: &mut T) -> (*mut c_void, u32) {
    let size = u32::try_from(size_of_val(value)).unwrap_or(0);
    (std::ptr::from_mut(value).cast(), size)
}

fn registry(name: PCWSTR, kind: REG_ROUTINE_FLAGS, to: (*mut c_void, u32)) -> Result<()> {
    let key = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let (data, mut size) = to;
    // SAFETY: two names that outlive the call, and a buffer of the size given.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key,
            name,
            kind,
            None,
            Some(data),
            Some(&raw mut size),
        )
    };
    read.ok()
}

fn registry_text(name: PCWSTR) -> Result<String> {
    let mut text = [0_u16; 64];
    registry(name, RRF_RT_REG_SZ, as_bytes(&mut text))?;
    Ok(string(&text))
}

fn locale_text(kind: u32) -> Result<String> {
    let mut text = [0; 80];
    // SAFETY: a null name is the user's locale; the buffer outlives the call.
    if unsafe { GetLocaleInfoEx(PCWSTR::null(), kind, Some(&mut text)) } == 0 {
        return Err(Error::from_thread());
    }
    Ok(string(&text))
}

fn sticky_keys() -> Result<bool> {
    let mut keys = STICKYKEYS::default();
    let (to, size) = as_bytes(&mut keys);
    keys.cbSize = size;
    let flags = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
    // SAFETY: a structure with its size set, which outlives the call.
    unsafe { SystemParametersInfoW(SPI_GETSTICKYKEYS, size, Some(to), flags) }?;
    Ok(keys.dwFlags.0 & SKF_STICKYKEYSON.0 != 0)
}

fn monitors() -> Result<Vec<[i32; 4]>> {
    unsafe extern "system" fn add(_: HMONITOR, _: HDC, rect: *mut RECT, all: LPARAM) -> BOOL {
        // SAFETY: the rectangle of the monitor the callback is for.
        let rect = unsafe { *rect };
        let all = std::ptr::with_exposed_provenance_mut::<Vec<[i32; 4]>>(all.0.cast_unsigned());
        // SAFETY: the list passed below, which outlives the enumeration.
        unsafe { &mut *all }.push([rect.left, rect.top, rect.right, rect.bottom]);
        true.into()
    }
    let mut all: Vec<[i32; 4]> = Vec::new();
    let to = LPARAM((&raw mut all).expose_provenance().cast_signed());
    // SAFETY: the callback runs only during the call.
    unsafe { EnumDisplayMonitors(None, None, Some(add), to) }.ok()?;
    Ok(all)
}

/// A file's version resource.
pub(super) struct FileVersion(Vec<u8>);

impl FileVersion {
    /// None for a file that has none.
    pub(super) fn of(path: &str) -> Option<Self> {
        let path = HSTRING::from(path);
        // SAFETY: a name that outlives the call.
        let size = unsafe { GetFileVersionInfoSizeW(&path, None) };
        let mut block = vec![0; size as usize];
        // SAFETY: as above, with a buffer of the size given.
        unsafe { GetFileVersionInfoW(&path, None, size, block.as_mut_ptr().cast()) }.ok()?;
        Some(Self(block))
    }

    /// The version's four numbers, which an update always changes.
    fn number(&self) -> Option<String> {
        let fixed = self.value(r"\", true)?.get(4..8)?;
        let [minor, major, revision, build] = fixed.first_chunk()?;
        Some(format!("{major}.{minor}.{build}.{revision}"))
    }

    /// The string named, in the file's first language.
    pub(super) fn string(&self, name: &str) -> Option<String> {
        let languages = self.value(r"\VarFileInfo\Translation", true)?;
        let [language, page] = languages.first_chunk()?;
        let text = self.value(
            &format!(r"\StringFileInfo\{language:04x}{page:04x}\{name}"),
            false,
        )?;
        Some(string(text))
    }

    /// A value, whose length Windows gives in bytes for a `binary` one and in
    /// characters for a string.
    fn value(&self, name: &str, binary: bool) -> Option<&[u16]> {
        let (mut value, mut length) = (std::ptr::null_mut(), 0);
        let name = HSTRING::from(name);
        let block = self.0.as_ptr().cast();
        // SAFETY: a version resource, a name and two local out-parameters.
        unsafe { VerQueryValueW(block, &name, &raw mut value, &raw mut length) }
            .ok()
            .ok()?;
        let length = if binary { length / 2 } else { length };
        // SAFETY: that many characters of the resource, which `self` keeps.
        Some(unsafe { std::slice::from_raw_parts(value.cast(), length as usize) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_machine_has_every_fact_a_header_needs() {
        let header = header("a test".to_owned(), &Clock::start()).expect("a header");
        // Windows 11, which is all that Verbatim runs on.
        assert!(header.windows_build >= 22000, "{header:?}");
        assert!(header.uia_core.starts_with("7.2."), "{header:?}");
        assert!(!header.locale.is_empty() && !header.monitors.is_empty());
        assert_eq!(header.keyboard_layout.len(), 8);
    }
}
