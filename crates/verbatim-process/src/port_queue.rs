//! A queue whose every item is one packet posted to an I/O completion
//! port, which files can join too: how verbatim.exe's reducer takes its
//! inputs.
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
//! The module's rule for its `unsafe` code: a packet carrying an item is
//! made only by [`Poster::send`], from a box it gives up; no other code can
//! post to the port or join a file to it, so no file and no file's wake has
//! an item's key; and each such packet is taken off the port exactly
//! once, by [`PortQueue`] or, for those left when everything is dropped, by
//! the queue's own drop, which turns it back into the box.

use std::collections::VecDeque;
use std::io;
use std::marker::PhantomData;
use std::os::windows::io::OwnedHandle;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use verbatim_log::{self as log, Category};
use windows::Win32::System::IO::{OVERLAPPED, PostQueuedCompletionStatus};

use crate::overlapped::{Completion, Completions, Port, PortFile};

/// The key of a packet carrying an item.
const ITEM_KEY: usize = 1;

/// The key of the packet the last [`Poster`] posts as it is dropped.
const CLOSED_KEY: usize = 2;

/// The key of the first file associated, above the queue's own.
const FIRST_FILE_KEY: usize = 3;

/// How many packets one wait takes at most.
const TAKEN_PER_WAIT: usize = 64;

/// What a wait with a timeout ([`PortQueue::recv_timeout`]) came to.
#[derive(Debug)]
pub enum Received<T> {
    /// The next item.
    Item(T),
    /// A completion of an operation on one of the queue's files, or the wake
    /// its reader posted ([`PortReader::read_on`]), under the file's key.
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
    port: Port,
    /// The live [`Poster`]s; the last one dropped posts [`CLOSED_KEY`].
    posters: AtomicUsize,
    /// Cleared when the [`PortQueue`] is dropped: later sends fail.
    open: AtomicBool,
    /// The queue carries `T`s from thread to thread: sendable and
    /// shareable only when `T` may be sent.
    items: PhantomData<std::sync::Mutex<T>>,
}

impl<T> Drop for Shared<T> {
    fn drop(&mut self) {
        // Nothing posts any more, and nothing takes: the items still on the
        // port are taken here and dropped, so none leaks.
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
    /// port refuses the packet, which only a system out of memory does.
    pub fn send(&self, item: T) -> Result<(), T> {
        if !self.shared.open.load(Ordering::SeqCst) {
            return Err(item);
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
        if posted.is_ok() {
            return Ok(());
        }
        // SAFETY: the packet was not posted, so the box was never given up.
        Err(*unsafe { Box::from_raw(item) })
    }

    /// Whether the [`PortQueue`] is still there to take items: after a
    /// [`send`](Self::send) that gave its item back, true means the port
    /// refused the packet, and a later send may succeed; false, that the
    /// taker has gone.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.shared.open.load(Ordering::SeqCst)
    }
}

/// The taking end: one thread waits on the port and takes the items in
/// the order they were posted.
pub struct PortQueue<T> {
    shared: Arc<Shared<T>>,
    completions: Completions,
    /// What was taken off the port and not yet handed out, in order.
    ready: VecDeque<Taken<T>>,
    /// The key the next associated file takes; never used twice.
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

impl<T> Drop for PortQueue<T> {
    fn drop(&mut self) {
        self.shared.open.store(false, Ordering::SeqCst);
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
    let shared = Arc::new(Shared {
        port: Port::new()?,
        posters: AtomicUsize::new(1),
        open: AtomicBool::new(true),
        items: PhantomData,
    });
    Ok((
        Poster {
            shared: Arc::clone(&shared),
        },
        PortQueue {
            shared,
            completions: Completions::with_capacity(TAKEN_PER_WAIT),
            ready: VecDeque::new(),
            next_key: FIRST_FILE_KEY,
            closed: false,
        },
    ))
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
        let key = self.next_key;
        self.next_key = key
            .checked_add(1)
            .ok_or_else(|| io::Error::other("every port key has been given"))?;
        self.shared.port.associate(file, key)
    }

