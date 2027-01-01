//! The sections that hold the processes' rings, and the dumps folder
//! (`books/dev/src/explanation/design/dumps.md`, "The ring" and "Dumps"): the
//! parent makes each child's section ([`section`]), of [`RING_BYTES`] or a debug
//! build's [`TEST_RING_BYTES`], and writes its [`SectionValue`] on the child's
//! line; the child's parse of that line gives it the one [`InheritedSection`],
//! which it takes once ([`InheritedSection::take`]), and its recorder writes its
//! ring there ([`super::start::start`]). The guardian hands Core the one dumps
//! folder with [`DUMPS`]. A parent keeps each traced section it made as a
//! [`Traced`], which a dump ([`super::dump`]) copies, and whose rest it saves in
//! a recorded run.

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::sync::Arc;

use verbatim_log::{self as log, Category};
use verbatim_recording::copying::{LOGS, Rest, save_ended, save_rest};
use verbatim_recording::ids::LogId;
use verbatim_recording::recorder::Recorder;
use verbatim_recording::ring::RingReader;
use verbatim_win32::section::{Section, View};

use super::copier::Copier;
use verbatim_win32::command_line::quote;

/// A process's section: its ring, its start region and its panic slots
/// (Decisions: 64 MiB, kept for now and refined in real use).
pub const RING_BYTES: usize = 64 << 20;

/// A debug build's parent reads a section's size in bytes here, so that a
/// test can make a ring wrap: one size for every process, or Core's and then,
/// after a comma, each reader's, which writes a third of what Core does.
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

/// The process a section is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RingOf {
    /// Core.
    Core,
    /// A reader.
    Reader,
}

/// The size of the section a parent makes for `of`: [`RING_BYTES`], or in a
/// debug build what [`TEST_RING_BYTES`] says when it is set.
///
/// # Errors
///
/// The test setting is not one or two numbers of bytes.
pub fn ring_bytes(of: RingOf) -> Result<usize, String> {
    if !cfg!(debug_assertions) {
        return Ok(RING_BYTES);
    }
    match std::env::var_os(TEST_RING_BYTES) {
        None => Ok(RING_BYTES),
        Some(value) => value
            .to_str()
            .and_then(|text| test_bytes(text, of))
            .ok_or_else(|| {
                format!(
                    "{TEST_RING_BYTES} {} is no number of bytes, nor Core's and the readers'",
                    value.display()
                )
            }),
    }
}

/// The size `text`, a value of [`TEST_RING_BYTES`], gives `of`.
fn test_bytes(text: &str, of: RingOf) -> Option<usize> {
    let (core, reader) = text.split_once(',').unwrap_or((text, text));
    let (core, reader) = (core.parse().ok()?, reader.parse().ok()?);
    Some(match of {
        RingOf::Core => core,
        RingOf::Reader => reader,
    })
}

/// A new section for the trace of `of`, a child, or none, with a warning, when it
/// cannot be made: the child is then launched neither recorded nor traced
/// (the module's page, "The ring").
#[must_use]
pub fn section(of: RingOf) -> Option<Section> {
    let made =
        ring_bytes(of).and_then(|bytes| Section::new(bytes).map_err(|error| error.to_string()));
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

/// The parent's side of a section a child inherits: the raw value of its
/// handle, which the parent writes on the child's line after `--trace`
/// while it keeps the section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SectionValue(usize);

impl SectionValue {
    /// The value of `section`'s handle, which the child inherits.
    #[must_use]
    pub fn of(section: &Section) -> Self {
        use std::os::windows::io::AsRawHandle as _;
        Self(section.handle().as_raw_handle().expose_provenance())
    }

    /// A value no section's, for a test of the line.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub const fn raw(value: usize) -> Self {
        Self(value)
    }

    /// The value, as the line writes it.
    #[must_use]
    pub fn text(self) -> String {
        self.0.to_string()
    }
}

/// The child's side: the section its own line's `--trace` names, which it
/// inherited. Neither `Clone` nor `Copy`, and made only by the parse of
/// that line, so it is taken once, by [`Self::take`], and the type, not a
/// flag, keeps the handle to one owner, as `verbatim_process`'s `InheritedPipes` does.
#[derive(Debug, PartialEq, Eq)]
pub struct InheritedSection(usize);

