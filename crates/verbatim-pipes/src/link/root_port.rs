//! A thread's completion port: what other threads post it, its files and its
//! sleep timer.

use std::convert::Infallible;
use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CloseThreadpoolWait, CreateThreadpoolWait,
    CreateWaitableTimerExW, PTP_CALLBACK_INSTANCE, PTP_WAIT, SetThreadpoolWait, SetWaitableTimer,
    TIMER_ALL_ACCESS, WaitForThreadpoolWaitCallbacks,
};

use crate::overlapped::{Completion, PortFile};
use crate::port_queue::{PortQueue, Poster, Received, Waker, port_queue};

/// One thread's completion port: the items other threads post it
/// ([`RootPort::inbox`]), its files' completions and its sleep timers' wakes,
/// handed out one at a time in the order they reached the port.
pub struct RootPort<T> {
    queue: PortQueue<T>,
    /// Kept to make inboxes; so the queue never closes while the port lives.
    poster: Poster<T>,
    /// The keys of this port's sleep timers, whose wakes are passed over
    /// outside their sleeps.
    sleep_keys: Vec<usize>,
}

/// What woke a [`RootPort`].
#[derive(Debug)]
pub enum Woke<T> {
    /// An operation's completion, or a wake posted with a file's key, such
    /// as a [`PortReader`](crate::transport::PortReader)'s.
    Io(Completion),
    /// The next item posted.
    Item(T),
    /// The time given ran out.
    Due,
}

/// What ended a [`RootPort::wait_for_sleep`]: its timer, or what would end
/// a wait with no timeout, never [`Woke::Due`].
#[derive(Debug)]
pub enum Slept<T> {
    /// The sleep's timer went off.
    Ended,
    /// Something came first.
    Woke(Woke<T>),
}

impl<T: Send> RootPort<T> {
    /// A new port with nothing on it.
    ///
    /// # Errors
    ///
    /// Returns the error if the port cannot be created.
    pub fn new() -> io::Result<Self> {
        let (poster, queue) = port_queue()?;
        Ok(Self {
            queue,
            poster,
            sleep_keys: Vec::new(),
        })
    }

    /// Where another thread posts items to this port.
    #[must_use]
    pub fn inbox(&self) -> Poster<T> {
        self.poster.clone()
    }

    /// The queue behind it, for a [`PortReader`](crate::transport::PortReader)'s
    /// turn and its first wake.
    #[must_use]
    pub const fn queue(&self) -> &PortQueue<T> {
        &self.queue
    }

    /// Associates `file`, opened for overlapped I/O, under a key no other
    /// file of this port has had.
    ///
    /// # Errors
    ///
    /// Returns the error if the association fails; the file is dropped.
    pub fn associate(&mut self, file: OwnedHandle) -> io::Result<PortFile> {
        self.queue.associate(file)
    }

    /// Waits up to `timeout`, or for ever when `None`, and returns what
    /// woke the port: one item or completion at a time, in the order they
    /// reached it.
    ///
    /// # Errors
    ///
    /// Returns the error if the wait fails.
    pub fn wait(&mut self, timeout: Option<Duration>) -> io::Result<Woke<T>> {
        let Ok(woke) = self.wait_with(timeout, None::<(usize, Infallible)>)?;
        Ok(woke)
    }

    /// A sleep timer that wakes this port, under a key nothing else of
    /// this port has had.
    ///
    /// # Errors
    ///
    /// The error if every key has been given, or Windows cannot make the
    /// timer or its wait.
    pub fn sleep_timer(&mut self) -> io::Result<SleepTimer> {
        let waker = self.queue.waker()?;
        let key = waker.key();
        let timer = SleepTimer::new(waker)?;
        self.sleep_keys.push(key);
        Ok(timer)
    }

    /// Waits as [`RootPort::wait`] does, but till `sleep` goes off `after` from
    /// now in place of a timeout, at its high-resolution timer's resolution
    /// rather than the port's whole milliseconds: Core's wait for a job's sleep.
    /// What was already taken off the port is returned with no timer set.
    ///
    /// # Errors
    ///
    /// Returns the error if the timer cannot be set or the wait fails.
    pub fn wait_for_sleep(&mut self, sleep: &SleepTimer, after: Duration) -> io::Result<Slept<T>> {
        while let Some(next) = self.queue.next_ready() {
            if let Some(woke) = self.woken(next)? {
                return Ok(Slept::Woke(woke));
            }
        }
        sleep.set(after)?;
        Ok(match self.wait_with(None, Some((sleep.key(), ())))? {
            Ok(woke) => Slept::Woke(woke),
            Err(()) => Slept::Ended,
        })
    }

    /// Waits up to `timeout`, or till the wake of the sleep timer `sleep`
    /// names by its key, which ends it as `Err` with what `sleep` gives. A
    /// sleep timer's wake that comes to another wait, its sleep having
    /// ended otherwise, is passed over.
    fn wait_with<S: Copy>(
        &mut self,
        timeout: Option<Duration>,
        sleep: Option<(usize, S)>,
    ) -> io::Result<Result<Woke<T>, S>> {
        // A timeout too long to be a time waits for ever.
        let deadline = timeout.and_then(|timeout| Instant::now().checked_add(timeout));
        loop {
            let left = deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
            let next = self.queue.wait(left)?;
            if let Received::Io(completion) = &next
                && completion.is_posted()
                && let Some((_, ended)) = sleep.filter(|(key, _)| *key == completion.key)
            {
                return Ok(Err(ended));
            }
            if let Some(woke) = self.woken(next)? {
                return Ok(Ok(woke));
            }
        }
    }

