//! The speech queue thread's inbox: every event the queue thread takes, from the
//! manager, [`SpeechControl`](crate::SpeechControl), the settings host,
//! the synth thread and the mixer's playback listener, is posted to one
//! inbox, first in, first out across posters, so a key's cancel and every
//! utterance keep the one order the key fence depends on.
//!
//! The inbox is two traits, so that the application can give the queue a
//! completion port, whose post takes no lock and never waits: the keyboard
//! hook's thread cancels speech through it on every key. This crate's own
//! tests use [`channel_inbox`], correct where no hook thread posts.

use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender, unbounded};

use verbatim_recording::recorder::{Carrier, Hands, Recorder, Stamped, carrier};

use crate::manager::QueueEvent;

/// One event for the speech queue thread, opaque outside this crate,
/// stamped: by the `send` line its poster writes, or, from the keyboard
/// hook, which writes no line, by its key's number and its place among
/// that key's posts.
pub struct QueueItem(pub(crate) Stamped<QueueEvent>);

impl QueueItem {
    /// A key press's cancel, for key press `key` (its key sequence
    /// number): it cancels current and queued speech, and ends a pause,
    /// and speech an earlier key press caused that reaches the manager
    /// after this cancel ends cancelled, unspoken, as it would have had it
    /// come first. A key press cancels at once, while what the press
    /// before it caused may still be on its way; NVDA runs a key's cancel
    /// in order behind the earlier keys' scripts
    /// (`nvda/source/inputCore.py` 584 to 612, `executeGesture`;
    /// `nvda/source/scriptHandler.py` 242 to 253, `queueScript`), and this
    /// keeps that order
    /// without making the cancel wait. The keyboard hook posts it to the
    /// queue's completion port itself.
    /// It is the hook's post number `place` of the key, stamped by `hook`.
    #[must_use]
    pub fn cancel_through(
        hook: Carrier<carrier::Hook>,
        key: verbatim_model::KeySeq,
        place: u32,
    ) -> Self {
        Self(hook.stamp(key.get(), place, QueueEvent::Cancel(Some(key))))
    }

    /// Shift's toggle: pauses speech where it is, or resumes it when
    /// paused. It is the hook's post number `place` of key `key`, stamped by
    /// `hook`.
    #[must_use]
    pub fn toggle_pause(
        hook: Carrier<carrier::Hook>,
        key: verbatim_model::KeySeq,
        place: u32,
    ) -> Self {
        Self(hook.stamp(key.get(), place, QueueEvent::TogglePause))
    }

    /// The key a key press's cancel names
    /// ([`SpeechControl::cancel_through`](crate::SpeechControl::cancel_through)),
    /// `None` for any other event: for a test that reads what was posted.
    #[must_use]
    pub fn cancels_through(&self) -> Option<verbatim_model::KeySeq> {
        match self.0.item() {
            QueueEvent::Cancel(key) => *key,
            QueueEvent::Speak(..)
            | QueueEvent::ApplySetting { .. }
            | QueueEvent::Commit
            | QueueEvent::Revert
            | QueueEvent::SwitchSynth { .. }
            | QueueEvent::Settle(_)
            | QueueEvent::SynthFinished
            | QueueEvent::TogglePause
            | QueueEvent::Drop(_)
            | QueueEvent::Ended(..)
            | QueueEvent::AfterQueued(_)
            | QueueEvent::Shutdown => None,
        }
    }

    /// The utterance an item speaks, `None` for any other event: the
    /// subject of a fault point that refuses an utterance's post.
    #[must_use]
    pub fn speaks(&self) -> Option<verbatim_model::UtteranceId> {
        match self.0.item() {
            QueueEvent::Speak(id, ..) => Some(*id),
            QueueEvent::ApplySetting { .. }
            | QueueEvent::Commit
            | QueueEvent::Revert
            | QueueEvent::SwitchSynth { .. }
            | QueueEvent::Settle(_)
            | QueueEvent::SynthFinished
            | QueueEvent::Cancel(_)
            | QueueEvent::TogglePause
            | QueueEvent::Drop(_)
            | QueueEvent::Ended(..)
            | QueueEvent::AfterQueued(_)
            | QueueEvent::Shutdown => None,
        }
    }
}

