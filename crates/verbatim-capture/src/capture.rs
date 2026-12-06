//! One round of world capture: the events that arrived, what was read for
//! them, and the lines for what the world does not say yet. Each read is
//! dated by the event that caused it ([`crate::said`]).

use std::collections::{BTreeMap, BTreeSet};

use verbatim_model::class::normalize;
use verbatim_world::format::{
    Act, Action, ElementId, Event, EventKind, Hwnd, Line, ObjectId, Property, Signal, Subject,
    Value, WorldTime,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_FOCUS, EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_DESKTOPSWITCH,
    EVENT_SYSTEM_FOREGROUND, OBJID_CARET, OBJID_CLIENT, OBJID_CURSOR, OBJID_WINDOW,
};

use crate::clipboard::Clip;
use crate::controls::Controls;
use crate::elements::{Cause, Elements, Found, Tree};
use crate::facts::{Facts, Windows};
use crate::hooks::RawEvent;
use crate::names;
use crate::objects::{Objects, Written};
use crate::said::earliest;
use crate::text::Sampled;

/// What arrived, with when.
pub enum Arrival<N> {
    /// A UI Automation event.
    Uia {
        /// When.
        t: WorldTime,
        /// Which.
        signal: Signal,
        /// Its sender, as it arrived.
        sender: Found<N>,
    },
    /// A `WinEvent`.
    Win(WorldTime, RawEvent),
    /// The clipboard changed.
    Clipboard(WorldTime),
}

/// World capture, on one thread, which waits for applications.
pub struct Capture<T: Tree, O, W> {
    /// UI Automation.
    pub tree: T,
    msaa: O,
    api: W,
    elements: Elements<T::Node>,
    objects: Written,
    facts: Facts,
    controls: Controls,
    clip: Clip,
    /// The texts read since the focus last changed, the focused one among
    /// them.
    texts: BTreeMap<ElementId, (T::Text, Sampled<T::Text>)>,
    /// What could not be recorded, so that the recording is refused.
    pub faults: Vec<String>,
}

impl<T: Tree, O: Objects, W: Windows> Capture<T, O, W> {
    /// Capture of what these answer, with the desktop's element as `root`
    /// read it.
    pub fn new(tree: T, msaa: O, api: W, root: &Found<T::Node>) -> Self {
        Self {
            tree,
            msaa,
            elements: Elements::new(root),
            objects: Written::default(),
            facts: Facts::default(),
            controls: Controls::default(),
            clip: Clip::default(),
            api,
            texts: BTreeMap::new(),
            faults: Vec::new(),
        }
    }

    /// The defaults a world's header gives.
    #[must_use]
    pub fn defaults(&self) -> &BTreeMap<String, Property> {
        self.elements.defaults()
    }

    /// Reads what a world begins with: the input desktop, the clipboard, the
    /// foreground and the focus.
    pub fn start(&mut self) -> Vec<Line> {
        let t = self.api.now();
        let mut lines = self.session(t);
        lines.extend(self.clip.read(&mut self.api));
        let round = Round {
            first: Some(t),
            ..Round::default()
        };
        lines.extend(self.read(round));
        lines
    }

    /// Reads what the policy asks for after what arrived.
    pub fn round(&mut self, arrived: Vec<Arrival<T::Node>>) -> Vec<Line> {
        let mut round = Round::default();
        let mut lines = Vec::new();
        for arrival in arrived {
            match arrival {
                Arrival::Uia {
                    t,
                    signal,
                    mut sender,
                } => {
                    self.elements.sender(&mut self.tree, t, &mut sender);
                    lines.push(round.uia(t, signal, &sender, &self.elements));
                }
                Arrival::Win(t, raw) => {
                    lines.push(round.win(t, &raw));
                    if raw.event == EVENT_SYSTEM_DESKTOPSWITCH {
                        lines.extend(self.session(t));
                    }
                }
                Arrival::Clipboard(t) => self.clip.changed(t),
            }
        }
        lines.extend(self.read(round));
        lines
    }

    /// What can change with no event: the focused text, its caret and
    /// selection, and which processes run.
    pub fn sample(&mut self) -> Vec<Line> {
        let mut lines = Vec::new();
        if let Some(focus) = self.elements.focus().cloned() {
            lines.extend(self.text(&focus, None, None));
        }
        let now = self.api.now();
        lines.extend(self.control(now));
        lines.extend(self.facts.exits(&mut self.api));
        lines
    }

    /// A step ended: the clipboard may be opened.
    pub fn step_ended(&mut self) -> Vec<Line> {
        self.clip.read(&mut self.api)
    }

    /// The recording ends. Answers the last lines.
    pub fn end(&mut self) -> Vec<Line> {
        let lines = self.clip.read(&mut self.api);
        if self.clip.unread(&mut self.api) {
            self.faults.push("the clipboard's last text".to_owned());
        }
        lines
    }

