//! The control plane's requests as Core's shell takes them
//! (`books/dev/src/reference/crates/verbatim-core-shell.md`, "The control
//! plane"): each forwarded request turned once into what Core's thread
//! does with it, and each of Core's answers into the protocol's reply.

use verbatim_control::plane::{Answer, Broadcast, CoreStatus, Forwarded, Responder};
use verbatim_control::protocol::{
    self, AncestryEntry, AskedRequest, CommittedFocus, EventPlace, FocusAncestry, FocusEntry,
    HeldIds, OutpostState, PendingEntry, ReplyPayload, WaitsAt,
};
use verbatim_core_rewrite::{
    Answered, Committed, DumpAnswer, DumpFailed, DumpedNode, FocusReport, HarnessNumber, Idleness,
    Outstanding, Reply, ReportedAncestry, ReportedEntry, Started, StartedPlace, Status,
};
use verbatim_core_shell_logic::inbox;
use verbatim_live::core_shell::door::process::this_process;
use verbatim_windows_calls::api::MenuPosted;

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
        Forwarded::Quit => Control::Quit,
        Forwarded::OpenMenu(reply) => Control::OpenMenu(reply),
        Forwarded::PlaneFailed(error) => return Err(error),
    })
}

/// Answers `read` from `status` and `focus`, which are read only for the
/// request that names them.
pub fn answer_read(
    read: Read,
    status: impl FnOnce() -> Status,
    focus: impl FnOnce() -> FocusReport,
) {
    match read {
        Read::Status(reply) => reply.answer(Answer::Status(status_reply(&status()))),
        Read::Focus(reply) => {
            reply.answer(Answer::Reply(ReplyPayload::Focus(focus_reply(&focus()))));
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
            program: outpost.program(),
            state,
        }
    });
    CoreStatus {
        pid: this_process(),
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

/// The frame that tells event subscribers an entry started.
#[must_use]
pub fn event_frame(started: &Started) -> Broadcast {
    let place = match started.place() {
        StartedPlace::Window { program, window } => EventPlace::Window { program, window },
        StartedPlace::Program(program) => EventPlace::Program(program),
        StartedPlace::WindowUnread { program, why } => EventPlace::WindowUnread { program, why },
        StartedPlace::Nowhere => EventPlace::Nowhere,
    };
    let event = started.event().map(|kind| kind.entry().name.to_owned());
    let job = started.job().to_owned();
    Broadcast::event(started.trace(), started.at(), job, event, place)
}

/// `DumpFocus`'s reply, in the protocol's shape.
#[must_use]
pub fn focus_reply(report: &FocusReport) -> protocol::FocusReport {
    let focus = match report.focus() {
        Committed::None => CommittedFocus::None,
        Committed::Live(commit, ancestry) => CommittedFocus::Live {
            commit: *commit,
            ancestry: ancestry_reply(ancestry),
        },
        Committed::Detached(commit, ancestry) => CommittedFocus::Detached {
            commit: *commit,
            ancestry: ancestry_reply(ancestry),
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
        number: asked.number(),
        program: asked.program(),
        due: asked.due(),
    });
    let held = report.held().iter().map(|(reader, ids)| HeldIds {
        reader: *reader,
        ids: ids.clone(),
    });
    protocol::FocusReport {
        focus,
        pending: pending.collect(),
        asked,
        held: held.collect(),
    }
}

fn ancestry_reply(ancestry: &ReportedAncestry) -> FocusAncestry {
    FocusAncestry {
        focus: FocusEntry {
            entry: entry_reply(ancestry.focus().entry()),
            value: ancestry.focus().value().clone(),
        },
        ancestors: ancestry.ancestors().iter().map(entry_reply).collect(),
    }
}

fn entry_reply(entry: &ReportedEntry) -> AncestryEntry {
    let window = entry.window();
    AncestryEntry {
        role: *entry.role(),
        name: entry.name().clone(),
        states: *entry.states(),
        window: window.handle,
        served_by: window.process,
        app: entry.app().clone(),
    }
}

#[cfg(test)]
mod tests {
    use verbatim_control::plane::Forwarded;
    use verbatim_control::protocol;
    use verbatim_control::protocol::{
        AncestryEntry, AskedRequest, CommittedFocus, FocusAncestry, FocusEntry, HeldIds,
        PendingEntry, WaitsAt,
    };
    use verbatim_core_rewrite::{Committed, FocusReport, Outstanding, ReportedAncestry};
    use verbatim_model::{Pid, Role, State, StateSet, WindowHandle};
    use verbatim_protocol::peer::{
        AppFailure, AppName, Id, Keeper, PeerGeneration, ProcessKey, ProcessRun, RequestNumber,
        ServedBy, Time,
    };

    use super::{Control, focus_reply, outstanding_reply};

    /// The plane's failure is the one forwarded item that ends Core; each
    /// request keeps what it carries.
    #[test]
    fn a_forwarded_request_is_turned_once_into_cores() {
        let failed = super::control_of(Forwarded::PlaneFailed(std::io::Error::other("gone")));
        assert_eq!(failed.expect_err("it ends Core").to_string(), "gone");
        let quit = super::control_of(Forwarded::Quit).expect("a request");
        assert!(matches!(quit, Control::Quit), "{quit:?}");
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
                unanswered: vec![Pid::of::<3>()],
                queue: 4,
                front: Some("five".to_owned()),
                requests: 6,
                unsettled: 7,
                utterances: 8,
                dues: 9,
            }
        );
    }
    /// [`ReportedAncestry::fixture`] in the protocol's shape.
    fn ancestry() -> FocusAncestry {
        FocusAncestry {
            focus: FocusEntry {
                entry: AncestryEntry {
                    role: Ok(Some(Role::Button)),
                    name: Ok(Some("the focus's name".to_owned())),
                    states: Ok(Some(StateSet::new().with(State::Focused))),
                    window: WindowHandle::of::<10>(),
                    served_by: ServedBy::Process(ProcessKey::Run(ProcessRun {
                        pid: Pid::of::<11>(),
                        created: 12,
                    })),
                    app: AppName::of("the focus's app"),
                },
                value: Ok(Some("the focus's value".to_owned())),
            },
            ancestors: vec![
                AncestryEntry {
                    role: Ok(Some(Role::Pane)),
                    name: Ok(Some("the parent's name".to_owned())),
                    states: Ok(Some(StateSet::new().with(State::Focusable))),
                    window: WindowHandle::of::<13>(),
                    served_by: ServedBy::Process(ProcessKey::Unopenable(Pid::of::<14>())),
                    app: AppName::of("the parent's app"),
                },
                AncestryEntry {
                    role: Err(AppFailure::TimedOut),
                    name: Err(AppFailure::Unreadable),
                    states: Ok(None),
                    window: WindowHandle::of::<15>(),
                    served_by: ServedBy::Plain,
                    app: AppName::NotRead,
                },
            ],
        }
    }

    /// Every field of Core's focus report reaches its own field of the
    /// reply, whichever way the focus is committed: each is set, and each to
    /// a value no other has.
    #[test]
    fn the_focus_report_is_written_field_for_field() {
        let number = |number| RequestNumber(std::num::NonZeroU64::new(number).expect("not 0"));
        let id = |number| Id::mint(Keeper::Root, number);
        for (committed, focus) in [
            (Committed::None, CommittedFocus::None),
            (
                Committed::Live(1, ReportedAncestry::fixture()),
                CommittedFocus::Live {
                    commit: 1,
                    ancestry: ancestry(),
                },
            ),
            (
                Committed::Detached(2, ReportedAncestry::fixture()),
                CommittedFocus::Detached {
                    commit: 2,
                    ancestry: ancestry(),
                },
            ),
        ] {
            let held = vec![
                (PeerGeneration(number(35)), vec![id(36), id(37)]),
                (PeerGeneration(number(39)), vec![id(40)]),
            ];
            let report = FocusReport::fixture(committed, held);
            let waits = report.pending()[0].1.expect("the front waits").at();
            assert_ne!(waits.line(), waits.column(), "a swap would show");
            assert_eq!(
                focus_reply(&report),
                protocol::FocusReport {
                    focus,
                    pending: vec![
                        PendingEntry {
                            job: "the front".to_owned(),
                            waits: Some(WaitsAt {
                                file: waits.file().to_owned(),
                                line: waits.line(),
                                column: waits.column(),
                            }),
                        },
                        PendingEntry {
                            job: "the next".to_owned(),
                            waits: None,
                        },
                    ],
                    asked: Some(AskedRequest {
                        number: number(31),
                        program: Some(Pid::of::<32>()),
                        due: Some(Time(33)),
                    }),
                    held: vec![
                        HeldIds {
                            reader: PeerGeneration(number(35)),
                            ids: vec![id(36), id(37)],
                        },
                        HeldIds {
                            reader: PeerGeneration(number(39)),
                            ids: vec![id(40)],
                        },
                    ],
                }
            );
        }
    }
}
