//! NVDA's `processDesktopSwitchWinEvent` (`IAccessibleHandler/__init__.py` 786
//! to 813), the job a drained desktop switch becomes, joined at the front.

use std::time::Duration;

use verbatim_model::Message;

use super::queue_object_with_focus;
use crate::core::NotSend;
use crate::machinery::commands_and_events::speech::Span;
use crate::machinery::cx::Cx;
use crate::machinery::jobs::failure::GaveUp;
use crate::machinery::jobs::queue::{Entry, Running};
use crate::machinery::jobs::tickets::Ticket;
use crate::machinery::reducer::Shared;
use crate::machinery::reducer::started::About;

/// How long after a return to the user's desktop the focus is read, NVDA's
/// `callLater(200, _handleUserDesktop)`.
const RETURN_DELAY: Duration = Duration::from_millis(200);

/// The input desktop's record: the return to the user's desktop.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct DesktopReturn {
    due: Return,
    _not_send: NotSend,
}

/// The return to the user's desktop.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
enum Return {
    /// No return waits.
    #[default]
    Idle,
    /// The return's read of the focus is due; a second return replaces it.
    /// Held for its drop, which cancels the due.
    Due(Ticket),
}

/// A desktop switch's job, and the return's.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Job(Kind);

#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Kind {
    /// The input desktop changed: to the user's when it opens.
    Switched { user: bool },
    /// The return's due ran.
    Returned,
}

impl Job {
    /// The job of a desktop switch, after which the input desktop is the
    /// user's when `input_desktop_open`.
    pub(in crate::machinery) const fn switched(input_desktop_open: bool) -> Self {
        Self(Kind::Switched {
            user: input_desktop_open,
        })
    }
}

impl From<Job> for crate::features::Job {
    fn from(job: Job) -> Self {
        Self::Desktop(job)
    }
}

impl Entry for Job {
    fn name(&self) -> &'static str {
        match self.0 {
            Kind::Switched { .. } => "desktop switch",
            Kind::Returned => "desktop return",
        }
    }

    fn about(&self) -> About {
        About::NOTHING
    }

    fn run(self, cx: Cx) -> Running {
        match self.0 {
            Kind::Switched { user } => Box::pin(async move {
                switched(cx, user);
                Ok(())
            }),
            Kind::Returned => Box::pin(returned(cx)),
        }
    }
}

/// The return's job, which its due queues.
const fn returned_job() -> Job {
    Job(Kind::Returned)
}

/// `processDesktopSwitchWinEvent`: back on the user's desktop, the focus is
/// read 200 ms later, a second return within them replacing the first's
/// due; on another, speech is cut and "Secure Desktop" said, as
/// `_handleSecureDesktopChange` does.
// TODO(port): the secure desktop's sleeping focus, a case beside the
// committed one (the secure screens phase); and NVDA's priority `NOW` for the
// message, once speech has priorities.
fn switched(mut cx: Cx, user: bool) {
    if user {
        cx.queue_after(RETURN_DELAY, returned_job)
            .keep(|core, ticket| core.desktop.due = Return::Due(ticket));
    } else {
        cx.with(true, Shared::stop_all_speech);
        cx.say([Span::message(Message::SecureDesktop)]);
    }
}

/// `_handleUserDesktop`: the object with the focus queued as a focus, with
/// no repeat test, whatever was committed since the return.
async fn returned(mut cx: Cx) -> Result<(), GaveUp> {
    cx.with(false, |shared| shared.core.desktop.due = Return::Idle);
    queue_object_with_focus(&mut cx).await;
    Ok(())
}