    /// What `next` is to this port's thread: none for the wake of a sleep
    /// that has ended.
    fn woken(&self, next: Received<T>) -> io::Result<Option<Woke<T>>> {
        Ok(match next {
            Received::Item(item) => Some(Woke::Item(item)),
            Received::Io(completion)
                if completion.is_posted() && self.sleep_keys.contains(&completion.key) =>
            {
                None
            }
            Received::Io(completion) => Some(Woke::Io(completion)),
            Received::TimedOut => Some(Woke::Due),
            // It holds a poster of its own, so its queue never closes.
            Received::Closed => return Err(io::Error::other("a port's own poster has gone")),
        })
    }
}

/// A high-resolution waitable timer that wakes its [`RootPort`] when it
/// goes off, ending [`RootPort::wait_for_sleep`]. Windows gives a
/// high-resolution timer no completion routine, so a thread-pool wait on it
/// posts the port's wake under the timer's key: one system call sets the
/// timer and one arms the wait, per sleep, and a thread of the system's
/// pool wakes once to post. None cancels it, so a sleep its job left early
/// still posts one wake: a wait for something else passes over it, and the
/// wait of a later sleep, whose key is the same, it ends early, so whoever
/// takes a sleep's end checks its time.
pub struct SleepTimer {
    timer: OwnedHandle,
    wait: PTP_WAIT,
    /// The wait's callback's context, which it posts with, kept unmoved
    /// until the wait is closed.
    wakes: Box<SleepWakes>,
}

/// What a [`SleepTimer`]'s wait posts.
struct SleepWakes {
    waker: Waker,
    /// How many wakes it has posted.
    #[cfg(any(test, feature = "test-support"))]
    posted: std::sync::atomic::AtomicU32,
}

impl std::fmt::Debug for SleepTimer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SleepTimer")
            .field("key", &self.wakes.waker.key())
            .finish_non_exhaustive()
    }
}

impl SleepTimer {
    /// A timer that is not set, which posts `own`, its port's wake.
    fn new(own: Waker) -> io::Result<Self> {
        // SAFETY: an unnamed, unsecured high-resolution timer; the handle
        // returned is owned below.
        let timer = unsafe {
            CreateWaitableTimerExW(
                None,
                None,
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
        }
        .map_err(verbatim_win32::values::win32_error)?;
        // SAFETY: a valid handle just returned, owned by nothing else.
        let timer = unsafe { OwnedHandle::from_raw_handle(timer.0) };
        let wakes = Box::new(SleepWakes {
            waker: own,
            #[cfg(any(test, feature = "test-support"))]
            posted: std::sync::atomic::AtomicU32::new(0),
        });
        let context = std::ptr::from_ref::<SleepWakes>(&wakes)
            .cast_mut()
            .cast::<c_void>();
        // SAFETY: the context is the boxed wakes, which this timer keeps
        // unmoved until `drop` has closed the wait after its callbacks.
        let wait = unsafe { CreateThreadpoolWait(Some(went_off), Some(context), None) }
            .map_err(verbatim_win32::values::win32_error)?;
        Ok(Self { timer, wait, wakes })
    }

    /// The key its wakes come under.
    pub(super) fn key(&self) -> usize {
        self.wakes.waker.key()
    }

    /// How many times it has gone off, each wake posted by then.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn went_off(&self) -> u32 {
        self.wakes.posted.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Sets it to go off `after` from now, and arms the wait that wakes the
    /// port when it does.
    fn set(&self, after: Duration) -> io::Result<()> {
        // Negative: relative to now, in 100-nanosecond units; at least one,
        // since zero would mean an absolute time.
        let due = i64::try_from(after.as_nanos() / 100)
            .unwrap_or(i64::MAX)
            .max(1)
            .saturating_neg();
        let timer = HANDLE(self.timer.as_raw_handle());
        // SAFETY: the timer is open; `due` lives across the call; no
        // period and no completion routine.
        unsafe { SetWaitableTimer(timer, &raw const due, 0, None, None, false) }
            .map_err(verbatim_win32::values::win32_error)?;
        // SAFETY: the wait and the timer are open for as long as this
        // timer; a wait armed again replaces the one before.
        unsafe { SetThreadpoolWait(self.wait, Some(timer), None) };
        Ok(())
    }
}

impl Drop for SleepTimer {
    fn drop(&mut self) {
        // SAFETY: the wait is open; disarmed, it starts no callback.
        unsafe { SetThreadpoolWait(self.wait, None, None) };
        // SAFETY: the wait is open; its pending callbacks are cancelled and
        // a running one is waited out, before its context is dropped.
        unsafe { WaitForThreadpoolWaitCallbacks(self.wait, true) };
        // SAFETY: the wait is open, and no callback of it runs.
        unsafe { CloseThreadpoolWait(self.wait) };
    }
}

/// A [`SleepTimer`]'s wait's callback, on a thread of the system's pool:
/// posts the port's wake under the timer's key.
unsafe extern "system" fn went_off(
    _instance: PTP_CALLBACK_INSTANCE,
    wakes: *mut c_void,
    _wait: PTP_WAIT,
    _result: u32,
) {
    // SAFETY: the context is the timer's boxed wakes, alive until its wait
    // is closed after its last callback.
    let wakes = unsafe { &*wakes.cast_const().cast::<SleepWakes>() };
    // Only a system out of memory refuses a post; the sleep then ends at
    // the port's next wake, and the reducer keeps its due till then.
    let _ = wakes.waker.wake();
    #[cfg(any(test, feature = "test-support"))]
    wakes
        .posted
        .fetch_add(1, std::sync::atomic::Ordering::Release);
}
