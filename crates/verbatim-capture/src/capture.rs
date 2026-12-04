//! One round of world capture: the events that arrived, what was read for
//! them, and the lines for what the world does not say yet.

use std::collections::{BTreeMap, BTreeSet};

use verbatim_world::format::{
    Clipboard, ElementId, Event, EventKind, Hwnd, Line, ObjectId, Property, Value, WorldTime,
};
use windows::Win32::UI::Accessibility::IUIAutomationElement;
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_DESKTOPSWITCH, OBJID_CARET, OBJID_CURSOR,
};
use windows::core::Result;

use crate::clock::Clock;
use crate::desktop::{self, Facts};
use crate::edit::Edit;
use crate::elements::{Cause, Elements, Failure};
use crate::hooks::RawEvent;
use crate::msaa::Live;
use crate::names;
use crate::objects::Written;
use crate::text::Sampled;
use crate::uia::{Raised, Uia, UiaText};

/// What arrived.
pub enum Arrival {
    /// A UI Automation event.
    Uia(Raised),
    /// A `WinEvent`, with when.
    Win(WorldTime, RawEvent),
    /// The clipboard changed, with when.
    Clipboard(WorldTime),
}

/// The focused element with its text.
struct Focused {
    id: ElementId,
    text: UiaText,
}

/// World capture, on one thread, which waits for applications.
pub struct Capture {
    clock: Clock,
    uia: Uia,
    msaa: Live,
    elements: Elements,
    objects: Written,
    facts: Facts,
    edit: Edit,
    focused: Option<Focused>,
    sampled: Sampled<<UiaText as crate::text::Provider>::Range>,
    /// What could not be recorded, so that the recording is refused.
    pub faults: Vec<String>,
}

impl Capture {
    /// Starts capture on this thread: nothing else in the process may use UI
    /// Automation until it returns. Answers the header and the first lines.
    /// `recorder` is the recorder's commit.
    ///
    /// # Errors
    ///
    /// When Windows or UI Automation does not answer.
    pub fn start(clock: Clock, recorder: String) -> Result<(Self, Vec<Line>)> {
        let uia = Uia::new(clock)?;
        let root = uia.root().map_err(|_| windows::core::Error::empty())?;
        let mut header = desktop::machine(recorder, &clock)?;
        let mut capture = Self {
            clock,
            msaa: Live::new(clock)?,
            elements: Elements::new(&root),
            objects: Written::default(),
            facts: Facts::default(),
            edit: Edit::default(),
            focused: None,
            sampled: Sampled::default(),
            faults: Vec::new(),
            uia,
        };
        header.defaults = capture.elements.defaults().clone();
        header.custom_properties = capture.uia.custom_properties.clone();
        header.custom_annotations = capture.uia.custom_annotations.clone();
        let mut lines = vec![Line::Header(Box::new(header))];
        lines.extend(capture.facts.session(clock.now())?);
        Ok((capture, lines))
    }

    /// UI Automation, to register for its events.
    #[must_use]
    pub fn uia(&self) -> &Uia {
        &self.uia
    }

    /// Reads what the policy asks for after what arrived. With nothing, as
    /// at the start, it reads the focus and the foreground.
    pub fn round(&mut self, arrived: Vec<Arrival>) -> Vec<Line> {
        let mut round = Round::default();
        if arrived.is_empty() {
            round.reads(self.clock.now());
        }
        for arrival in arrived {
            self.arrived(arrival, &mut round);
        }
        let Round {
            mut lines,
            times,
            senders,
            objects,
            mut windows,
        } = round;
        let Some((first, last)) = times else {
            return lines;
        };
        lines.extend(self.facts.look(last));
        let front = self.facts.foreground();
        windows.extend(front);
        let cause = Cause {
            first,
            last,
            senders: senders.into_iter().collect(),
            windows: front.into_iter().collect(),
        };
        let (read, focus) = self.elements.read(&mut self.uia, &cause);
        windows.extend(read.iter().filter_map(window_of));
        lines.extend(read);
        self.refocus(focus);
        let focused = self.focused.as_ref().map(|focused| &focused.id);
        let changed = cause
            .senders
            .iter()
            .any(|sender| Some(&sender.0) == focused);
        lines.extend(self.text(Some(first), changed));
        lines.extend(self.edit.read(first, self.facts.focus()));
        let objects: Vec<_> = objects.into_iter().collect();
        lines.extend(self.objects.read(&mut self.msaa, first, &objects));
        lines.extend(self.facts.read(last, windows));
        lines
    }

    /// What can change with no event: the focused text, its caret and
    /// selection, and which processes run.
    pub fn sample(&mut self) -> Vec<Line> {
        let mut lines = self.text(None, false);
        let now = self.clock.now();
        lines.extend(self.edit.read(now, self.facts.focus()));
        lines.extend(self.facts.exits(now));
        lines
    }

