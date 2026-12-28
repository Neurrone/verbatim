//! The version of a process's program ([`QueryHandle::version`]) and of a file.
//! A file's is read from the disk, which can wait for a file system filter, such
//! as an antivirus's, and never for an application.
//!
//! What a program's version is follows NVDA (`_setProductInfo`,
//! `_getImmersivePackageInfo` and `_getExecutableFileInfo` of
//! `nvda/source/appModuleHandler.py`, and `getFileVersionInfo` of
//! `nvda/source/fileUtils.py`).

use std::ffi::c_void;

use verbatim_model::ProgramVersion;
use windows::Win32::Foundation::{
    APPMODEL_ERROR_NO_PACKAGE, ERROR_INSUFFICIENT_BUFFER, ERROR_RESOURCE_DATA_NOT_FOUND,
    ERROR_RESOURCE_LANG_NOT_FOUND, ERROR_RESOURCE_NAME_NOT_FOUND, ERROR_RESOURCE_TYPE_NOT_FOUND,
    ERROR_SUCCESS,
};
use windows::Win32::Storage::FileSystem::{
    FILE_VER_GET_NEUTRAL, GetFileVersionInfoExW, GetFileVersionInfoSizeExW, VS_FIXEDFILEINFO,
    VerQueryValueW,
};
use windows::Win32::Storage::Packaging::Appx::GetPackageFullName;
use windows::core::{Error, HSTRING, PCWSTR, PWSTR, Result, w};

use crate::process::QueryHandle;

impl QueryHandle {
    /// The version of the process's program: its package's for a process with a
    /// package identity, and for any other the `ProductVersion` text of its
    /// file. None for a program that gives neither, or one that starts with no
    /// number.
    ///
    /// # Errors
    ///
    /// The failure of the call that could not say, as its `HRESULT`, such as
    /// for a process that has ended.
    pub fn version(&self) -> std::result::Result<Option<ProgramVersion>, i32> {
        let text = match self.package() {
            Ok(Some(package)) => Ok(package_version(&package).map(str::to_owned)),
            Ok(None) => self.image().and_then(|path| {
                product_version(&HSTRING::from(path)).map_err(|error| error.code().0)
            }),
            Err(error) => Err(error.code().0),
        };
        Ok(text?.as_deref().and_then(ProgramVersion::at_start_of))
    }

    /// The full name of the process's package, none for a process without a
    /// package identity. Any other failure is an error, where NVDA reads the
    /// file instead, which can say another version.
    fn package(&self) -> Result<Option<String>> {
        let mut name = Vec::new();
        loop {
            let mut length = u32::try_from(name.len()).unwrap_or(u32::MAX);
            let buffer = (!name.is_empty()).then_some(PWSTR(name.as_mut_ptr()));
            // SAFETY: an open handle with query access, and a buffer of the
            // length given, or none and 0.
            let read = unsafe { GetPackageFullName(self.handle(), &raw mut length, buffer) };
            let length = usize::try_from(length).unwrap_or(usize::MAX);
            match read {
                ERROR_SUCCESS => {
                    // The length counts the null.
                    name.truncate(length.saturating_sub(1));
                    return Ok(Some(String::from_utf16_lossy(&name)));
                }
                APPMODEL_ERROR_NO_PACKAGE => return Ok(None),
                // The name never changes, so the second read's buffer fits.
                ERROR_INSUFFICIENT_BUFFER if length > name.len() => name.resize(length, 0),
                error => return Err(error.to_hresult().into()),
            }
        }
    }
}

/// The version in a package's full name, whose parts are the name, version,
/// architecture, resource and publisher, none of which can hold the mark
/// between them.
fn package_version(full_name: &str) -> Option<&str> {
    full_name.split('_').nth(1)
}

/// The `ProductVersion` text of the file `path`, none for a file without one.
fn product_version(path: &HSTRING) -> Result<Option<String>> {
    Ok(Resource::of(path)?.and_then(|resource| resource.text("ProductVersion")))
}

/// A file's version resource.
pub(crate) struct Resource(Vec<u8>);

impl Resource {
    /// Reads the version resource of the file `path`, none for a file without
    /// one.
    ///
    /// It is the file's own (`FILE_VER_GET_NEUTRAL`). Microsoft's page says that
    /// this flag takes the texts from the file of translations; Windows takes
    /// them from the file itself, which this module's test of `cmd.exe` pins.
    /// `GetFileVersionInfoW`, which NVDA calls, does take them from the file of
    /// translations beside a program of Windows' own, which can keep another
    /// version; NVDA mends that for File Explorer alone (`_setProductInfo` of
    /// `nvda/source/appModules/explorer.py`).
    pub(crate) fn of(path: &HSTRING) -> Result<Option<Self>> {
        let mut unused = 0_u32;
        // SAFETY: a name that outlives the call and a local out-parameter.
        let size =
            unsafe { GetFileVersionInfoSizeExW(FILE_VER_GET_NEUTRAL, path, &raw mut unused) };
        if size == 0 {
            let error = Error::from_thread();
            let none = [
                ERROR_RESOURCE_DATA_NOT_FOUND,
                ERROR_RESOURCE_TYPE_NOT_FOUND,
                ERROR_RESOURCE_NAME_NOT_FOUND,
                ERROR_RESOURCE_LANG_NOT_FOUND,
            ];
            let is_none = none.iter().any(|none| error.code() == none.to_hresult());
            return if is_none { Ok(None) } else { Err(error) };
        }
        let mut block = vec![0_u8; usize::try_from(size).unwrap_or(usize::MAX)];
        let to = block.as_mut_ptr().cast();
        // SAFETY: as above, with a buffer of the size given.
        unsafe { GetFileVersionInfoExW(FILE_VER_GET_NEUTRAL, path, None, size, to) }?;
        Ok(Some(Self(block)))
    }

