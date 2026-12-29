//! The control plane's requests as Core's shell takes them:
//! what the plane forwards, and each of Core's answers as the protocol's reply.

use verbatim_config::gui::MenuPosted;
use verbatim_control::plane::{Answer, Broadcast, CoreStatus, Responder};
use verbatim_control::protocol::ReplyPayload;
use verbatim_core::{Answered, ForClient, Reply, Started, Status};
use verbatim_core_shell_logic::inbox;
use verbatim_live::core_shell::door::process::this_process;
use verbatim_live::core_shell::door::run::ToldAt;
use verbatim_protocol::peer::Time;
use verbatim_speech::reducer::Say;

use crate::Steps;

/// A request the plane forwarded, as Core's thread takes it; its reply
/// token is no content of its hand-off ([`inbox::Control`]).
pub type Control = inbox::Control<Responder>;

/// A read of Core's records, answered between two steps.
pub type Read = inbox::Read<Responder>;

/// Answers `read` from `reducer`'s records, read only for the request that
/// names them.
pub fn answer_read<S: Steps>(read: Read, reducer: &S) {
    match read {
        Read::Status(reply) => reply.answer(Answer::Status(status_reply(reducer.status()))),
        Read::Focus(reply) => {
            reply.answer(Answer::Reply(ReplyPayload::Focus(reducer.focus_report())));
        }
        Read::Queue(reply) => {
            reply.answer(Answer::Reply(ReplyPayload::Queue(reducer.queue_report())));
        }
    }
}

/// Answers `OpenMenu`'s `responder` with what became of its post to the
/// GUI: `Ok` once taken, an error once the GUI's loop has ended.
pub fn answer_open_menu(responder: Responder, posted: MenuPosted) {
    responder.answer(match posted {
        MenuPosted::Taken => Answer::Reply(ReplyPayload::Ok),
        MenuPosted::Ended => Answer::Error(MENU_ENDED.to_owned()),
    });
}

/// What `OpenMenu` is answered once the GUI's loop has ended.
pub const MENU_ENDED: &str = "Verbatim's menu has ended";

/// The reply token the reducer holds for `responder`: its answer or its
/// drop answers the responder once.
#[must_use]
pub fn reply<T: ForClient>(responder: Responder) -> Reply<T> {
    Reply::new(move |answered: Answered<T>| match answered {
        Answered::Given(given) => responder.answer(match given.payload() {
            Ok(payload) => Answer::Reply(payload),
            Err(why) => Answer::Error(why),
        }),
        // The responder's drop answers it abandoned.
        Answered::Abandoned => drop(responder),
    })
}

/// `Status`'s reply: Core's process and version, and the outposts the
/// reducer lists. The plane adds the active synthesizer.
#[must_use]
pub fn status_reply(status: Status) -> CoreStatus {
    let (outposts, ready) = status.into_parts();
    CoreStatus {
        pid: this_process(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        outposts,
        ready,
    }
}

/// The frame that tells speech subscribers `said` is said, stamped as it is
/// told. Its event time is its cause's, for a key or a reader's event.
#[must_use]
pub fn speech_frame(said: &Say) -> Broadcast {
    let Say { handed, measured } = said;
    let observed = measured.and_then(|measured| measured.path.cause().began().observed());
    let now = Time(ToldAt::now().micros());
    Broadcast::speech_queued(handed.id(), handed.trace(), handed.text(), observed, now)
}

/// The frame that tells event subscribers an entry started.
#[must_use]
pub fn job_frame(started: Started) -> Broadcast {
    let (trace, at, job, event, place) = started.into_parts();
    let event = event.map(|kind| kind.entry().name.to_owned());
    Broadcast::job_started(trace, at, job.to_owned(), event, place)
}
