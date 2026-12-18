//! Core's state as lines: the committed focus, the queue and a tree dump,
//! one fact per line.

use verbatim_control::protocol::{
    AncestryEntry, AskedOf, AskedRequest, CommittedFocus, DumpEnd, DumpedNode, FieldRead, Location,
    QueueReport, TreeDump, TreeNotDumped,
};
use verbatim_model::{Role, State};
use verbatim_protocol::peer::walk_answers::{PauseWhy, StopWhy};
use verbatim_protocol::peer::{AppName, NodeApi, NotRead, ServedBy};

use crate::{program_text, timestamp};

/// The committed focus's lines: which commit, then the focus, then each
/// ancestor, nearest first.
pub(crate) fn focus_lines(focus: &CommittedFocus) -> Vec<String> {
    let (commit, ancestry, state) = match focus {
        CommittedFocus::None => return vec!["no focus committed".to_owned()],
        CommittedFocus::Live { commit, ancestry } => (commit, ancestry, "live"),
        CommittedFocus::Detached { commit, ancestry } => {
            (commit, ancestry, "detached, its reader ended")
        }
    };
    let head = format!("commit {commit}, {state}");
    let focus = format!(
        "focus: {}, value {}",
        entry_text(&ancestry.focus.entry),
        read_text(&ancestry.focus.value, "value")
    );
    let ancestors = ancestry
        .ancestors
        .iter()
        .map(|entry| format!("ancestor: {}", entry_text(entry)));
    [head, focus].into_iter().chain(ancestors).collect()
}

/// One entry of the focus ancestry: its API, role and name, its window and
/// the program serving it.
fn entry_text(entry: &AncestryEntry) -> String {
    let served = match entry.served_by {
        ServedBy::Process(key) => program_text(key),
        ServedBy::Unreadable => "a program that could not be read".to_owned(),
        ServedBy::Plain => "no program".to_owned(),
    };
    let app = match &entry.app {
        AppName::Read(name) => name.as_str().to_owned(),
        AppName::NotRead => "name not read".to_owned(),
    };
    format!(
        "{} {}, window {} of {served} ({app})",
        api_text(entry.api),
        summary(entry.role, &entry.name),
        entry.window.get()
    )
}

/// An API as a line names it.
const fn api_text(api: NodeApi) -> &'static str {
    match api {
        NodeApi::Uia => "UIA",
        NodeApi::Msaa => "MSAA",
        NodeApi::Ia2 => "IA2",
        NodeApi::Window => "window",
    }
}

/// The queue's lines: each pending entry, the front first, the request the
/// front awaits, and the ids held of each reader.
pub(crate) fn queue_lines(queue: &QueueReport) -> Vec<String> {
    let mut lines = Vec::new();
    if queue.pending.is_empty() {
        lines.push("pending: none".to_owned());
    }
    for entry in &queue.pending {
        lines.push(match &entry.waits {
            Some(at) => format!(
                "pending: {}, waits at {}:{}:{}",
                entry.job, at.file, at.line, at.column
            ),
            None => format!("pending: {}, not started", entry.job),
        });
    }
    lines.push(match queue.asked {
        None => "asked: none".to_owned(),
        Some(AskedRequest::NotFound { number }) => {
            format!(
                "asked: request {}, not found among Core's requests",
                number.0
            )
        }
        Some(AskedRequest::Out { number, of, due }) => {
            let of = match of {
                AskedOf::Listener => "the listener".to_owned(),
                AskedOf::Outpost(run) => format!(
                    "the outpost of program pid {} created at {}",
                    run.pid, run.created
                ),
                AskedOf::UnassignedOutpost => "an outpost not yet assigned".to_owned(),
            };
            let due = due.map_or_else(
                || "it lasts".to_owned(),
                |due| format!("due {}", timestamp::local(due)),
            );
            format!("asked: request {} of {of}, {due}", number.0)
        }
    });
    if queue.held.is_empty() {
        lines.push("held: none".to_owned());
    }
    for held in &queue.held {
        lines.push(format!(
            "held: {} ids of reader generation {}",
            held.ids.len(),
            held.reader.0.0
        ));
    }
    lines
}

/// A tree dump's lines: one node per line, indented two spaces per depth
/// level, then how the walk ended if before the tree's end.
pub(crate) fn tree_lines(dump: &TreeDump) -> Vec<String> {
    let mut lines = Vec::new();
    node_lines(&dump.root, 0, &mut lines);
    let ended = match dump.end {
        DumpEnd::Whole => None,
        DumpEnd::Paused(PauseWhy::Budget) => Some("the walk reached its budget of nodes"),
        DumpEnd::Paused(PauseWhy::Matched) => Some("the walk paused at a match"),
        DumpEnd::Stopped(StopWhy::Repeated) => Some("the walk reached a node it had read"),
        DumpEnd::Stopped(StopWhy::TooDeep) => Some("the walk reached its depth limit"),
    };
    lines.extend(ended.map(|why| format!("(tree incomplete: {why})")));
    lines
}