    /// The numbers of its fixed part.
    pub(crate) fn fixed(&self) -> Option<VS_FIXEDFILEINFO> {
        let (value, length) = self.value(w!(r"\"))?;
        let whole =
            usize::try_from(length).is_ok_and(|length| length >= size_of::<VS_FIXEDFILEINFO>());
        // SAFETY: a `VS_FIXEDFILEINFO` inside the block, by the length just
        // checked; read unaligned, since the resource sets no alignment.
        whole.then(|| unsafe { value.cast::<VS_FIXEDFILEINFO>().read_unaligned() })
    }

    /// The text `name` in the first language the resource lists, as NVDA takes
    /// it.
    fn text(&self, name: &str) -> Option<String> {
        let (value, length) = self.value(w!(r"\VarFileInfo\Translation"))?;
        if length < 4 {
            return None;
        }
        // SAFETY: at least four bytes inside the block, by the length just
        // checked; read unaligned, as above.
        let [language, codepage] = unsafe { value.cast::<[u16; 2]>().read_unaligned() };
        let path = format!(r"\StringFileInfo\{language:04x}{codepage:04x}\{name}");
        // A text's length is in UTF-16 units.
        let (value, length) = self.value(PCWSTR(HSTRING::from(path).as_ptr()))?;
        let units = (0..usize::try_from(length).ok()?).map(|at| {
            // SAFETY: a unit of the text inside the block, by its length; read
            // unaligned, as above.
            unsafe { value.cast::<u16>().wrapping_add(at).read_unaligned() }
        });
        let text: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
        Some(String::from_utf16_lossy(&text))
    }

    /// The value at `path` in the resource, inside its block, and its length.
    fn value(&self, path: PCWSTR) -> Option<(*const c_void, u32)> {
        let (mut value, mut length) = (std::ptr::null_mut(), 0_u32);
        let block = self.0.as_ptr().cast();
        // SAFETY: the version resource read whole, a name that outlives the
        // call, and two local out-parameters.
        let found = unsafe { VerQueryValueW(block, path, &raw mut value, &raw mut length) };
        (found.as_bool() && !value.is_null()).then_some((value.cast_const(), length))
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW};

    use super::*;

    /// The version resource by the call NVDA makes, whose texts can be the
    /// translations' and whose fixed part is always the file's own.
    fn as_nvda_reads(path: &HSTRING) -> Resource {
        // SAFETY: a name that outlives the call.
        let size = unsafe { GetFileVersionInfoSizeW(path, None) };
        let mut block = vec![0_u8; usize::try_from(size).unwrap()];
        let to = block.as_mut_ptr().cast();
        // SAFETY: as above, with a buffer of the size given.
        unsafe { GetFileVersionInfoW(path, None, size, to) }.expect("its version resource");
        Resource(block)
    }

    /// A program of Windows' own has the version of its own file, which is that
    /// of its fixed part, not the one its file of translations keeps.
    #[test]
    fn a_program_without_a_package_has_its_file_s_product_version() {
        let mut child = std::process::Command::new("cmd.exe")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("a child");
        let process = QueryHandle::open(child.id()).expect("the child opens");
        let read = (process.version(), process.image());
        drop(child.stdin.take());
        child.wait().expect("the child ends");
        let path = HSTRING::from(read.1.expect("its path"));
        let fixed = as_nvda_reads(&path).fixed().unwrap();
        let (high, low) = (fixed.dwProductVersionMS, fixed.dwProductVersionLS);
        let parts =
            [high >> 16, high & 0xFFFF, low >> 16, low & 0xFFFF].map(|part| part.to_string());
        let expected = ProgramVersion::at_start_of(&parts.join("."));
        assert!(expected.is_some());
        assert_eq!(read.0, Ok(expected));
        // Held open, a process that has ended cannot be asked for its program.
        assert!(process.version().is_err(), "{:?}", process.version());
    }

    /// This test's own program has no version resource.
    #[test]
    fn a_program_that_gives_no_version_has_none() {
        let process = QueryHandle::open(std::process::id()).expect("this process opens");
        assert_eq!(process.version(), Ok(None));
    }

    #[test]
    fn a_package_s_version_is_the_second_part_of_its_name() {
        let name = "Microsoft.WindowsTerminal_1.25.3551.0_x64__8wekyb3d8bbwe";
        assert_eq!(package_version(name), Some("1.25.3551.0"));
    }

    #[test]
    fn a_file_that_cannot_be_read_is_an_error_not_a_file_without_a_version() {
        let folder = verbatim_test_temp::TempFolder::new("version-absent");
        let absent = HSTRING::from(folder.path().join("absent.exe").as_path());
        assert!(product_version(&absent).is_err());
    }
}
