//! A worker's channel, whose worker answers its thread's messages while it
//! waits for the next item: COM gives a thread in a single-threaded
//! apartment a window, and a sender to a window no one looks at waits.
//!
//! What the worker does after a wake is decided from the channel alone. An
//! item is in the channel before the wake is set, the end of the jobs is an
//! item too, and the worker looks in the channel before each wait, so no wake
//! is lost. A wake with nothing behind it, such as the second of two items
//! taken together, costs one more look.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, SendError, Sender, TryRecvError};

use verbatim_log::{self as log, Category};
use verbatim_win32::wake::Wake;

use crate::reader::shell::{Served, end_for_what_is_lost};
use crate::reader::worker::Posted;

/// The one sending end of a worker's channel, whose drop posts the end, at
/// which the worker ends once it has taken what was posted before. Nothing
/// can follow the end, since the drop takes what posts.
#[derive(Debug)]
pub struct Jobs<R: Served> {
    items: Sender<Queued<R>>,
    wake: Arc<Wake>,
}

/// An item of the channel.
#[derive(Debug)]
enum Queued<R: Served> {
    /// What was posted.
    Posted(Posted<R>),
    /// The last item, which the drop of [`Jobs`] posts.
    End,
}

/// An item whose worker had ended, kept so that what it holds is released
/// where its holder chooses.
#[derive(Debug)]
pub struct Unsent<R: Served>(#[expect(dead_code, reason = "held for its drop alone")] Queued<R>);

/// The worker's end of its channel.
#[derive(Debug)]
pub struct Inbox<R: Served> {
    items: Receiver<Queued<R>>,
    wake: Arc<Wake>,
}

/// A worker's channel.
///
/// # Errors
///
/// When Windows cannot make its event.
pub fn channel<R: Served>() -> std::io::Result<(Jobs<R>, Inbox<R>)> {
    let wake = Arc::new(Wake::new()?);
    let (sender, items) = mpsc::channel();
    let jobs = Jobs {
        items: sender,
        wake: Arc::clone(&wake),
    };
    Ok((jobs, Inbox { items, wake }))
}

impl<R: Served> Jobs<R> {
    /// Posts `posted` to the worker.
    ///
    /// # Errors
    ///
    /// The item, when the worker's end is gone.
    pub fn post(&self, posted: Posted<R>) -> Result<(), Unsent<R>> {
        self.queue(Queued::Posted(posted))
    }

    /// The one way into the channel: the item, then the wake.
    fn queue(&self, item: Queued<R>) -> Result<(), Unsent<R>> {
        self.items
            .send(item)
            .map_err(|SendError(item)| Unsent(item))?;
        self.wake.set();
        Ok(())
    }
}

impl<R: Served> Drop for Jobs<R> {
    fn drop(&mut self) {
        // A worker whose end is gone has ended, and waits for nothing.
        let _ended = self.queue(Queued::End);
    }
}

impl<R: Served> Inbox<R> {
    /// The next item posted, waited for with this thread's messages
    /// answered, or none at the end, which every item posted comes before.
    ///
    /// A wait Windows cannot make ends the reader, which Core starts again:
    /// the root would wait for ever for the answer of an item posted since.
    pub fn next(&self) -> Option<Posted<R>> {
        loop {
            match self.items.try_recv() {
                Ok(Queued::Posted(posted)) => return Some(posted),
                // A closed channel's end was taken before.
                Ok(Queued::End) | Err(TryRecvError::Disconnected) => return None,
                Err(TryRecvError::Empty) => {}
            }
            if let Err(error) = self.wake.wait_answering_messages() {
                log::defect!(
                    Category::Processes,
                    %error, "a worker could not wait for its next job; the reader ends"
                );
                end_for_what_is_lost();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;
    use std::sync::mpsc;
    use std::time::Duration;

    use verbatim_protocol::peer::FromListener;

    use super::{Inbox, channel};
    use crate::reader::worker::Posted;

    /// Whether `inbox`'s wait ends, on a thread of its own, within a bound.
    fn wakes(inbox: Inbox<FromListener>) -> bool {
        let (woke, waited) = mpsc::channel();
        std::thread::spawn(move || {
            inbox.wake.wait_answering_messages().expect("it waits");
            let _ = woke.send(());
        });
        waited.recv_timeout(Duration::from_secs(5)).is_ok()
    }

    /// A worker already waiting learns of an item, and of the end of its
    /// jobs, only from the wake: each sets it, though nobody waits yet.
    #[test]
    fn an_item_and_the_end_of_the_jobs_each_set_the_wake() {
        let (jobs, inbox) = channel().expect("a channel");
        let posted = jobs.post(Posted::Checkpoint(NonZeroU64::MIN));
        posted.expect("the inbox is held");
        assert!(wakes(inbox), "an item sets no wake");
        drop(jobs);

        let (jobs, inbox) = channel().expect("a channel");
        drop(jobs);
        assert!(wakes(inbox), "the end of the jobs sets no wake");
    }

    /// The end is an item of the channel, which a woken worker finds whether
    /// or not the channel is closed yet: a second sending end stands for a
    /// drop that has set the wake and not yet closed it.
    #[test]
    fn a_worker_that_looks_before_the_channel_is_closed_finds_the_end() {
        let (jobs, inbox) = channel::<FromListener>().expect("a channel");
        let posted = jobs.post(Posted::Checkpoint(NonZeroU64::MIN));
        posted.expect("the inbox is held");
        let unclosed = jobs.items.clone();
        drop(jobs);
        let (ends, ended) = mpsc::channel();
        std::thread::spawn(move || {
            let posted = std::iter::from_fn(|| inbox.next()).count();
            let _ = ends.send(posted);
        });
        let posted = ended.recv_timeout(Duration::from_secs(5));
        assert_eq!(posted, Ok(1), "the item, then the end");
        drop(unclosed);
    }
}
