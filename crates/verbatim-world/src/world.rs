//! A recording, parsed once into what the server looks up.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::clock::{Deed, Gate};
use crate::format::{
    Clipboard, Desktop, Element, ElementId, Event, EventKind, FORMAT, Foreground, Header, Hwnd,
    Line, MessageLine, Msaa, ObjectId, Of, Process, Property, Say, Speech, Step, Subject, Thread,
    Window, WorldTime,
};
use crate::reads::{DESTROYED, Why, by_element, caret_moved, happened, is_called, window_of};
use crate::server::What;
use crate::text::Text;

/// One of the recorder's reads of a thing: when it began and when it ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadTimes(pub WorldTime, pub WorldTime);

/// What was recorded of one thing, by when each read began.
#[derive(Debug)]
pub(crate) struct Timeline<T>(Vec<(ReadTimes, T)>);

impl<T> Timeline<T> {
    fn put(&mut self, times: ReadTimes, fact: T) {
        let place = self.0.partition_point(|entry| entry.0.0 <= times.0);
        self.0.insert(place, (times, fact));
    }

    /// What held at `at`, of something that no read found.
    pub(crate) fn at(&self, at: WorldTime) -> Result<&T, Why> {
        let when = When {
            at,
            untaken: None,
            held: false,
        };
        self.read(when, |_, _, _| false)
    }

    /// Of the reads begun by `when`, the one that ended last. A read that
    /// spans its untaken action does not count yet. The answer is stale when
    /// the thing `raised` an event after that read, given its start and what
    /// it found, began, and by `when`: if a later read did not count, or if
    /// `when` is held.
    pub(crate) fn read(
        &self,
        when: When,
        raised: impl Fn(WorldTime, WorldTime, &T) -> bool,
    ) -> Result<&T, Why> {
        if self.0.is_empty() {
            return Err(Why::NeverRecorded);
        }
        let (begun, _) = self
            .0
            .split_at(self.0.partition_point(|entry| entry.0.0 <= when.at));
        let counts = |times: ReadTimes| when.untaken.is_none_or(|untaken| times.1 <= untaken);
        let counted = begun.iter().filter(|entry| counts(entry.0));
        let last = counted.max_by_key(|entry| entry.0.1);
        let (times, fact) = last.ok_or(Why::NotYetRecorded)?;
        let lagging = begun.iter().any(|entry| !counts(entry.0));
        let lagging = lagging || when.held;
        if lagging && raised(times.0, when.at, fact) {
            return Err(Why::Stale);
        }
        Ok(fact)
    }
}

/// When a read is answered, with what decides which of the recorder's reads
/// count.
#[derive(Clone, Copy, Debug)]
pub(crate) struct When {
    pub(crate) at: WorldTime,
    /// When the recorded reader did what this one has still to do.
    pub(crate) untaken: Option<WorldTime>,
    /// Whether `at` is in or follows a step the recorder read nothing in,
    /// before its read at the step's end, so that what raised an event by
    /// then is known only from that read ([`World::held`]).
    pub(crate) held: bool,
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
    fn put(&mut self, key: K, times: ReadTimes, fact: T) {
        self.0.entry(key).or_default().put(times, fact);
    }

    fn of(&self, key: &K) -> Result<&Timeline<T>, Why> {
        self.0.get(key).ok_or(Why::NeverRecorded)
    }

    pub(crate) fn read(
        &self,
        key: &K,
        when: When,
        raised: impl Fn(WorldTime, WorldTime, &T) -> bool,
    ) -> Result<&T, Why> {
        self.of(key)?.read(when, raised)
    }

    /// What one read found, whatever was read since.
    pub(crate) fn kept(&self, key: &K, times: ReadTimes) -> Result<&T, Why> {
        let mut entries = self.of(key)?.0.iter().rev();
        let kept = entries.find(|entry| entry.0 == times);
        Ok(&kept.ok_or(Why::NeverRecorded)?.1)
    }

    /// Everything's answer at `at`, to search: what is found is read with
    /// [`Self::read`] before it answers.
    pub(crate) fn all(&self, when: When) -> impl Iterator<Item = &T> {
        let lines = self.0.values();
        lines.filter_map(move |line| line.read(when, |_, _, _| false).ok())
    }
}

