//! The control plane's requests as Core's shell takes them:
//! each forwarded request turned once into what Core's thread
//! does with it, and each of Core's answers into the protocol's reply.

use verbatim_control::plane::{Answer, Broadcast, CoreFault, CoreStatus, Forwarded, Responder};
use verbatim_control::protocol::{
    self, AncestryEntry, AskedOf, AskedRequest, CommittedFocus, DumpEnd, DumpedProperties,
    FocusAncestry, FocusEntry, HeldIds, JobPlace, Location, OutpostState, PendingEntry,
    QueueReport, ReplyPayload, TreeDump, TreeNotDumped, WaitsAt,
};
use verbatim_core_rewrite::{
    Address, Answered, Committed, DumpAnswer, DumpFailed, DumpedNode, HarnessNumber, Idleness,
    Outstanding, Reply, ReportedAncestry, ReportedEntry, Started, StartedPlace, Status,
};
use verbatim_core_shell_logic::inbox;
use verbatim_live::core_shell::door::process::this_process;
use verbatim_live::core_shell::door::run::ToldAt;
use verbatim_protocol::peer::Time;
use verbatim_speech::reducer::Say;
use verbatim_windows_calls::api::{MenuPosted, TestFault};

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
            let focus = focus_reply(&reducer.focus_report());
            reply.answer(Answer::Reply(ReplyPayload::Focus(focus)));
        }
        Read::Queue(reply) => {
            let queue = queue_reply(reducer.queue_report());
            reply.answer(Answer::Reply(ReplyPayload::Queue(queue)));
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
            ReplyPayload::NotIdle(outstanding_reply(outstanding)),
        )),
        // The responder's drop answers it abandoned.
        Answered::Abandoned => drop(responder),
    })
}

/// The reply token the reducer holds for a tree dump's `responder`.
#[must_use]
pub fn dump_reply(responder: Responder) -> Reply<DumpAnswer> {
    Reply::new(move |answered: Answered<DumpAnswer>| match answered {
        Answered::Given(given) => {
            responder.answer(Answer::Reply(dump_payload(given)));
        }
        // The responder's drop answers it abandoned.
        Answered::Abandoned => drop(responder),
    })
}

/// A tree dump's answer, as the protocol says it.
fn dump_payload(given: DumpAnswer) -> ReplyPayload {
    match given {
        Ok(dumped) => {
            let (root, end) = dumped.into_parts();
            let end = match end {
                verbatim_core_rewrite::DumpEnd::Whole => DumpEnd::Whole,
                verbatim_core_rewrite::DumpEnd::Paused(why) => DumpEnd::Paused(why),
                verbatim_core_rewrite::DumpEnd::Stopped(why) => DumpEnd::Stopped(why),
            };
            ReplyPayload::DumpTree(TreeDump {
                root: node_reply(root),
                end,
            })
        }
        Err(failed) => ReplyPayload::TreeNotDumped(match failed {
            DumpFailed::NoFocus => TreeNotDumped::NoFocus,
            DumpFailed::NoProgram => TreeNotDumped::NoProgram,
            DumpFailed::NotRead(why) => TreeNotDumped::NotRead(why),
        }),
    }
}

fn node_reply(node: DumpedNode) -> protocol::DumpedNode {
    let children = |children: Vec<DumpedNode>| children.into_iter().map(node_reply).collect();
    match node {
        DumpedNode::Uia {
            properties,
            cell,
            table_counts,
            children: under,
        } => protocol::DumpedNode::Uia {
            properties: properties_reply(properties),
            cell,
            table_counts,
            children: children(under),
        },
        DumpedNode::Msaa {
            properties,
            children: under,
        } => protocol::DumpedNode::Msaa {
            properties: properties_reply(properties),
            children: children(under),
        },
        DumpedNode::Ia2 {
            properties,
            children: under,
        } => protocol::DumpedNode::Ia2 {
            properties: properties_reply(properties),
            children: children(under),
        },
    }
}

