//! Events, and a wait on several at once: what a thread that waits for a
//! pipe and for a signal from another thread together waits on, as the
//! synth thread waits for its host's next frame and for its utterance's
//! cancel, and a synthesizer host for its write to Core and for Core's
//! next command.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{
    CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, ResetEvent, SetEvent,
    WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::HSTRING;

use crate::overlapped::{wait_milliseconds, win32_error};

/// A manual-reset event: set, it stays set until reset, or until an
/// overlapped operation it is given to starts.
#[derive(Debug)]
pub struct Event {
    handle: OwnedHandle,
}

impl Event {
    /// A new event, not set.
    ///
    /// # Errors
    ///
    /// Returns the error if the event cannot be created.
    pub fn new() -> io::Result<Self> {
        // SAFETY: a manual-reset event, unnamed, with default security; the
        // handle returned is owned below.
        let event = unsafe { CreateEventW(None, true, false, None) }.map_err(win32_error)?;
        Ok(Self {
            // SAFETY: a valid handle just returned, owned by nothing else.
            handle: unsafe { OwnedHandle::from_raw_handle(event.0) },
        })
    }

    /// A new event named `name`, not set, which another process can set
    /// by its name ([`set_named`]), as the end-to-end harness makes its
    /// readiness event; an event of that name already made is opened.
    ///
    /// # Errors
    ///
    /// Returns the error if the event cannot be created.
    pub fn named(name: &str) -> io::Result<Self> {
        // SAFETY: a manual-reset event of the caller's name, with default
        // security; the handle returned is owned below.
        let event = unsafe { CreateEventW(None, true, false, &HSTRING::from(name)) }
            .map_err(win32_error)?;
        Ok(Self {
            // SAFETY: a valid handle just returned, owned by nothing else.
            handle: unsafe { OwnedHandle::from_raw_handle(event.0) },
        })
    }

    /// Sets the event, waking every thread waiting on it. Never blocks.
    pub fn set(&self) {
        // SAFETY: the event this value owns, open for its life. Setting an
        // open event cannot fail.
        let _ = unsafe { SetEvent(self.raw()) };
    }

    /// Resets the event.
    pub fn reset(&self) {
        // SAFETY: as for `set`.
        let _ = unsafe { ResetEvent(self.raw()) };
    }

    /// Whether the event is set, with a zero wait.
    #[must_use]
    pub fn is_set(&self) -> bool {
        // SAFETY: as for `set`; a zero timeout only reads the state.
        unsafe { WaitForSingleObject(self.raw(), 0) == WAIT_OBJECT_0 }
    }

    pub(crate) fn raw(&self) -> HANDLE {
        HANDLE(self.handle.as_raw_handle())
    }
}

impl AsRawHandle for Event {
    fn as_raw_handle(&self) -> std::os::windows::io::RawHandle {
        self.handle.as_raw_handle()
    }
}

/// Sets the named event `name`, which another process made: opened for
/// setting alone, set, and closed, as the end-to-end harness's readiness
/// event is set once Verbatim is ready.
///
/// # Errors
///
/// Returns the error if no such event can be opened, or it cannot be set.
pub fn set_named(name: &str) -> io::Result<()> {
    // SAFETY: opens an existing named event for setting; the handle
    // returned is owned below.
    let event = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(name)) }
        .map_err(win32_error)?;
    // SAFETY: a valid handle just returned, owned by nothing else.
    let event = unsafe { OwnedHandle::from_raw_handle(event.0) };
    // SAFETY: the event just opened, with the right to set it.
    unsafe { SetEvent(HANDLE(event.as_raw_handle())) }.map_err(win32_error)
}

