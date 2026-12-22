//! Fault points: the hand-offs whose failure paths the tests run.
//!
//! A fault point is a call to [`hit`] placed immediately before the
//! operation it stands for, with a subject naming that call: the item
//! posted, the thread and generation started, the registration and element
//! or handler. When a test has armed the point with [`arm`] and its
//! selector picks the subject, `hit` answers true and the code takes the
//! path the real failure takes, with the error the real call returns, so
//! the test runs the production failure path rather than a copy of it.
//!
//! Points are compiled only under `cfg(any(test, feature = "faults"))` in
//! the crates that place them, so a crate's own unit tests reach its points
//! with no feature, and a release build or the end-to-end build has none.
//! The table of armed points is process-wide, under one lock: tests that
//! arm points run one at a time in their binary, or select subjects no
//! other test of the binary makes.
//!
//! Tier: Windows-specific by the tier list; it depends only on `workspace-hack`, and only tests build it: every point is compiled under `cfg(any(test, feature = "faults"))` in the crate that places it, so a release build and the end-to-end build carry none. Start reading at `Fault`, which declares every point, and `arm`.
//!
//! - A fault point stands for the operation's failure, not for the system's state behind it.
//! - `arm` returns a `Guard` whose drop disarms the point and asserts it fired exactly the times armed, since a fault that never fired proves nothing. An observation point, `reach`, counts as a firing where nothing fails, so a test can wait for evidence that the code got there.
//! - One process-wide table of armed points sits under one lock; tests that arm points run one at a time in their binary or select subjects no other test of the binary makes.
//! - Nothing turns a `faults` feature on but `cargo xtask faults`, which `cargo xtask ci` runs (`FAULT_CRATES` and `FAULT_TESTS` in `xtask/src/ci.rs`). `verbatim-audio` is a vocabulary crate and cannot depend on this one, so its `faults` feature compiles its own observation point.

// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used
    )
)]
#![forbid(unsafe_code)]

