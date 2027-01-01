//! The disk that the settings' saver writes to, each call on it recorded.

use std::fs;
use std::io::{self, Write as _};
use std::marker::PhantomData;
use std::path::Path;

use verbatim_recording::recorder::Recorder;
use verbatim_recording::replacing::Disk;
use verbatim_windows_calls::api::passed::SettingsApi;
use verbatim_windows_calls::api::{Live, Misses, Recorded, Told};

/// The machine's own disk, each call on it written by `recorder`.
#[must_use]
pub fn settings_disk(recorder: &'static Recorder) -> impl Disk {
    RecordedDisk(recorder)
}

/// The machine's own disk, as [`settings_disk`] gives it.
struct RecordedDisk(&'static Recorder);

impl RecordedDisk {
    /// The recorded calls, on what is borrowed for `'a`.
    const fn calls<'a>(&self) -> Recorded<Raw<'a>> {
        Recorded::new(Raw(PhantomData), self.0)
    }
}

impl Disk for RecordedDisk {
    type File = Open;

    fn create(&mut self, path: &Path) -> io::Result<Open> {
        self.calls().create(Place(path))
    }

    fn write(&mut self, file: &mut Open, contents: &[u8]) -> io::Result<()> {
        self.calls().write(Contents(file, contents))
    }

    fn flush(&mut self, file: &mut Open) -> io::Result<()> {
        self.calls().flush(Flushed(file))
    }

    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        self.calls().rename(Place(from), Place(to))
    }

    fn create_dir_all(&mut self, path: &Path) -> io::Result<()> {
        self.calls().make_folder(Place(path))
    }
}

/// The live calls, on what is borrowed for `'a`.
struct Raw<'a>(PhantomData<&'a ()>);

impl Misses for Raw<'_> {
    type Miss = std::convert::Infallible;
}

impl Live for Raw<'_> {}

/// A path, as a call takes it.
struct Place<'a>(&'a Path);

impl Told for Place<'_> {
    fn told(&self) -> serde_json::Value {
        self.0.to_string_lossy().into_owned().told()
    }
}

/// A file being written.
struct Open(fs::File);

/// A thread writes one at a time, which its creation's line names.
impl Told for Open {
    fn told(&self) -> serde_json::Value {
        ().told()
    }
}

/// What is written, and to what.
struct Contents<'a>(&'a mut Open, &'a [u8]);

/// How many bytes, since the settings are in the line of what the write came to.
impl Told for Contents<'_> {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({ "bytes": self.1.len() })
    }
}

/// A file to flush.
struct Flushed<'a>(&'a mut Open);

impl Told for Flushed<'_> {
    fn told(&self) -> serde_json::Value {
        self.0.told()
    }
}

impl<'a> SettingsApi for Raw<'a> {
    type Place = Place<'a>;
    type File = Open;
    type Contents = Contents<'a>;
    type Flushed = Flushed<'a>;

    fn create(&mut self, Place(path): Place<'a>) -> io::Result<Open> {
        fs::File::create(path).map(Open)
    }

    fn write(&mut self, Contents(Open(file), bytes): Contents<'a>) -> io::Result<()> {
        file.write_all(bytes)
    }

    fn flush(&mut self, Flushed(Open(file)): Flushed<'a>) -> io::Result<()> {
        file.sync_all()
    }

    fn rename(&mut self, Place(from): Place<'a>, Place(to): Place<'a>) -> io::Result<()> {
        // On Windows it replaces a file already there.
        fs::rename(from, to)
    }

    fn make_folder(&mut self, Place(path): Place<'a>) -> io::Result<()> {
        fs::create_dir_all(path)
    }
}
