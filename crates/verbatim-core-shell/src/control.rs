//! The control plane's requests as Core's shell takes them
//! (`books/dev/src/reference/crates/verbatim-core-shell.md`, "The control
//! plane"): each forwarded request turned once into what Core's thread
//! does with it, and each of Core's answers into the protocol's reply.

use std::time::Duration;

use verbatim_control::plane::{Answer, CoreStatus, Forwarded, Responder};
use verbatim_control::protocol::{
    self, App, AskedRequest, CommittedFocus, FocusEntry, FocusLine, HeldIds, OutpostState,
    PendingEntry, Program, ReplyPayload, ServedBy, WaitsAt,
};
use verbatim_core_rewrite::{
    Answered, Committed, DumpAnswer, DumpFailed, DumpedNode, FocusReport, HarnessNumber, Idleness,
    Outstanding, Reply, ReportedEntry, ReportedLine, Status,
};
use verbatim_model::Pid;
use verbatim_protocol::peer::{AppName, ProcessKey};
use verbatim_recording::api::MenuPosted;

/// A request the plane forwarded, as Core's thread takes it; its reply
/// token is no content of its hand-off.
#[derive(Debug, serde::Serialize)]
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
        #[serde(skip)]
        reply: Responder,
    },
    /// `DumpTree`, stepped.
    DumpTree {
        /// Whether each node's location is read.
        locations: bool,
        /// Its answer.
        #[serde(skip)]
        reply: Responder,
    },
    /// `Quit`, stepped once the keyboard hook is stopped.
    Quit,
    /// `OpenMenu`, taken between turns without stepping, as a click on
    /// the tray icon: the menu is asked to open at the pointer.
    OpenMenu(#[serde(skip)] Responder),
}

/// A read of Core's records, answered between two steps.
#[derive(Debug, serde::Serialize)]
pub enum Read {
    /// `Status`.
    Status(#[serde(skip)] Responder),
    /// `DumpFocus`.
    Focus(#[serde(skip)] Responder),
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
            Forwarded::DumpTree { locations, reply } => Self::DumpTree { locations, reply },
            Forwarded::Quit => Self::Quit,
            Forwarded::OpenMenu(reply) => Self::OpenMenu(reply),
            Forwarded::PlaneFailed(error) => return Err(error),
        })
    }
}

impl Read {
    /// Answers it from `status` and `focus`, which are read only for the
    /// request that names them.
    pub fn answer(self, status: impl FnOnce() -> Status, focus: impl FnOnce() -> FocusReport) {
        match self {
            Self::Status(reply) => reply.answer(Answer::Status(status_reply(&status()))),
            Self::Focus(reply) => {
                reply.answer(Answer::Reply(ReplyPayload::Focus(focus_reply(&focus()))));
            }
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
        Answered::Given(Idleness::NotIdle(outstanding)) => responder.answer(Answer::Reply(
            ReplyPayload::NotIdle(outstanding_reply(&outstanding)),
        )),
        // The responder's drop answers it abandoned.
        Answered::Abandoned => drop(responder),
    })
}

/// The reply token the reducer holds for a tree dump's `responder`.
#[must_use]
pub fn dump_reply(responder: Responder) -> Reply<DumpAnswer> {
    Reply::new(move |answered: Answered<DumpAnswer>| match answered {
        Answered::Given(Ok(dumped)) => responder.answer(Answer::Reply(ReplyPayload::DumpTree {
            root: node_reply(dumped.root()),
            truncated: dumped.truncated(),
            locations: dumped.locations(),
        })),
        Answered::Given(Err(failed)) => responder.answer(Answer::Error(dump_failure(&failed))),
        // The responder's drop answers it abandoned.
        Answered::Abandoned => drop(responder),
    })
}

/// Why a tree dump failed, as its error says it.
fn dump_failure(failed: &DumpFailed) -> String {
    match failed {
        DumpFailed::NoFocus => "no focus is committed".to_owned(),
        DumpFailed::NoProgram => "the focus's window has no program Verbatim could read".to_owned(),
        DumpFailed::NotRead(why) => format!("the focus's window was not walked: {why:?}"),
    }
}