use std::any::Any;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Each fault point, and the subject it passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The relay's port refuses its mailbox's wake
    /// (`verbatim-supervisor`'s `Mailbox::send`). Subject: the item sent.
    RelayWake,
    /// A port refuses one of the keyboard hook's posts (`verbatim-input-windows`'s
    /// `ports`). Subject: the post.
    KeyPostRefused,
    /// The keyboard hook's procedure panics before or after its key's post
    /// to Core (`verbatim-input-windows`'s `hook`). Subject: the
    /// thread and the stage.
    HookPanics,
    /// The GUI thread fails as it is about to pop the menu
    /// (`verbatim-gui`'s `GuiCore::show_menu`): a Rust panic in a function
    /// C++ calls, or a C++ exception thrown in a C++ function Rust calls,
    /// in an event handler, in a modal dialog's loop or in the popup menu's
    /// loop. Subject: the failure, a `verbatim_gui::GuiFault`.
    GuiFails,
    /// The speech queue's port refuses an utterance (`verbatim-app`'s
    /// `PortInbox`). Subject: the utterance's id.
    SpeechPostRefused,
    /// A thread on a request's path cannot be started: the listener's
    /// reading thread, subject `(name, pid, generation)`, and the outpost's
    /// worker, subject `(name, generation)`.
    ThreadStart,
    /// `RemoveEventHandlerGroup` fails (`verbatim-uia`'s subscription).
    /// Subject: `(registration, runtime id)` of the element.
    RemoveGroup,
    /// `AddFocusChangedEventHandler` fails. Subject: `(registration,
    /// handler index)`.
    AddFocusHandler,
    /// `RemoveFocusChangedEventHandler` fails. Subject: `(registration,
    /// handler index)`.
    RemoveFocusHandler,
    /// An observation point, not a failure ([`reach`]): an outpost's
    /// shutdown begins to wait for the calls in progress
    /// (`verbatim-outpost`'s `Outpost::shutdown`). Subject: the outpost's
    /// target process id.
    ShutdownWaitsForCalls,
    /// An observation point ([`reach`]): one of `verbatim-uia`'s
    /// registration calls into an application ended by UIA's connection
    /// timeout, as its time past the timeout shows, since such a call
    /// reports success. Subject: the registration's id.
    RegistrationCallPassedTimeout,
    /// An observation point ([`reach`]): `verbatim-ia2` is about to send a
    /// window message to an application, once its checks have passed.
    /// Subject: `(window, message, timeout, buffer)`, an
    /// `(isize, u32, Option<u32>, Option<usize>)`: the message's time limit
    /// in milliseconds, `None` for none, and the address in the target's
    /// memory of the buffer it carries, `None` for none.
    WindowMessageSent,
    /// A generated remote program fails a step inside its try block
    /// (`verbatim-uia-rops`'s `batch`). Subject: the step's place in its
    /// batch, a `u8`.
    ProgramStepFails,
    /// A generated remote program stops before a step, outside any try
    /// block, as an instruction that fails unhandled stops it. Subject: the
    /// step's place, a `u8`.
    ProgramStops,
    /// A generated remote program loops before a step until the platform's
    /// limit on one run stops it. Subject: the step's place, a `u8`.
    ProgramOverruns,
    /// A generated remote program's answer is lost after it ran, as an
    /// application that stops answering ends a run with no status read.
    /// Subject: the place of the program's first step, a `u8`.
    ProgramAnswerLost,
    /// A batch step run by calls fails with `E_FAIL`, as a call failing
    /// other than by its element being gone or the provider timing out
    /// does (`verbatim-uia-rops`'s `batch`, its ordinary-calls executor).
    /// Subject: the step's place, a `u8`.
    StepCallsFail,
    /// A colour program that goes on from the rows an earlier program read
    /// fails before it runs, with `E_FAIL` (`verbatim-uia-rops`'s
    /// `terminal_colours::go_on_remote`). Subject: how many rows were read
    /// before it, a `usize`.
    ColourProgramFails,
    /// A live fetch of an element's control pattern ends at UI
    /// Automation's transaction timeout, `UIA_E_TIMEOUT`, as a busy
    /// provider's does (`verbatim-uia`'s `ElementExt::current_pattern`).
    /// Subject: the pattern's id, an `i32`.
    PatternFetchTimesOut,
    /// The raw probe of a window for a UI Automation provider gets no
    /// answer in time, as a busy window's does (`verbatim-uia`'s
    /// `raw_probe`). Subject: the window's handle, an `isize`.
    RawProbeTimesOut,
    /// A reader's worker's job panics before it runs, as a defect in a job
    /// does (`verbatim-live`'s reader worker). Subject: the worker's
    /// number, a `u64`.
    ReaderJobPanics,
    /// An item a reader's registration thread takes panics before it is
    /// made, as a defect in one does (`verbatim-live`'s `Registering`).
    /// Subject: the registrations' id, a `u64`.
    RegistrationItemPanics,
    /// A reader's main thread panics as it reads one of Core's messages,
    /// before its `receive` line, as a defect in the frame's decoding does
    /// (`verbatim-live`'s shell). Subject: the message's place on its pipe,
    /// a `u32`.
    ReaderMessagePanics,
    /// A UI Automation handler's invocation panics after taking its event's
    /// trace, before it builds what it heard, as a defect in a handler does
    /// (`verbatim-live`'s `events::sink`). Subject: the event's kind, an
    /// `EventKind`.
    UiaCallbackPanics,
    /// A reader's main thread panics in its clean end, after its last
    /// turn and outside its catch, as a defect in the end does
    /// (`verbatim-live`'s shell). Subject: none, a `()`.
    ReaderEndPanics,
    /// A point that holds: a log's segment thread, as it is about to make a
    /// segment, waits until the test lets it go ([`hold`]), as a slow disk
    /// would keep it (`verbatim-process`'s `segments`). Subject: the log's
    /// id, a `verbatim_recording::ids::LogId`.
    SegmentThreadHeld,
    /// A log's segment thread panics as it is about to make a segment, as a
    /// defect there does (`verbatim-process`'s `segments`). Subject: as
    /// [`Fault::SegmentThreadHeld`]'s.
    SegmentThreadPanics,
    /// An observation point: a writer begins to wait for its log's next
    /// segment (`verbatim-process`'s `segments`). Subject: as
    /// [`Fault::SegmentThreadHeld`]'s.
    WriterWaits,
}

/// Whether a subject is the one a test names: false for a subject of
/// another type.
type Selects = Box<dyn Fn(&dyn Any) -> bool + Send>;

/// A point armed by a test.
struct Armed {
    id: u64,
    fault: Fault,
    selects: Selects,
    /// How many more times it fires.
    left: usize,
    /// How many times it has fired.
    fired: usize,
    /// Whether the test let go the threads it holds ([`hold`]).
    released: bool,
    /// How many threads it holds now.
    holding: usize,
}

/// The armed points.
struct Table {
    next: u64,
    armed: Vec<Armed>,
}

static TABLE: Mutex<Table> = Mutex::new(Table {
    next: 0,
    armed: Vec::new(),
});

