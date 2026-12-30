//! Core's state as lines: the committed focus, the queue and a tree dump,
//! one fact per line.

use verbatim_control::protocol::{
    AncestryEntry, AskedOf, AskedRequest, ChangedBy, CommittedFocus, ControlIdentity, DumpEnd,
    DumpedNode, EntryWindow, FieldRead, LevelSaid, Location, PropertyChange, QueueReport, TextMade,
    TreeDump, TreeNotDumped,
};
use verbatim_extension_rules::Fact;
use verbatim_model::property::Attribute;
use verbatim_model::{Role, State, StateSet};
use verbatim_protocol::peer::walk_answers::{PauseWhy, StopWhy};
use verbatim_protocol::peer::{AppName, NodeApi, NotRead, ServedBy};
use verbatim_rule_types::{Change, ControlType, FurtherName, Text};

use crate::{program_text, timestamp};

/// The committed focus's lines: which commit, then the focus, then each
/// ancestor, nearest first, each followed by what a rule of an extension can name
/// of it.
pub(crate) fn focus_lines(focus: &CommittedFocus) -> Vec<String> {
    let (commit, ancestry, state) = match focus {
        CommittedFocus::None => return vec!["no focus committed".to_owned()],
        CommittedFocus::Live { commit, ancestry } => (commit, ancestry, "live"),
        CommittedFocus::Detached { commit, ancestry } => {
            (commit, ancestry, "detached, its reader ended")
        }
    };
    let head = format!("commit {commit}, {state}");
    let focus = &ancestry.focus.entry;
    let mut lines = vec![head, format!("focus: {}", entry_text(focus))];
    lines.extend(fact_lines(focus, Some(&ancestry.focus.value)));
    for entry in &ancestry.ancestors {
        lines.push(format!("ancestor: {}", entry_text(entry)));
        lines.extend(fact_lines(entry, None));
    }
    lines
}

/// What a rule can name of `entry`, a fact a line, as the line of a rule's match
/// that is true of it. One with nothing to match, or not read, is a comment that
/// says so, so that all of them can be copied together. After a property, what the
/// rules changed of it is a comment too; after the last, what they changed of one that
/// has no line. `value` is the focus's alone.
fn fact_lines(entry: &AncestryEntry, value: Option<&FieldRead<String>>) -> Vec<String> {
    let text = |fact: Fact, read: &FieldRead<String>| {
        fact_line(fact, read, |text| format!(" = {}", quoted(text)))
    };
    let changes = entry.changed_by.iter();
    let mut changes: Vec<_> = changes.map(|each| change_line(entry, each)).collect();
    let mut lines = Vec::new();
    let mut property = |fact: Fact, line: String| {
        lines.push(line);
        let of_it = changes.extract_if(.., |(property, _)| *property == fact.name());
        lines.extend(of_it.map(|(_, line)| line));
    };
    let role = fact_line(Fact::Role, &entry.role, |role| {
        format!(" = {}", quoted(&role.name()))
    });
    property(Fact::Role, role);
    let name = Fact::Text(Text::Name);
    property(name, text(name, &entry.name));
    if let Some(value) = value {
        let fact = Fact::Text(Text::Value);
        property(fact, text(fact, value));
    }
    let states = entry
        .states
        .map(|states| states.filter(|it| *it != StateSet::new()));
    let states = fact_line(Fact::States, &states, |states| {
        let names: Vec<_> = states.iter().map(|state| quoted(&state.name())).collect();
        match &names[..] {
            [one] => format!(" = {one}"),
            all => format!(".all-of = [{}]", all.join(", ")),
        }
    });
    property(Fact::States, states);
    let description = Fact::Text(Text::Description);
    property(description, text(description, &entry.description));
    lines.extend(changes.into_iter().map(|(_, line)| line));
    let window = |fact: Fact, told: fn(&EntryWindow) -> Option<String>| {
        let read = (entry.window_read.as_ref()).map(|window| window.as_ref().and_then(told));
        fact_line(fact, &read.map_err(|why| *why), |told| format!(" = {told}"))
    };
    let control_id = Fact::Further(FurtherName::WindowControlId);
    lines.extend([
        window(Fact::WindowClass, |window| {
            window.class.as_ref().map(|class| quoted(&class.seen))
        }),
        window(Fact::RawWindowClass, |window| {
            window.class.as_ref().map(|class| quoted(&class.real))
        }),
        window(control_id, |window| Some(window.control_id.to_string())),
    ]);
    match &entry.identity {
        ControlIdentity::Uia {
            automation_id,
            class_name,
            framework,
            control_type,
        } => lines.extend([
            text(Fact::Text(Text::AutomationId), automation_id),
            text(Fact::Text(Text::UiaClassName), class_name),
            text(Fact::Text(Text::Framework), framework),
            control_type_line(control_type),
        ]),
        ControlIdentity::Msaa => lines.push(format!("# {}: none", Fact::Attributes.name())),
        ControlIdentity::Ia2 { attributes } => match attributes {
            Ok(Some(attributes)) if !attributes.0.is_empty() => {
                let each = attributes.0.iter();
                lines.extend(each.map(|(name, held)| attribute_line(name, held)));
            }
            Ok(_) => lines.push(fact_line::<()>(Fact::Attributes, &Ok(None), |()| {
                String::new()
            })),
            Err(why) => lines.push(fact_line::<()>(Fact::Attributes, &Err(*why), |()| {
                String::new()
            })),
        },
        ControlIdentity::Window => {}
    }
    lines
}

