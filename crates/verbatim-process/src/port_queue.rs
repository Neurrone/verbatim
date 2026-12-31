//! A queue whose every item is one packet posted to an I/O completion
//! port, which files and timers can join too: how speech's thread takes its
//! inputs, and, behind a [`RootPort`](crate::link::RootPort), every thread of
//! the link.
//!
//! Any thread posts an item with [`Poster::send`], one
//! `PostQueuedCompletionStatus` that never waits, the item boxed and its
//! address carried as the packet's `OVERLAPPED` pointer, which the port
//! hands back untouched. The one thread holding the [`PortQueue`] waits on
//! the port and takes the items in the order the port received them: a
//! completion port's queue is first in, first out, so that order is the
//! single order of arrival across every thread that posts. The waiting
//! thread takes up to 64 packets per wait, so a burst costs it one system
//! call, not one per item.
//!
//! A file that joins the port ([`PortQueue::associate`]) has its operations'
//! completions handed out in that same order, as [`Received::Io`]. A
//! [`PortReader`](crate::transport::PortReader) reads one with `take_one`
//! and `read_on`, so that an item is never behind more than one read a file.
//!
//! A post is refused only by a system out of memory, and its item is given
//! back. A sender that went on without it would leave a gap no one learns of,
//! such as a pipe's end its taker waits for: so [`Poster::post`] ends the
//! process by a panic, and a sender with an answer of its own to a refusal
//! uses [`Poster::send`].
//!
//! The module's rule for its `unsafe` code: a packet carrying an item is
//! made only by [`Poster::send`], from a box it gives up; every other post,
//! a [`Waker`]'s among them, and every file has a key above the item's,
//! which the queue gave; and each such packet is taken off the port exactly
//! once, by [`PortQueue`] or, for those left when it is dropped, by its own
//! drop or the last poster's, which turns it back into the box.

use std::collections::VecDeque;
use std::io;
use std::marker::PhantomData;
use std::os::windows::io::OwnedHandle;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use verbatim_log::{self as log, Category};
use windows::Win32::System::IO::{OVERLAPPED, PostQueuedCompletionStatus};

use crate::overlapped::{Completion, Completions, Port, PortFile, Wakes};

/// The key of a packet carrying an item.
const ITEM_KEY: usize = 1;

/// The key of the packet the last [`Poster`] posts as it is dropped.
const CLOSED_KEY: usize = 2;

/// The first key given to a file or a [`Waker`], above the queue's own.
const FIRST_GIVEN_KEY: usize = 3;

/// How many packets one wait takes at most.
const TAKEN_PER_WAIT: usize = 64;

/// What a wait with a timeout ([`PortQueue::recv_timeout`]) came to.
#[derive(Debug)]
pub enum Received<T> {
    /// The next item.
    Item(T),
    /// A completion of an operation on one of the queue's files, or the wake
    /// its reader posted ([`PortReader::read_on`]), under the file's key; or a
    /// [`Waker`]'s wake, under its own.
    ///
    /// [`PortReader::read_on`]: crate::transport::PortReader::read_on
    Io(Completion),
    /// The time ran out with nothing taken; posters remain, so more may come.
    /// A system wait can end up to a clock tick before the deadline
    /// measured by [`Instant`], so a caller with a deadline of its own
    /// checks it rather than taking this to mean the deadline has passed.
    TimedOut,
    /// Every [`Poster`] has gone and every item has been taken, or the
    /// port can no longer be waited on: nothing more will come. An operation
    /// on a file still in flight is not waited for.
    Closed,
}

/// What the posters and the taker share.
struct Shared<T> {
    port: Arc<Port>,
    /// The live [`Poster`]s; the last one dropped posts [`CLOSED_KEY`].
    posters: AtomicUsize,
    /// Cleared when the [`PortQueue`] is dropped: later sends fail.
    open: AtomicBool,
    /// The queue carries `T`s from thread to thread: sendable and
    /// shareable only when `T` may be sent.
    items: PhantomData<std::sync::Mutex<T>>,
}