/// Notified each time a point fires, for [`Guard::wait_fired`].
static FIRED: Condvar = Condvar::new();

fn table() -> MutexGuard<'static, Table> {
    TABLE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Arms `fault` to fire `times` times, each at a call whose subject, of
/// type `S`, `selects` picks. Dropping the guard disarms it, and asserts
/// that it fired exactly `times` times: a fault that never fired proves
/// nothing.
pub fn arm<S: Any>(
    fault: Fault,
    selects: impl Fn(&S) -> bool + Send + 'static,
    times: usize,
) -> Guard {
    let mut table = table();
    let id = table.next;
    // A u64 counted once per arming never wraps in practice, so each
    // arming's id is unique.
    table.next = table.next.wrapping_add(1);
    table.armed.push(Armed {
        id,
        fault,
        selects: Box::new(move |subject| subject.downcast_ref::<S>().is_some_and(&selects)),
        left: times,
        fired: 0,
        released: false,
        holding: 0,
    });
    Guard { id, fault, times }
}

/// Whether the fault point `fault` fires at this call, whose subject is
/// `subject`: true when a test armed it with a selector that picks the
/// subject, and it has firings left.
pub fn hit<S: Any>(fault: Fault, subject: &S) -> bool {
    let mut table = table();
    let Some(armed) = table
        .armed
        .iter_mut()
        .find(|armed| armed.fault == fault && armed.left > 0 && (armed.selects)(subject))
    else {
        return false;
    };
    armed.left = armed.left.saturating_sub(1);
    armed.fired = armed.fired.saturating_add(1);
    FIRED.notify_all();
    true
}

/// An observation point: what a point calls when the code reaches the
/// place it stands for, where nothing fails. It counts as a firing of each
/// armed point whose selector picks the subject, even past the times it
/// was armed for, so a test waits with [`Guard::wait_fired`] for the
/// evidence that the code got there, and a guard's drop fails a test whose
/// code got there more often than it was armed for; the code goes on
/// either way.
pub fn reach<S: Any>(fault: Fault, subject: &S) {
    let mut table = table();
    let mut fired = false;
    for armed in table
        .armed
        .iter_mut()
        .filter(|armed| armed.fault == fault && (armed.selects)(subject))
    {
        armed.left = armed.left.saturating_sub(1);
        armed.fired = armed.fired.saturating_add(1);
        fired = true;
    }
    if fired {
        FIRED.notify_all();
    }
}

/// A point that holds the calling thread: when `fault` is armed with a
/// selector that picks `subject` and has firings left, it fires, then waits
/// until the test lets it go with [`Guard::release`] or drops the guard;
/// otherwise it returns at once. The table's lock is let go while it
/// waits, so other points fire meanwhile.
pub fn hold<S: Any>(fault: Fault, subject: &S) {
    let mut table = table();
    let Some(armed) = table
        .armed
        .iter_mut()
        .find(|armed| armed.fault == fault && armed.left > 0 && (armed.selects)(subject))
    else {
        return;
    };
    armed.left = armed.left.saturating_sub(1);
    armed.fired = armed.fired.saturating_add(1);
    armed.holding = armed.holding.saturating_add(1);
    let id = armed.id;
    FIRED.notify_all();
    let mut table = FIRED
        .wait_while(table, |table| {
            table
                .armed
                .iter()
                .any(|armed| armed.id == id && !armed.released)
        })
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(armed) = table.armed.iter_mut().find(|armed| armed.id == id) {
        armed.holding = armed.holding.saturating_sub(1);
    }
}

/// [`hit`] with a subject built by `subject` only while `fault` is armed,
/// for a subject whose making is itself a call the build without fault
/// points does not make.
pub fn hit_with<S: Any>(fault: Fault, subject: impl FnOnce() -> S) -> bool {
    let armed = table()
        .armed
        .iter()
        .any(|armed| armed.fault == fault && armed.left > 0);
    armed && hit(fault, &subject())
}

/// An armed fault point ([`arm`]).
#[must_use = "dropping the guard disarms the point and checks it fired"]
pub struct Guard {
    id: u64,
    fault: Fault,
    times: usize,
}

impl Guard {
    /// How many times the point has fired so far.
    #[must_use]
    pub fn fired(&self) -> usize {
        table()
            .armed
            .iter()
            .find(|armed| armed.id == self.id)
            .map_or(0, |armed| armed.fired)
    }

