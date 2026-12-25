//! The Windows a recording is made on, for its header:
//! the build, its update
//! revision and display version from the registry, and UI Automation
//! core's file version.

use std::ffi::c_void;

use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
};
use windows::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, REG_ROUTINE_FLAGS, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::core::{HSTRING, PCWSTR, w};

/// The Windows this process runs on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsFacts {
    /// The build number.
    pub build: u32,
    /// The update revision.
    pub revision: u32,
    /// The display version, such as `25H2`, as UTF-16 code units.
    pub display_version: Vec<u16>,
    /// UI Automation core's file version, `major.minor.build.revision`.
    pub uia_core: String,
}

/// The build number of the Windows this process runs on.
///
/// # Errors
///
/// A value the registry does not give, with what it was.
pub fn windows_build() -> Result<u32, String> {
    let build = registry_text(w!("CurrentBuildNumber"))?;
    String::from_utf16(&build)
        .ok()
        .filter(|text| text.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| format!("CurrentBuildNumber {build:?} is no number"))
}

/// Reads the Windows this process runs on.
///
/// # Errors
///
/// A value the registry or the file does not give, with what it was.
pub fn windows_facts() -> Result<WindowsFacts, String> {
    let build = windows_build()?;
    let mut revision = 0_u32;
    registry(w!("UBR"), RRF_RT_REG_DWORD, as_bytes(&mut revision))?;
    Ok(WindowsFacts {
        build,
        revision,
        display_version: registry_text(w!("DisplayVersion"))?,
        uia_core: uia_core()?,
    })
}

/// Where a value that Windows writes goes.
fn as_bytes<T>(value: &mut T) -> (*mut c_void, u32) {
    let size = u32::try_from(size_of_val(value)).unwrap_or(u32::MAX);
    (std::ptr::from_mut(value).cast(), size)
}

/// Reads the value `name` of the current version's key.
fn registry(name: PCWSTR, kind: REG_ROUTINE_FLAGS, to: (*mut c_void, u32)) -> Result<(), String> {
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
    // SAFETY: `name` is one of the static names above.
    let shown = unsafe { name.display() };
    read.ok()
        .map_err(|error| format!("the registry's {shown}: {error}"))
}

/// A text value of the current version's key, up to its null.
fn registry_text(name: PCWSTR) -> Result<Vec<u16>, String> {
    let mut text = [0_u16; 64];
    registry(name, RRF_RT_REG_SZ, as_bytes(&mut text))?;
    let end = text
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(text.len());
    Ok(text.get(..end).unwrap_or_default().to_vec())
}

/// UI Automation core's file version, from its fixed version information.
fn uia_core() -> Result<String, String> {
    let mut folder = [0_u16; 260];
    // SAFETY: a buffer the call writes at most its length of.
    let length = unsafe { GetSystemDirectoryW(Some(&mut folder)) };
    let folder = usize::try_from(length)
        .ok()
        .filter(|&length| length > 0 && length < folder.len())
        .and_then(|length| folder.get(..length))
        .ok_or_else(|| "the system folder could not be read".to_owned())?;
    let path = HSTRING::from(format!(
        r"{}\UIAutomationCore.dll",
        String::from_utf16_lossy(folder)
    ));
    let failed = |what: &str| format!("{} {what}", path.to_string_lossy());
    // SAFETY: a name that outlives the call.
    let size = unsafe { GetFileVersionInfoSizeW(&path, None) };
    if size == 0 {
        return Err(failed("has no version information"));
    }
    let mut block = vec![0_u8; usize::try_from(size).map_err(|error| error.to_string())?];
    // SAFETY: as above, with a buffer of the size given.
    unsafe { GetFileVersionInfoW(&path, None, size, block.as_mut_ptr().cast()) }
        .map_err(|error| failed(&format!("version could not be read: {error}")))?;
    let (mut value, mut length) = (std::ptr::null_mut(), 0_u32);
    // SAFETY: the version resource just read, the root's name, and two
    // local out-parameters.
    let found = unsafe {
        VerQueryValueW(
            block.as_ptr().cast(),
            w!(r"\"),
            &raw mut value,
            &raw mut length,
        )
    };
    if !found.as_bool()
        || value.is_null()
        || usize::try_from(length).is_ok_and(|length| length < size_of::<VS_FIXEDFILEINFO>())
    {
        return Err(failed("has no fixed version"));
    }
    // SAFETY: a `VS_FIXEDFILEINFO` inside `block`, which outlives the read;
    // read unaligned, since the resource sets no alignment.
    let fixed = unsafe { value.cast::<VS_FIXEDFILEINFO>().read_unaligned() };
    let high = fixed.dwFileVersionMS;
    let low = fixed.dwFileVersionLS;
    Ok(format!(
        "{}.{}.{}.{}",
        high >> 16,
        high & 0xFFFF,
        low >> 16,
        low & 0xFFFF
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This machine, Windows 11, gives every fact.
    #[test]
    fn this_machine_gives_every_fact() {
        let facts = windows_facts().unwrap();
        assert!(facts.build >= 22000, "{facts:?}");
        assert!(!facts.display_version.is_empty(), "{facts:?}");
        assert!(facts.uia_core.starts_with("7.2."), "{facts:?}");
    }
}