impl<T> Shared<T> {
    /// Takes the items on the port and drops them.
    fn drop_items(&self) {
        let mut completions = Completions::with_capacity(TAKEN_PER_WAIT);
        while let Ok(taken) = self.port.wait(&mut completions, Some(Duration::ZERO)) {
            if taken == 0 {
                break;
            }
            for completion in completions.iter() {
                if completion.key == ITEM_KEY {
                    // SAFETY: an item packet's pointer is a box `send` gave
                    // up, taken off the port this once (the module's rule).
                    drop(unsafe { Box::from_raw(completion.pointer().cast::<T>()) });
                }
            }
        }
    }
}

/// An item whose sender found the queue open just before its drop is on the
/// port still, and leaks if it is not taken here.
impl<T> Drop for Shared<T> {
    fn drop(&mut self) {
        self.drop_items();
    }
}

/// Why an item was not posted; either way it is given back.
#[derive(Debug)]
pub enum Unposted<T> {
    /// The [`PortQueue`] has been dropped.
    Gone(T),
    /// The port refused the packet, which only a system out of memory does;
    /// a later send may succeed.
    Refused(T, io::Error),
}

/// Posts items to a [`PortQueue`]. Cloned for every thread that posts.
pub struct Poster<T> {
    shared: Arc<Shared<T>>,
}

impl<T> Clone for Poster<T> {
    fn clone(&self) -> Self {
        self.shared.posters.fetch_add(1, Ordering::SeqCst);
        Self {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl<T> Drop for Poster<T> {
    fn drop(&mut self) {
        if self.shared.posters.fetch_sub(1, Ordering::SeqCst) == 1 {
            // Behind everything this and every other poster posted, so the
            // taker sees the end after the last item.
            let _ = self.shared.port.post(CLOSED_KEY);
        }
    }
}

impl<T> std::fmt::Debug for Poster<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Poster")
    }
}

impl<T: Send + 'static> Poster<T> {
    /// Posts `item`, behind everything posted before it from any thread.
    /// Never waits.
    ///
    /// # Errors
    ///
    /// Gives `item` back when the [`PortQueue`] has been dropped, or the
    /// port refuses the packet ([`Unposted`]).
    pub fn send(&self, item: T) -> Result<(), Unposted<T>> {
        if !self.shared.open.load(Ordering::SeqCst) {
            return Err(Unposted::Gone(item));
        }
        #[cfg(any(test, feature = "test-support"))]
        if verbatim_faults::hit(
            verbatim_faults::Fault::PostRefused,
            &std::any::type_name::<T>(),
        ) {
            return Err(Unposted::Refused(item, io::Error::other("a test's fault")));
        }
        let item = Box::into_raw(Box::new(item));
        // SAFETY: the port is open; the pointer is carried, never read by
        // the system, and comes back to the queue's taker (the module's
        // rule).
        let posted = unsafe {
            PostQueuedCompletionStatus(
                self.shared.port.raw(),
                0,
                ITEM_KEY,
                Some(item.cast::<OVERLAPPED>()),
            )
        };
        posted.map_err(|error| {
            // SAFETY: the packet was not posted, so the box was never given
            // up.
            let item = *unsafe { Box::from_raw(item) };
            Unposted::Refused(item, crate::overlapped::win32_error(error))
        })
    }

    /// Posts `item` as [`send`](Self::send) does, for a sender that cannot go
    /// on without it: its taker's process ends, and is started again, rather
    /// than wait for what is lost.
    ///
    /// # Errors
    ///
    /// Gives `item` back when the [`PortQueue`] has been dropped, its thread
    /// ending; and, once the port refused it, while this thread is already
    /// unwinding from a panic, which ends the process itself.
    ///
    /// # Panics
    ///
    /// The port refused it.
    #[expect(
        clippy::panic,
        clippy::panic_in_result_fn,
        reason = "the taker would wait for what is lost: the process is started again"
    )]
    pub fn post(&self, item: T) -> Result<(), T> {
        match self.send(item) {
            Ok(()) => Ok(()),
            Err(Unposted::Gone(item)) => Err(item),
            // A panic now would abort the process before the first one's catch
            // has done its work, such as sending Core's unsent keys.
            Err(Unposted::Refused(item, _)) if std::thread::panicking() => Err(item),
            Err(Unposted::Refused(_, error)) => {
                panic!("a port refused {}: {error}", std::any::type_name::<T>())
            }
        }
    }
}