    /// An action as the world names its target: the reader names an element
    /// by its runtime id, which a later element can have taken.
    #[must_use]
    pub fn act(&self, mut act: Act) -> Act {
        match &mut act.action {
            Action::SetFocus(Subject::Element(id))
            | Action::Invoke(Subject::Element(id))
            | Action::SelectText { element: id, .. } => {
                *id = self.elements.holder(id.clone());
            }
            _ => {}
        }
        act
    }

    /// The reader's in-process helper registered in a process.
    pub fn helped(&mut self, pid: u32) -> Option<Line> {
        self.facts.helped(&mut self.api, pid)
    }

    fn session(&mut self, t: WorldTime) -> Vec<Line> {
        match self.facts.session(&mut self.api, t) {
            Ok(line) => line.into_iter().collect(),
            Err(error) => {
                self.faults.push(format!("the session: {error}"));
                Vec::new()
            }
        }
    }

    fn read(&mut self, round: Round<T::Node>) -> Vec<Line> {
        let Some(first) = round.first else {
            return Vec::new();
        };
        let turned = round.turned.unwrap_or(first);
        // The local reads come first, since they are over at once.
        let mut lines: Vec<_> = self.facts.look(&mut self.api, turned).into_iter().collect();
        let front = self.facts.front();
        let (front, focus) =
            front.map_or((None, None), |front| (front.hwnd, front.gui_thread.focus));
        let mut named = round.windows.clone();
        for hwnd in front.into_iter().chain(focus) {
            earliest(&mut named, hwnd, turned);
        }
        lines.extend(self.facts.read(&mut self.api, named));
        // NVDA asks for the client object of every window above the focus
        // that UI Automation does not serve.
        let mut objects = round.objects;
        let above = front.into_iter().chain(focus);
        for hwnd in above.flat_map(|hwnd| self.facts.chain(hwnd)) {
            for object in [OBJID_CLIENT.0, OBJID_WINDOW.0] {
                let child = 0;
                let id = ObjectId {
                    hwnd,
                    object,
                    child,
                };
                if !self.objects.has(id, turned) {
                    earliest(&mut objects, id, turned);
                }
            }
        }
        let cause = Cause {
            senders: round.senders,
            turned,
            front,
        };
        let mut read = self.elements.read(&mut self.tree, &cause);
        if let Some(focus) = focus.filter(|focus| round.turned.is_some() && Some(*focus) != front) {
            let found = self.elements.focused(&mut self.tree, turned, focus);
            read.lines.extend(found.lines);
            for text in found.texts {
                if read.texts.iter().all(|one| one.0 != text.0) {
                    read.texts.push(text);
                }
            }
        }
        let inside = read.lines.iter().filter_map(window_of);
        let inside = inside.filter(|(hwnd, t)| !self.facts.has(*hwnd, *t));
        let mut windows = BTreeMap::new();
        for (hwnd, t) in inside {
            earliest(&mut windows, hwnd, t);
        }
        lines.extend(self.facts.read(&mut self.api, windows));
        lines.extend(read.lines);
        let caret = focus.and_then(|focus| round.windows.get(&focus)).copied();
        let mut texts = read.texts;
        for id in round.spoke {
            if texts.iter().all(|text| text.0 != id)
                && let Some((_, node)) = cause.senders.get(&id)
            {
                texts.push((id, node.clone()));
            }
        }
        if round.turned.is_some() {
            let focus = self.elements.focus();
            let kept = |id: &ElementId| Some(id) == focus || texts.iter().any(|one| one.0 == *id);
            self.texts.retain(|id, _| kept(id));
        }
        lines.extend(self.texts(texts, &cause, caret, &round.texts));
        let asked = caret.into_iter().chain(round.turned).min();
        let asked = asked.unwrap_or_else(|| self.api.now());
        lines.extend(self.control(asked));
        lines.extend(self.objects.read(&mut self.msaa, objects));
        lines
    }

    /// Reads the texts that events are about, and those not read before.
    /// `caret` is when the first event arrived from the window with the
    /// keyboard focus, and `changed` when the last one did that says each
    /// element's text changed.
    fn texts(
        &mut self,
        found: Vec<(ElementId, T::Node)>,
        cause: &Cause<T::Node>,
        caret: Option<WorldTime>,
        changed: &BTreeMap<ElementId, WorldTime>,
    ) -> Vec<Line> {
        let focus = self.elements.focus().cloned();
        let mut lines = Vec::new();
        for (id, node) in found {
            let mut t = cause.senders.get(&id).map(|sender| sender.0);
            if Some(&id) == focus.as_ref() {
                t = t.into_iter().chain(caret).min();
            }
            if !self.texts.contains_key(&id) {
                let Some(text) = self.tree.text(&node) else {
                    continue;
                };
                self.texts.insert(id.clone(), (text, Sampled::default()));
                t = t.or(Some(cause.turned));
            }
            if t.is_some() {
                lines.extend(self.text(&id, t, changed.get(&id).copied()));
            }
        }
        lines
    }