fn node_reply(node: &DumpedNode) -> protocol::DumpedNode {
    protocol::DumpedNode {
        role: *node.role(),
        name: node.name().clone(),
        value: node.value().clone(),
        states: *node.states(),
        details: node.details().clone(),
        children: node.children().iter().map(node_reply).collect(),
    }
}

/// `Status`'s reply: Core's process and version, and the outposts the
/// reducer lists. The plane adds the active synthesizer.
#[must_use]
pub fn status_reply(status: &Status) -> CoreStatus {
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
    CoreStatus {
        pid: Pid(std::process::id()),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        outposts: outposts.collect(),
        ready: status.ready(),
    }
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
        waits: waits.as_ref().map(|point| WaitsAt {
            file: point.at().file().to_owned(),
            line: point.at().line(),
            column: point.at().column(),
        }),
    });
    let asked = report.asked().map(|asked| AskedRequest {
        number: asked.number().0.get(),
        program: asked.program(),
        due_ms: asked.due().map(|due| due.0 / 1_000),
    });
    let held = report.held().iter().map(|(reader, ids)| HeldIds {
        reader: reader.0.0.get(),
        ids: ids.clone(),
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
    let served_by = served_by(window.process);
    FocusEntry {
        role: *entry.role(),
        name: entry.name().clone(),
        value: entry.value().clone(),
        states: *entry.states(),
        window: window.handle.0,
        served_by,
        app: match entry.app() {
            AppName::Read(executable) => App::Read(executable.as_str().to_owned()),
            AppName::NotRead => App::NotRead,
        },
    }
}

/// The program serving a window, as the control protocol reports it.
fn served_by(process: verbatim_protocol::peer::ServedBy) -> ServedBy {
    match process {
        verbatim_protocol::peer::ServedBy::Process(ProcessKey::Run(run)) => {
            let Program { pid, created_ms } = Program::of(run);
            ServedBy::Process { pid, created_ms }
        }
        verbatim_protocol::peer::ServedBy::Process(ProcessKey::Unopenable(pid)) => {
            ServedBy::Unopenable(pid)
        }
        verbatim_protocol::peer::ServedBy::Unreadable => ServedBy::Unreadable,
        verbatim_protocol::peer::ServedBy::Plain => ServedBy::Plain,
    }
}

#[cfg(test)]
mod tests {
    use verbatim_control::plane::Forwarded;
    use verbatim_control::protocol;
    use verbatim_core_rewrite::Outstanding;
    use verbatim_model::Pid;

    use super::{Control, outstanding_reply, served_by};

    /// The plane's failure is the one forwarded item that ends Core; each
    /// request keeps what it carries.
    #[test]
    fn a_forwarded_request_is_turned_once_into_cores() {
        let failed = Control::of(Forwarded::PlaneFailed(std::io::Error::other("gone")));
        assert_eq!(failed.expect_err("it ends Core").to_string(), "gone");
        let quit = Control::of(Forwarded::Quit).expect("a request");
        assert!(matches!(quit, Control::Quit), "{quit:?}");
    }

    /// A window no program serves is reported plain, one unread as
    /// unreadable (Dickson, 2026-12-10).
    #[test]
    fn a_plain_window_is_reported_plain() {
        use verbatim_protocol::peer::ServedBy as Core;
        assert_eq!(served_by(Core::Plain), protocol::ServedBy::Plain);
        assert_eq!(served_by(Core::Unreadable), protocol::ServedBy::Unreadable);
        assert_eq!(
            served_by(Core::Process(
                verbatim_protocol::peer::ProcessKey::Unopenable(Pid(5))
            )),
            protocol::ServedBy::Unopenable(Pid(5))
        );
    }

    /// Every field of Core's outstanding work reaches its own field of the
    /// reply: each is set, and each to a value no other has.
    #[test]
    fn the_outstanding_work_is_written_field_for_field() {
        assert_eq!(
            outstanding_reply(&Outstanding::fixture()),
            protocol::Outstanding {
                awaited_input: Some(1),
                handled_input: Some(2),
                unanswered: vec![Pid(3)],
                queue: 4,
                front: Some("five".to_owned()),
                requests: 6,
                unsettled: 7,
                utterances: 8,
                dues: 9,
            }
        );
    }
}