/// A wake with no item, under a key of its own, for what joins the queue
/// beside items and files, such as a timer ([`PortQueue::waker`]).
pub(crate) struct Waker {
    port: Arc<Port>,
    key: usize,
}

impl Waker {
    /// The key its wakes come under.
    pub(crate) const fn key(&self) -> usize {
        self.key
    }

    /// Posts the wake, behind everything posted before it.
    ///
    /// # Errors
    ///
    /// The port refused it, which only a system out of memory does.
    pub(crate) fn wake(&self) -> io::Result<()> {
        self.port.post(self.key)
    }
}

/// The taking end: one thread waits on the port and takes the items in
/// the order they were posted.
pub struct PortQueue<T> {
    shared: Arc<Shared<T>>,
    completions: Completions,
    /// What was taken off the port and not yet handed out, in order.
    ready: VecDeque<Taken<T>>,
    /// The key the next file or waker takes; never used twice.
    next_key: usize,
    /// Every poster has gone, and every item before the end was taken.
    closed: bool,
}

/// A packet taken off the port and not yet handed out.
enum Taken<T> {
    Item(T),
    Io(Completion),
}

// SAFETY: the taker owns its room for completions outright; the pointers
// in it are the items of packets already taken into `ready`, never read
// again, and those of a file's completions, there and in `ready`, are only
// ever compared, so moving the taker to another thread moves nothing shared
// but the `T`s, which are `Send`.
unsafe impl<T: Send> Send for PortQueue<T> {}

/// What waits is dropped with the taker, not with the last poster, since an
/// item may hold what answers a waiter as it is dropped.
impl<T> Drop for PortQueue<T> {
    fn drop(&mut self) {
        self.shared.open.store(false, Ordering::SeqCst);
        self.shared.drop_items();
    }
}

impl<T> std::fmt::Debug for PortQueue<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("PortQueue")
    }
}

/// A new queue on a port of its own: its poster, to be cloned for every
/// thread that posts, and its taker.
///
/// # Errors
///
/// Returns the error if the port cannot be made.
pub fn port_queue<T: Send>() -> io::Result<(Poster<T>, PortQueue<T>)> {
    Ok(over(Port::new()?))
}

/// A new queue on `port`, which nothing else posts to.
fn over<T: Send>(port: Port) -> (Poster<T>, PortQueue<T>) {
    let shared = Arc::new(Shared {
        port: Arc::new(port),
        posters: AtomicUsize::new(1),
        open: AtomicBool::new(true),
        items: PhantomData,
    });
    (
        Poster {
            shared: Arc::clone(&shared),
        },
        PortQueue {
            shared,
            completions: Completions::with_capacity(TAKEN_PER_WAIT),
            ready: VecDeque::new(),
            next_key: FIRST_GIVEN_KEY,
            closed: false,
        },
    )
}

/// Has `times` posts of an `I` refused ([`Poster::send`]), until the guard is
/// dropped, as a system out of memory would.
#[cfg(any(test, feature = "test-support"))]
pub fn refused<I>(times: usize) -> verbatim_faults::Guard {
    let refused = std::any::type_name::<I>();
    verbatim_faults::arm(
        verbatim_faults::Fault::PostRefused,
        move |item: &&'static str| *item == refused,
        times,
    )
}

impl<T> Wakes for PortQueue<T> {
    /// # Errors
    ///
    /// Also for a key this queue never gave: another port's file may have the
    /// key of an item, whose packet carries a box (the module's rule).
    fn wake(&self, file: &PortFile) -> io::Result<()> {
        if !(FIRST_GIVEN_KEY..self.next_key).contains(&file.key()) {
            return Err(io::Error::other("a wake for a file of another port"));
        }
        self.shared.port.post(file.key())
    }
}