    /// Reads one text, with the elements it embeds.
    fn text(
        &mut self,
        id: &ElementId,
        t0: Option<WorldTime>,
        changed: Option<WorldTime>,
    ) -> Vec<Line> {
        let read = self.texts.get_mut(id);
        let read = read.and_then(|(text, sampled)| sampled.read(text, id, t0, changed));
        let Some((line, embedded)) = read else {
            return Vec::new();
        };
        let t = t0.unwrap_or_else(|| self.api.now());
        let mut lines = vec![line];
        for (id, node) in embedded {
            if !self.elements.has(&id, t) {
                lines.extend(self.elements.add(&mut self.tree, t, &node));
            }
        }
        lines
    }

    /// Reads the control with the keyboard focus, for an event at `t`.
    fn control(&mut self, t: WorldTime) -> Vec<Line> {
        let focus = self.facts.front().and_then(|front| front.gui_thread.focus);
        let control = focus.and_then(|hwnd| Some((hwnd, self.facts.class(hwnd)?)));
        control.map_or_else(Vec::new, |(hwnd, class)| {
            self.controls.read(&mut self.api, t, hwnd, normalize(class))
        })
    }
}

/// What one round's events name, each with when the first of them arrived.
struct Round<N> {
    /// The first event that something is read for.
    first: Option<WorldTime>,
    /// The first that says the focus or the foreground changed.
    turned: Option<WorldTime>,
    senders: BTreeMap<ElementId, (WorldTime, N)>,
    objects: BTreeMap<ObjectId, WorldTime>,
    windows: BTreeMap<Hwnd, WorldTime>,
    /// When the last event arrived that says an element's text changed.
    texts: BTreeMap<ElementId, WorldTime>,
    /// What raised an event of its text, which NVDA then reads.
    spoke: BTreeSet<ElementId>,
}

impl<N> Default for Round<N> {
    fn default() -> Self {
        Self {
            first: None,
            turned: None,
            senders: BTreeMap::new(),
            objects: BTreeMap::new(),
            windows: BTreeMap::new(),
            texts: BTreeMap::new(),
            spoke: BTreeSet::new(),
        }
    }
}

impl<N: Clone> Round<N> {
    fn reads(&mut self, t: WorldTime, turned: bool) {
        self.first = self.first.into_iter().chain([t]).min();
        if turned {
            self.turned = self.turned.into_iter().chain([t]).min();
        }
    }

    fn uia(
        &mut self,
        t: WorldTime,
        signal: Signal,
        sender: &Found<N>,
        elements: &Elements<N>,
    ) -> Line {
        let is = |event: &str| matches!(&signal, Signal::Event(name) if name == event);
        self.reads(t, is("AutomationFocusChanged"));
        if matches!(&signal, Signal::Event(name) if name.starts_with("Text_")) {
            self.spoke.insert(sender.id.clone());
        }
        if is("Text_TextChanged") {
            let last = self.texts.entry(sender.id.clone()).or_insert(t);
            *last = t.max(*last);
        }
        let first = self.senders.get(&sender.id).map_or(t, |one| one.0.min(t));
        let node = sender.node.clone();
        self.senders.insert(sender.id.clone(), (first, node));
        let kind = EventKind::Uia {
            signal,
            sender: sender.id.clone(),
            patterns: names::patterns(&sender.props),
            cached: elements.written(sender.props.clone()),
        };
        Line::Event(Event { t, kind })
    }

    fn win(&mut self, t: WorldTime, raw: &RawEvent) -> Line {
        let object = ObjectId {
            hwnd: Hwnd(raw.hwnd.cast_unsigned() as u64),
            object: raw.object,
            child: raw.child,
        };
        if names_object(raw) {
            let turned = [EVENT_SYSTEM_FOREGROUND, EVENT_OBJECT_FOCUS];
            self.reads(t, turned.contains(&raw.event));
            earliest(&mut self.windows, object.hwnd, t);
            earliest(&mut self.objects, object, t);
            // NVDA asks for the client object of one that names its window.
            if (raw.object, raw.child) == (OBJID_WINDOW.0, 0) {
                let client = ObjectId {
                    object: OBJID_CLIENT.0,
                    ..object
                };
                earliest(&mut self.objects, client, t);
            }
        }
        let kind = EventKind::Win {
            event: raw.event,
            object,
            thread: raw.thread,
            time: raw.time,
        };
        Line::Event(Event { t, kind })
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

/// The window an element is, with when its read began.
fn window_of(line: &Line) -> Option<(Hwnd, WorldTime)> {
    let Line::Element(element) = line else {
        return None;
    };
    let property: &Property = element.props.get("NativeWindowHandle")?;
    match property.plain {
        Value::I4(hwnd) if hwnd != 0 => Some((Hwnd(hwnd.cast_unsigned().into()), element.t0)),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
