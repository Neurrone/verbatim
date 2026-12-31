//! The handles a child inherits, taken from its command line: the ends of a
//! reader's pipes, and the handles of a link.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows::Win32::Foundation::{
    GetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation,
};
use windows::Win32::Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType};

use crate::arguments;

/// Marks `handles` inheritable, or not.
pub(super) fn set_inheritable(handles: &[HANDLE], inheritable: bool) -> io::Result<()> {
    let flags = if inheritable {
        HANDLE_FLAG_INHERIT
    } else {
        HANDLE_FLAGS(0)
    };
    for &handle in handles {
        // SAFETY: each handle is a valid handle this process owns; the call
        // changes only its inherit flag.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, flags) }.map_err(to_io)?;
    }
    Ok(())
}

/// The values of the two pipe ends a reader inherited, as the parse of its
/// launch line names them (`arguments::rewrite`): neither `Clone` nor
/// `Copy`, and made only by that parse, so a value is taken by
/// [`take_inherited_pipes`] once, and the type, not a flag, keeps each
/// handle to one owner.
#[derive(Debug, PartialEq, Eq)]
pub struct InheritedPipes {
    /// The values, as the line named them.
    named: arguments::Pipes,
}

impl InheritedPipes {
    /// The pipes the parse of a reader's line found.
    pub(crate) const fn named(named: arguments::Pipes) -> Self {
        Self { named }
    }
}

/// The value of the crash link a reader inherited, as the parse of its launch
/// line names it, unchecked, since a reader whose link is malformed runs
/// without it: as [`InheritedPipes`], made by that parse alone and taken once
/// ([`crate::crash::take_inherited`]).
#[derive(Debug, PartialEq, Eq)]
pub struct InheritedLink {
    /// The value, as the line gave it.
    named: String,
}

impl InheritedLink {
    /// The link the parse of a reader's line found.
    pub(crate) const fn named(named: String) -> Self {
        Self { named }
    }

    /// The value, taken.
    pub(crate) fn into_value(self) -> String {
        self.named
    }
}

/// Takes the two pipe ends a reader inherited, as [`inherited_pipe_handles`]
/// checks and wraps them: the values must differ, and each must name an open
/// handle of a pipe, so a malformed line is an error rather than a handle
/// that would close another when dropped.
///
/// It is safe because `pipes` is consumed: its values come only from the
/// parse of the reader's own launch line, which names handles its launcher
/// made for it alone, and no copy of it exists to take them again.
///
/// # Errors
///
/// As [`inherited_pipe_handles`].
#[expect(
    clippy::needless_pass_by_value,
    reason = "taken by value, so the one value naming the handles is consumed"
)]
pub fn take_inherited_pipes(pipes: InheritedPipes) -> io::Result<(OwnedHandle, OwnedHandle)> {
    let InheritedPipes {
        named: arguments::Pipes { pipe_in, pipe_out },
    } = pipes;
    // SAFETY: the values the reader's launch line names, which its launcher
    // made for this process alone; `pipes` held them and is consumed here,
    // so this is their one take, and `inherited_pipe_handles` checks each
    // names an open pipe.
    unsafe { inherited_pipe_handles(pipe_in, pipe_out) }
}

/// Turns the raw values of a child's two inherited pipe handles, as its
/// command line passed them, into the handles it reads commands from and
/// writes messages to, whether they were opened synchronous or overlapped
/// ([`launch_host`](crate::launch::launch_host)).
///
/// The values come from the command line, so what can be checked is: they
/// must differ, and each must name an open pipe handle in this process. A
/// value that fails the check is an error rather than a handle that would
/// close some other handle when dropped.
///
/// Both handles are made non-inheritable, so no process the child creates
/// can hold its pipes open after it exits.
///
/// # Errors
///
/// Returns an error when the values are equal or either is not an open
/// pipe handle, or when either cannot be made non-inheritable.
///
/// # Safety
///
/// Each value must be an inherited pipe handle this process owns and
/// nothing else uses; each is owned by exactly one returned handle. The
/// checks above catch a malformed command line, not a pipe handle some
/// other part of the process owns.
pub unsafe fn inherited_pipe_handles(
    pipe_in: usize,
    pipe_out: usize,
) -> io::Result<(OwnedHandle, OwnedHandle)> {
    if pipe_in == pipe_out {
        return Err(io::Error::other(
            "the two pipe handle values on the command line are the same",
        ));
    }
    for value in [pipe_in, pipe_out] {
        let handle = HANDLE(std::ptr::with_exposed_provenance_mut(value));
        let mut flags = 0u32;
        // SAFETY: GetHandleInformation only reads the handle table, and
        // fails for a value that names no open handle.
        let open = unsafe { GetHandleInformation(handle, &raw mut flags) };
        // SAFETY: GetFileType only queries an open handle, checked above.
        let is_pipe = open.is_ok() && unsafe { GetFileType(handle) } == FILE_TYPE_PIPE;
        if !is_pipe {
            return Err(io::Error::other(format!(
                "the handle value {value} on the command line is not an open pipe"
            )));
        }
    }
    // SAFETY: both values name open pipe handles (checked above), distinct
    // from each other, and the caller guarantees they are owned and
    // unshared.
    let reader =
        unsafe { OwnedHandle::from_raw_handle(std::ptr::with_exposed_provenance_mut(pipe_in)) };
    // SAFETY: as above.
    let writer =
        unsafe { OwnedHandle::from_raw_handle(std::ptr::with_exposed_provenance_mut(pipe_out)) };
    // Inherited handles arrive inheritable. Left so, a process this child
    // created with handle inheritance, or one a library inside it created,
    // would hold the pipes open after the child exited, and Core would
    // never see their end.
    set_inheritable(
        &[
            HANDLE(reader.as_raw_handle()),
            HANDLE(writer.as_raw_handle()),
        ],
        false,
    )?;
    Ok((reader, writer))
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
pub(crate) fn listed(handles: &[&OwnedHandle]) -> String {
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
pub(crate) unsafe fn take_listed<const N: usize>(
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
    let raw: Vec<HANDLE> = handles.iter().map(crate::raw).collect();
    set_inheritable(&raw, false).map_err(LinkMiss::Unmapped)?;
    Ok(handles)
}

pub(super) fn to_io(error: windows::core::Error) -> io::Error {
    io::Error::other(error)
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
        set_inheritable(&[HANDLE(inherited.as_raw_handle())], true)
            .expect("made inheritable, as inherited");
        let _ = inherited.into_raw_handle();
        // SAFETY: the handle given up above, owned by nothing else.
        let take = || unsafe { take_listed::<1>("--a-link", Some(&value)) };
        let _owned = take().expect("taken");
        let again = take();
        assert!(matches!(again, Err(LinkMiss::NotOpen(_))), "{again:?}");
    }
}
