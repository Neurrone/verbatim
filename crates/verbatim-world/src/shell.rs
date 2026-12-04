//! The text a recording holds of the desktop and the taskbar. They are the
//! person's own on the machine it was made on: icons, windows, networks and
//! devices. Only what Windows or the scenario put there may join the corpus.

use std::collections::BTreeMap;

use crate::format::{
    ElementId, EventKind, Hwnd, Line, Link, MsaaProps, Process, Property, Signal, Value,
};
use crate::others::SHOWN;
use crate::private::{bytes_of, names};
use crate::world::{LoadError, World, parse};

/// The classes of the desktop's and the taskbar's windows.
const SHELL: [&str; 4] = [
    "Progman",
    "Shell_SecondaryTrayWnd",
    "Shell_TrayWnd",
    "WorkerW",
];

/// What Windows itself shows there before anybody has used it (Claude,
/// 2026-12-04).
const OWN: [&str; 15] = [
    "Desktop",
    "DesktopWindowXamlSource",
    "File Explorer pinned",
    "FolderView",
    "Microsoft Edge",
    "Microsoft Edge pinned",
    "Program Manager",
    "Recycle Bin",
    "Running applications",
    "Search",
    "Show Desktop",
    "Show Hidden Icons",
    "Start",
    "Task View",
    "Taskbar",
];

/// What the clock's text begins with, which says only when it was (Claude,
/// 2026-12-04).
const CLOCK: &str = "Clock ";

/// A text of the desktop or the taskbar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellText {
    /// Its line, counted from 1.
    pub line: usize,
    /// The text.
    pub text: String,
    /// Whether Windows or the scenario put it there.
    pub fixture: bool,
}

/// Every text the recording holds of the desktop and the taskbar.
///
/// # Errors
///
/// When it is not a recording in the current format.
pub fn shell_texts(world: &str) -> Result<Vec<ShellText>, LoadError> {
    World::load(world)?;
    let lines = world.lines().enumerate();
    let lines: Vec<(usize, Line)> = lines
        .map(|(i, line)| Ok((i + 1, parse(i, line)?)))
        .collect::<Result<_, LoadError>>()?;
    Ok(texts(&lines))
}

pub(crate) fn texts(lines: &[(usize, Line)]) -> Vec<ShellText> {
    let places = Places::of(lines);
    let put = Put::of(lines);
    let shown = lines.iter().filter(|(_, line)| places.in_shell(line));
    let texts = shown.flat_map(|(line, shown)| {
        let texts = texts_of(shown).into_iter().filter(|text| !text.is_empty());
        texts.map(|text| ShellText {
            line: *line,
            fixture: put.there(&text),
            text,
        })
    });
    texts.collect()
}

/// Where each thing is.
#[derive(Default)]
struct Places<'a> {
    /// Each window's parent and class.
    windows: BTreeMap<Hwnd, (Option<Hwnd>, &'a str)>,
    parents: BTreeMap<&'a ElementId, &'a ElementId>,
    handles: BTreeMap<&'a ElementId, Hwnd>,
}

impl<'a> Places<'a> {
    fn of(lines: &'a [(usize, Line)]) -> Self {
        let mut places = Self::default();
        for (_, line) in lines {
            match line {
                Line::Window(window) => {
                    let place = (window.parent, window.class.as_str());
                    places.windows.insert(window.hwnd, place);
                }
                Line::Element(element) => {
                    if let Link::Is(parent) = &element.raw_parent {
                        places.parents.insert(&element.id, parent);
                    }
                    let hwnd = window_of(&element.runtime_id, &element.props);
                    places.handles.extend(hwnd.map(|hwnd| (&element.id, hwnd)));
                }
                Line::Event(event) => {
                    if let EventKind::Uia { sender, cached, .. } = &event.kind {
                        let hwnd = window_of(&[], cached);
                        places.handles.extend(hwnd.map(|hwnd| (sender, hwnd)));
                    }
                }
                _ => {}
            }
        }
        places
    }

    /// Whether a line is of something in the desktop or the taskbar.
    fn in_shell(&self, line: &Line) -> bool {
        let hwnd = match line {
            Line::Window(line) => Some(line.hwnd),
            Line::Element(line) => self.window(&line.id),
            Line::Text(line) => self.window(&line.element),
            Line::Msaa(line) => Some(line.id.hwnd),
            Line::Message(line) => Some(line.hwnd),
            Line::Event(line) => match &line.kind {
                EventKind::Uia { sender, .. } => self.window(sender),
                EventKind::Win { .. } => None,
            },
            _ => None,
        };
        let mut next = hwnd;
        // As far as there are windows, should two be each other's parent.
        for _ in 0..=self.windows.len() {
            let Some((parent, class)) = next.and_then(|hwnd| self.windows.get(&hwnd)) else {
                return false;
            };
            if SHELL.contains(class) {
                return true;
            }
            next = *parent;
        }
        false
    }