impl<K: Ord, T> Timelines<K, Option<T>> {
    /// What something that is gone at `at` was.
    pub(crate) fn before(&self, key: &K, at: WorldTime) -> Option<&T> {
        let entries = self.0.get(key)?.0.iter().rev();
        let mut begun = entries.filter(|entry| entry.0.0 <= at);
        begun.find_map(|entry| entry.1.as_ref())
    }
}

impl Timelines<ElementId, Option<Element>> {
    /// Gives each line's [`Element::unread`] properties the values of the
    /// element's read that ended last before it ended, whatever their
    /// dates, since each line's values are what its read found when it
    /// ran. One that read does not have, or that follows the element's
    /// going, stays unread, a miss.
    fn answer_unread(&mut self) {
        for timeline in self.0.values_mut() {
            // By when each read ended; a stable sort keeps the timeline's
            // order among reads that ended together.
            let mut by_end: Vec<_> = timeline.0.iter_mut().collect();
            by_end.sort_by_key(|entry| entry.0.1);
            let mut rest = by_end.as_mut_slice();
            while let Some((prior, after)) = rest.split_first_mut() {
                let Some(place) = after.first_mut() else {
                    break;
                };
                if let (Some(prior), Some(element)) = (prior.1.as_ref(), place.1.as_mut()) {
                    let found: Vec<_> = element
                        .unread
                        .iter()
                        .filter_map(|name| Some((name.clone(), prior.props.get(name)?.clone())))
                        .collect();
                    element
                        .unread
                        .retain(|name| !found.iter().any(|(read, _)| read == name));
                    element.props.extend(found);
                }
                rest = after;
            }
        }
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
    /// When the recorder's read at the end of each step that read nothing
    /// began, by the step's number.
    resumed: BTreeMap<u32, WorldTime>,
    /// What the recorded reader did to an application, by time, until the
    /// replay's clock takes it.
    pub(crate) gates: Vec<Gate>,
    /// What the recorded reader requested, by time.
    pub(crate) says: Vec<Say>,
    /// What the recorded reader gave its synthesizer, by time.
    pub(crate) speech: Vec<Speech>,
}

/// Why a recording did not load.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LoadError {
    /// The first line is not a header, and why.
    NoHeader(String),
    /// The header names another format version.
    Version(u32),
    /// A line, counted from 1, is not one the format allows.
    Line(usize, String),
    /// The utterances and the `say` lines disagree.
    Speech(String),
    /// A `resumed` line names no step that read nothing.
    Resumed(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHeader(why) => write!(f, "the first line is not a header: {why}"),
            Self::Version(found) => write!(f, "format version {found}, where {FORMAT} is read"),
            Self::Line(number, why) => write!(f, "line {number}: {why}"),
            Self::Speech(why) => write!(f, "speech: {why}"),
            Self::Resumed(why) => write!(f, "steps: {why}"),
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
        let any: AnyHeader =
            serde_json::from_str(first).map_err(|error| LoadError::NoHeader(error.to_string()))?;
        if any.header.format != FORMAT {
            return Err(LoadError::Version(any.header.format));
        }
        let Line::Header(header) = parse(0, first)? else {
            return Err(LoadError::NoHeader("it is another kind of line".to_owned()));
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
            resumed: BTreeMap::new(),
            gates: Vec::new(),
            says: Vec::new(),
            speech: Vec::new(),
        };
        let lines = lines.map(|(i, line)| Ok((i.saturating_add(1), parse(i, line)?)));
        let mut lines = lines.collect::<Result<Vec<_>, _>>()?;
        // The events first, which say when what was read came to be, and the
        // texts last, whose elements say which window shows their caret.
        lines.sort_by_key(|(_, line)| match line {
            Line::Event(_) => 0,
            Line::Text(_) => 2,
            Line::Header(_)
            | Line::Process(_)
            | Line::Window(_)
            | Line::Foreground(_)
            | Line::Thread(_)
            | Line::Desktop(_)
            | Line::Element(_)
            | Line::Focus(_)
            | Line::Gone(_)
            | Line::Msaa(_)
            | Line::Message(_)
            | Line::Key(_)
            | Line::Act(_)
            | Line::Step(_)
            | Line::End(_)
            | Line::Resumed(_)
            | Line::Reader(_)
            | Line::Say(_)
            | Line::Speech(_)
            | Line::Clipboard(_) => 1,
        });
        for (number, line) in lines {
            world
                .add(line)
                .map_err(|why| LoadError::Line(number, why))?;
        }
        world.elements.answer_unread();
        world.events.sort_by_key(|event| event.t);
        world.script.sort_by_key(|entry| entry.0);
        world.gates.sort_by_key(|gate| gate.at);
        world.speech.sort_by_key(|speech| speech.t);
        world.says.sort_by_key(|say| say.t);
        world.check_speech()?;
        world.check_resumed()?;
        Ok(world)
    }

