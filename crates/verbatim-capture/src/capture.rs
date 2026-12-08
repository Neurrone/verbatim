//! One round of world capture: the events that arrived, what was read for
//! them, and the lines for what the world does not say yet. Each read is
//! dated by the event that caused it ([`crate::said`]).

use std::collections::{BTreeMap, BTreeSet};

use verbatim_model::class::normalize;
use verbatim_world::format::{
    Act, Action, ElementId, Event, EventKind, Hwnd, Line, ObjectId, Property, Resumed, Signal,
    Subject, Value, WorldTime,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_DESTROY, EVENT_OBJECT_FOCUS, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE,
    EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_FOREGROUND, OBJID_CARET, OBJID_CLIENT, OBJID_CURSOR,
    OBJID_WINDOW,
};

use crate::clipboard::Clip;
use crate::controls::Controls;
use crate::elements::{Cause, Elements, Found, Tree};
use crate::facts::{Facts, Windows};
use crate::hooks::RawEvent;
use crate::names;
use crate::objects::{Objects, Reach, Written};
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
    /// While a step that reads nothing runs, its number and what its events
    /// named, read once it ends.
    held: Option<(u32, Round<T::Node>)>,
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
            held: None,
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
            turned: Some(t),
            ..Round::default()
        };
        lines.extend(self.read(round));
        lines
    }

    /// Reads what the policy asks for after what arrived. While a step that
    /// reads nothing runs, each event is written with what came with it, and
    /// what it names is read when the step ends.
    pub fn round(&mut self, arrived: Vec<Arrival<T::Node>>) -> Vec<Line> {
        let (holding, mut round) = match self.held.take() {
            Some((n, round)) => (Some(n), round),
            None => (None, Round::default()),
        };
        let mut lines = Vec::new();
        for arrival in arrived {
            match arrival {
                Arrival::Uia {
                    t,
                    signal,
                    mut sender,
                } => {
                    self.elements
                        .sender(&mut self.tree, t, &mut sender, holding.is_none());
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
        match holding {
            Some(n) => self.held = Some((n, round)),
            None => lines.extend(self.read(round)),
        }
        lines
    }

    /// What can change with no event: the focused text, its caret and
    /// selection, and which processes run. The application is not asked
    /// while a step that reads nothing runs.
    pub fn sample(&mut self) -> Vec<Line> {
        let mut lines = Vec::new();
        if !self.holding() {
            if let Some(focus) = self.elements.focus().cloned() {
                lines.extend(self.text(&focus, None, None));
            }
            let now = self.api.now();
            lines.extend(self.control(now));
        }
        lines.extend(self.facts.exits(&mut self.api));
        lines
    }

    /// Step `n`, which reads nothing, began
    /// ([`verbatim_world::format::Step::reads_nothing`]).
    pub fn hold(&mut self, n: u32) {
        self.held.get_or_insert_with(|| (n, Round::default()));
    }

    /// Whether a step that reads nothing runs.
    #[must_use]
    pub fn holding(&self) -> bool {
        self.held.is_some()
    }

    /// A step ended: what a step that reads nothing named is read, dated from
    /// that read's own start, which its `resumed` line gives, so that the
    /// world never answers it earlier, and the clipboard may be opened.
    pub fn step_ended(&mut self) -> Vec<Line> {
        let mut lines = match self.held.take() {
            Some((n, round)) => {
                let t = self.api.now();
                let mut lines = vec![Line::Resumed(Resumed { t, n })];
                lines.extend(self.read(round.dated(t)));
                lines
            }
            None => Vec::new(),
        };
        lines.extend(self.clip.read(&mut self.api));
        lines
    }

    /// The recording ends. Answers the last lines.
    pub fn end(&mut self) -> Vec<Line> {
        let lines = self.step_ended();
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
            Action::SetFocus(_)
            | Action::Invoke(_)
            | Action::Click { .. }
            | Action::SetForeground(_) => {}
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
        // that UI Automation does not serve, as the focus moves.
        let mut objects = round.objects;
        let above = front.into_iter().chain(focus);
        let above = above.filter(|_| round.turned.is_some());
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
            first,
            turned: round.turned,
            front,
        };
        let mut read = self.elements.read(&mut self.tree, &cause);
        self.faults.append(&mut read.faults);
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
        // An event of the focused window reads the focused text, which a
        // round where the focus did not move did not find again.
        let focused = self.elements.focus().cloned();
        let unfound = focused.filter(|id| texts.iter().all(|one| one.0 != *id));
        let unfound = unfound.filter(|id| caret.is_some() && self.texts.contains_key(id));
        lines.extend(self.texts(texts, &cause, caret, &round.texts));
        if let Some(id) = unfound {
            lines.extend(self.text(&id, caret, round.texts.get(&id).copied()));
        }
        let asked = caret.into_iter().chain(round.turned).min();
        let asked = asked.unwrap_or_else(|| self.api.now());
        lines.extend(self.control(asked));
        let objects = objects.into_iter().filter_map(|(id, t)| {
            let reach = self.reach(id)?;
            Some((id, (t, reach)))
        });
        let objects = objects.collect();
        lines.extend(self.objects.read(&mut self.msaa, objects));
        lines
    }

    /// How much is read of an object an event named, none when nothing is,
    /// by its window's facts as this round read them. NVDA drops the events
    /// of a hung window and of one that is gone
    /// (`IAccessibleHandler/__init__.py` 570 to 575). In a window with a UI
    /// Automation provider of its own, only the caret's object is read, and
    /// alone, since NVDA's walks there stay in UI Automation. NVDA decides
    /// that by its own lists of window classes (`isUIAWindow`), which count
    /// as program exceptions and are not copied (Dickson, 2026-12-07): in a
    /// window of its bad classes that has a provider it reads MSAA, and
    /// misses there.
    fn reach(&self, id: ObjectId) -> Option<Reach> {
        let window = self.facts.window(id.hwnd).filter(|window| !window.hung)?;
        if !window.uia_server_side {
            Some(Reach::Whole)
        } else if id.object == OBJID_CARET.0 {
            Some(Reach::Alone)
        } else {
            None
        }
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
                t = t.or(Some(cause.at()));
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
    /// The same, read for at `t` rather than as of each event: what a step
    /// that read nothing changed is not known before it is read.
    fn dated(self, t: WorldTime) -> Self {
        fn at<K: Ord>(named: BTreeMap<K, WorldTime>, t: WorldTime) -> BTreeMap<K, WorldTime> {
            named.into_keys().map(|key| (key, t)).collect()
        }
        let senders = self.senders.into_iter();
        Self {
            first: self.first.map(|_| t),
            turned: self.turned.map(|_| t),
            senders: senders.map(|(id, (_, node))| (id, (t, node))).collect(),
            objects: at(self.objects, t),
            windows: at(self.windows, t),
            texts: at(self.texts, t),
            spoke: self.spoke,
        }
    }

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
            hwnd: Hwnd(crate::widths::wide(raw.hwnd.cast_unsigned())),
            object: raw.object,
            child: raw.child,
        };
        if names_object(raw) {
            let turned = [EVENT_SYSTEM_FOREGROUND, EVENT_OBJECT_FOCUS];
            self.reads(t, turned.contains(&raw.event));
            earliest(&mut self.windows, object.hwnd, t);
        }
        if names_object(raw) && makes_object(raw) {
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

/// The `WinEvent`s NVDA hooks (`IAccessibleHandler/internalWinEventHandler.py`
/// 34 to 63): its 23 and `IAccessible2`'s document load, attribute change,
/// page change and caret (`include/ia2/api/AccessibleEventID.idl`).
const HOOKED: [u32; 27] = [
    0x20, 0x3, 0x2, 0x4, 0x5, 0x6, 0x7, 0x12, 0x15, 0x8005, 0x8002, 0x8003, 0x8001, 0x800D, 0x800B,
    0x800C, 0x8006, 0x8007, 0x8008, 0x8009, 0x800A, 0x800E, 0x8019, 0x105, 0x110, 0x111, 0x11B,
];

/// Whether NVDA makes an object of an event's: it hooks the event, and it
/// forgets a destroyed object and drops every location change and hide but
/// the caret's (`internalWinEventHandler.py` 94 to 103, `eventHandler.py`
/// 504 to 514).
fn makes_object(raw: &RawEvent) -> bool {
    let caret = raw.object == OBJID_CARET.0;
    let dropped = raw.event == EVENT_OBJECT_DESTROY
        || ([EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_HIDE].contains(&raw.event) && !caret);
    HOOKED.contains(&raw.event) && !dropped
}

/// The window an element is, with when its read began.
fn window_of(line: &Line) -> Option<(Hwnd, WorldTime)> {
    let Line::Element(element) = line else {
        return None;
    };
    let property: &Property = element.props.get("NativeWindowHandle")?;
    match property.plain {
        Value::I4(hwnd) if hwnd != 0 => Some((Hwnd(hwnd.cast_unsigned().into()), element.t0)),
        Value::Empty
        | Value::Bool(_)
        | Value::I4(_)
        | Value::R8(_)
        | Value::Text(_)
        | Value::I4s(_)
        | Value::R8s(_)
        | Value::Element(_)
        | Value::Elements(_)
        | Value::NotSupported
        | Value::Mixed
        | Value::Failed(_)
        | Value::Other(_) => None,
    }
}

#[cfg(test)]
mod tests;