impl InheritedSection {
    /// The section `value` names, as the parse of this process's own line
    /// read it.
    pub(crate) const fn named(value: usize) -> Self {
        Self(value)
    }

    /// The section `value` names, for a test of a reader's line.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub const fn of_value(value: usize) -> Self {
        Self::named(value)
    }

    /// The handle's raw value, which a log or a test reads.
    #[must_use]
    pub const fn value(&self) -> usize {
        self.0
    }

    /// Takes the section, which this process inherited for its trace.
    ///
    /// # Errors
    ///
    /// The value names no open handle.
    pub fn take(self) -> io::Result<Section> {
        // SAFETY: the value this process's own line names after `--trace`,
        // which the parent made inheritable for this process alone; `self`
        // held it and is consumed here, so this is its one take, and
        // `take_inherited` checks that it names an open handle.
        let handle = unsafe { verbatim_win32::inheriting::take_inherited(self.0) }?;
        Ok(Section::of(handle))
    }
}

/// A traced process's section as a dump copies it: the log its ring
/// holds, by its holder's own records, and the section, shared with each
/// dump thread that copies it, so that it outlives the process. One
/// pointer, so that a child's record stays small.
#[derive(Clone, Debug)]
pub struct Traced(Arc<(LogId, Section)>);

impl Traced {
    /// `section`, holding `log`'s ring.
    #[must_use]
    pub fn new(log: LogId, section: Section) -> Self {
        Self(Arc::new((log, section)))
    }

    /// The log its ring holds.
    #[must_use]
    pub fn log(&self) -> LogId {
        self.0.0
    }

    /// The section.
    #[must_use]
    pub fn section(&self) -> &Section {
        &self.0.1
    }

    /// Saves what the recording in `folder` lacks of the ring
    /// ([`save_rest`]), its process having ended.
    ///
    /// # Errors
    ///
    /// The section cannot be mapped or holds no ring, or as [`save_rest`].
    pub fn save_rest(&self, folder: &Path) -> io::Result<()> {
        save_rest(&self.ring()?, &folder.join(LOGS), self.log(), Rest::Ended)
    }

    /// The same of a Core, for its guardian, though its copier had not begun its file
    /// ([`save_ended`]).
    ///
    /// # Errors
    ///
    /// The section cannot be mapped or holds no ring, or as [`save_ended`].
    pub fn save_core(&self, folder: &Path) -> io::Result<()> {
        save_ended(&self.ring()?, &folder.join(LOGS), self.log())
    }

    /// [`Self::save_rest`], its recording stopped, which ends its log there.
    ///
    /// # Errors
    ///
    /// As [`Self::save_rest`].
    pub fn save_stopped(&self, folder: &Path) -> io::Result<()> {
        save_rest(&self.ring()?, &folder.join(LOGS), self.log(), Rest::Stopped)
    }

    /// Starts copying this process's own ring into the recording in `folder`, in
    /// mid-run ([`Copier::start_in_mid_run`]), `post` posting the item. Where it
    /// cannot, a warning says so, and the recording's account names the log.
    #[must_use]
    pub fn start_in_mid_run(
        &self,
        recorder: &Recorder,
        folder: &Path,
        post: impl FnOnce(),
    ) -> Option<Copier<View>> {
        let start =
            |ring| Copier::start_in_mid_run(recorder, post, ring, &folder.join(LOGS), self.log());
        self.ring()
            .and_then(start)
            .map_err(|error| {
                log::warning!(
                    Category::Recording,
                    %error, "this process's copier cannot start; it is not recorded"
                );
            })
            .ok()
    }

    fn ring(&self) -> io::Result<RingReader<View>> {
        RingReader::of(self.section().map()?).map_err(io::Error::other)
    }
}

#[cfg(test)]
mod tests {
    use super::{RingOf, test_bytes};

    /// One size is every process's; of two, the second is the readers'; and
    /// neither half is passed over where it is no number.
    #[test]
    fn a_tests_setting_sizes_the_readers_rings_apart_from_cores() {
        let sizes = |text| [RingOf::Core, RingOf::Reader].map(|of| test_bytes(text, of));
        assert_eq!(sizes("4096"), [Some(4096), Some(4096)]);
        assert_eq!(sizes("8192,4096"), [Some(8192), Some(4096)]);
        assert_eq!(sizes("8192,"), [None, None]);
        assert_eq!(sizes(",4096"), [None, None]);
    }
}