    /// The first event from a source that came during a read.
    fn during(&self, read: ReadTimes, source: impl Fn(&EventKind) -> bool) -> Option<&Event> {
        let events = self.events.iter();
        let events = events.filter(|event| read.0 <= event.t && event.t <= read.1);
        let events = events.filter(|event| source(&event.kind));
        events.min_by_key(|event| event.t)
    }

    fn add(&mut self, line: Line) -> Result<(), String> {
        match line {
            Line::Header(_) => return Err("a second header".to_owned()),
            Line::Process(line) => self
                .processes
                .put(line.pid, found(line.t, line.ended)?, line),
            Line::Window(line) => {
                self.windows
                    .put(line.hwnd, found(line.t, line.ended)?, Some(line));
            }
            Line::Foreground(line) => self.foreground.put(found(line.t, line.ended)?, line),
            Line::Thread(line) => self.threads.put(line.tid, found(line.t, line.ended)?, line),
            Line::Desktop(line) => self.desktop.put(found(line.t, line.ended)?, line),
            Line::Element(line) => {
                read_in_order(line.t0, line.began.unwrap_or(line.t0))?;
                read_in_order(line.began.unwrap_or(line.t0), line.t1)?;
                unread_alone(&line, &self.header.defaults)?;
                self.elements
                    .put(line.id.clone(), ReadTimes(line.t0, line.t1), Some(*line));
            }
            Line::Focus(line) => self.focus.put(found(line.t, line.ended)?, line.id),
            Line::Gone(line) => {
                let mut times = found(line.t, line.ended)?;
                match line.what {
                    Subject::Element(id) => self.elements.put(id, times, None),
                    Subject::Object(id) => self.objects.put(id, times, None),
                    Subject::Window(id) => {
                        // One read before exists until it is destroyed, not only
                        // until it hides.
                        let destroyed = self.during(times, |kind| happened(kind, id, DESTROYED));
                        if let Some(destroyed) = destroyed
                            && self.windows.before(&id, times.0).is_some()
                        {
                            times.0 = destroyed.t;
                        }
                        self.windows.put(id, times, None);
                    }
                }
            }
            Line::Msaa(line) => {
                read_in_order(line.t0, line.began.unwrap_or(line.t0))?;
                read_in_order(line.began.unwrap_or(line.t0), line.t1)?;
                self.objects
                    .put(line.id, ReadTimes(line.t0, line.t1), Some(*line));
            }
            Line::Text(mut line) => {
                read_in_order(line.t0, line.t1)?;
                let times = ReadTimes(line.t0, line.t1);
                // A caret that moved is found once the program tells it, which
                // is the latest that it can have moved: by the text's own
                // event, or by moving the caret that Windows shows in the
                // text's window, which may come first (Claude, 2026-12-06).
                let element = self.elements.of(&line.element).ok();
                let element = element.and_then(|read| read.at(line.t0).ok()?.as_ref());
                let window = element.and_then(window_of);
                let moved = self.during(times, |kind| {
                    (by_element(kind, &line.element)
                        && is_called(kind, "Text_TextSelectionChanged"))
                        || window.is_some_and(|hwnd| caret_moved(kind, hwnd))
                });
                line.t0 = moved.map_or(line.t0, |moved| moved.t);
                let (element, times) = (line.element.clone(), ReadTimes(line.t0, line.t1));
                self.texts.put(element, times, Text::parse(*line)?);
            }
            Line::Message(line) => {
                let sent = line.sent.clone();
                let key = (line.hwnd, line.msg, line.wparam, line.lparam, sent);
                self.messages.put(key, found(line.t, line.ended)?, line);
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
            Line::Resumed(line) => {
                if self.resumed.insert(line.n, line.t).is_some() {
                    return Err(format!("a second read at step {}'s end", line.n));
                }
            }
            Line::Reader(line) => self.script.push((line.t, What::Reader(line))),
            // The world serves no read of either.
            Line::Say(line) => self.says.push(line),
            Line::Speech(line) => {
                if let Some(heard) = line.heard {
                    read_in_order(line.t, heard)?;
                }
                self.speech.push(line);
            }
            Line::Clipboard(line) => self.clipboard.put(ReadTimes(line.t, line.t), line),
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

    /// What the recorded reader gave its synthesizer, in order, for a
    /// reference synthesizer to time its own speech by.
    #[must_use]
    pub fn speech(&self) -> &[Speech] {
        &self.speech
    }

    /// What the recorded reader requested, in order. The utterances its
    /// synthesizer was given of each are those in [`World::speech`] whose
    /// `of` names it.
    #[must_use]
    pub fn says(&self) -> &[Say] {
        &self.says
    }

    /// Each `say` is numbered once, and each utterance names a `say` there
    /// is.
    fn check_speech(&self) -> Result<(), LoadError> {
        let mut numbers = BTreeSet::new();
        if let Some(twice) = self.says.iter().find(|say| !numbers.insert(say.n)) {
            return Err(LoadError::Speech(format!("two says numbered {}", twice.n)));
        }
        let unknown = self.speech.iter().find_map(|speech| match speech.of {
            Of::Say(n) | Of::Ends(n) if !numbers.contains(&n) => Some(n),
            Of::Say(_) | Of::Ends(_) | Of::NoSay => None,
        });
        match unknown {
            Some(n) => Err(LoadError::Speech(format!(
                "an utterance of say {n}, which no say line numbers"
            ))),
            None => Ok(()),
        }
    }

    /// Whether `at` is after the start of a step that the recorder read
    /// nothing in ([`Step::reads_nothing`]) and before the recorder's read at
    /// its end began ([`Resumed`](crate::format::Resumed)), in that step or
    /// in the next, which the driver can begin before that read does: what
    /// the step's events changed is known only from that read. A thing that
    /// read found unchanged has no line of it, and its read before the step
    /// answers from then on. A step with no such read held to the
    /// recording's end.
    pub(crate) fn held(&self, at: WorldTime) -> bool {
        let (begun, _) = self
            .script
            .split_at(self.script.partition_point(|entry| entry.0 <= at));
        let mut held = begun.iter().filter_map(|(_, what)| match what {
            What::Step(step) if step.reads_nothing() => Some(self.resumed.get(&step.n)),
            What::Event(..) | What::Key(_) | What::Step(_) | What::End(_) | What::Reader(_) => None,
        });
        held.any(|resumed| resumed.is_none_or(|resumed| at < *resumed))
    }

    /// Each read at a step's end is of a step that read nothing, and begins
    /// after the step did.
    fn check_resumed(&self) -> Result<(), LoadError> {
        for (n, t) in &self.resumed {
            let step = self.steps().find(|step| step.n == *n);
            if !step.is_some_and(|step| step.reads_nothing() && step.t <= *t) {
                let why = format!("a read at the end of step {n}, which held no key before it");
                return Err(LoadError::Resumed(why));
            }
        }
        Ok(())
    }

    /// The scenario's steps, in order.
    pub fn steps(&self) -> impl Iterator<Item = &Step> {
        self.script.iter().filter_map(|(_, what)| match what {
            What::Step(step) => Some(step),
            What::Event(..) | What::Key(_) | What::End(_) | What::Reader(_) => None,
        })
    }
}

fn parse(index: usize, line: &str) -> Result<Line, LoadError> {
    serde_json::from_str(line)
        .map_err(|error| LoadError::Line(index.saturating_add(1), error.to_string()))
}

/// Refuses a property an element's read is said not to have asked for that
/// it has, or that a default answers.
fn unread_alone(line: &Element, defaults: &BTreeMap<String, Property>) -> Result<(), String> {
    let said = |name: &&String| line.props.contains_key(*name);
    if let Some(name) = line.unread.iter().find(said) {
        return Err(format!("{name} is both read and unread"));
    }
    let default = |name: &&String| defaults.contains_key(*name);
    if let Some(name) = line.unread.iter().find(default) {
        return Err(format!("{name} is unread and a default"));
    }
    Ok(())
}

/// The times of the read that found a fact of one line.
fn found(t: WorldTime, ended: Option<WorldTime>) -> Result<ReadTimes, String> {
    let ended = ended.unwrap_or(t);
    read_in_order(t, ended)?;
    Ok(ReadTimes(t, ended))
}

fn read_in_order(from: WorldTime, to: WorldTime) -> Result<(), String> {
    if from > to {
        return Err(format!("it ends at {} before it began, {}", to.0, from.0));
    }
    Ok(())
}
