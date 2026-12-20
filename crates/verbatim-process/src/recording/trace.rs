//! A traced run's sections and dumps folder (`docs/design/trace.md`,
//! "1. Rings" and "4. Dumps"): the parent makes each child's section
//! ([`section`]), of [`RING_BYTES`] or a debug build's
//! [`TEST_RING_BYTES`]; the child takes the one it inherited once
//! ([`take`]), and its recorder writes its ring there
//! ([`super::start::start`]). The guardian hands Core the one dumps folder
//! with [`DUMPS`].

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::sync::OnceLock;

use verbatim_log::{self as log, Category};
use verbatim_win32::section::Section;

use crate::arguments::quote;

/// A process's section: its ring, its start region and its panic slots
/// (Decisions: 64 MiB, kept for now and refined in real use).
pub const RING_BYTES: usize = 64 << 20;

/// A debug build's parent reads a section's size in bytes here, so that a
/// test can make a ring wrap.
pub const TEST_RING_BYTES: &str = "VERBATIM_TEST_RING_BYTES";

/// Core's flag of the folder its dumps are written to, which its guardian
/// derives.
pub const DUMPS: &str = "--dumps";

/// The `--dumps` argument naming `folder`, quoted, with a leading space.
#[must_use]
pub fn dumps_argument(folder: &Path) -> OsString {
    let mut line = OsString::from(" ");
    line.push(DUMPS);
    line.push(" ");
    line.push(quote(folder.as_os_str()));
    line
}

/// The size of a section a parent makes: [`RING_BYTES`], or in a debug
/// build [`TEST_RING_BYTES`]'s value when it is set.
///
/// # Errors
///
/// The test setting is not a number of bytes.
pub fn ring_bytes() -> Result<usize, String> {
    if !cfg!(debug_assertions) {
        return Ok(RING_BYTES);
    }
    match std::env::var_os(TEST_RING_BYTES) {
        None => Ok(RING_BYTES),
        Some(value) => value
            .to_str()
            .and_then(|text| text.parse().ok())
            .ok_or_else(|| {
                format!(
                    "{TEST_RING_BYTES} {} is no number of bytes",
                    value.display()
                )
            }),
    }
}

/// A new section for a child's trace, or none, with a warning, when it
/// cannot be made: the child is then launched neither recorded nor traced
/// ("Failures").
#[must_use]
pub fn section() -> Option<Section> {
    let made =
        ring_bytes().and_then(|bytes| Section::new(bytes).map_err(|error| error.to_string()));
    match made {
        Ok(section) => Some(section),
        Err(why) => {
            log::warning!(
                Category::Recording,
                why,
                "a child's trace section could not be made; it runs untraced"
            );
            None
        }
    }
}

/// Whether this process has taken its section.
static TAKEN: OnceLock<()> = OnceLock::new();

/// Takes the section `value` names, which this process inherited for its
/// trace: once in a process, so that no second owner of its handle is
/// made.
///
/// # Errors
///
/// A second take, or a value that names no open handle.
pub fn take(value: usize) -> io::Result<Section> {
    if TAKEN.set(()).is_err() {
        return Err(io::Error::other("this process's section was taken already"));
    }
    // SAFETY: the value `--trace` names, which the parent made inheritable
    // for this process alone; `TAKEN` makes this its one take, and
    // `take_inherited` checks that it names an open handle.
    let handle = unsafe { crate::guardian::job::take_inherited(value) }?;
    Ok(Section::of(handle))
}