    /// The reader's in-process helper registered in a process.
    pub fn helped(&mut self, pid: u32) -> Option<Line> {
        self.facts.helped(self.clock.now(), pid)
    }

    fn arrived(&mut self, arrival: Arrival, round: &mut Round) {
        match arrival {
            Arrival::Uia(raised) => {
                let Ok(sender) = raised.sender.resolve() else {
                    self.faults.push("an event's sender was lost".to_owned());
                    return;
                };
                round.reads(raised.t);
                match self.uia.arrived(sender) {
                    Ok(found) => {
                        let kind = EventKind::Uia {
                            signal: raised.signal,
                            sender: found.id.clone(),
                            patterns: names::patterns(&found.props),
                            cached: self.elements.written(found.props),
                        };
                        round.lines.push(Line::Event(Event { t: raised.t, kind }));
                        round.senders.entry(found.id).or_insert(found.node);
                    }
                    Err(Failure::Gone(_) | Failure::Failed) => {
                        self.faults.push("an event's sender has no name".to_owned());
                    }
                }
            }
            Arrival::Win(t, raw) => {
                let object = ObjectId {
                    hwnd: Hwnd(raw.hwnd.cast_unsigned() as u64),
                    object: raw.object,
                    child: raw.child,
                };
                let kind = EventKind::Win {
                    event: raw.event,
                    object,
                    thread: raw.thread,
                    time: raw.time,
                };
                round.lines.push(Line::Event(Event { t, kind }));
                if raw.event == EVENT_SYSTEM_DESKTOPSWITCH {
                    match self.facts.session(t) {
                        Ok(lines) => round.lines.extend(lines),
                        Err(error) => self.faults.push(format!("the session: {error}")),
                    }
                }
                if names_object(&raw) {
                    round.reads(t);
                    round.objects.insert(object);
                    round.windows.insert(object.hwnd);
                }
            }
            Arrival::Clipboard(t) => match desktop::clipboard() {
                Ok(text) => round.lines.push(Line::Clipboard(Clipboard { t, text })),
                Err(error) => self.faults.push(format!("the clipboard: {error}")),
            },
        }
    }
}

impl Capture {
    /// Takes the text of the element that has the focus now.
    fn refocus(&mut self, focus: Option<IUIAutomationElement>) {
        let id = self.elements.focus();
        if self.focused.as_ref().map(|focused| &focused.id) == id {
            return;
        }
        self.focused = id.zip(focus).and_then(|(id, focus)| {
            let text = UiaText::of(&focus, self.clock)?;
            let id = id.clone();
            Some(Focused { id, text })
        });
    }

    /// The focused text, with the elements it embeds.
    fn text(&mut self, t0: Option<WorldTime>, changed: bool) -> Vec<Line> {
        let Some(Focused { id, text }) = &mut self.focused else {
            return Vec::new();
        };
        let Some(line) = self.sampled.read(text, id, t0, changed) else {
            return Vec::new();
        };
        let now = t0.unwrap_or_else(|| self.clock.now());
        let embedded = std::mem::take(&mut text.embedded);
        let mut lines = vec![line];
        for (id, element) in embedded {
            if !self.elements.has(&id) {
                lines.extend(self.elements.add(&mut self.uia, now, &element));
            }
        }
        lines
    }
}

/// What one round gathers of its events.
#[derive(Default)]
struct Round {
    /// The events' own lines.
    lines: Vec<Line>,
    /// When the first and the last event arrived that something is read for.
    times: Option<(WorldTime, WorldTime)>,
    senders: BTreeMap<ElementId, IUIAutomationElement>,
    objects: BTreeSet<ObjectId>,
    windows: BTreeSet<Hwnd>,
}

impl Round {
    fn reads(&mut self, t: WorldTime) {
        let (first, last) = self.times.unwrap_or((t, t));
        self.times = Some((first.min(t), last.max(t)));
    }
}

/// Whether an event says something of an object that could be read. The
/// mouse pointer's do not, and an object that moved has only moved, which
/// applications say for each frame, but for the caret (Claude, 2026-12-04).
fn names_object(raw: &RawEvent) -> bool {
    // The system's, IAccessible2's and the objects' own.
    let about = matches!(raw.event, 0x1..=0xFF | 0x101..=0x1FF | 0x8000..=0x80FF);
    let moved = raw.event == EVENT_OBJECT_LOCATIONCHANGE && raw.object != OBJID_CARET.0;
    about && !moved && raw.hwnd != 0 && raw.object != OBJID_CURSOR.0
}

/// The window an element is.
fn window_of(line: &Line) -> Option<Hwnd> {
    let Line::Element(element) = line else {
        return None;
    };
    let property: &Property = element.props.get("NativeWindowHandle")?;
    match property.plain {
        Value::I4(hwnd) if hwnd != 0 => Some(Hwnd(hwnd.cast_unsigned().into())),
        _ => None,
    }
}
