//! The control plane's requests as Core's shell takes them
//! (`books/dev/src/reference/crates/verbatim-core-shell.md`, "The control
//! plane"): each forwarded request turned once into what Core's thread
//! does with it, and each of Core's answers into the protocol's reply.

use std::time::Duration;

use verbatim_control::plane::{Answer, Forwarded, Responder};
use verbatim_control::protocol::{
    self, App, AskedRequest, CommittedFocus, FocusEntry, FocusLine, HeldIds, OutpostState,
    PendingEntry, Program, ReplyPayload, ServedBy, StatusInfo,
};
use verbatim_core_rewrite::{
    Answered, Committed, FocusReport, HarnessNumber, Idleness, Outstanding, Reply, ReportedEntry,
    ReportedLine, Status,
};
use verbatim_model::Pid;
use verbatim_model::peer::{AppName, ProcessKey};

/// The answer to a tree dump until the rewrite's Core builds it.
pub const NO_TREE_DUMP: &str = "the tree dump is not built in the rewrite's Core yet";

/// A request the plane forwarded, as Core's thread takes it.
#[derive(Debug)]
pub enum Control {
    /// A read of Core's records between two steps.
    Read(Read),
    /// `AwaitIdle`, stepped.
    AwaitIdle {
        /// The harness's numbered key to wait for, if any.
        after: Option<HarnessNumber>,
        /// How long Core waits, on its own clock.
        within: Duration,
        /// Its answer.
        reply: Responder,
    },
    /// `DumpTree`, answered with an error until the dump is built.
    DumpTree(Responder),
    /// `Quit`, stepped once the keyboard hook is stopped.
    Quit,
}

/// A read of Core's records, answered between two steps.
#[derive(Debug)]
pub enum Read {
    /// `Status`.
    Status(Responder),
    /// `DumpFocus`.
    Focus(Responder),
}

impl Control {
    /// What the plane forwarded, or its failure, which ends Core.
    ///
    /// # Errors
    ///
    /// The plane's failed wait.
    pub fn of(forwarded: Forwarded) -> std::io::Result<Self> {
        Ok(match forwarded {
            Forwarded::Status(reply) => Self::Read(Read::Status(reply)),
            Forwarded::DumpFocus(reply) => Self::Read(Read::Focus(reply)),
            Forwarded::AwaitIdle {
                after,
                within,
                reply,
            } => Self::AwaitIdle {
                after: after.map(HarnessNumber::new),
                within,
                reply,
            },
            Forwarded::DumpTree { reply, .. } => Self::DumpTree(reply),
            Forwarded::Quit => Self::Quit,
            Forwarded::PlaneFailed(error) => return Err(error),
        })
    }
}

impl Read {
    /// Answers it from `status` and `focus`, which are read only for the
    /// request that names them.
    pub fn answer(self, status: impl FnOnce() -> Status, focus: impl FnOnce() -> FocusReport) {
        match self {
            Self::Status(reply) => reply.answer(Answer::Reply(status_reply(&status()))),
            Self::Focus(reply) => {
                reply.answer(Answer::Reply(ReplyPayload::Focus(focus_reply(&focus()))));
            }
        }
    }
}

/// The reply token the reducer holds for `responder`: its answer or its
/// drop answers the responder once.
#[must_use]
pub fn idle_reply(responder: Responder) -> Reply<Idleness> {
    Reply::new(move |answered| match answered {
        Answered::Given(Idleness::Idle) => responder.answer(Answer::Reply(ReplyPayload::Idle)),
        Answered::Given(Idleness::NotIdle(outstanding)) => responder.answer(Answer::Reply(
            ReplyPayload::NotIdle(outstanding_reply(&outstanding)),
        )),
        // The responder's drop answers it abandoned.
        Answered::Abandoned => drop(responder),
    })
}

/// `Status`'s reply: Core's process and version, and the outposts the
/// reducer lists. The plane fills in the active synthesizer.
#[must_use]
pub fn status_reply(status: &Status) -> ReplyPayload {
    let outposts = status.outposts().iter().map(|outpost| {
        let state = match outpost.state() {
            verbatim_core_rewrite::OutpostState::Starting(outpost) => {
                OutpostState::Starting { outpost }
            }
            verbatim_core_rewrite::OutpostState::Ready(outpost) => OutpostState::Ready { outpost },
            verbatim_core_rewrite::OutpostState::Restarting => OutpostState::Restarting,
        };
        protocol::OutpostStatus {
            program: Program::of(outpost.program()),
            state,
        }
    });
    ReplyPayload::Status(StatusInfo {
        pid: Pid(std::process::id()),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        active_synth: None,
        outposts: outposts.collect(),
        ready: status.ready(),
    })
}