impl<T: Send> PortQueue<T> {
    /// Associates `file`, opened for overlapped I/O, with the queue's port,
    /// under a key no other file of this queue has had: its completions are
    /// handed out by [`recv_timeout`](Self::recv_timeout), in the order the
    /// port received them and the items.
    ///
    /// # Errors
    ///
    /// Returns the error if the association fails; the file is dropped.
    pub fn associate(&mut self, file: OwnedHandle) -> io::Result<PortFile> {
        let key = self.new_key()?;
        self.shared.port.associate(file, key)
    }

    /// A key nothing of this queue has had.
    fn new_key(&mut self) -> io::Result<usize> {
        let key = self.next_key;
        self.next_key = key
            .checked_add(1)
            .ok_or_else(|| io::Error::other("every port key has been given"))?;
        Ok(key)
    }

    /// A waker of this queue, under a key nothing else of it has had: its
    /// wakes are handed out as [`Received::Io`].
    ///
    /// # Errors
    ///
    /// The error if every key has been given.
    pub(crate) fn waker(&mut self) -> io::Result<Waker> {
        Ok(Waker {
            key: self.new_key()?,
            port: Arc::clone(&self.shared.port),
        })
    }

    /// The next item or file's completion, waiting up to `timeout` for one,
    /// or what ended the wait without one: the time running out, which
    /// leaves the queue open, or the queue's end, as a port that can no longer
    /// be waited on is.
    pub fn recv_timeout(&mut self, timeout: Duration) -> Received<T> {
        self.wait(Some(timeout)).unwrap_or_else(|error| {
            log::error!(
                Category::Processes,
                %error, "a queue's port could not be waited on"
            );
            Received::Closed
        })
    }

    /// What was taken off the port and not yet handed out: the next of it,
    /// with no wait.
    pub(crate) fn next_ready(&mut self) -> Option<Received<T>> {
        Some(match self.ready.pop_front()? {
            Taken::Item(item) => Received::Item(item),
            Taken::Io(completion) => Received::Io(completion),
        })
    }

    /// Waits as [`recv_timeout`](Self::recv_timeout) does, or for ever when
    /// `timeout` is `None`.
    ///
    /// # Errors
    ///
    /// The port could not be waited on.
    pub(crate) fn wait(&mut self, timeout: Option<Duration>) -> io::Result<Received<T>> {
        // A timeout too long to be a time waits for ever.
        let deadline = timeout.and_then(|timeout| Instant::now().checked_add(timeout));
        loop {
            if let Some(next) = self.next_ready() {
                return Ok(next);
            }
            if self.closed {
                return Ok(Received::Closed);
            }
            let left = deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
            if self.shared.port.wait(&mut self.completions, left)? == 0 {
                return Ok(Received::TimedOut);
            }
            self.take_completions();
        }
    }