    /// Posts a wake under `file`'s key, behind everything posted before it.
    ///
    /// # Errors
    ///
    /// Returns the error if the port refuses it, or if the key is none this
    /// queue gave a file: another port's file may have the key of an item,
    /// whose packet carries a box (the module's rule).
    pub(crate) fn wake(&self, file: &PortFile) -> io::Result<()> {
        if !(FIRST_FILE_KEY..self.next_key).contains(&file.key()) {
            return Err(io::Error::other("a wake for a file of another port"));
        }
        self.shared.port.post(file.key())
    }

    /// The next item, waiting for one as long as it takes; `None` once
    /// every [`Poster`] has gone and every item has been taken. For a queue
    /// with no files: a file's completion is passed over as a defect.
    pub fn recv(&mut self) -> Option<T> {
        self.next_item(None)
    }

    /// The next item or file's completion, waiting up to `timeout` for one,
    /// or what ended the wait without one: the time running out, which
    /// leaves the queue open, or the queue's end.
    pub fn recv_timeout(&mut self, timeout: Duration) -> Received<T> {
        // A timeout too long to be a time waits for ever.
        self.next(Instant::now().checked_add(timeout))
    }

    /// The next item if one is already on the port, without waiting: a
    /// zero-timeout dequeue. For a queue with no files, as
    /// [`recv`](Self::recv) is.
    pub fn try_recv(&mut self) -> Option<T> {
        self.next_item(Some(Instant::now()))
    }

    /// The next item of a queue with no files, waiting until `deadline`, or
    /// for ever when `None`.
    fn next_item(&mut self, deadline: Option<Instant>) -> Option<T> {
        loop {
            match self.next(deadline) {
                Received::Item(item) => return Some(item),
                Received::Io(completion) => log::defect!(
                    Category::Processes,
                    key = completion.key,
                    "a file's completion came to a wait for items alone"
                ),
                Received::TimedOut | Received::Closed => return None,
            }
        }
    }

    /// The next item or completion, waiting until `deadline`, or for ever when `None`.
    fn next(&mut self, deadline: Option<Instant>) -> Received<T> {
        loop {
            match self.ready.pop_front() {
                Some(Taken::Item(item)) => return Received::Item(item),
                Some(Taken::Io(completion)) => return Received::Io(completion),
                None => {}
            }
            if self.closed {
                return Received::Closed;
            }
            let timeout =
                deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
            match self.shared.port.wait(&mut self.completions, timeout) {
                Ok(0) => return Received::TimedOut,
                Ok(_) => self.take_completions(),
                Err(error) => {
                    log::error!(
                        Category::Processes,
                        %error, "a queue's port could not be waited on"
                    );
                    return Received::Closed;
                }
            }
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
                FIRST_FILE_KEY.. => self.ready.push_back(Taken::Io(completion)),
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
        assert_eq!(queue.try_recv(), None);
    }

    #[test]
    fn the_queue_ends_after_the_last_item_once_every_poster_has_gone() {
        let (poster, mut queue) = port_queue::<u32>().expect("a queue");
        let other = poster.clone();
        other.send(7).expect("posted");
        drop(other);
        drop(poster);
        assert_eq!(queue.recv(), Some(7));
        assert_eq!(queue.recv(), None);
    }

    #[test]
    fn a_wait_that_runs_out_is_told_from_the_queue_ending() {
        let (poster, mut queue) = port_queue::<u32>().expect("a queue");
        assert!(matches!(
            queue.recv_timeout(Duration::ZERO),
            Received::TimedOut
        ));
        drop(poster);
        assert!(matches!(
            queue.recv_timeout(Duration::ZERO),
            Received::Closed
        ));
    }

    #[test]
    fn a_send_after_the_taker_has_gone_gives_the_item_back() {
        let (poster, queue) = port_queue::<u32>().expect("a queue");
        drop(queue);
        assert_eq!(poster.send(3), Err(3));
    }

    /// Counts its drops.
    #[derive(Debug)]
    struct Counted(Arc<AtomicUsize>);

    impl Drop for Counted {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn items_never_taken_are_dropped_with_the_queue() {
        let dropped = Arc::new(AtomicUsize::new(0));
        let (poster, queue) = port_queue::<Counted>().expect("a queue");
        poster.send(Counted(Arc::clone(&dropped))).expect("posted");
        drop(queue);
        drop(poster);
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
    }
}
