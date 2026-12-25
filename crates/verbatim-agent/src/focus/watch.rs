//! A watch on the process whose text a wait reads: its end wakes the wait,
//! which then fails at once naming it, since no text of an ended process
//! can change again.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};

use crate::protocol::ProcessState;

/// Process `pid`, watched by a thread that says once when it ends,
/// until this is dropped.
pub(crate) struct ProcessWatch {
    pid: u32,
    process: OwnedHandle,
    /// Set on drop, to end the watching thread.
    stop: OwnedHandle,
    thread: Option<JoinHandle<()>>,
}

impl ProcessWatch {
    /// Watches process `pid`, calling `ended` when it ends.
    ///
    /// # Errors
    ///
    /// Returns an error if the process cannot be opened or the thread not
    /// started.
    pub(crate) fn new(pid: u32, ended: impl FnOnce() + Send + 'static) -> io::Result<Self> {
        // SAFETY: a query-and-wait open of a plain process id; owned below.
        let process = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                pid,
            )
        }
        .map_err(|error| io::Error::other(format!("process {pid} cannot be watched: {error}")))?;
        // SAFETY: a handle just opened, owned here alone.
        let process = unsafe { OwnedHandle::from_raw_handle(process.0) };
        // SAFETY: an unnamed manual-reset event, not set; owned below.
        let stop = unsafe { CreateEventW(None, true, false, None) }.map_err(io::Error::other)?;
        // SAFETY: as above.
        let stop = unsafe { OwnedHandle::from_raw_handle(stop.0) };
        // The thread waits on both handles, which this value keeps open
        // until it has joined the thread.
        let raw = [
            process.as_raw_handle() as usize,
            stop.as_raw_handle() as usize,
        ];
        let thread = std::thread::Builder::new()
            .name("verbatim-agent-process-watch".to_owned())
            .spawn(move || {
                let handles = raw.map(|handle| HANDLE(handle as *mut _));
                // SAFETY: both handles stay open until this thread is joined.
                let waited = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
                if waited == WAIT_OBJECT_0 {
                    ended();
                }
            })?;
        Ok(Self {
            pid,
            process,
            stop,
            thread: Some(thread),
        })
    }

    /// Fails, naming the process and its exit code, once it has ended.
    pub(crate) fn require_running(&self, what: &str) -> io::Result<()> {
        let handle = HANDLE(self.process.as_raw_handle());
        // SAFETY: an open handle, not waited on for any time.
        if unsafe { WaitForSingleObject(handle, 0) } != WAIT_OBJECT_0 {
            return Ok(());
        }
        let code = match crate::process::exit_state(handle)? {
            ProcessState::Exited { exit_code } => exit_code,
            ProcessState::Running => None,
        };
        Err(io::Error::other(format!(
            "{what}: its process {} ended, with exit code {code:?}",
            self.pid
        )))
    }
}

impl Drop for ProcessWatch {
    fn drop(&mut self) {
        // SAFETY: an open event handle.
        let _ = unsafe { SetEvent(HANDLE(self.stop.as_raw_handle())) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_process_that_ends_wakes_the_wait_and_is_named() {
        let mut child = Command::new("cmd.exe")
            .args(["/c", "exit 3"])
            .spawn()
            .expect("starts");
        let (sender, wakes) = mpsc::channel();
        let watch = ProcessWatch::new(child.id(), move || {
            let _ = sender.send(());
        })
        .expect("watches");
        child.wait().expect("ends");
        wakes
            .recv_timeout(Duration::from_secs(10))
            .expect("the end wakes the wait");
        let error = watch.require_running("the text").expect_err("ended");
        assert_eq!(
            error.to_string(),
            format!(
                "the text: its process {} ended, with exit code Some(3)",
                child.id()
            )
        );
    }

    #[test]
    fn a_running_process_passes_and_its_watch_ends_on_drop() {
        let (sender, wakes) = mpsc::channel();
        let watch = ProcessWatch::new(std::process::id(), move || {
            let _ = sender.send(());
        })
        .expect("watches");
        watch.require_running("the text").expect("running");
        drop(watch);
        assert_eq!(wakes.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }
}