    /// Moves the items and completions the last wait took into `ready`, in order.
    fn take_completions(&mut self) {
        for completion in self.completions.iter() {
            match completion.key {
                ITEM_KEY => {
                    // SAFETY: an item packet's pointer is a box `send` gave
                    // up, taken off the port this once (the module's rule).
                    let item = unsafe { Box::from_raw(completion.pointer().cast::<T>()) };
                    self.ready.push_back(Taken::Item(*item));
                }
                CLOSED_KEY if self.shared.posters.load(Ordering::SeqCst) == 0 => {
                    self.closed = true;
                }
                FIRST_GIVEN_KEY.. => self.ready.push_back(Taken::Io(completion)),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod file_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// How long a test waits for an item it posted.
    const BOUND: Duration = Duration::from_secs(10);

    #[test]
    fn items_posted_from_several_threads_are_taken_in_the_order_posted() {
        let (poster, mut queue) = port_queue::<String>().expect("a queue");
        poster.send("first".to_owned()).expect("posted");
        let other = poster.clone();
        std::thread::spawn(move || other.send("second".to_owned()).expect("posted"))
            .join()
            .expect("the thread ends");
        poster.send("third".to_owned()).expect("posted");
        let taken: Vec<String> = (0..3)
            .map(|_| match queue.recv_timeout(BOUND) {
                Received::Item(item) => item,
                other @ (Received::Io(_) | Received::TimedOut | Received::Closed) => {
                    panic!("no item came: {other:?}")
                }
            })
            .collect();
        assert_eq!(taken, ["first", "second", "third"]);
        assert!(matches!(
            queue.recv_timeout(Duration::ZERO),
            Received::TimedOut
        ));
    }

    #[test]
    fn the_queue_ends_after_the_last_item_once_every_poster_has_gone() {
        let (poster, mut queue) = port_queue::<u32>().expect("a queue");
        let other = poster.clone();
        other.send(7).expect("posted");
        drop(other);
        drop(poster);
        assert!(matches!(queue.recv_timeout(BOUND), Received::Item(7)));
        assert!(matches!(queue.recv_timeout(BOUND), Received::Closed));

        // The end comes alone in its wait, which has not run out.
        let (poster, mut queue) = port_queue::<u32>().expect("a queue");
        drop(poster);
        assert!(matches!(
            queue.recv_timeout(Duration::ZERO),
            Received::Closed
        ));
    }

    /// More items than one wait takes, posted while the taker waits.
    #[test]
    fn no_item_is_lost_when_sends_race_the_waits() {
        const ITEMS: u32 = 20_000;
        let (poster, mut queue) = port_queue::<u32>().expect("a queue");
        let sender = std::thread::spawn(move || {
            for item in 0..ITEMS {
                poster.send(item).expect("sent");
            }
        });
        for item in 0..ITEMS {
            let received = queue.recv_timeout(BOUND);
            assert!(
                matches!(received, Received::Item(taken) if taken == item),
                "{item}"
            );
        }
        sender.join().expect("the sender ends");
    }

    #[test]
    fn a_send_after_the_taker_has_gone_gives_the_item_back() {
        let (poster, queue) = port_queue::<u32>().expect("a queue");
        drop(queue);
        assert!(matches!(poster.send(3), Err(Unposted::Gone(3))));
        assert_eq!(poster.post(4), Err(4));
    }

    /// Counts its drops.
    #[derive(Debug)]
    struct Counted(Arc<AtomicUsize>);

    impl Drop for Counted {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// They are dropped with the taker, though a poster remains: one may hold
    /// what answers a waiter as it is dropped.
    #[test]
    fn items_never_taken_are_dropped_with_the_queue() {
        let dropped = Arc::new(AtomicUsize::new(0));
        let (poster, queue) = port_queue::<Counted>().expect("a queue");
        poster.send(Counted(Arc::clone(&dropped))).expect("posted");
        drop(queue);
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
        drop(poster);
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
    }

    /// A refused item comes back to its sender, and a sender that cannot go on
    /// without it panics; the same post is taken once the port takes posts.
    #[test]
    fn a_refused_post_gives_its_item_back_or_panics() {
        /// An item of this test's alone, which its fault names.
        #[derive(Debug)]
        struct Marked(u32);
        let (poster, mut queue) = port_queue::<Marked>().expect("a queue");
        {
            let _refused = refused::<Marked>(2);
            assert!(matches!(
                poster.send(Marked(3)),
                Err(Unposted::Refused(Marked(3), _))
            ));
            let unwound = std::panic::AssertUnwindSafe(|| poster.post(Marked(4)));
            assert!(std::panic::catch_unwind(unwound).is_err());
        }
        poster.send(Marked(5)).expect("posted");
        assert!(matches!(
            queue.recv_timeout(BOUND),
            Received::Item(Marked(5))
        ));
    }

    /// A port that cannot be waited on is an error to a wait that returns one,
    /// and the queue's end to one that does not.
    #[test]
    fn a_failed_wait_is_returned_as_an_error() {
        let (_poster, mut queue) = over::<u32>(Port::unwaitable());
        assert!(queue.wait(None).is_err());
        assert!(matches!(
            queue.recv_timeout(Duration::ZERO),
            Received::Closed
        ));
    }
}