/// A dumped node's reads, each field named so that one Core adds does not
/// compile until it is written here.
fn properties_reply(properties: verbatim_core_rewrite::DumpedProperties) -> DumpedProperties {
    let (
        role,
        name,
        value,
        states,
        description,
        keyboard_shortcut,
        position_in_set,
        set_size,
        level,
        class_name,
        location,
    ) = properties.into_parts();
    DumpedProperties {
        role,
        name,
        value,
        states,
        description,
        keyboard_shortcut,
        position_in_set,
        set_size,
        level,
        class_name,
        location: match location {
            verbatim_core_rewrite::Location::NotAsked => Location::NotAsked,
            verbatim_core_rewrite::Location::Read(read) => Location::Read(read),
        },
    }
}

/// `Status`'s reply: Core's process and version, and the outposts the
/// reducer lists. The plane adds the active synthesizer.
#[must_use]
pub fn status_reply(status: Status) -> CoreStatus {
    let (outposts, ready) = status.into_parts();
    let outposts = outposts.into_iter().map(|outpost| {
        let (program, state) = outpost.into_parts();
        let state = match state {
            verbatim_core_rewrite::OutpostState::Starting(outpost) => {
                OutpostState::Starting { outpost }
            }
            verbatim_core_rewrite::OutpostState::Ready(outpost) => OutpostState::Ready { outpost },
            verbatim_core_rewrite::OutpostState::Restarting => OutpostState::Restarting,
        };
        protocol::OutpostStatus { program, state }
    });
    CoreStatus {
        pid: this_process(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        outposts: outposts.collect(),
        ready,
    }
}

fn outstanding_reply(outstanding: Outstanding) -> protocol::Outstanding {
    let (
        awaited_input,
        handled_input,
        unanswered,
        queue,
        front,
        requests,
        unsettled,
        utterances,
        dues,
    ) = outstanding.into_parts();
    protocol::Outstanding {
        awaited_input: awaited_input.map(HarnessNumber::get),
        handled_input: handled_input.map(HarnessNumber::get),
        unanswered,
        queue,
        front: front.map(str::to_owned),
        requests,
        unsettled,
        utterances,
        dues,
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
    let place = match place {
        StartedPlace::Window { program, window } => JobPlace::Window {
            served_by: program,
            window,
        },
        StartedPlace::Program(program) => JobPlace::Program(program),
        StartedPlace::WindowUnread { program, why } => JobPlace::WindowUnread { program, why },
        StartedPlace::Nowhere => JobPlace::Nowhere,
    };
    let event = event.map(|kind| kind.entry().name.to_owned());
    Broadcast::job_started(trace, at, job.to_owned(), event, place)
}

/// `DumpFocus`'s reply, in the protocol's shape.
#[must_use]
pub fn focus_reply(focus: &Committed) -> CommittedFocus {
    match focus {
        Committed::None => CommittedFocus::None,
        Committed::Live(commit, ancestry) => CommittedFocus::Live {
            commit: *commit,
            ancestry: ancestry_reply(ancestry),
        },
        Committed::Detached(commit, ancestry) => CommittedFocus::Detached {
            commit: *commit,
            ancestry: ancestry_reply(ancestry),
        },
    }
}

/// `DumpQueue`'s reply, in the protocol's shape.
#[must_use]
pub fn queue_reply(report: verbatim_core_rewrite::QueueReport) -> QueueReport {
    let (pending, asked, held) = report.into_parts();
    let pending = pending.into_iter().map(|(job, waits)| PendingEntry {
        job: job.to_owned(),
        waits: waits.map(|point| WaitsAt {
            file: point.at().file().to_owned(),
            line: point.at().line(),
            column: point.at().column(),
        }),
    });
    let asked = asked.map(|asked| match asked {
        verbatim_core_rewrite::AskedRequest::Out { number, of, due } => AskedRequest::Out {
            number,
            of: match of {
                Address::Listener => AskedOf::Listener,
                Address::Outpost(run) => AskedOf::Outpost(run),
            },
            due,
        },
        verbatim_core_rewrite::AskedRequest::NotFound { number } => {
            AskedRequest::NotFound { number }
        }
    });
    let held = held
        .into_iter()
        .map(|(reader, ids)| HeldIds { reader, ids });
    QueueReport {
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
        api: entry.api(),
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
    use verbatim_control::plane::{CoreFault, Forwarded};
    use verbatim_control::protocol;
    use verbatim_control::protocol::{
        AncestryEntry, AskedOf, AskedRequest, CommittedFocus, DumpEnd, DumpedProperties,
        FocusAncestry, FocusEntry, HeldIds, Location, PendingEntry, ReplyPayload, TreeDump,
        TreeNotDumped, WaitsAt,
    };
    use verbatim_core_rewrite::{
        Address, Committed, DumpFailed, Dumped, Outstanding, QueueReport, ReportedAncestry,
    };
    use verbatim_model::property::{PropertyId, PropertyValue};
    use verbatim_model::{
        CellPosition, Pid, Rect, Role, State, StateSet, TableCounts, WindowHandle,
    };
    use verbatim_protocol::peer::walk_answers::{PauseWhy, StopWhy};
    use verbatim_protocol::peer::{
        AppFailure, AppName, Id, Keeper, NodeApi, NotRead, PeerGeneration, ProcessKey, ProcessRun,
        PropertyRead, PropertyReads, RequestNumber, ServedBy, StepFailed, Time, Unanswered,
    };
    use verbatim_windows_calls::api::TestFault;

    use super::{Control, dump_payload, focus_reply, node_reply, outstanding_reply, queue_reply};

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

    /// Every field of Core's outstanding work reaches its own field of the
    /// reply: each is set, and each to a value no other has.
    #[test]
    fn the_outstanding_work_is_written_field_for_field() {
        assert_eq!(
            outstanding_reply(Outstanding::fixture()),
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
                    api: NodeApi::Uia,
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
                    api: NodeApi::Msaa,
                    role: Ok(Some(Role::Pane)),
                    name: Ok(Some("the parent's name".to_owned())),
                    states: Ok(Some(StateSet::new().with(State::Focusable))),
                    window: WindowHandle::of::<13>(),
                    served_by: ServedBy::Process(ProcessKey::Unopenable(Pid::of::<14>())),
                    app: AppName::of("the parent's app"),
                },
                AncestryEntry {
                    api: NodeApi::Window,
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

    /// Every field of Core's committed focus reaches its own field of the
    /// reply, its API among them, whichever way the focus is committed: each
    /// is set, and each to a value no other has.
    #[test]
    fn the_focus_report_is_written_field_for_field() {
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
            assert_eq!(focus_reply(&committed), focus);
        }
    }

    /// Every field of Core's queue report reaches its own field of the
    /// reply, whichever reader its front's request is asked of, or none:
    /// each is set, and each to a value no other has.
    #[test]
    fn the_queue_report_is_written_field_for_field() {
        let number = |number| RequestNumber(std::num::NonZeroU64::new(number).expect("not 0"));
        let id = |number| Id::mint(Keeper::Root, number);
        let run = ProcessRun {
            pid: Pid::of::<32>(),
            created: 34,
        };
        let out = |of| verbatim_core_rewrite::AskedRequest::Out {
            number: number(31),
            of,
            due: Some(Time(33)),
        };
        let asked_out = |of| AskedRequest::Out {
            number: number(31),
            of,
            due: Some(Time(33)),
        };
        for (asked, reply) in [
            (
                Some(out(Address::Listener)),
                Some(asked_out(AskedOf::Listener)),
            ),
            (
                Some(out(Address::Outpost(run))),
                Some(asked_out(AskedOf::Outpost(run))),
            ),
            (
                Some(verbatim_core_rewrite::AskedRequest::Out {
                    number: number(31),
                    of: Address::Listener,
                    due: None,
                }),
                Some(AskedRequest::Out {
                    number: number(31),
                    of: AskedOf::Listener,
                    due: None,
                }),
            ),
            (
                Some(verbatim_core_rewrite::AskedRequest::NotFound { number: number(31) }),
                Some(AskedRequest::NotFound { number: number(31) }),
            ),
            (None, None),
        ] {
            let held = vec![
                (PeerGeneration(number(35)), vec![id(36), id(37)]),
                (PeerGeneration(number(39)), vec![id(40)]),
            ];
            let report = QueueReport::fixture(asked, held);
            let waits = report.pending()[0].1.expect("the front waits").at();
            assert_ne!(waits.line(), waits.column(), "a swap would show");
            assert_eq!(
                queue_reply(report),
                protocol::QueueReport {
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
                    asked: reply,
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

    /// Core's dump of one node of the API `api`, each read set to a value
    /// no other has, its location `rect` when given, cell `cell` and table
    /// counts `counts`, and its walk ended `end`.
    fn read_node(
        api: NodeApi,
        rect: Option<Result<Option<Rect>, AppFailure>>,
        cell: Option<CellPosition>,
        counts: Result<Option<TableCounts>, AppFailure>,
        end: verbatim_core_rewrite::DumpEnd,
    ) -> Dumped {
        let has = |id, value| PropertyRead {
            id,
            value: Ok(Some(value)),
        };
        let failed = |id, why| PropertyRead {
            id,
            value: Err(why),
        };
        let mut reads = vec![
            has(PropertyId::Role, PropertyValue::Role(Role::Button)),
            failed(PropertyId::Name, AppFailure::TimedOut),
            has(PropertyId::Value, PropertyValue::Text("value".to_owned())),
            has(
                PropertyId::States,
                PropertyValue::States(StateSet::new().with(State::Focused)),
            ),
            has(
                PropertyId::Description,
                PropertyValue::Text("description".to_owned()),
            ),
            has(
                PropertyId::KeyboardShortcut,
                PropertyValue::Text("shortcut".to_owned()),
            ),
            has(PropertyId::PositionInSet, PropertyValue::Count(1)),
            has(PropertyId::SetSize, PropertyValue::Count(2)),
            has(PropertyId::Level, PropertyValue::Count(3)),
            failed(PropertyId::ClassName, AppFailure::Unreadable),
            PropertyRead {
                id: PropertyId::Cell,
                value: Ok(cell.map(PropertyValue::Cell)),
            },
            PropertyRead {
                id: PropertyId::TableCounts,
                value: counts.map(|counts| counts.map(PropertyValue::TableCounts)),
            },
        ];
        if let Some(rect) = rect {
            reads.push(PropertyRead {
                id: PropertyId::Rect,
                value: rect.map(|rect| rect.map(PropertyValue::Rect)),
            });
        }
        Dumped::fixture(PropertyReads(reads), api, rect.is_some(), end).expect("the dump's set")
    }

    /// The same, in the protocol's shape.
    fn sent_properties(location: Location) -> DumpedProperties {
        DumpedProperties {
            role: Ok(Some(Role::Button)),
            name: Err(AppFailure::TimedOut),
            value: Ok(Some("value".to_owned())),
            states: Ok(Some(StateSet::new().with(State::Focused))),
            description: Ok(Some("description".to_owned())),
            keyboard_shortcut: Ok(Some("shortcut".to_owned())),
            position_in_set: Ok(Some(1)),
            set_size: Ok(Some(2)),
            level: Ok(Some(3)),
            class_name: Err(AppFailure::Unreadable),
            location,
        }
    }

    /// Every field of a dumped tree reaches its own field of the reply: each
    /// node by its API with its children, each location as read or not
    /// asked, and each end of the walk; each failure is a typed reply.
    #[test]
    fn a_tree_dump_is_written_field_for_field() {
        use verbatim_core_rewrite::DumpedNode as Core;
        let rect = Rect {
            left: 4,
            top: 5,
            width: 6,
            height: 7,
        };
        let whole = verbatim_core_rewrite::DumpEnd::Whole;
        let leaf = |api, rect| {
            read_node(api, rect, None, Ok(None), whole)
                .into_parts()
                .0
                .properties()
                .clone()
        };
        let ia2 = Core::Ia2 {
            properties: leaf(NodeApi::Ia2, Some(Ok(None))),
            children: Vec::new(),
        };
        let msaa = Core::Msaa {
            properties: leaf(NodeApi::Msaa, None),
            children: vec![ia2],
        };
        let counts = TableCounts {
            rows: 10,
            columns: 11,
        };
        let uia = read_node(
            NodeApi::Uia,
            Some(Err(AppFailure::Unreadable)),
            None,
            Ok(Some(counts)),
            whole,
        )
        .into_parts()
        .0;
        let cell = CellPosition { row: 8, column: 9 };
        let root = read_node(
            NodeApi::Uia,
            Some(Ok(Some(rect))),
            Some(cell),
            Err(AppFailure::TimedOut),
            whole,
        );
        let Core::Uia {
            properties,
            cell: read_cell,
            table_counts,
            ..
        } = root.into_parts().0
        else {
            panic!("an element");
        };
        let core_tree = Core::Uia {
            properties,
            cell: read_cell,
            table_counts,
            children: vec![msaa, uia],
        };
        let sent_tree = protocol::DumpedNode::Uia {
            properties: sent_properties(Location::Read(Ok(Some(rect)))),
            cell: Ok(Some(cell)),
            table_counts: Err(AppFailure::TimedOut),
            children: vec![
                protocol::DumpedNode::Msaa {
                    properties: sent_properties(Location::NotAsked),
                    children: vec![protocol::DumpedNode::Ia2 {
                        properties: sent_properties(Location::Read(Ok(None))),
                        children: Vec::new(),
                    }],
                },
                protocol::DumpedNode::Uia {
                    properties: sent_properties(Location::Read(Err(AppFailure::Unreadable))),
                    cell: Ok(None),
                    table_counts: Ok(Some(TableCounts {
                        rows: 10,
                        columns: 11,
                    })),
                    children: Vec::new(),
                },
            ],
        };
        assert_eq!(node_reply(core_tree), sent_tree);
        for (core_end, end) in [
            (whole, DumpEnd::Whole),
            (
                verbatim_core_rewrite::DumpEnd::Paused(PauseWhy::Budget),
                DumpEnd::Paused(PauseWhy::Budget),
            ),
            (
                verbatim_core_rewrite::DumpEnd::Stopped(StopWhy::Repeated),
                DumpEnd::Stopped(StopWhy::Repeated),
            ),
        ] {
            let dumped = read_node(NodeApi::Msaa, None, None, Ok(None), core_end);
            let root = protocol::DumpedNode::Msaa {
                properties: sent_properties(Location::NotAsked),
                children: Vec::new(),
            };
            assert_eq!(
                dump_payload(Ok(dumped)),
                ReplyPayload::DumpTree(TreeDump { root, end })
            );
        }
        let not_read = NotRead::Step(StepFailed::NotThere);
        for (failed, sent) in [
            (DumpFailed::NoFocus, TreeNotDumped::NoFocus),
            (DumpFailed::NoProgram, TreeNotDumped::NoProgram),
            (
                DumpFailed::NotRead(not_read),
                TreeNotDumped::NotRead(not_read),
            ),
            (
                DumpFailed::NotRead(NotRead::Unanswered(Unanswered::NotResponding)),
                TreeNotDumped::NotRead(NotRead::Unanswered(Unanswered::NotResponding)),
            ),
        ] {
            assert_eq!(dump_payload(Err(failed)), ReplyPayload::TreeNotDumped(sent));
        }
    }
}
