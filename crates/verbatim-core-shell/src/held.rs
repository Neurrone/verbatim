//! Held work, which another program can hold for as long as that one hangs
//! (`verbatim_core::HeldWork`), each piece on a short-lived thread of its own. Core's job
//! waits for it until the user leaves, and the thread then waits alone.
//!
//! Its one answer is its reply token: what the work gave, or that it failed, when the
//! token is dropped unanswered, as by work that failed or a thread that could not start.
//! A panic of the thread ends Core, as any does, and answers nothing.

use std::io::Error;

use verbatim_core::{Held, HeldDone, HeldWork, Posted};
use verbatim_core_shell_logic::act::Written;
use verbatim_core_shell_logic::held;
use verbatim_live::core_shell::door::held::clipboard::clipboard;
use verbatim_log::{self as log, Category, SpanKind};
use verbatim_protocol::peer::RequestNumber;
use verbatim_recording::recorder::Carrier;
use verbatim_recording::threads;
use verbatim_windows_calls::api::LiveTurns;

use crate::shell::{Item, OutsideInbox};
use crate::short_lived;

/// Does `work`, which its `line` hands to its thread, answering on `inbox`.
pub(crate) fn start(work: HeldWork, line: Written, inbox: OutsideInbox) {
    let recorder = inbox.recorder();
    let does = move |work| {
        let turns = LiveTurns::of_thread(verbatim_live::System, Carrier::of(recorder));
        let Ok(mut turns) = turns else {
            return Err(Error::other("the thread has its turns already"));
        };
        let Ok(done) = held::does(&mut turns, &mut clipboard(recorder), line.hands(work));
        done.map_err(Error::from_raw_os_error)
    };
    start_by(does, work, inbox);
}

/// [`start`], by `does`.
pub(crate) fn start_by(
    does: impl FnOnce(Held) -> Result<HeldDone, Error> + Send + 'static,
    work: HeldWork,
    inbox: OutsideInbox,
) {
    let (request, trace, work) = work.into_parts();
    let reply = Reply::new(inbox, request);
    short_lived::start(threads::HELD_WORK, move || {
        log::under(SpanKind::Effect, trace, || match does(work) {
            Ok(done) => reply.done(done),
            Err(error) => {
                log::warning!(
                    Category::Processes,
                    ?request, %error, "work that another program can hold failed"
                );
            }
        });
    });
}

/// A piece of held work's one answer: what it gave, or a failure when it is dropped
/// unanswered.
pub(crate) struct Reply {
    /// Where it answers, and the work's number: taken by the answer, so that the drop
    /// answers only an unanswered reply.
    answer: Option<(OutsideInbox, RequestNumber)>,
}

impl Reply {
    pub(crate) const fn new(inbox: OutsideInbox, request: RequestNumber) -> Self {
        Self {
            answer: Some((inbox, request)),
        }
    }

    fn done(mut self, done: HeldDone) {
        self.give(Some(done));
    }

    fn give(&mut self, done: Option<HeldDone>) {
        if let Some((inbox, request)) = self.answer.take() {
            inbox.send(Item::Posted(Posted::Worked { request, done }));
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        self.give(None);
    }
}
