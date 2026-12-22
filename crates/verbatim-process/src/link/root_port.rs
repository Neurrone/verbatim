//! A thread's completion port with its inbox, its sleep timer, and the ring
//! another process wakes it by.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CloseThreadpoolWait, CreateThreadpoolWait,
    CreateWaitableTimerExW, PTP_CALLBACK_INSTANCE, PTP_WAIT, SetThreadpoolWait, SetWaitableTimer,
    TIMER_ALL_ACCESS, WaitForThreadpoolWaitCallbacks,
};

use crate::overlapped::{Completion, Completions, Port, PortFile};

/// The key an inbox's packets carry; files associated through a
/// [`RootPort`] take keys after it.
const INBOX_KEY: usize = 0;

/// How many completions one wait takes from the port.
const COMPLETIONS_PER_WAIT: usize = 16;

/// One thread's completion port, with an inbox other threads send to
/// ([`RootPort::inbox`]). It is made and waited on by the thread that owns
/// it, as a port's operations' memory is that thread's.
pub struct RootPort<T> {
    port: Arc<Port>,
    /// Kept to make inboxes; so the channel never ends while the port
    /// lives.
    sender: mpsc::Sender<T>,
    receiver: Receiver<T>,
    completions: Completions,
    /// Completions the last wait took and no call has returned yet.
    taken: VecDeque<Completion>,
    /// The key the next associated file takes; never used twice.
    next_key: usize,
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
    /// Everything the inbox held, in the order sent; never empty.
    Inbox(Vec<T>),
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

/// Where other threads send a [`RootPort`]'s thread items, each waking it.
pub struct Inbox<T> {
    sender: mpsc::Sender<T>,
    port: Arc<Port>,
}

impl<T> Clone for Inbox<T> {
    fn clone(&self) -> Self {
        Self {
            sender: self.sender.clone(),
            port: Arc::clone(&self.port),
        }
    }
}

impl<T> std::fmt::Debug for Inbox<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Inbox").finish_non_exhaustive()
    }
}

/// Why an item was not sent.
#[derive(Debug)]
pub enum Unposted<T> {
    /// The port's thread has gone; the item is given back.
    Gone(T),
    /// The item waits on the channel, but the port refused the wake.
    Wake(io::Error),
}

impl<T> Inbox<T> {
    /// Sends `item`, then posts the wake that has the port's thread drain
    /// the inbox. Every send posts after it sends, so a drain that finds
    /// nothing is a wake for an item an earlier drain took, and nothing is
    /// lost.
    ///
    /// # Errors
    ///
    /// [`Unposted::Gone`] once the port's thread has dropped its port;
    /// [`Unposted::Wake`] if the port refused the wake.
    pub fn send(&self, item: T) -> Result<(), Unposted<T>> {
        self.sender
            .send(item)
            .map_err(|refused| Unposted::Gone(refused.0))?;
        self.port.post(INBOX_KEY).map_err(Unposted::Wake)
    }
}

impl<T> RootPort<T> {
    /// A new port with an empty inbox.
    ///
    /// # Errors
    ///
    /// Returns the error if the port cannot be created.
    pub fn new() -> io::Result<Self> {
        let (sender, receiver) = mpsc::channel();
        Ok(Self {
            port: Arc::new(Port::new()?),
            sender,
            receiver,
            completions: Completions::with_capacity(COMPLETIONS_PER_WAIT),
            taken: VecDeque::new(),
            next_key: INBOX_KEY + 1,
            sleep_keys: Vec::new(),
        })
    }

    /// An inbox of this port, for another thread.
    #[must_use]
    pub fn inbox(&self) -> Inbox<T> {
        Inbox {
            sender: self.sender.clone(),
            port: Arc::clone(&self.port),
        }
    }

    /// The port, for a [`PortReader`](crate::transport::PortReader)'s turn.
    #[must_use]
    pub fn port(&self) -> &Port {
        &self.port
    }

    /// Associates `file`, opened for overlapped I/O, under a key no other
    /// file of this port has had.
    ///
    /// # Errors
    ///
    /// Returns the error if the association fails; the file is dropped.
    pub fn associate(&mut self, file: OwnedHandle) -> io::Result<PortFile> {
        let key = self.next_key;
        self.next_key = key
            .checked_add(1)
            .ok_or_else(|| io::Error::other("every port key has been given"))?;
        self.port.associate(file, key)
    }

    /// A ring of `capacity` items, which one other thread writes
    /// ([`RingPoster`]) and this port's thread drains when its wake's
    /// completion comes ([`RingTaker::woke`]), under a key no file or other
    /// ring of this port has had.
    ///
    /// # Errors
    ///
    /// The error if every key has been given.
    pub fn ring<U>(&mut self, capacity: usize) -> io::Result<(RingPoster<U>, RingTaker<U>)> {
        let key = self.next_key;
        self.next_key = key
            .checked_add(1)
            .ok_or_else(|| io::Error::other("every port key has been given"))?;
        let (producer, consumer) = rtrb::RingBuffer::new(capacity);
        Ok((
            RingPoster {
                ring: producer,
                port: Arc::clone(&self.port),
                key,
            },
            RingTaker {
                ring: consumer,
                key,
            },
        ))
    }

