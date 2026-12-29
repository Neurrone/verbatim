//! The control plane's requests as Core's shell takes them:
//! each forwarded request turned once into what Core's thread
//! does with it, and each of Core's answers into the protocol's reply.

use verbatim_config::gui::MenuPosted;
use verbatim_control::plane::{Answer, Broadcast, CoreFault, CoreStatus, Forwarded, Responder};
use verbatim_control::protocol::ReplyPayload;
use verbatim_core::{
    Answered, DumpAnswer, HarnessNumber, Idleness, ReloadAnswer, Reply, Started, Status,
};
use verbatim_core_shell_logic::inbox;
use verbatim_live::core_shell::door::process::this_process;
use verbatim_live::core_shell::door::run::ToldAt;
use verbatim_protocol::peer::Time;
use verbatim_speech::reducer::Say;
use verbatim_windows_calls::api::TestFault;

use crate::Steps;

/// A request the plane forwarded, as Core's thread takes it; its reply
/// token is no content of its hand-off ([`inbox::Control`]).
pub type Control = inbox::Control<Responder>;

/// A read of Core's records, answered between two steps.
pub type Read = inbox::Read<Responder>;

/// What the plane forwarded, or its failure, which ends Core.
///
/// # Errors
///
/// The plane's failed wait.
pub fn control_of(forwarded: Forwarded) -> std::io::Result<Control> {
    Ok(match forwarded {
        Forwarded::Status(reply) => Control::Read(Read::Status(reply)),
        Forwarded::DumpFocus(reply) => Control::Read(Read::Focus(reply)),
        Forwarded::DumpQueue(reply) => Control::Read(Read::Queue(reply)),
        Forwarded::AwaitIdle {
            after,
            within,
            reply,
        } => Control::AwaitIdle {
            after: after.map(HarnessNumber::new),
            within,
            reply,
        },
        Forwarded::DumpTree { locations, reply } => Control::DumpTree { locations, reply },
        Forwarded::ReloadRules { of, reply } => Control::ReloadRules { of, reply },
        Forwarded::Quit => Control::Quit,
        Forwarded::OpenMenu(reply) => Control::OpenMenu(reply),
        Forwarded::DumpRecorder(reply) => Control::DumpRecorder(reply),
        Forwarded::StartRecording {
            folder,
            video,
            reply,
        } => Control::StartRecording {
            folder,
            video,
            reply,
        },
        Forwarded::StopRecording(reply) => Control::StopRecording(reply),
        Forwarded::InjectFault(fault) => Control::InjectFault(match fault {
            CoreFault::PanicCore => TestFault::PanicCore,
            CoreFault::PanicThread => TestFault::PanicThread,
            CoreFault::Crash => TestFault::Crash,
            CoreFault::FastFail => TestFault::FastFail,
            CoreFault::Hang => TestFault::Hang,
        }),
        Forwarded::PlaneFailed(error) => return Err(error),
    })
}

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
pub fn idle_reply(responder: Responder) -> Reply<Idleness> {
    Reply::new(move |answered| match answered {
        Answered::Given(Idleness::Idle) => responder.answer(Answer::Reply(ReplyPayload::Idle)),
        Answered::Given(Idleness::NotIdle(outstanding)) => {
            responder.answer(Answer::Reply(ReplyPayload::NotIdle(outstanding)));
        }
        // The responder's drop answers it abandoned.
        Answered::Abandoned => drop(responder),
    })
}

/// The reply token the reducer holds for a tree dump's `responder`.
#[must_use]
pub fn dump_reply(responder: Responder) -> Reply<DumpAnswer> {
    Reply::new(move |answered: Answered<DumpAnswer>| match answered {
        Answered::Given(given) => {
            responder.answer(Answer::Reply(match given {
                Ok(tree) => ReplyPayload::DumpTree(tree),
                Err(why) => ReplyPayload::TreeNotDumped(why),
            }));
        }
        // The responder's drop answers it abandoned.
        Answered::Abandoned => drop(responder),
    })
}

/// The reply token the reducer holds for a reload's `responder`.
#[must_use]
pub fn reload_reply(responder: Responder) -> Reply<ReloadAnswer> {
    Reply::new(move |answered: Answered<ReloadAnswer>| match answered {
        Answered::Given(Ok(reloaded)) => {
            let (generation, modules) = reloaded.into_parts();
            responder.answer(Answer::Reply(ReplyPayload::RulesReloaded {
                generation: generation.get(),
                modules,
            }));
        }
        Answered::Given(Err(why)) => responder.answer(Answer::Error(why.to_string())),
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

#[cfg(test)]
mod tests {
    use verbatim_control::plane::{CoreFault, Forwarded};
    use verbatim_windows_calls::api::TestFault;

    use super::Control;

    /// The plane's failure is the one forwarded item that ends Core; each
    /// request keeps what it carries.
    #[test]
    fn a_forwarded_request_is_turned_once_into_cores() {
        let failed = super::control_of(Forwarded::PlaneFailed(std::io::Error::other("gone")));
        assert_eq!(failed.expect_err("it ends Core").to_string(), "gone");
        let quit = super::control_of(Forwarded::Quit).expect("a request");
        assert!(matches!(quit, Control::Quit), "{quit:?}");
        let hang = super::control_of(Forwarded::InjectFault(CoreFault::Hang)).expect("a request");
        assert!(
            matches!(hang, Control::InjectFault(TestFault::Hang)),
            "{hang:?}"
        );
    }
}