const fn added(change: Change) -> &'static str {
    match change {
        Change::Add => "added",
        Change::Remove => "removed",
    }
}

/// The property that a rule changed of `entry`, by its name in a rule file, and the line
/// that says what the rule made of it, which rule that was, and what the application had
/// said, where it says such a thing.
fn change_line(entry: &AncestryEntry, changed: &ChangedBy) -> (&'static str, String) {
    let text = |read: &FieldRead<String>| said(read, |text| quoted(text));
    let states = |states: &StateSet| {
        let names: Vec<_> = states.iter().map(State::name).collect();
        if names.is_empty() {
            "none".to_owned()
        } else {
            names.join(", ")
        }
    };
    let number = |read: &FieldRead<u32>| said(read, u32::to_string);
    let set = |to: &dyn std::fmt::Display| format!("{to}, set");
    let made = |made: &TextMade| match made {
        TextMade::Is(text) => set(&quoted(text.as_str())),
        TextMade::Cleared => "cleared".to_owned(),
        TextMade::Tidied(how) => format!("{}, applied", how.name()),
    };
    let (property, did, raw) = match &changed.change {
        PropertyChange::Name(to) => ("name", made(to), Some(text(&entry.name))),
        PropertyChange::Description(to) => {
            ("description", made(to), Some(text(&entry.description)))
        }
        PropertyChange::Value { said, made: to } => ("value", made(to), Some(text(said))),
        PropertyChange::Role(to) => {
            let raw = said(&entry.role, |role| role.name());
            ("role", set(&to.name()), Some(raw))
        }
        PropertyChange::State(state, change) => {
            let did = format!("{}, {}", state.name(), added(*change));
            ("states", did, Some(said(&entry.states, states)))
        }
        PropertyChange::Behaviour(behaviour, change) => {
            let did = format!("{}, {}", behaviour.name(), added(*change));
            ("behaviours", did, None)
        }
        PropertyChange::Level { said, made } => {
            let raw = match said {
                LevelSaid::NotAsked => "not asked of an ancestor".to_owned(),
                LevelSaid::Read(read) => number(read),
            };
            ("level", set(made), Some(raw))
        }
        PropertyChange::PositionCleared {
            position_in_set,
            set_size,
        } => {
            let raw = format!("{} of {}", number(position_in_set), number(set_size));
            ("position", "cleared".to_owned(), Some(raw))
        }
        PropertyChange::Presentation(to) => ("presentation", set(&to.name()), None),
        PropertyChange::AnnouncedAsContainer(to) => ("announced-as-container", set(to), None),
    };
    let (module, rule) = (changed.module.as_str(), changed.rule.as_str());
    let raw = raw.map_or_else(String::new, |raw| format!(", raw: {raw}"));
    (
        property,
        format!("# {property}: {did} by {module}/{rule}{raw}"),
    )
}