/// `node` and its children, from `depth`, as [`tree_lines`] gives them.
fn node_lines(node: &DumpedNode, depth: usize, lines: &mut Vec<String>) {
    let (api, properties, children) = match node {
        DumpedNode::Uia {
            properties,
            children,
            ..
        } => ("UIA", properties, children),
        DumpedNode::Msaa {
            properties,
            children,
        } => ("MSAA", properties, children),
        DumpedNode::Ia2 {
            properties,
            children,
        } => ("IA2", properties, children),
    };
    let place = match properties.location {
        Location::NotAsked => String::new(),
        Location::Read(Ok(Some(rect))) => format!(
            ", at {},{} {}x{}",
            rect.left, rect.top, rect.width, rect.height
        ),
        Location::Read(Ok(None)) => ", no location".to_owned(),
        Location::Read(Err(why)) => format!(", location unread: {why:?}"),
    };
    let off = matches!(properties.states, Ok(Some(states)) if states.contains(State::Offscreen));
    lines.push(format!(
        "{}{api} {}{place}{}",
        "  ".repeat(depth),
        summary(properties.role, &properties.name),
        if off { ", off screen" } else { "" }
    ));
    for child in children {
        node_lines(child, depth.saturating_add(1), lines);
    }
}

/// Why a tree dump has no tree, as a line.
pub(crate) fn not_dumped_text(why: TreeNotDumped) -> String {
    match why {
        TreeNotDumped::NoFocus => "no tree: no focus is committed".to_owned(),
        TreeNotDumped::NoProgram => {
            "no tree: the focus's window has no program Verbatim could read".to_owned()
        }
        TreeNotDumped::NotRead(NotRead::Unanswered(why)) => {
            format!("no tree: the walk was not answered: {why:?}")
        }
        TreeNotDumped::NotRead(NotRead::Step(why)) => {
            format!("no tree: the walk did not run: {why:?}")
        }
    }
}

/// A node's role and name, each as read: none, or a failed read with why,
/// shown apart from each other.
pub(crate) fn summary(role: FieldRead<Role>, name: &FieldRead<String>) -> String {
    let role = match role {
        Ok(Some(role)) => format!("{role:?}"),
        Ok(None) => "(no role)".to_owned(),
        Err(why) => format!("(role unread: {why:?})"),
    };
    format!("{role} {}", read_text(name, "name"))
}

/// A text read: the text, none, or a failed read with why.
fn read_text(read: &FieldRead<String>, what: &str) -> String {
    match read {
        Ok(Some(text)) => text.clone(),
        Ok(None) => format!("(no {what})"),
        Err(why) => format!("({what} unread: {why:?})"),
    }
}

#[cfg(test)]
mod tests {
    use verbatim_control::protocol::{
        DumpedProperties, FocusAncestry, FocusEntry, HeldIds, PendingEntry, WaitsAt,
    };
    use verbatim_model::{Pid, Rect, StateSet, WindowHandle};
    use verbatim_protocol::peer::{
        AppFailure, Executable, PeerGeneration, ProcessKey, ProcessRun, RequestNumber, Unanswered,
    };

    use super::*;

    /// A failed read prints apart from an empty one.
    #[test]
    fn a_failed_read_prints_apart_from_an_empty_one() {
        assert_eq!(summary(Ok(None), &Ok(None)), "(no role) (no name)");
        assert_eq!(
            summary(Err(AppFailure::TimedOut), &Err(AppFailure::Unreadable)),
            "(role unread: TimedOut) (name unread: Unreadable)"
        );
        assert_eq!(
            summary(Ok(Some(Role::Button)), &Ok(Some("OK".into()))),
            "Button OK"
        );
    }

    const RUN: ProcessRun = ProcessRun {
        pid: Pid::of::<40>(),
        created: 133_000_000_000_000_001,
    };

    /// An entry read through `api`, named `name`, in window 9 of [`RUN`].
    fn entry(api: NodeApi, name: &str) -> AncestryEntry {
        AncestryEntry {
            api,
            role: Ok(Some(Role::Button)),
            name: Ok(Some(name.to_owned())),
            states: Ok(None),
            window: WindowHandle::of::<9>(),
            served_by: ServedBy::Process(ProcessKey::Run(RUN)),
            app: AppName::Read(Executable::new("explorer.exe").expect("a name")),
        }
    }

    /// The focus prints with its value and each ancestor, each with the API
    /// Core read it through.
    #[test]
    fn the_focus_prints_each_entry_with_its_api() {
        assert_eq!(focus_lines(&CommittedFocus::None), ["no focus committed"]);
        let ancestry = FocusAncestry {
            focus: FocusEntry {
                entry: entry(NodeApi::Uia, "OK"),
                value: Err(AppFailure::TimedOut),
            },
            ancestors: vec![entry(NodeApi::Msaa, "pane"), entry(NodeApi::Ia2, "doc")],
        };
        let program = "window 9 of program pid 40 created at 133000000000000001 (explorer.exe)";
        assert_eq!(
            focus_lines(&CommittedFocus::Detached {
                commit: 3,
                ancestry
            }),
            [
                "commit 3, detached, its reader ended".to_owned(),
                format!("focus: UIA Button OK, {program}, value (value unread: TimedOut)"),
                format!("ancestor: MSAA Button pane, {program}"),
                format!("ancestor: IA2 Button doc, {program}"),
            ]
        );
    }

