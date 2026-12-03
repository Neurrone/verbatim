//! A recording, parsed once into what the server looks up.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::clock::{Deed, Gate};
use crate::format::{
    Clipboard, Desktop, Element, ElementId, Event, FORMAT, Foreground, Header, Hwnd, Line,
    MessageLine, Msaa, ObjectId, Process, Step, Subject, Thread, Window, WorldTime,
};
use crate::reads::Why;
use crate::server::What;
use crate::text::Text;

/// One recorded fact, and when the read that found it began and ended.
#[derive(Debug)]
struct Entry<T> {
    t0: WorldTime,
    t1: WorldTime,
    fact: T,
}

/// What was recorded of one thing. Of the reads begun by a time, the one
/// that ended last answers, so a read that an earlier one outlasted is not
/// kept, and both times rise.
#[derive(Debug)]
pub(crate) struct Timeline<T>(Vec<Entry<T>>);

impl<T> Timeline<T> {
    fn put(&mut self, t0: WorldTime, t1: WorldTime, fact: T) {
        let place = self.0.partition_point(|entry| entry.t0 <= t0);
        if place > 0 && self.0[place - 1].t1 > t1 {
            return;
        }
        let outlasted = self.0[place..].partition_point(|entry| entry.t1 < t1);
        let entry = Entry { t0, t1, fact };
        self.0.splice(place..place + outlasted, [entry]);
    }

    fn entry(&self, at: WorldTime) -> Result<&Entry<T>, Why> {
        match self.0.partition_point(|entry| entry.t0 <= at) {
            0 if self.0.is_empty() => Err(Why::NeverRecorded),
            0 => Err(Why::NotYetRecorded),
            count => Ok(&self.0[count - 1]),
        }
    }

    /// What held at `at`, when the reader has still to do what was recorded
    /// at `untaken`: a read that spans that may have found its result.
    pub(crate) fn at(&self, at: WorldTime, untaken: Option<WorldTime>) -> Result<&T, Why> {
        let entry = self.entry(at)?;
        if untaken.is_some_and(|untaken| entry.t0 < untaken && untaken < entry.t1) {
            return Err(Why::SpansAction);
        }
        Ok(&entry.fact)
    }
}

impl<T> Default for Timeline<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

/// Timelines by what they are of.
#[derive(Debug)]
pub(crate) struct Timelines<K, T>(BTreeMap<K, Timeline<T>>);

impl<K: Ord, T> Timelines<K, T> {
    fn put(&mut self, key: K, t0: WorldTime, t1: WorldTime, fact: T) {
        self.0.entry(key).or_default().put(t0, t1, fact);
    }

    pub(crate) fn at(&self, key: &K, at: WorldTime, untaken: Option<WorldTime>) -> Result<&T, Why> {
        self.0.get(key).ok_or(Why::NeverRecorded)?.at(at, untaken)
    }

    /// Everything recorded by `at`, to search: what is found is read with
    /// [`Self::at`] before it answers.
    pub(crate) fn all(&self, at: WorldTime) -> impl Iterator<Item = &T> {
        let entries = self.0.values().filter_map(move |line| line.entry(at).ok());
        entries.map(|entry| &entry.fact)
    }
}

impl<K, T> Default for Timelines<K, T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

/// A window message as its sender writes it, with the structure it names.
pub(crate) type MessageKey = (Hwnd, u32, u64, i64, Option<Vec<u8>>);

/// A loaded recording. `None` in a timeline is something that went.
#[derive(Debug)]
pub struct World {
    pub(crate) header: Header,
    pub(crate) processes: Timelines<u32, Process>,
    pub(crate) windows: Timelines<Hwnd, Option<Window>>,
    pub(crate) foreground: Timeline<Foreground>,
    pub(crate) threads: Timelines<u32, Thread>,
    pub(crate) desktop: Timeline<Desktop>,
    pub(crate) elements: Timelines<ElementId, Option<Element>>,
    pub(crate) focus: Timeline<ElementId>,
    pub(crate) objects: Timelines<ObjectId, Option<Msaa>>,
    pub(crate) texts: Timelines<ElementId, Text>,
    pub(crate) messages: Timelines<MessageKey, MessageLine>,
    pub(crate) clipboard: Timeline<Clipboard>,
    /// The events, by time.
    pub(crate) events: Vec<Event>,
    /// The inputs and markers, by time, which nothing a reader does moves.
    pub(crate) script: Vec<(WorldTime, What)>,
    /// What the recorded reader did to an application, by time, until the
    /// replay's clock takes it.
    pub(crate) gates: Vec<Gate>,
}

/// Why a recording did not load.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LoadError {
    /// The first line is not a header.
    NoHeader,
    /// The header names another format version.
    Version(u32),
    /// A line, counted from 1, is not one the format allows.
    Line(usize, String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHeader => write!(f, "the first line is not a header"),
            Self::Version(found) => write!(f, "format version {found}, where {FORMAT} is read"),
            Self::Line(number, why) => write!(f, "line {number}: {why}"),
        }
    }
}

impl std::error::Error for LoadError {}

/// As much of a header as every version has.
#[derive(Deserialize)]
struct AnyHeader {
    header: AnyVersion,
}