/// What a read answered, in the words of a line about a change.
fn said<T>(read: &FieldRead<T>, written: impl FnOnce(&T) -> String) -> String {
    match read {
        Ok(Some(value)) => written(value),
        Ok(None) => "none".to_owned(),
        Err(why) => format!("not read, {why:?}"),
    }
}

/// The line of `fact`, with what `written` makes of its value after its name.
fn fact_line<T>(fact: Fact, read: &FieldRead<T>, written: impl FnOnce(&T) -> String) -> String {
    let name = fact.name();
    match read {
        Ok(Some(value)) => format!("{name}{}", written(value)),
        Ok(None) => format!("# {name}: none"),
        Err(why) => format!("# {name}: not read, {why:?}"),
    }
}

/// The line of a control type, which a rule names, from UI Automation's number.
fn control_type_line(read: &FieldRead<i32>) -> String {
    let fact = Fact::ControlType;
    if let Ok(Some(number)) = read
        && ControlType::numbered(*number).is_none()
    {
        return format!("# {}: {number}, which has no name", fact.name());
    }
    let named = read.map(|number| number.and_then(ControlType::numbered));
    fact_line(fact, &named, |known| format!(" = {}", quoted(known.name())))
}

/// The line of the attribute `name`. Of one made of parts, a rule can test only
/// that it is there.
fn attribute_line(name: &str, held: &Attribute) -> String {
    let bare = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_');
    let key = if !name.is_empty() && name.chars().all(bare) {
        name.to_owned()
    } else {
        quoted(name)
    };
    let fact = Fact::Attributes.name();
    match held {
        Attribute::Text(text) => format!("{fact}.{key} = {}", quoted(text)),
        Attribute::Parts(parts) => {
            let parts = parts.iter();
            let parts = parts.map(|(part, text)| format!("{} {}", quoted(part), quoted(text)));
            let parts = parts.collect::<Vec<_>>().join(", ");
            format!("{fact}.{key}.missing = false # its parts: {parts}")
        }
    }
}

/// `text` as a rule file writes it, on one line whatever it holds.
fn quoted(text: &str) -> String {
    let written = text.chars().map(|letter| match letter {
        '"' | '\\' => format!("\\{letter}"),
        _ if letter.is_control() => format!("\\u{:04X}", u32::from(letter)),
        _ => letter.to_string(),
    });
    format!("\"{}\"", written.collect::<String>())
}