/// Where the speech queue thread's events are posted, from any thread.
pub trait SpeechInbox: Send + Sync {
    /// Posts `item` behind everything posted before it, from any thread.
    /// Never waits.
    ///
    /// # Errors
    ///
    /// Gives `item` back when the queue can no longer take it: the queue
    /// thread has gone, or the inbox refused it.
    fn post(&self, item: QueueItem) -> Result<(), QueueItem>;

    /// Whether the queue thread still takes what is posted: after a
    /// [`post`](Self::post) that gave its item back, true means the inbox
    /// refused it for now, and a later post may succeed; false means the
    /// queue thread's end has gone.
    fn is_open(&self) -> bool;

    /// The process's recorder, which each post is written to as a `send`
    /// line and the queue thread's take as its `take` line.
    fn recorder(&self) -> &'static Recorder;
}

/// The speech queue thread's end of its inbox.
pub trait SpeechInboxTaker: Send {
    /// Waits for the next item, in the order posted; `None` once nothing
    /// more can come.
    fn take(&mut self) -> Option<QueueItem>;
}

/// An inbox on an unbounded channel. Its post takes the channel's lock to
/// wake the waiting queue thread, so it is for a speech pipeline no
/// keyboard hook posts to, such as a test's.
#[must_use]
pub fn channel_inbox(
    recorder: &'static Recorder,
) -> (Arc<dyn SpeechInbox>, Box<dyn SpeechInboxTaker>) {
    let (sender, receiver) = unbounded();
    (
        Arc::new(ChannelInbox(sender, recorder)),
        Box::new(ChannelTaker(receiver)),
    )
}

/// [`channel_inbox`]'s posting end.
struct ChannelInbox(Sender<QueueItem>, &'static Recorder);

impl SpeechInbox for ChannelInbox {
    fn post(&self, item: QueueItem) -> Result<(), QueueItem> {
        self.0.send(item).map_err(|error| error.0)
    }

    /// Always true: a channel inbox cannot see its taker go.
    fn is_open(&self) -> bool {
        true
    }

    fn recorder(&self) -> &'static Recorder {
        self.1
    }
}

/// [`channel_inbox`]'s taking end.
struct ChannelTaker(Receiver<QueueItem>);

impl SpeechInboxTaker for ChannelTaker {
    fn take(&mut self) -> Option<QueueItem> {
        self.0.recv().ok()
    }
}

/// Posts `event` to `inbox`, its `send` line written by `by`, giving it back
/// when it was refused.
pub(crate) fn post(
    inbox: &dyn SpeechInbox,
    event: QueueEvent,
    by: &impl Hands,
) -> Result<(), QueueEvent> {
    inbox
        .post(QueueItem(by.send(event)))
        .map_err(|item| by.refused(item.0))
}

/// Posts `event` to `inbox` from outside a turn, as [`post`] does: from a
/// thread of speech's own, or the settings dialog's.
pub(crate) fn post_outside(inbox: &dyn SpeechInbox, event: QueueEvent) -> Result<(), QueueEvent> {
    post(
        inbox,
        event,
        &Carrier::<carrier::Inbox>::of(inbox.recorder()),
    )
}

#[cfg(test)]
mod tests {
    use verbatim_model::KeySeq;
    use verbatim_recording::recorder::{Carrier, Stamp, unrecorded};

    use super::QueueItem;

    /// A key's cancel and Shift's toggle are stamped by the key's number
    /// and the post's place among that key's posts; only the cancel names
    /// the key it cancels through, and neither speaks.
    #[test]
    fn a_keys_posts_are_stamped_by_the_key_and_only_its_cancel_names_it() {
        let key = KeySeq::new(12);
        let hook = Carrier::of(unrecorded());
        let cancel = QueueItem::cancel_through(hook, key, 1);
        assert_eq!(cancel.0.stamp(), Stamp::Key { seq: 12, place: 1 });
        assert_eq!(cancel.cancels_through(), Some(key));
        assert_eq!(cancel.speaks(), None);
        let toggle = QueueItem::toggle_pause(hook, key, 2);
        assert_eq!(toggle.0.stamp(), Stamp::Key { seq: 12, place: 2 });
        assert_eq!(toggle.cancels_through(), None);
        assert_eq!(toggle.speaks(), None);
    }
}
