//! Whether a process this one starts inherits a handle, and the take of one
//! this process inherited: alone ([`take_inherited`]), or as a link's argument
//! lists it with others ([`listed`], [`take_listed`]).

use std::io;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};

use windows::Win32::Foundation::{
    GetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation,
};

use crate::values::{raw, win32_error};

/// Marks `handles` inheritable, or not.
///
/// # Errors
///
/// The error of the first handle whose flag could not be changed.
///
/// # Safety
///
/// Each handle is open and this process's own. One made inheritable is given to
/// the process about to be created, or stands for one it was given, and is made
/// non-inheritable again at once after, since every process created meanwhile
/// that inherits handles takes it too.
pub unsafe fn set_inheritable(handles: &[HANDLE], inheritable: bool) -> io::Result<()> {
    let flags = if inheritable {
        HANDLE_FLAG_INHERIT
    } else {
        HANDLE_FLAGS(0)
    };
    for &handle in handles {
        // SAFETY: an open handle of this process's, by the caller's promise;
        // the call changes only its inherit flag.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, flags) }
            .map_err(io::Error::other)?;
    }
    Ok(())
}

/// Takes a handle this process inherited, as its value, making it no
/// longer inheritable.
///
/// # Safety
///
/// `value` must be a handle this process inherited and that nothing else
/// owns, taken once.
///
/// # Errors
///
/// The value names no open handle.
pub unsafe fn take_inherited(value: usize) -> io::Result<OwnedHandle> {
    let handle = HANDLE(std::ptr::with_exposed_provenance_mut(value));
    let mut flags = 0_u32;
    // SAFETY: only reads the handle table, failing for a value that names
    // no open handle.
    unsafe { GetHandleInformation(handle, &raw mut flags) }.map_err(win32_error)?;
    // SAFETY: an open handle, which the caller promises nothing else owns.
    let owned = unsafe { OwnedHandle::from_raw_handle(handle.0) };
    // SAFETY: the handle just taken, made non-inheritable.
    unsafe { set_inheritable(&[handle], false) }?;
    Ok(owned)
}

/// Why a link's argument could not be taken: a list of the values of handles
/// this process inherited, in decimal, separated by commas.
#[derive(Debug)]
pub enum LinkMiss {
    /// The process was started without this argument.
    Missing(&'static str),
    /// This argument's value is not its count of distinct decimal handle
    /// values.
    Malformed(&'static str, String),
    /// A value names no open handle of this process that it inherited and
    /// has not taken.
    NotOpen(usize),
    /// The link's page could not be mapped.
    Unmapped(io::Error),
}

impl std::fmt::Display for LinkMiss {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(flag) => write!(formatter, "no {flag} argument"),
            Self::Malformed(flag, value) => {
                write!(formatter, "a malformed {flag} argument {value:?}")
            }
            Self::NotOpen(value) => write!(
                formatter,
                "the handle {value} is not open, or is taken already"
            ),
            Self::Unmapped(error) => {
                write!(formatter, "the link's page could not be mapped: {error}")
            }
        }
    }
}

/// The value of a link's argument naming `handles`, which [`take_listed`]
/// reads.
#[must_use]
pub fn listed(handles: &[&OwnedHandle]) -> String {
    handles
        .iter()
        .map(|handle| handle.as_raw_handle().expose_provenance().to_string())
        .collect::<Vec<_>>()
        .join(",")
}

/// Takes the `N` handles `argument`, the value of `flag`, names, and makes
/// them non-inheritable. An inherited handle arrives inheritable, so one that
/// is not was taken already, by this argument's take or another's.
///
/// # Errors
///
/// Why the argument could not be taken.
///
/// # Safety
///
/// Each value must be a handle this process inherited for the link and that
/// nothing else owns.
pub unsafe fn take_listed<const N: usize>(
    flag: &'static str,
    argument: Option<&str>,
) -> Result<[OwnedHandle; N], LinkMiss> {
    let argument = argument.ok_or(LinkMiss::Missing(flag))?;
    let malformed = || LinkMiss::Malformed(flag, argument.to_owned());
    let values: Vec<usize> = argument
        .split(',')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .map_err(|_unparsed| malformed())?;
    let values: [usize; N] = values.try_into().map_err(|_count| malformed())?;
    let distinct: std::collections::BTreeSet<usize> = values.into_iter().collect();
    if distinct.len() != N {
        return Err(malformed());
    }
    for value in values {
        let mut flags = 0u32;
        let handle = HANDLE(std::ptr::with_exposed_provenance_mut(value));
        // SAFETY: only reads the handle table, failing for a value that
        // names no open handle.
        let open = unsafe { GetHandleInformation(handle, &raw mut flags) };
        if open.is_err() || flags & HANDLE_FLAG_INHERIT.0 == 0 {
            return Err(LinkMiss::NotOpen(value));
        }
    }
    // SAFETY: each value names an open handle, not taken yet and distinct
    // from the others (checked above), and the caller guarantees each is the
    // link's alone.
    let handles = values.map(|value| unsafe {
        OwnedHandle::from_raw_handle(std::ptr::with_exposed_provenance_mut(value))
    });
    let taken: Vec<HANDLE> = handles.iter().map(raw).collect();
    // SAFETY: the handles just taken, made non-inheritable.
    unsafe { set_inheritable(&taken, false) }.map_err(LinkMiss::Unmapped)?;
    Ok(handles)
}

#[cfg(test)]
mod tests {
    use std::os::windows::io::{AsRawHandle as _, IntoRawHandle as _};

    use super::{HANDLE, LinkMiss, listed, set_inheritable, take_listed};
    use crate::signal::Signal;

    /// A link's argument that does not name as many distinct open handles as the
    /// link has is refused before a handle is owned, and says which it is.
    #[test]
    fn a_malformed_link_or_one_not_open_is_refused() {
        // SAFETY: each argument is refused before any handle is owned.
        let take = |argument| unsafe { take_listed::<4>("--a-link", argument) };
        assert!(matches!(take(None), Err(LinkMiss::Missing(_))));
        for value in ["", "1,2,3", "1,2,3,4,5", "8,12,16,x", "8,8,12,16"] {
            let taken = take(Some(value));
            assert!(
                matches!(taken, Err(LinkMiss::Malformed(..))),
                "{value:?}: {taken:?}"
            );
        }
        let taken = take(Some("999992,999996,1000000,1000004"));
        assert!(
            matches!(taken, Err(LinkMiss::NotOpen(999_992))),
            "{taken:?}"
        );
    }

    /// A handle a take has owned is no longer inheritable, so a second
    /// argument that names it is refused rather than owning it twice.
    #[test]
    fn a_handle_not_inheritable_is_not_taken() {
        let inherited = Signal::new()
            .expect("an event")
            .handle()
            .try_clone()
            .expect("a handle");
        let value = listed(&[&inherited]);
        // SAFETY: an open handle of this test's, which creates no process.
        unsafe { set_inheritable(&[HANDLE(inherited.as_raw_handle())], true) }
            .expect("made inheritable, as inherited");
        let _ = inherited.into_raw_handle();
        // SAFETY: the handle given up above, owned by nothing else.
        let take = || unsafe { take_listed::<1>("--a-link", Some(&value)) };
        let _owned = take().expect("taken");
        let again = take();
        assert!(matches!(again, Err(LinkMiss::NotOpen(_))), "{again:?}");
    }
}