    /// The queue prints each pending entry, the request the front awaits
    /// and of whom, or that it was not found, and the ids held.
    #[test]
    fn the_queue_prints_what_the_front_awaits() {
        let number = RequestNumber(std::num::NonZeroU64::new(7).expect("nonzero"));
        let report = |asked| QueueReport {
            pending: vec![
                PendingEntry {
                    job: "focus".to_owned(),
                    waits: Some(WaitsAt {
                        file: "focus.rs".to_owned(),
                        line: 4,
                        column: 9,
                    }),
                },
                PendingEntry {
                    job: "caret".to_owned(),
                    waits: None,
                },
            ],
            asked,
            held: vec![HeldIds {
                reader: PeerGeneration(number),
                ids: Vec::new(),
            }],
        };
        let asked = |of| {
            let lines = queue_lines(&report(Some(AskedRequest::Out {
                number,
                of,
                due: None,
            })));
            lines[2].clone()
        };
        assert_eq!(
            queue_lines(&report(None)),
            [
                "pending: focus, waits at focus.rs:4:9",
                "pending: caret, not started",
                "asked: none",
                "held: 0 ids of reader generation 7",
            ]
        );
        assert_eq!(
            asked(AskedOf::Listener),
            "asked: request 7 of the listener, it lasts"
        );
        assert_eq!(
            asked(AskedOf::Outpost(RUN)),
            "asked: request 7 of the outpost of program pid 40 created at 133000000000000001, it lasts"
        );
        assert_eq!(
            asked(AskedOf::UnassignedOutpost),
            "asked: request 7 of an outpost not yet assigned, it lasts"
        );
        let not_found = queue_lines(&report(Some(AskedRequest::NotFound { number })));
        assert_eq!(
            not_found[2],
            "asked: request 7, not found among Core's requests"
        );
        let empty = QueueReport {
            pending: Vec::new(),
            asked: None,
            held: Vec::new(),
        };
        assert_eq!(
            queue_lines(&empty),
            ["pending: none", "asked: none", "held: none"]
        );
    }

    /// The properties of a button named `name` at `location`.
    fn properties(name: &str, location: Location) -> DumpedProperties {
        DumpedProperties {
            role: Ok(Some(Role::Button)),
            name: Ok(Some(name.to_owned())),
            value: Ok(None),
            states: Ok(None),
            description: Ok(None),
            keyboard_shortcut: Ok(None),
            position_in_set: Ok(None),
            set_size: Ok(None),
            level: Ok(None),
            class_name: Ok(None),
            location,
        }
    }

    /// A tree prints one node per line with its API, its location as read
    /// when asked, and how the walk ended before the tree's end.
    #[test]
    fn a_tree_prints_each_node_with_its_api_and_location() {
        let rect = Rect {
            left: 1,
            top: 2,
            width: 3,
            height: 4,
        };
        let mut off = properties("off", Location::Read(Ok(Some(rect))));
        off.states = Ok(Some(StateSet::from_iter([State::Offscreen])));
        let ia2 = DumpedNode::Ia2 {
            properties: properties("c", Location::Read(Err(AppFailure::TimedOut))),
            children: vec![DumpedNode::Msaa {
                properties: off,
                children: Vec::new(),
            }],
        };
        let msaa = DumpedNode::Msaa {
            properties: properties("b", Location::Read(Ok(None))),
            children: vec![ia2],
        };
        let root = DumpedNode::Uia {
            properties: properties("a", Location::NotAsked),
            cell: Ok(None),
            table_counts: Ok(None),
            children: vec![msaa],
        };
        let tree = |end| {
            tree_lines(&TreeDump {
                root: root.clone(),
                end,
            })
        };
        assert_eq!(
            tree(DumpEnd::Whole),
            [
                "UIA Button a",
                "  MSAA Button b, no location",
                "    IA2 Button c, location unread: TimedOut",
                "      MSAA Button off, at 1,2 3x4, off screen",
            ]
        );
        let last = |end| tree(end).pop().expect("a line");
        assert_eq!(
            last(DumpEnd::Paused(PauseWhy::Budget)),
            "(tree incomplete: the walk reached its budget of nodes)"
        );
        assert_eq!(
            last(DumpEnd::Stopped(StopWhy::Repeated)),
            "(tree incomplete: the walk reached a node it had read)"
        );
        assert_eq!(
            last(DumpEnd::Stopped(StopWhy::TooDeep)),
            "(tree incomplete: the walk reached its depth limit)"
        );
    }

    /// Each reason a tree was not dumped prints as its line.
    #[test]
    fn a_tree_not_dumped_says_why() {
        assert_eq!(
            not_dumped_text(TreeNotDumped::NoFocus),
            "no tree: no focus is committed"
        );
        assert_eq!(
            not_dumped_text(TreeNotDumped::NotRead(NotRead::Unanswered(
                Unanswered::NotResponding
            ))),
            "no tree: the walk was not answered: NotResponding"
        );
    }
}