    /// Waits up to `timeout` for the point to have fired every time it was
    /// armed to, the evidence that the failure it stands for has happened;
    /// returns whether it has.
    #[must_use]
    pub fn wait_fired(&self, timeout: Duration) -> bool {
        let table = table();
        let (table, _) = FIRED
            .wait_timeout_while(table, timeout, |table| {
                table
                    .armed
                    .iter()
                    .find(|armed| armed.id == self.id)
                    .is_some_and(|armed| armed.fired < self.times)
            })
            .unwrap_or_else(PoisonError::into_inner);
        table
            .armed
            .iter()
            .find(|armed| armed.id == self.id)
            .is_some_and(|armed| armed.fired == self.times)
    }
}

impl Guard {
    /// How many threads the point holds now ([`hold`]).
    #[must_use]
    pub fn holding(&self) -> usize {
        table()
            .armed
            .iter()
            .find(|armed| armed.id == self.id)
            .map_or(0, |armed| armed.holding)
    }

    /// Lets go every thread the point holds and every one it holds later
    /// ([`hold`]).
    pub fn release(&self) {
        let mut table = table();
        if let Some(armed) = table.armed.iter_mut().find(|armed| armed.id == self.id) {
            armed.released = true;
        }
        FIRED.notify_all();
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let fired = {
            let mut table = table();
            let at = table.armed.iter().position(|armed| armed.id == self.id);
            at.map_or(0, |at| table.armed.swap_remove(at).fired)
        };
        // A thread the point held is let go with it.
        FIRED.notify_all();
        if !std::thread::panicking() {
            assert_eq!(
                fired, self.times,
                "the fault point {:?} fired {fired} times, not {}",
                self.fault, self.times
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_fires_only_for_the_subject_selected_and_only_as_often_as_armed() {
        let guard = arm(Fault::RelayWake, |subject: &u32| *subject == 7, 1);
        assert!(!hit(Fault::RelayWake, &6_u32), "another subject");
        assert!(!hit(Fault::RelayWake, &7_i64), "a subject of another type");
        assert!(!hit(Fault::ThreadStart, &7_u32), "another point");
        assert!(hit(Fault::RelayWake, &7_u32));
        assert!(!hit(Fault::RelayWake, &7_u32), "it fired its one time");
        assert_eq!(guard.fired(), 1);
        drop(guard);
        assert!(!hit(Fault::RelayWake, &7_u32), "disarmed");
    }

    #[test]
    fn an_observation_point_reached_counts_as_a_firing() {
        let guard = arm(
            Fault::ShutdownWaitsForCalls,
            |subject: &u32| *subject == 3,
            1,
        );
        reach(Fault::ShutdownWaitsForCalls, &4_u32);
        assert_eq!(guard.fired(), 0, "another subject");
        reach(Fault::ShutdownWaitsForCalls, &3_u32);
        assert!(guard.wait_fired(Duration::ZERO));
    }

    #[test]
    #[should_panic(expected = "fired 2 times, not 1")]
    fn an_observation_point_reached_past_its_times_fails_the_test() {
        type Sent = (isize, u32, Option<u32>, Option<usize>);
        const SENT: Sent = (0, 0, None, None);
        let guard = arm(Fault::WindowMessageSent, |_: &Sent| true, 1);
        reach(Fault::WindowMessageSent, &SENT);
        reach(Fault::WindowMessageSent, &SENT);
        assert_eq!(guard.fired(), 2);
    }

    #[test]
    fn a_holding_point_holds_until_released_and_others_fire_meanwhile() {
        let held = arm(Fault::SegmentThreadHeld, |subject: &u8| *subject == 1, 1);
        let other = arm(Fault::WriterWaits, |subject: &u8| *subject == 1, 1);
        let (done, finished) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            hold(Fault::SegmentThreadHeld, &1_u8);
            done.send(()).unwrap();
        });
        assert!(held.wait_fired(Duration::from_secs(5)));
        assert_eq!(held.holding(), 1, "let go before its release");
        reach(Fault::WriterWaits, &1_u8);
        assert!(other.wait_fired(Duration::ZERO));
        held.release();
        finished.recv_timeout(Duration::from_secs(5)).unwrap();
        thread.join().unwrap();
        assert_eq!(held.holding(), 0);
        hold(Fault::SegmentThreadHeld, &1_u8);
        assert_eq!(held.fired(), 1, "a second hold past its times held nothing");
    }

    #[test]
    #[should_panic(expected = "fired 0 times, not 1")]
    fn a_point_that_never_fired_fails_the_test() {
        let _guard = arm(Fault::KeyPostRefused, |subject: &u8| *subject == 1, 1);
    }
}