    /// Waits up to `timeout`, or for ever when `None`, and returns what
    /// woke the port: one completion at a time, in the order the port gave
    /// them, or everything the inbox holds. A wake whose drain finds
    /// nothing is not returned; the wait goes on to the same time.
    ///
    /// # Errors
    ///
    /// Returns the error if the wait fails.
    pub fn wait(&mut self, timeout: Option<Duration>) -> io::Result<Woke<T>> {
        let Ok(woke) = self.wait_with(timeout, None::<(usize, Infallible)>)?;
        Ok(woke)
    }

    /// A sleep timer that wakes this port, under a key no file or ring of
    /// this port has had.
    ///
    /// # Errors
    ///
    /// The error if every key has been given, or Windows cannot make the
    /// timer or its wait.
    pub fn sleep_timer(&mut self) -> io::Result<SleepTimer> {
        let key = self.next_key;
        self.next_key = key
            .checked_add(1)
            .ok_or_else(|| io::Error::other("every port key has been given"))?;
        let timer = SleepTimer::new(Arc::clone(&self.port), key)?;
        self.sleep_keys.push(key);
        Ok(timer)
    }

    /// Waits as [`RootPort::wait`] does, but till `sleep` goes off `after` from
    /// now in place of a timeout, at its high-resolution timer's resolution
    /// rather than the port's whole milliseconds: Core's wait for a job's sleep.
    ///
    /// # Errors
    ///
    /// Returns the error if the timer cannot be set or the wait fails.
    pub fn wait_for_sleep(&mut self, sleep: &SleepTimer, after: Duration) -> io::Result<Slept<T>> {
        sleep.set(after)?;
        Ok(match self.wait_with(None, Some((sleep.key(), ())))? {
            Ok(woke) => Slept::Woke(woke),
            Err(()) => Slept::Ended,
        })
    }

    /// Waits up to `timeout`, or till the wake of the sleep timer `sleep`
    /// names by its key, which ends it as `Err` with what `sleep` gives. A
    /// sleep timer's wake that comes to another wait, its sleep having
    /// ended otherwise, is passed over as an empty drain is.
    fn wait_with<S: Copy>(
        &mut self,
        timeout: Option<Duration>,
        sleep: Option<(usize, S)>,
    ) -> io::Result<Result<Woke<T>, S>> {
        // A timeout too long to be a time waits for ever.
        let deadline = timeout.and_then(|timeout| Instant::now().checked_add(timeout));
        loop {
            let Some(completion) = self.taken.pop_front() else {
                let left =
                    deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
                if self.port.wait(&mut self.completions, left)? == 0 {
                    return Ok(Ok(Woke::Due));
                }
                self.taken.extend(self.completions.iter());
                continue;
            };
            if !completion.is_posted() {
                return Ok(Ok(Woke::Io(completion)));
            }
            if completion.key == INBOX_KEY {
                let items: Vec<T> = self.receiver.try_iter().collect();
                if !items.is_empty() {
                    return Ok(Ok(Woke::Inbox(items)));
                }
            } else if let Some((_, ended)) = sleep.filter(|(key, _)| *key == completion.key) {
                return Ok(Err(ended));
            } else if !self.sleep_keys.contains(&completion.key) {
                return Ok(Ok(Woke::Io(completion)));
            }
        }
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

/// What a [`SleepTimer`]'s wait posts to, and under which key.
struct SleepWakes {
    port: Arc<Port>,
    key: usize,
    /// How many wakes it has posted.
    #[cfg(feature = "test-support")]
    posted: std::sync::atomic::AtomicU32,
}

impl std::fmt::Debug for SleepTimer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SleepTimer")
            .field("key", &self.wakes.key)
            .finish_non_exhaustive()
    }
}

impl SleepTimer {
    /// A timer that is not set, which wakes `port` under `key`.
    fn new(port: Arc<Port>, key: usize) -> io::Result<Self> {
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
        .map_err(crate::overlapped::win32_error)?;
        // SAFETY: a valid handle just returned, owned by nothing else.
        let timer = unsafe { OwnedHandle::from_raw_handle(timer.0) };
        let wakes = Box::new(SleepWakes {
            port,
            key,
            #[cfg(feature = "test-support")]
            posted: std::sync::atomic::AtomicU32::new(0),
        });
        let context = std::ptr::from_ref::<SleepWakes>(&wakes)
            .cast_mut()
            .cast::<c_void>();
        // SAFETY: the context is the boxed wakes, which this timer keeps
        // unmoved until `drop` has closed the wait after its callbacks.
        let wait = unsafe { CreateThreadpoolWait(Some(went_off), Some(context), None) }
            .map_err(crate::overlapped::win32_error)?;
        Ok(Self { timer, wait, wakes })
    }