/// Waits until any of `events` is set, at most `timeout` (`None` waits for
/// as long as it takes), and returns the index of the first one set, the
/// lowest when several are; `None` when the time ran out, which is never
/// before `timeout` has passed. A thread blocked
/// here uses no processor time and wakes for nothing else.
///
/// # Errors
///
/// Returns the wait's error, or an error, waiting for nothing, when
/// `events` is empty or holds more than the system's limit of 64.
pub fn wait_any(events: &[&Event], timeout: Option<Duration>) -> io::Result<Option<usize>> {
    if !(1..=64).contains(&events.len()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a wait takes one to 64 events",
        ));
    }
    let handles: Vec<HANDLE> = events.iter().map(|event| event.raw()).collect();
    let began = Instant::now();
    let mut left = timeout;
    let waited = loop {
        let milliseconds = left.map_or(INFINITE, wait_milliseconds);
        // SAFETY: every handle is an event the caller's references keep open
        // across the call.
        let waited = unsafe { WaitForMultipleObjects(&handles, false, milliseconds) };
        if waited != WAIT_TIMEOUT {
            break waited;
        }
        // The system may end a wait up to a clock tick before its time, so
        // what is left is waited too.
        left = timeout.map(|timeout| timeout.saturating_sub(began.elapsed()));
        if left.is_none_or(|left| left.is_zero()) {
            return Ok(None);
        }
    };
    if waited == WAIT_FAILED {
        return Err(io::Error::last_os_error());
    }
    let index = waited
        .0
        .checked_sub(WAIT_OBJECT_0.0)
        .map(crate::usize_from)
        .filter(|index| *index < handles.len());
    if let Some(index) = index {
        Ok(Some(index))
    } else {
        Err(io::Error::other(format!(
            "a wait on events ended with {:#x}",
            waited.0
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wait whose time runs out has had all of it, though one system wait
    /// in a hundred or so ends early: thousands of them, on many threads so
    /// that they take a second.
    #[test]
    fn a_wait_that_runs_out_had_all_its_time() {
        let event = Event::new().unwrap();
        std::thread::scope(|scope| {
            for thread in 0..64_u64 {
                let event = &event;
                scope.spawn(move || {
                    for more in 0..40 {
                        let timeout = Duration::from_millis(1 + (thread + more) % 40);
                        let began = Instant::now();
                        assert_eq!(wait_any(&[event], Some(timeout)).unwrap(), None);
                        let took = began.elapsed();
                        assert!(took >= timeout, "{took:?} of {timeout:?}");
                    }
                });
            }
        });
    }

    #[test]
    fn a_wait_returns_the_lowest_event_set_and_none_when_the_time_runs_out() {
        let (first, second) = (Event::new().unwrap(), Event::new().unwrap());
        assert_eq!(
            wait_any(&[&first, &second], Some(Duration::ZERO)).unwrap(),
            None
        );
        second.set();
        assert_eq!(wait_any(&[&first, &second], None).unwrap(), Some(1));
        first.set();
        assert_eq!(wait_any(&[&first, &second], None).unwrap(), Some(0));
        first.reset();
        assert!(!first.is_set());
        assert!(second.is_set());
    }

    /// A timeout is waited in whole milliseconds rounded up, so a wait for
    /// a deadline less than a millisecond away waits rather than returning
    /// at once, and a caller looping to a deadline never spins.
    #[test]
    fn a_timeout_is_rounded_up_to_whole_milliseconds() {
        use crate::overlapped::wait_milliseconds;
        assert_eq!(wait_milliseconds(Duration::ZERO), 0);
        assert_eq!(wait_milliseconds(Duration::from_micros(1)), 1);
        assert_eq!(wait_milliseconds(Duration::from_micros(999)), 1);
        assert_eq!(wait_milliseconds(Duration::from_millis(1)), 1);
        assert_eq!(wait_milliseconds(Duration::from_micros(1_001)), 2);
        assert_eq!(wait_milliseconds(Duration::MAX), u32::MAX - 1);
    }

    /// A named event another process made is set by its name, and a name
    /// no event has is an error, not a silent miss.
    #[test]
    fn a_named_event_is_set_by_its_name() {
        let name = format!("Local\\verbatim-process-test-{}", std::process::id());
        let made = Event::named(&name).unwrap();
        assert!(!made.is_set());
        set_named(&name).unwrap();
        assert!(made.is_set());
        let missing = set_named(&format!("{name}-none")).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    }

    /// A wait on no events, or on more than the system's limit of 64, is
    /// refused before it waits.
    #[test]
    fn a_wait_on_no_events_or_more_than_64_is_refused() {
        let events: Vec<Event> = (0..65).map(|_| Event::new().unwrap()).collect();
        let all: Vec<&Event> = events.iter().collect();
        for refused in [&all[..0], &all[..]] {
            let error = wait_any(refused, None).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
            assert_eq!(error.to_string(), "a wait takes one to 64 events");
        }
        events[63].set();
        assert_eq!(wait_any(&all[..64], None).unwrap(), Some(63));
    }
}