    /// The window that an element is in.
    fn window(&self, id: &ElementId) -> Option<Hwnd> {
        let mut next = id;
        for _ in 0..=self.parents.len() {
            if let Some(hwnd) = self.handles.get(next) {
                return Some(*hwnd);
            }
            next = self.parents.get(next)?;
        }
        None
    }
}

/// The window that an element is, or says in its runtime id that it is in.
fn window_of(runtime_id: &[i32], props: &BTreeMap<String, Property>) -> Option<Hwnd> {
    let own = match props.get("NativeWindowHandle").map(|own| &own.plain) {
        Some(Value::I4(hwnd)) if *hwnd != 0 => Some(*hwnd),
        _ => None,
    };
    let within = match runtime_id {
        [42, hwnd, ..] => Some(*hwnd),
        _ => None,
    };
    let hwnd = own.or(within)?;
    Some(Hwnd(hwnd.cast_unsigned().into()))
}

/// What the scenario puts on the desktop and the taskbar.
struct Put<'a> {
    steps: Vec<String>,
    /// The programs its steps name, and the reader.
    programs: Vec<&'a str>,
}

impl<'a> Put<'a> {
    fn of(lines: &'a [(usize, Line)]) -> Self {
        let steps = lines.iter().filter_map(|(_, line)| match line {
            Line::Step(step) => {
                let until = step.until.as_deref().unwrap_or("");
                Some(format!("{} {until}", step.target).to_lowercase())
            }
            _ => None,
        });
        let steps: Vec<String> = steps.collect();
        let named = |process: &Process| {
            let mut steps = steps.iter();
            !process.identity.is_empty() && steps.any(|step| step.contains(&process.identity))
        };
        let programs = lines.iter().filter_map(|(_, line)| match line {
            Line::Process(process) if named(process) => Some(process.identity.as_str()),
            Line::Reader(reader) => Some(reader.reader.as_str()),
            _ => None,
        });
        let programs = programs.collect();
        Self { steps, programs }
    }

    /// Whether a text is the scenario's or Windows' own. One with no letter
    /// or digit is a picture.
    fn there(&self, text: &str) -> bool {
        OWN.contains(&text)
            || text.starts_with(CLOCK)
            || !text.contains(char::is_alphanumeric)
            || self.steps.iter().any(|step| names(step, text))
            || self.programs.contains(&program_in(text).as_str())
    }
}

/// The program whose button on the taskbar shows `text`, its executable and
/// how many windows it has.
fn program_in(text: &str) -> String {
    let name = text.split(" - ").next().unwrap_or(text).to_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_owned()
}

/// The texts that a line shows.
fn texts_of(line: &Line) -> Vec<String> {
    let props = |props: &BTreeMap<String, Property>| {
        let shown = SHOWN.iter().filter_map(|name| props.get(*name));
        shown.filter_map(|shown| text(&shown.plain)).collect()
    };
    match line {
        Line::Window(line) => vec![line.text.clone()],
        Line::Element(line) => props(&line.props),
        Line::Text(line) => vec![line.content.clone()],
        Line::Msaa(line) => {
            let MsaaProps {
                name,
                value,
                description,
                help,
                ..
            } = &line.props;
            let fields = [name, value, description, help];
            fields.into_iter().filter_map(text).collect()
        }
        Line::Message(_) => {
            let texts = bytes_of(line).step_by(2);
            texts
                .map(|text| text.trim_end_matches('\0').to_owned())
                .collect()
        }
        Line::Event(line) => match &line.kind {
            EventKind::Uia { signal, cached, .. } => {
                let mut texts: Vec<String> = props(cached);
                match signal {
                    Signal::Property { name, value } if SHOWN.contains(&name.as_str()) => {
                        texts.extend(text(value));
                    }
                    Signal::Notification { text, .. } => texts.push(text.clone()),
                    _ => {}
                }
                texts
            }
            EventKind::Win { .. } => Vec::new(),
        },
        _ => Vec::new(),
    }
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::Text(text) => Some(text.clone()),
        _ => None,
    }
}