    /// The key its wakes come under.
    pub(super) fn key(&self) -> usize {
        self.wakes.key
    }

    /// How many times it has gone off, each wake posted by then.
    #[cfg(feature = "test-support")]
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
            .map_err(crate::overlapped::win32_error)?;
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
    let _ = wakes.port.post(wakes.key);
    #[cfg(feature = "test-support")]
    wakes
        .posted
        .fetch_add(1, std::sync::atomic::Ordering::Release);
}

/// Where one thread, which may not block, sends a [`RootPort`]'s thread
/// items, each waking it: the keyboard hook's way to Core.
/// The items wait in a bounded ring with one writer, whose push
/// takes no lock and never waits (the `rtrb` crate's), and each push posts
/// a wake with no pointer under a key of the ring's own, after which the
/// port's thread drains the ring ([`RingTaker::take`]). It is not `Clone`:
/// one thread writes it.
pub struct RingPoster<T> {
    ring: rtrb::Producer<T>,
    port: Arc<Port>,
    key: usize,
}

impl<T> std::fmt::Debug for RingPoster<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("RingPoster").finish_non_exhaustive()
    }
}

/// An item put in a ring, and whether its wake went.
#[derive(Debug)]
#[must_use = "a wake the port refused is reported by the sender"]
pub enum RingSent {
    /// The wake that has the port's thread drain the ring was posted.
    Woken,
    /// The port refused the wake, which only a system out of memory does:
    /// the item waits in the ring for the next item's wake, since every
    /// drain takes all the ring holds, and the sender reports the refusal,
    /// so that a failure of Windows' is never silent.
    Unwoken(io::Error),
}

/// Why an item was not put in a ring.
#[derive(Debug, PartialEq, Eq)]
pub enum RingRefused<T> {
    /// The ring is full, its thread not having drained it: the item is
    /// given back, to be sent again.
    Full(T),
    /// The port's thread has dropped its taker; the item is given back.
    Gone(T),
}

impl<T> RingPoster<T> {
    /// A wake of this ring with no item, for the sending thread to post
    /// when something beside the ring wants draining ([`RingWaker`]).
    #[must_use]
    pub fn waker(&self) -> RingWaker {
        RingWaker {
            port: Arc::clone(&self.port),
            key: self.key,
        }
    }

    /// Whether the port's thread still holds the ring's taker.
    #[must_use]
    pub fn is_open(&self) -> bool {
        !self.ring.is_abandoned()
    }

    /// Puts `item`, in the form `made` gives it, in the ring, behind every
    /// item put before it, then posts the wake that has the port's thread
    /// drain the ring. Never waits, and never logs, since the keyboard
    /// hook's thread sends: a wake the port refuses is given to the sender
    /// to report ([`RingSent`]).
    ///
    /// # Errors
    ///
    /// The item, given back as it came, when the ring is full or its taker
    /// has gone.
    pub fn send<U>(
        &mut self,
        item: U,
        made: impl FnOnce(U) -> T,
    ) -> Result<RingSent, RingRefused<U>> {
        if self.ring.is_abandoned() {
            return Err(RingRefused::Gone(item));
        }
        // One place, or none when the ring is full.
        let Ok(place) = self.ring.write_chunk_uninit(1) else {
            return Err(RingRefused::Full(item));
        };
        place.fill_from_iter(std::iter::once(made(item)));
        Ok(match self.port.post(self.key) {
            Ok(()) => RingSent::Woken,
            Err(error) => RingSent::Unwoken(error),
        })
    }
}

/// A ring's wake with no item ([`RingPoster::waker`]): the port's thread
/// takes it as a wake of the ring, which finds nothing new, and drains what
/// it drains with the ring. The keyboard hook posts it when its key
/// records' ring is half full, since releases and swallowed repeats post
/// nothing to Core. Never waits and never logs; not `Clone`, since one
/// thread posts it.
pub struct RingWaker {
    port: Arc<Port>,
    key: usize,
}

impl std::fmt::Debug for RingWaker {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RingWaker")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

impl RingWaker {
    /// Posts the wake.
    ///
    /// # Errors
    ///
    /// The port refused it, which only a system out of memory does.
    pub fn wake(&self) -> io::Result<()> {
        self.port.post(self.key)
    }
}

/// The port's thread's end of a ring ([`RootPort::ring`]).
pub struct RingTaker<T> {
    ring: rtrb::Consumer<T>,
    key: usize,
}

impl<T> std::fmt::Debug for RingTaker<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RingTaker")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

impl<T> RingTaker<T> {
    /// Whether `completion` is a wake of this ring's.
    #[must_use]
    pub fn woke(&self, completion: &Completion) -> bool {
        completion.is_posted() && completion.key == self.key
    }

    /// Everything the ring holds, in the order sent: empty for a wake
    /// whose items an earlier drain took.
    pub fn take(&mut self) -> Vec<T> {
        std::iter::from_fn(|| self.ring.pop().ok()).collect()
    }
}