#[derive(Deserialize)]
struct AnyVersion {
    format: u32,
}

impl World {
    /// Parses a recording.
    ///
    /// # Errors
    ///
    /// When it is not a recording in the current format.
    pub fn load(text: &str) -> Result<Self, LoadError> {
        let mut lines = text.lines().enumerate();
        let first = lines.next().map_or("", |line| line.1);
        let any: AnyHeader = serde_json::from_str(first).map_err(|_| LoadError::NoHeader)?;
        if any.header.format != FORMAT {
            return Err(LoadError::Version(any.header.format));
        }
        let Line::Header(header) = parse(0, first)? else {
            return Err(LoadError::NoHeader);
        };
        let mut world = Self {
            header: *header,
            processes: Timelines::default(),
            windows: Timelines::default(),
            foreground: Timeline::default(),
            threads: Timelines::default(),
            desktop: Timeline::default(),
            elements: Timelines::default(),
            focus: Timeline::default(),
            objects: Timelines::default(),
            texts: Timelines::default(),
            messages: Timelines::default(),
            clipboard: Timeline::default(),
            events: Vec::new(),
            script: Vec::new(),
            gates: Vec::new(),
        };
        for (i, line) in lines {
            world
                .add(parse(i, line)?)
                .map_err(|why| LoadError::Line(i + 1, why))?;
        }
        world.events.sort_by_key(|event| event.t);
        world.script.sort_by_key(|entry| entry.0);
        world.gates.sort_by_key(|gate| gate.at);
        Ok(world)
    }

    fn add(&mut self, line: Line) -> Result<(), String> {
        match line {
            Line::Header(_) => return Err("a second header".to_owned()),
            Line::Process(line) => self.processes.put(line.pid, line.t, line.t, line),
            Line::Window(line) => self.windows.put(line.hwnd, line.t, line.t, Some(line)),
            Line::Foreground(line) => self.foreground.put(line.t, line.t, line),
            Line::Thread(line) => self.threads.put(line.tid, line.t, line.t, line),
            Line::Desktop(line) => self.desktop.put(line.t, line.t, line),
            Line::Element(line) => {
                read_in_order(line.t0, line.t1)?;
                self.elements
                    .put(line.id.clone(), line.t0, line.t1, Some(*line));
            }
            Line::Focus(line) => self.focus.put(line.t, line.t, line.id),
            Line::Gone(line) => match line.what {
                Subject::Element(id) => self.elements.put(id, line.t, line.t, None),
                Subject::Object(id) => self.objects.put(id, line.t, line.t, None),
                Subject::Window(id) => self.windows.put(id, line.t, line.t, None),
            },
            Line::Msaa(line) => {
                read_in_order(line.t0, line.t1)?;
                self.objects.put(line.id, line.t0, line.t1, Some(*line));
            }
            Line::Text(line) => {
                read_in_order(line.t0, line.t1)?;
                let (element, t0, t1) = (line.element.clone(), line.t0, line.t1);
                self.texts.put(element, t0, t1, Text::parse(*line)?);
            }
            Line::Message(line) => {
                let sent = line.sent.clone();
                let key = (line.hwnd, line.msg, line.wparam, line.lparam, sent);
                self.messages.put(key, line.t, line.t, line);
            }
            Line::Event(line) => self.events.push(line),
            Line::Key(line) => {
                if let Some(passed) = line.passed {
                    read_in_order(line.t, passed)?;
                    let deed = Deed::Pass {
                        vk: line.vk,
                        extended: line.flags & 1 != 0,
                        released: line.flags & 0x80 != 0,
                    };
                    self.gate(passed, deed, None);
                }
                self.script.push((line.t, What::Key(line)));
            }
            Line::Act(line) => {
                if let Some(event) = line.event {
                    read_in_order(line.t, event)?;
                }
                self.gate(line.t, Deed::Act(line.action), line.event);
            }
            Line::Step(line) => self.script.push((line.t, What::Step(line))),
            Line::End(line) => self.script.push((line.t, What::End(line))),
            Line::Reader(line) => self.script.push((line.t, What::Reader(line))),
            Line::Clipboard(line) => self.clipboard.put(line.t, line.t, line),
        }
        Ok(())
    }

    fn gate(&mut self, at: WorldTime, deed: Deed, event: Option<WorldTime>) {
        self.gates.push(Gate {
            at,
            deed,
            event,
            done: None,
        });
    }

    /// The recording machine's facts.
    #[must_use]
    pub fn header(&self) -> &Header {
        &self.header
    }

    /// The scenario's steps, in order.
    pub fn steps(&self) -> impl Iterator<Item = &Step> {
        self.script.iter().filter_map(|(_, what)| match what {
            What::Step(step) => Some(step),
            _ => None,
        })
    }
}

fn parse(index: usize, line: &str) -> Result<Line, LoadError> {
    serde_json::from_str(line).map_err(|error| LoadError::Line(index + 1, error.to_string()))
}

fn read_in_order(from: WorldTime, to: WorldTime) -> Result<(), String> {
    if from > to {
        return Err(format!("it ends at {} before it began, {}", to.0, from.0));
    }
    Ok(())
}
