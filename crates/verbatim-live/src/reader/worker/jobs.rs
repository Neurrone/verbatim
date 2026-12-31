//! A worker's channel, whose worker answers its thread's messages while it
//! waits for the next item: COM gives a thread in a single-threaded
//! apartment a window, and a sender to a window no one looks at waits.
//!
//! What the worker does after a wake is decided from the channel alone. An
//! item is in the channel, or its close done, before the wake is set, and
//! the worker looks in the channel before each wait, so no wake is lost. A
//! wake with nothing behind it, such as the second of two items taken
//! together, costs one more look.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, SendError, Sender, TryRecvError};

use verbatim_log::{self as log, Category};
use verbatim_win32::wake::Wake;

use crate::reader::shell::{Served, end_for_what_is_lost};
use crate::reader::worker::Posted;

/// The sending end of a worker's channel, whose drop closes it, at which
/// the worker ends once it has taken what was posted before.
#[derive(Debug)]
pub struct Jobs<R: Served> {
    /// Dropped before `wake`, as fields are in their order, so that the
    /// worker the drop wakes finds its channel closed.
    posts: Sender<Posted<R>>,
    wake: WakesAtDrop,
}

/// The sending end's hold on the wake, set as it is dropped.
#[derive(Debug)]
struct WakesAtDrop(Arc<Wake>);

impl Drop for WakesAtDrop {
    fn drop(&mut self) {
        self.0.set();
    }
}

/// The worker's end of its channel.
#[derive(Debug)]
pub struct Inbox<R: Served> {
    posted: Receiver<Posted<R>>,
    wake: Arc<Wake>,
}

/// A worker's channel.
///
/// # Errors
///
/// When Windows cannot make its event.
pub fn channel<R: Served>() -> std::io::Result<(Jobs<R>, Inbox<R>)> {
    let wake = Arc::new(Wake::new()?);
    let (posts, posted) = mpsc::channel();
    let jobs = Jobs {
        posts,
        wake: WakesAtDrop(Arc::clone(&wake)),
    };
    Ok((jobs, Inbox { posted, wake }))
}

impl<R: Served> Jobs<R> {
    /// Posts `posted` to the worker.
    ///
    /// # Errors
    ///
    /// The item, when the worker's end is gone.
    pub fn post(&self, posted: Posted<R>) -> Result<(), Box<SendError<Posted<R>>>> {
        self.posts.send(posted).map_err(Box::new)?;
        self.wake.0.set();
        Ok(())
    }
}

impl<R: Served> Inbox<R> {
    /// The next item posted, waited for with this thread's messages
    /// answered, or none once the sending end is dropped and every item
    /// taken.
    ///
    /// A wait Windows cannot make ends the reader, which Core starts again:
    /// the root would wait for ever for the answer of an item posted since.
    pub fn next(&self) -> Option<Posted<R>> {
        loop {
            match self.posted.try_recv() {
                Ok(posted) => return Some(posted),
                Err(TryRecvError::Disconnected) => return None,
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
}