fn outstanding_reply(outstanding: &Outstanding) -> protocol::Outstanding {
    protocol::Outstanding {
        awaited_input: outstanding.awaited_input().map(HarnessNumber::get),
        handled_input: outstanding.handled_input().map(HarnessNumber::get),
        unanswered: outstanding.unanswered().to_vec(),
        queue: outstanding.queue(),
        front: outstanding.front().map(str::to_owned),
        requests: outstanding.requests(),
        unsettled: outstanding.unsettled(),
        utterances: outstanding.utterances(),
        dues: outstanding.dues(),
    }
}

/// `DumpFocus`'s reply, in the protocol's shape.
#[must_use]
pub fn focus_reply(report: &FocusReport) -> protocol::FocusReport {
    let focus = match report.focus() {
        Committed::None => CommittedFocus::None,
        Committed::Live(commit, line) => CommittedFocus::Live {
            commit: *commit,
            line: line_reply(line),
        },
        Committed::Detached(commit, line) => CommittedFocus::Detached {
            commit: *commit,
            line: line_reply(line),
        },
    };
    let pending = report.pending().iter().map(|(job, waits)| PendingEntry {
        job: (*job).to_owned(),
        waits: waits.as_ref().map(|point| format!("{point:?}")),
    });
    let asked = report.asked().map(|asked| AskedRequest {
        number: asked.number().0.get(),
        program: asked.program(),
        due_ms: asked.due().map(|due| due.0 / 1_000),
    });
    let held = report.held().iter().map(|(reader, ids)| HeldIds {
        reader: reader.0.0.get(),
        ids: *ids,
    });
    protocol::FocusReport {
        focus,
        pending: pending.collect(),
        asked,
        held: held.collect(),
    }
}

fn line_reply(line: &ReportedLine) -> FocusLine {
    FocusLine {
        focus: entry_reply(line.focus()),
        ancestors: line.ancestors().iter().map(entry_reply).collect(),
    }
}

fn entry_reply(entry: &ReportedEntry) -> FocusEntry {
    let window = entry.window();
    let served_by = match window.process {
        verbatim_model::peer::ServedBy::Process(ProcessKey::Run(run)) => {
            ServedBy::Process(Program::of(run))
        }
        verbatim_model::peer::ServedBy::Process(ProcessKey::Unopenable(pid)) => {
            ServedBy::Unopenable(pid)
        }
        verbatim_model::peer::ServedBy::Unreadable => ServedBy::Unreadable,
    };
    FocusEntry {
        role: entry.role(),
        name: entry.name().map(str::to_owned),
        value: entry.value().map(str::to_owned),
        states: entry.states(),
        window: window.handle.0,
        served_by,
        app: match entry.app() {
            AppName::Read(executable) => App::Read(executable.as_str().to_owned()),
            AppName::NotRead => App::NotRead,
        },
    }
}

#[cfg(test)]
mod tests {
    use verbatim_control::plane::Forwarded;
    use verbatim_control::protocol;
    use verbatim_core_rewrite::Outstanding;

    use super::{Control, outstanding_reply};

    /// The plane's failure is the one forwarded item that ends Core; each
    /// request keeps what it carries.
    #[test]
    fn a_forwarded_request_is_turned_once_into_cores() {
        let failed = Control::of(Forwarded::PlaneFailed(std::io::Error::other("gone")));
        assert_eq!(failed.expect_err("it ends Core").to_string(), "gone");
        let quit = Control::of(Forwarded::Quit).expect("a request");
        assert!(matches!(quit, Control::Quit), "{quit:?}");
    }

    /// Every field of Core's outstanding work reaches the reply.
    #[test]
    fn the_outstanding_work_is_written_field_for_field() {
        assert_eq!(
            outstanding_reply(&Outstanding::default()),
            protocol::Outstanding {
                awaited_input: None,
                handled_input: None,
                unanswered: Vec::new(),
                queue: 0,
                front: None,
                requests: 0,
                unsettled: 0,
                utterances: 0,
                dues: 0,
            }
        );
    }
}
