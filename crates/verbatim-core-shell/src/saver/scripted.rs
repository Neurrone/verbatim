//! A disk in memory for the settings' writer: every call is noted, any can be
//! failed, and one can be held until it is released.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use verbatim_recording::replacing::Disk;

/// How long a test waits for the writer to come to a call.
const LIMIT: Duration = Duration::from_secs(5);

/// A call by its name and the names of its files, such as
/// `rename settings.toml.tmp settings.toml`.
type Call = String;

#[derive(Debug, Default)]
struct Script {
    files: BTreeMap<PathBuf, Vec<u8>>,
    calls: Vec<Call>,
    /// Each call that fails, with the Windows error it gives.
    failing: BTreeMap<Call, i32>,
    held: Option<Call>,
}

/// The disk, shared by its clones: a test keeps one and gives the writer the
/// other.
#[derive(Clone, Debug, Default)]
pub struct ScriptedDisk(Arc<(Mutex<Script>, Condvar)>);

/// `path`'s last part.
fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

impl ScriptedDisk {
    fn script(&self) -> MutexGuard<'_, Script> {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes `call`, waits while it is held, and gives its failure, if any.
    fn called(&self, call: &str) -> io::Result<MutexGuard<'_, Script>> {
        let mut script = self.script();
        script.calls.push(call.to_owned());
        self.0.1.notify_all();
        let held = |script: &mut Script| script.held.as_deref() == Some(call);
        let waited = self.0.1.wait_while(script, held);
        let script = waited.unwrap_or_else(PoisonError::into_inner);
        if let Some(code) = script.failing.get(call) {
            return Err(io::Error::from_raw_os_error(*code));
        }
        Ok(script)
    }

    /// Puts a file of `contents` at `path`.
    pub fn put(&self, path: &Path, contents: &str) {
        let contents = contents.as_bytes().to_vec();
        self.script().files.insert(path.to_path_buf(), contents);
    }

    /// The text of the file at `path`, none when there is none.
    #[must_use]
    pub fn text(&self, path: &Path) -> Option<String> {
        let script = self.script();
        let contents = script.files.get(path)?;
        Some(String::from_utf8_lossy(contents).into_owned())
    }

    /// Every call made, in order.
    #[must_use]
    pub fn calls(&self) -> Vec<String> {
        self.script().calls.clone()
    }

    /// Fails `call` whenever it is made, from now, as access denied.
    pub fn fail(&self, call: &str) {
        self.fail_with(call, 5);
    }

    /// Fails `call` whenever it is made, from now, with the Windows error `code`.
    pub fn fail_with(&self, call: &str, code: i32) {
        self.script().failing.insert(call.to_owned(), code);
    }

    /// Fails no call, from now.
    pub fn mend(&self) {
        self.script().failing.clear();
    }

    /// Holds `call` when it is next made, until [`Self::release`].
    pub fn hold(&self, call: &str) {
        self.script().held = Some(call.to_owned());
    }

    /// Lets the held call go on.
    pub fn release(&self) {
        self.script().held = None;
        self.0.1.notify_all();
    }

    /// Waits until `call` has been made `times` times, and says whether it was
    /// within the limit.
    #[must_use]
    pub fn came(&self, call: &str, times: usize) -> bool {
        let fewer = |script: &mut Script| {
            let made = script.calls.iter().filter(|made| *made == call);
            made.count() < times
        };
        let waited = self.0.1.wait_timeout_while(self.script(), LIMIT, fewer);
        let (_script, waited) = waited.unwrap_or_else(PoisonError::into_inner);
        !waited.timed_out()
    }
}

/// None there.
fn none() -> io::Error {
    io::ErrorKind::NotFound.into()
}

impl Disk for ScriptedDisk {
    type File = PathBuf;

    fn create(&mut self, path: &Path) -> io::Result<PathBuf> {
        let mut script = self.called(&format!("create {}", name(path)))?;
        script.files.insert(path.to_path_buf(), Vec::new());
        Ok(path.to_path_buf())
    }

    fn write(&mut self, file: &mut PathBuf, contents: &[u8]) -> io::Result<()> {
        let call = format!("write {}", name(file));
        let (mut script, came_to) = match self.called(&call) {
            Ok(script) => (script, Ok(contents)),
            Err(error) => (self.script(), Err(error)),
        };
        let written = script.files.get_mut(file).ok_or_else(none)?;
        // A disk that fills takes the start of what is written.
        let half = contents.get(..contents.len() / 2).unwrap_or_default();
        written.extend_from_slice(came_to.as_ref().map_or(half, |whole| *whole));
        came_to.map(drop)
    }

    fn flush(&mut self, file: &mut PathBuf) -> io::Result<()> {
        self.called(&format!("flush {}", name(file))).map(drop)
    }

    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        let mut script = self.called(&format!("rename {} {}", name(from), name(to)))?;
        let contents = script.files.remove(from).ok_or_else(none)?;
        script.files.insert(to.to_path_buf(), contents);
        Ok(())
    }

    fn create_dir_all(&mut self, path: &Path) -> io::Result<()> {
        self.called(&format!("make {}", name(path))).map(drop)
    }
}