/// One entry of the focus ancestry: its API, its window and the program serving
/// it.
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
        "{}, window {} of {served} ({app})",
        api_text(entry.api()),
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
        DumpedProperties, FocusAncestry, FocusEntry, HeldIds, PendingEntry, WaitsAt, WindowClass,
    };
    use verbatim_extension_rules::{Supported, load};
    use verbatim_model::property::Attributes;
    use verbatim_model::{Pid, Rect, WindowHandle};
    use verbatim_protocol::peer::{
        AppFailure, PeerGeneration, ProcessKey, ProcessRun, RequestNumber, Unanswered,
    };
    use verbatim_rule_types::{Behaviour, ModuleName, Origin, Presentation, RuleId, Transform};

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

    /// An entry named `name` and told apart by `identity`, in window 9 of
    /// [`RUN`].
    fn entry(name: &str, identity: ControlIdentity) -> AncestryEntry {
        AncestryEntry {
            role: Ok(Some(Role::Button)),
            name: Ok(Some(name.to_owned())),
            states: Ok(Some(
                StateSet::new().with(State::Focused).with(State::Focusable),
            )),
            description: Ok(None),
            changed_by: Vec::new(),
            window: WindowHandle::of::<9>(),
            served_by: ServedBy::Process(ProcessKey::Run(RUN)),
            app: AppName::of("explorer"),
            window_read: Ok(Some(EntryWindow {
                class: Some(WindowClass {
                    seen: "Edit".to_owned(),
                    real: "TEdit".to_owned(),
                }),
                control_id: -3,
            })),
            identity,
        }
    }

    /// The lines of an entry are those of a rule's match, whatever its texts
    /// hold. A fact with none, or whose read failed, is a comment that says which.
    #[test]
    fn each_entry_prints_the_lines_of_a_rules_match() {
        assert_eq!(focus_lines(&CommittedFocus::None), ["no focus committed"]);
        let ancestry = FocusAncestry {
            focus: Box::new(FocusEntry {
                entry: entry(
                    "a \"b\"\nc:\\d\u{7f}",
                    ControlIdentity::Uia {
                        automation_id: Ok(Some(String::new())),
                        class_name: Err(AppFailure::Unreadable),
                        framework: Ok(None),
                        control_type: Ok(Some(50_004)),
                    },
                ),
                value: Err(AppFailure::TimedOut),
            }),
            ancestors: vec![entry(
                "doc",
                ControlIdentity::Ia2 {
                    attributes: Ok(Some(Attributes(
                        [
                            ("a b".to_owned(), Attribute::Text("c".to_owned())),
                            (
                                "formula".to_owned(),
                                Attribute::Parts([("d".to_owned(), "e".to_owned())].into()),
                            ),
                        ]
                        .into(),
                    ))),
                },
            )],
        };
        let program = "window 9 of program pid 40 created at 133000000000000001 (explorer)";
        let lines = focus_lines(&CommittedFocus::Detached {
            commit: 3,
            ancestry,
        });
        let focus = [
            r#"role = "button""#,
            r#"name = "a \"b\"\u000Ac:\\d\u007F""#,
            "# value: not read, TimedOut",
            r#"states.all-of = ["focused", "focusable"]"#,
            "# description: none",
            r#"window-class = "Edit""#,
            r#"raw-window-class = "TEdit""#,
            "window-control-id = -3",
            r#"automation-id = """#,
            "# uia-class-name: not read, Unreadable",
            "# framework: none",
            r#"control-type = "Edit""#,
        ];
        let ancestor = [
            r#"role = "button""#,
            r#"name = "doc""#,
            r#"states.all-of = ["focused", "focusable"]"#,
            "# description: none",
            r#"window-class = "Edit""#,
            r#"raw-window-class = "TEdit""#,
            "window-control-id = -3",
            r#"attributes."a b" = "c""#,
            r#"attributes.formula.missing = false # its parts: "d" "e""#,
        ];
        let of_focus = format!("focus: UIA, {program}");
        let of_ancestor = format!("ancestor: IA2, {program}");
        let mut printed = vec!["commit 3, detached, its reader ended", &of_focus];
        printed.extend(focus);
        printed.push(&of_ancestor);
        printed.extend(ancestor);
        assert_eq!(lines, printed);
        for (backend, facts) in [("uia", &focus[..]), ("msaa", &ancestor[..])] {
            let facts = facts.join("\n");
            let rule = format!(
                "applications = [\"explorer\"]\n[[control-rules]]\nid = \"copied\"\nbackend = \"{backend}\"\n[control-rules.match]\n{facts}\n[control-rules.action]\nset.name = \"other\"\n"
            );
            load(&rule, Origin::BuiltIn, &Supported::whole_format()).expect("a rule");
        }
    }

    /// What the rules changed is said after the property it is of, in the order applied,
    /// or after them all for one that has no line; each says the rule and what the
    /// application had said.
    #[test]
    fn what_a_rule_changed_is_said_after_its_property() {
        let by = |rule: &str, change| ChangedBy {
            module: ModuleName::new("notepad").expect("a module's name"),
            rule: RuleId::new(rule.to_owned()).expect("a rule's name"),
            change,
        };
        let is = |text: &str| TextMade::Is(text.to_owned().try_into().expect("a text"));
        let value = || Ok(Some("5".to_owned()));
        let level = |said| PropertyChange::Level {
            said,
            made: std::num::NonZeroU32::new(3).expect("a level"),
        };
        let mut focus = entry("&a", ControlIdentity::Msaa);
        focus.changed_by = vec![
            by("one", level(LevelSaid::Read(Ok(None)))),
            by("one", PropertyChange::Name(is("&b"))),
            by("one", PropertyChange::Description(is("c"))),
            by("one", PropertyChange::Role(Role::EditableText)),
            by(
                "one",
                PropertyChange::Behaviour(Behaviour::EditableText, Change::Add),
            ),
            by("one", PropertyChange::State(State::Focused, Change::Remove)),
            by(
                "one",
                PropertyChange::Value {
                    said: value(),
                    made: TextMade::Cleared,
                },
            ),
            by(
                "two",
                PropertyChange::Name(TextMade::Tidied(Transform::StripAmpersand)),
            ),
            by("two", PropertyChange::State(State::Checked, Change::Add)),
        ];
        let mut above = entry("d", ControlIdentity::Window);
        above.role = Err(AppFailure::TimedOut);
        above.changed_by = vec![
            by(
                "one",
                PropertyChange::Value {
                    said: value(),
                    made: is("6"),
                },
            ),
            by("one", PropertyChange::Role(Role::Button)),
            by("one", PropertyChange::Presentation(Presentation::Layout)),
            by("one", level(LevelSaid::NotAsked)),
            by("one", PropertyChange::AnnouncedAsContainer(false)),
            by(
                "one",
                PropertyChange::PositionCleared {
                    position_in_set: Ok(Some(2)),
                    set_size: Ok(Some(5)),
                },
            ),
        ];
        let focus = focus_lines(&CommittedFocus::Live {
            commit: 3,
            ancestry: FocusAncestry {
                focus: Box::new(FocusEntry {
                    entry: focus,
                    value: value(),
                }),
                ancestors: vec![above],
            },
        });
        let program = "window 9 of program pid 40 created at 133000000000000001 (explorer)";
        let expected = [
            "commit 3, live",
            &format!("focus: MSAA, {program}"),
            r#"role = "button""#,
            r"# role: editable-text, set by notepad/one, raw: button",
            r#"name = "&a""#,
            r#"# name: "&b", set by notepad/one, raw: "&a""#,
            r#"# name: strip-ampersand, applied by notepad/two, raw: "&a""#,
            r#"value = "5""#,
            r#"# value: cleared by notepad/one, raw: "5""#,
            r#"states.all-of = ["focused", "focusable"]"#,
            "# states: focused, removed by notepad/one, raw: focused, focusable",
            "# states: checked, added by notepad/two, raw: focused, focusable",
            "# description: none",
            r#"# description: "c", set by notepad/one, raw: none"#,
            "# level: 3, set by notepad/one, raw: none",
            "# behaviours: editable-text, added by notepad/one",
            r#"window-class = "Edit""#,
            r#"raw-window-class = "TEdit""#,
            "window-control-id = -3",
            "# attributes: none",
            &format!("ancestor: window, {program}"),
            "# role: not read, TimedOut",
            "# role: button, set by notepad/one, raw: not read, TimedOut",
            r#"name = "d""#,
            r#"states.all-of = ["focused", "focusable"]"#,
            "# description: none",
            r#"# value: "6", set by notepad/one, raw: "5""#,
            "# presentation: layout, set by notepad/one",
            "# level: 3, set by notepad/one, raw: not asked of an ancestor",
            "# announced-as-container: false, set by notepad/one",
            "# position: cleared by notepad/one, raw: 2 of 5",
            r#"window-class = "Edit""#,
            r#"raw-window-class = "TEdit""#,
            "window-control-id = -3",
        ];
        assert_eq!(focus, expected);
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
