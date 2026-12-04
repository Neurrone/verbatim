//! Whose text a recording holds, for a person to look at before it joins the
//! corpus. A recording is of every application, the one that was open beside
//! the scenario's among them.

use std::collections::{BTreeMap, BTreeSet};

use crate::format::{
    ElementId, EventKind, Hwnd, Line, MsaaProps, Process, Property, Signal, Step, Value,
};
use crate::world::{LoadError, World, parse};

/// The shell's own programs, by their identities.
const SHELL: [&str; 8] = [
    "applicationframehost",
    "csrss",
    "dwm",
    "explorer",
    "searchhost",
    "shellexperiencehost",
    "startmenuexperiencehost",
    "textinputhost",
];

/// The properties that say what an element shows.
pub(crate) const SHOWN: [&str; 8] = [
    "FullDescription",
    "HelpText",
    "ItemStatus",
    "LegacyIAccessibleDescription",
    "LegacyIAccessibleName",
    "LegacyIAccessibleValue",
    "Name",
    "ValueValue",
];

/// The programs whose text a recording holds, but for the shell's and those
/// that the scenario's steps name.
///
/// # Errors
///
/// When it is not a recording in the current format.
pub fn others(world: &str) -> Result<BTreeSet<String>, LoadError> {
    World::load(world)?;
    let lines = world.lines().enumerate();
    let lines: Vec<Line> = lines
        .map(|(i, line)| parse(i, line))
        .collect::<Result<_, LoadError>>()?;
    let owners = Owners::of(&lines);
    let shown = lines.iter().filter_map(|line| owners.shows(line));
    let shown: BTreeSet<u32> = shown.collect();
    let names = shown.into_iter().map(|pid| owners.name(pid));
    Ok(names.flatten().collect())
}

/// Which process each thing is of.
#[derive(Default)]
struct Owners<'a> {
    processes: BTreeMap<u32, &'a Process>,
    windows: BTreeMap<Hwnd, u32>,
    elements: BTreeMap<&'a ElementId, u32>,
    steps: Vec<String>,
}

impl<'a> Owners<'a> {
    fn of(lines: &'a [Line]) -> Self {
        let mut owners = Self::default();
        for line in lines {
            match line {
                Line::Process(process) => {
                    owners.processes.insert(process.pid, process);
                }
                Line::Window(window) => {
                    owners.windows.insert(window.hwnd, window.pid);
                }
                Line::Element(element) => {
                    let pid = process_of(&element.props);
                    owners.elements.extend(pid.map(|pid| (&element.id, pid)));
                }
                Line::Event(event) => {
                    if let EventKind::Uia { sender, cached, .. } = &event.kind {
                        let pid = process_of(cached);
                        owners.elements.extend(pid.map(|pid| (sender, pid)));
                    }
                }
                Line::Step(Step { target, until, .. }) => {
                    let until = until.as_deref().unwrap_or("");
                    owners
                        .steps
                        .push(format!("{target} {until}").to_lowercase());
                }
                _ => {}
            }
        }
        owners
    }

    /// The process that a line holds text of.
    fn shows(&self, line: &Line) -> Option<u32> {
        let element = |id| self.elements.get(id).copied();
        let window = |hwnd| self.windows.get(hwnd).copied();
        match line {
            Line::Window(line) if !line.text.is_empty() => Some(line.pid),
            Line::Element(line) if shown(&line.props) => element(&line.id),
            Line::Text(line) if !line.content.is_empty() => element(&line.element),
            Line::Msaa(line) if object_shown(&line.props) => window(&line.id.hwnd),
            Line::Message(line) if line.buffer.is_some() => window(&line.hwnd),
            Line::Event(line) => match &line.kind {
                EventKind::Uia {
                    signal,
                    sender,
                    cached,
                    ..
                } if shown(cached) || matches!(signal, Signal::Notification { .. }) => {
                    element(sender)
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// A process, unless it is the shell's or the scenario's.
    fn name(&self, pid: u32) -> Option<String> {
        let Some(process) = self.processes.get(&pid) else {
            return Some(format!("process {pid}, which the recorder could not ask"));
        };
        let file = process.image.rsplit('\\').next().unwrap_or("");
        let named = self
            .steps
            .iter()
            .any(|step| step.contains(&process.identity));
        let known = named || SHELL.contains(&process.identity.as_str());
        (!known).then(|| file.to_owned())
    }
}

fn process_of(props: &BTreeMap<String, Property>) -> Option<u32> {
    match props.get("ProcessId")?.plain {
        Value::I4(pid) => Some(pid.cast_unsigned()),
        _ => None,
    }
}

fn is_text(value: &Value) -> bool {
    matches!(value, Value::Text(text) if !text.is_empty())
}

fn shown(props: &BTreeMap<String, Property>) -> bool {
    let mut props = SHOWN.iter().filter_map(|name| props.get(*name));
    props.any(|property| is_text(&property.plain))
}

fn object_shown(props: &MsaaProps) -> bool {
    [&props.name, &props.value, &props.description]
        .into_iter()
        .any(is_text)
}
