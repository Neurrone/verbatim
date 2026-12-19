//! A recording's token of a finalizer, `recorder.jsonl.part`
//! (`books/dev/src/explanation/design/recording.md`, "The recording process"): opened with no sharing, so
//! one finalizer holds a folder at a time, written whole once the work is
//! done, and renamed to `recorder.jsonl` through the handle held since the
//! start, so the token is never let go before the account is in place.

use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::Path;

use windows::Win32::Foundation::{ERROR_SHARING_VIOLATION, HANDLE};
use windows::Win32::Storage::FileSystem::{
    DELETE, FILE_RENAME_INFO, FileRenameInfo, SetFileInformationByHandle,
};

/// `GENERIC_WRITE`.
const GENERIC_WRITE: u32 = 0x4000_0000;

/// The folder's token, held open with no sharing.
#[derive(Debug)]
pub struct Token(File);

/// Why the token was not taken.
#[derive(Debug)]
pub enum NotTaken {
    /// Another finalizer holds it.
    Held,
    /// It exists already, where it was to be created new.
    Exists,
    /// Another error.
    Failed(io::Error),
}

impl std::fmt::Display for NotTaken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Held => f.write_str("another finalizer holds the folder"),
            Self::Exists => f.write_str("the folder's token exists already"),
            Self::Failed(error) => error.fmt(f),
        }
    }
}

impl Token {
    /// Takes the token at `path`: created new when `new`, else opened or
    /// created.
    ///
    /// # Errors
    ///
    /// Another finalizer holds it, it exists where it was to be new, or the
    /// open failed.
    pub fn take(path: &Path, new: bool) -> Result<Self, NotTaken> {
        let mut options = OpenOptions::new();
        options
            .write(true)
            .share_mode(0)
            .access_mode(GENERIC_WRITE | DELETE.0);
        if new {
            options.create_new(true);
        } else {
            options.create(true);
        }
        options.open(path).map(Self).map_err(|error| {
            match error
                .raw_os_error()
                .and_then(|code| u32::try_from(code).ok())
            {
                Some(code) if code == ERROR_SHARING_VIOLATION.0 => NotTaken::Held,
                Some(_) | None if error.kind() == io::ErrorKind::AlreadyExists => NotTaken::Exists,
                Some(_) | None => NotTaken::Failed(error),
            }
        })
    }

    /// Writes `text` as the token's whole content, then renames it to
    /// `to`, which must be in its folder, through its handle.
    ///
    /// # Errors
    ///
    /// The write or the rename failed.
    pub fn finish(mut self, text: &[u8], to: &Path) -> io::Result<()> {
        self.0.set_len(0)?;
        self.0.write_all(text)?;
        self.0.sync_all()?;
        let name: Vec<u16> = to.as_os_str().encode_wide().collect();
        let header = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
        let bytes = header.saturating_add(name.len().saturating_add(1).saturating_mul(2));
        // A buffer of `u64`s, aligned for the structure's handle.
        let mut buffer = vec![0_u64; bytes.div_ceil(8)];
        let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
        let length = u32::try_from(name.len().saturating_mul(2)).map_err(io::Error::other)?;
        // SAFETY: `buffer` is zeroed, aligned and large enough for the
        // structure and the name after its start, with a null; the fields
        // are written through the pointer into it.
        unsafe { (*info).FileNameLength = length };
        // SAFETY: as above: a place inside `buffer`.
        let to = unsafe { std::ptr::addr_of_mut!((*info).FileName) }.cast::<u16>();
        // SAFETY: `to` has room for the name and its null within `buffer`.
        unsafe { std::ptr::copy_nonoverlapping(name.as_ptr(), to, name.len()) };
        let size = u32::try_from(bytes).map_err(io::Error::other)?;
        // SAFETY: the open file's handle, with `DELETE` access, and the
        // structure built above, of `size` bytes, which outlives the call.
        unsafe {
            SetFileInformationByHandle(
                HANDLE(self.0.as_raw_handle()),
                FileRenameInfo,
                info.cast(),
                size,
            )
        }
        .map_err(io::Error::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A token taken is refused to a second taker while held, and renamed
    /// whole through its handle.
    #[test]
    fn a_token_is_held_alone_and_renamed_through_its_handle() {
        let dir = std::env::temp_dir().join(format!("verbatim-token-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let part = dir.join("recorder.jsonl.part");
        let token = Token::take(&part, true).unwrap();
        assert!(matches!(Token::take(&part, false), Err(NotTaken::Held)));
        token
            .finish(b"{\"done\":true}\n", &dir.join("recorder.jsonl"))
            .unwrap();
        assert!(!part.exists());
        assert_eq!(
            std::fs::read(dir.join("recorder.jsonl")).unwrap(),
            b"{\"done\":true}\n"
        );
        assert!(matches!(
            Token::take(&dir.join("recorder.jsonl"), true),
            Err(NotTaken::Exists)
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
