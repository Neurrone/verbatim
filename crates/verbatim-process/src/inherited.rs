//! What a child inherits, as its command line names it: the ends of a reader's
//! pipes, taken here, and its crash link's value.

use std::io;
use std::os::windows::io::{FromRawHandle as _, OwnedHandle};

use verbatim_win32::inheriting::set_inheritable;
use verbatim_win32::values::raw;
use windows::Win32::Foundation::{GetHandleInformation, HANDLE};
use windows::Win32::Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType};

use crate::arguments;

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
    // SAFETY: the two handles just taken, made non-inheritable.
    unsafe { set_inheritable(&[raw(&reader), raw(&writer)], false) }?;
    Ok((reader, writer))
}

pub(super) fn to_io(error: windows::core::Error) -> io::Error {
    io::Error::other(error)
}
