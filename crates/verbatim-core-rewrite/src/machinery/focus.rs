//! The focus: Core's one record of the committed focus and the last focus
//! accepted, and the job a UI Automation focus becomes, which judges, reads,
//! commits and then runs the `FocusEntered` and `GainFocus` lists, as NVDA's
//! `executeEvent` and `api.setFocusObject` do (`eventHandler.py` 312 to 429,
//! `api.py` 80 to 194). Features never read, find, watch or keep a focus;
//! their handlers are lent it as an [`On::Focus`], and they keep a late result
//! about it only through [`UnkeptFocus::keep_for`]
//! (`books/dev/src/reference/crates/verbatim-core-rewrite.md`, "The focus").

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::iter;
use std::marker::PhantomData;
use std::num::NonZeroU64;

#[cfg(any(test, feature = "sim"))]
use verbatim_model::peer::PropertySet;
use verbatim_model::peer::batch::{CaretWait, Point, PointOf, StepPlace};
use verbatim_model::peer::batch::{Known, MAX_DEPTH, Subject, WalkEnd};
use verbatim_model::peer::plan::{Prepared, focus_of};
use verbatim_model::peer::step::CaretWatch;
use verbatim_model::peer::step::{Ancestors, Found, Line as Walked, Read as ReadStep, Step};
use verbatim_model::peer::{
    AfterKey, Answers, Asks, Checked, Handle, IdRef, Identity, Node, NotRead, PeerGeneration, Plan,
    Token, Unanswered,
};
#[cfg(any(test, feature = "sim"))]
use verbatim_model::property::{PropertyAnswer, PropertyValues};
use verbatim_model::request::{FollowGroup, NodeWindow, ProgramOf};
use verbatim_model::tell::Read;
use verbatim_model::{Role, UtteranceId};

use super::commands::LineNode;
use super::commands::{self, SayAllAtPress};
use super::cx::Cx;
use super::driver::{Decision, Shared};
use super::event::{Event, EventObject};
use super::events::{self, Ended, Refocused, Start};
use super::failure::GaveUp;
use super::links::Each;
use super::queue::{Entry, Running};
use super::settings::AppName;
use super::speech::Subject as Announced;
use super::thing::Thing;
use super::tickets::{Awaited, Ticket};
use super::what::{Entered, Gained, On};
use crate::core::{Core, NotSend};
use crate::features::announcement::{Presented, Reported};
use crate::features::behaviours::{self, Behaviours, Composed, Judged, Rules};
use crate::features::{self, ControlRead, FocusRead, FocusSlot};

/// The focus's record: the committed focus's lifecycle, and the last focus
/// accepted.
#[derive(Debug)]
pub struct Focus {
    now: Now,
    accepted: LastAccepted,
    _not_send: NotSend,
}

/// The committed focus's lifecycle.
#[derive(Debug)]
enum Now {
    /// None is committed yet.
    Starting,
    /// One is committed.
    Live(Box<Live>),
    /// Its node's reader ended: what was known of it is kept, its references
    /// dropped.
    Detached(Box<Detached>),
}

/// The committed focus.
#[derive(Debug)]
struct Live {
    /// This commit's number, minted by the commit, never sent.
    generation: FocusGeneration,
    /// The focus, then its ancestors.
    line: Line,
    reach: Reach,
    /// The late results begun for this focus, one place each.
    late: BTreeMap<FocusSlot, Ticket>,
}

/// What was known of the committed focus after its node's reader ended.
#[derive(Debug)]
struct Detached {
    generation: FocusGeneration,
    line: Line,
}

/// The focus and its ancestors, nearest first. A line cannot lack its focus.
#[derive(Debug)]
struct Line {
    focus: LineEntry,
    ancestors: Vec<LineEntry>,
}

/// What was read of one control of the line, its behaviours, and what was
/// said of it. It holds no reader's id, so it outlives the reader that read
/// it.
#[derive(Debug)]
struct LineEntry {
    identity: Option<Identity>,
    window: NodeWindow,
    /// The name of the program serving its window, as of the commit.
    app: AppName,
    read: FocusRead,
    composed: Composed,
    reported: Reported,
}

/// Whether the program's node of the focus was found.
#[derive(Debug)]
enum Reach {
    /// It was, and is watched.
    Watched { node: IdRef<Node>, watch: Ticket },
    /// Its program reports another element focused.
    Unfound,
}

/// The last focus accepted: the newest focus a reader read that Core executed
/// (ADR 0003, "Terms").
#[derive(Debug)]
enum LastAccepted {
    None,
    /// A UI Automation element, by the listener's reference to it.
    Element {
        token: IdRef<Token>,
    },
}

/// The number of a commit of the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FocusGeneration(NonZeroU64);

/// Core's reference to one committed focus's node, with the number of that
/// commit. Only Core makes one, and no question names it but its own.
#[derive(Clone, Debug)]
pub struct FocusNode {
    pub(super) node: IdRef<Node>,
    of: FocusGeneration,
}

/// The committed focus as an event's control, with the number of its commit
/// and its node when found. Only Core makes one.
#[derive(Clone, Debug)]
pub struct FocusHandle {
    of: FocusGeneration,
    node: Option<IdRef<Node>>,
}

/// An ancestor of the committed focus as an event's control: its place in
/// the line of one commit. Only Core makes one.
#[derive(Clone, Copy, Debug)]
pub struct AncestorNode(LineAt);

impl AncestorNode {
    /// Its place in the line: 1 for the nearest ancestor.
    #[cfg(test)]
    pub(crate) const fn place(self) -> usize {
        self.0.place
    }
}

/// An entry of the focus line of one commit: 0 is the focus, then each
/// ancestor, nearest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LineAt {
    of: FocusGeneration,
    place: usize,
}

/// A question about the focus: a plan whose steps name the focus's node
/// through [`FocusPlan::about`]. Made only by [`FocusNode::plan`].
#[derive(Debug)]
pub struct FocusPlan {
    focus: FocusNode,
    plan: Plan,
}

/// A caret key's question about the focus, made only by
/// [`FocusNode::after_key`]: Core writes its watch about the focus's node.
#[derive(Debug)]
pub struct FocusAfterKey {
    focus: FocusNode,
    question: AfterKey,
}

impl Default for Focus {
    fn default() -> Self {
        Self {
            now: Now::Starting,
            accepted: LastAccepted::None,
            _not_send: NotSend::default(),
        }
    }
}

impl Focus {
    /// The committed focus's node, while it is found and its reader runs.
    #[must_use]
    pub fn node(&self) -> Option<FocusNode> {
        match &self.now {
            Now::Live(live) => match &live.reach {
                Reach::Watched { node, .. } => Some(FocusNode {
                    node: node.clone(),
                    of: live.generation,
                }),
                Reach::Unfound => None,
            },
            Now::Starting | Now::Detached(_) => None,
        }
    }

    /// The committed focus's nearest window, also after its reader ended.
    #[must_use]
    pub fn window(&self) -> Option<&NodeWindow> {
        self.line().map(|line| &line.focus.window)
    }

    /// The committed focus as an event's control.
    pub(in crate::machinery) fn handle(&self) -> Option<FocusHandle> {
        let (of, node) = match &self.now {
            Now::Starting => return None,
            Now::Live(live) => match &live.reach {
                Reach::Watched { node, .. } => (live.generation, Some(node.clone())),
                Reach::Unfound => (live.generation, None),
            },
            Now::Detached(detached) => (detached.generation, None),
        };
        Some(FocusHandle { of, node })
    }

    /// Which control an announcement of `focus` is about, while `focus`
    /// names the commit held: NVDA marks only the focus object's speech as
    /// had-focus (`eventHandler.py` 196 to 206).
    pub(in crate::machinery) fn subject(&self, focus: &FocusHandle) -> Option<Announced> {
        if self.held_generation() != Some(focus.of) {
            return None;
        }
        let identity = self.line()?.focus.identity.clone();
        Some(identity.map_or(Announced::Unidentified, Announced::Control))
    }

    /// The focus held, when the commit of `new` keeps its speech though it
    /// leaves the line: an MSAA menu item, with `new` among its ancestors and
    /// an MSAA popup menu, as NVDA's `isMenuItemOfCurrentFocus`
    /// (`eventHandler.py` 244 to 293) keeps a submenu's item announced
    /// before its menu's focus.
    fn menu_item_under(&self, new: &LineEntry) -> Option<Identity> {
        let line = self.line()?;
        let item = line.focus.identity.as_ref()?;
        let menu = new.identity.as_ref()?;
        let is_item = line.focus.read.role() == Some(&Role::MenuItem) && item.msaa_ids().is_some();
        let is_menu = new.read.role() == Some(&Role::Menu) && menu.msaa_ids().is_some();
        let mut ancestors = line.ancestors.iter();
        let under = ancestors.any(|entry| entry.identity.as_ref().is_some_and(|it| it.is(menu)));
        (is_item && is_menu && under).then(|| item.clone())
    }

    /// The commit held, live or detached.
    pub(in crate::machinery) const fn held_generation(&self) -> Option<FocusGeneration> {
        match &self.now {
            Now::Starting => None,
            Now::Live(live) => Some(live.generation),
            Now::Detached(detached) => Some(detached.generation),
        }
    }

    /// What the committed focus's watch's items wait in the queue as, while
    /// it is watched.
    pub(in crate::machinery) fn watch(&self) -> Option<Awaited> {
        match &self.now {
            Now::Live(live) => match &live.reach {
                Reach::Watched { watch, .. } => Some(watch.of()),
                Reach::Unfound => None,
            },
            Now::Starting | Now::Detached(_) => None,
        }
    }

    /// The line entry `at` names, while its commit is held.
    fn entry(&self, at: LineAt) -> Option<&LineEntry> {
        let line = self.line()?;
        if self.held_generation() != Some(at.of) {
            return None;
        }
        iter::once(&line.focus).chain(&line.ancestors).nth(at.place)
    }

    /// The same, to change.
    fn entry_mut(&mut self, at: LineAt) -> Option<&mut LineEntry> {
        if self.held_generation() != Some(at.of) {
            return None;
        }
        let line = match &mut self.now {
            Now::Starting => return None,
            Now::Live(live) => &mut live.line,
            Now::Detached(detached) => &mut detached.line,
        };
        iter::once(&mut line.focus)
            .chain(&mut line.ancestors)
            .nth(at.place)
    }

    /// What the line entry `at` names is presented as, from what was last
    /// read of it.
    pub(crate) fn presented_at(&self, at: LineAt) -> Option<Presented> {
        self.entry(at).map(LineEntry::presented)
    }

    /// The behaviours of the line entry `at` names, kept since its commit.
    pub(crate) fn behaviours_at(&self, at: LineAt) -> Option<Behaviours> {
        self.entry(at).map(|entry| entry.composed.behaviours())
    }

    /// Each control of the line, the focus then its ancestors, nearest first,
    /// with its behaviours and their facts, also after the focus's reader
    /// ended: what commands are found among as a key is pressed.
    pub(crate) fn line_behaviours(&self) -> Vec<(LineNode, &Composed)> {
        let (Some(focus), Some(line)) = (self.handle(), self.line()) else {
            return Vec::new();
        };
        let of = focus.of;
        let ancestors = (1..).zip(&line.ancestors).map(|(place, entry)| {
            let at = LineAt { of, place };
            (LineNode::Ancestor(AncestorNode(at)), &entry.composed)
        });
        let focus = (LineNode::Focus(focus), &line.focus.composed);
        iter::once(focus).chain(ancestors).collect()
    }

    /// The committed focus's behaviours with their facts, also after its
    /// reader ended.
    #[must_use]
    pub fn composed(&self) -> Option<&Composed> {
        self.line().map(|line| &line.focus.composed)
    }

    /// What was last read of the line entry `at` names, for Core to write a
    /// told change into as it makes the change's event, with its behaviours.
    pub(in crate::machinery) fn read_at_mut(
        &mut self,
        at: LineAt,
    ) -> Option<(&mut FocusRead, Behaviours)> {
        let entry = self.entry_mut(at)?;
        Some((&mut entry.read, entry.composed.behaviours()))
    }

    /// What was last said of the line entry `at` names.
    pub(crate) fn reported(&self, at: LineAt) -> Option<&Reported> {
        self.entry(at).map(|entry| &entry.reported)
    }

    /// The same, for the announcement to write as it speaks.
    pub(crate) fn reported_mut(&mut self, at: LineAt) -> Option<&mut Reported> {
        self.entry_mut(at).map(|entry| &mut entry.reported)
    }

    /// What was read of the committed focus, then of each ancestor, nearest
    /// first, also after its reader ended.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn reads(&self) -> Vec<&FocusRead> {
        let line = self.line().into_iter();
        line.flat_map(|line| iter::once(&line.focus).chain(&line.ancestors))
            .map(|entry| &entry.read)
            .collect()
    }

    /// Each line entry's every field, focus first, as the tests compare the
    /// record whole: its identity, window, program, read, behaviours and what
    /// was said of it, the last three as their `Debug` text.
    #[cfg(test)]
    pub(crate) fn line_fields(&self) -> Vec<EntryFields> {
        let line = self.line().into_iter();
        let entries = line.flat_map(|line| iter::once(&line.focus).chain(&line.ancestors));
        entries
            .map(|entry| EntryFields {
                identity: entry.identity.as_ref().map(|it| format!("{it:?}")),
                window: entry.window.handle.0,
                app: format!("{:?}", entry.app),
                read: format!("{:?}", entry.read),
                composed: format!("{:?}", entry.composed),
                reported: format!("{:?}", entry.reported),
            })
            .collect()
    }

    /// The last focus accepted's element, by the listener's id for it.
    #[cfg(test)]
    pub(crate) fn accepted_id(&self) -> Option<verbatim_model::peer::Id> {
        match &self.accepted {
            LastAccepted::Element { token } => Some(token.id()),
            LastAccepted::None => None,
        }
    }

    /// The number of the commit held, live or detached.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub const fn generation(&self) -> Option<FocusGeneration> {
        self.held_generation()
    }

    /// The committed focus as an event's control, for a replay's test to
    /// speak about it as its announcement does.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn focus_handle(&self) -> Option<FocusHandle> {
        self.handle()
    }

    /// Whether the committed focus's reader ended.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub const fn detached(&self) -> bool {
        matches!(self.now, Now::Detached(_))
    }

    /// The late results kept for the committed focus, by slot.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn late(&self) -> Vec<FocusSlot> {
        match &self.now {
            Now::Live(live) => live.late.keys().copied().collect(),
            Now::Starting | Now::Detached(_) => Vec::new(),
        }
    }

    /// The reader of the committed focus's node.
    pub(in crate::machinery) fn reader(&self) -> Option<PeerGeneration> {
        let node = self.node()?;
        Some(node.node.object()?.of())
    }

    /// The program names of the line held, the focus's first, then each
    /// ancestor's, nearest first: the stack's application layers.
    pub(crate) fn app_names(&self) -> impl Iterator<Item = &AppName> {
        self.line().into_iter().flat_map(Line::names)
    }

    /// The line held, live or detached.
    const fn line(&self) -> Option<&Line> {
        match &self.now {
            Now::Starting => None,
            Now::Live(live) => Some(&live.line),
            Now::Detached(detached) => Some(&detached.line),
        }
    }

    /// The next commit's number.
    fn next(&self) -> FocusGeneration {
        let held = match &self.now {
            Now::Starting => return FocusGeneration(NonZeroU64::MIN),
            Now::Live(live) => live.generation,
            Now::Detached(detached) => detached.generation,
        };
        FocusGeneration(held.0.saturating_add(1))
    }

    /// What the focus job judges a new focus by: the last focus accepted, and
    /// the stopping points of the line held, however it was committed, as
    /// NVDA compares a new focus with whatever ancestors it holds (`api.py`
    /// 98 to 147).
    fn held(&self) -> Held {
        let accepted = match &self.accepted {
            LastAccepted::Element { token } => Some(token.clone()),
            LastAccepted::None => None,
        };
        let entries = self.line().into_iter();
        let entries = entries.flat_map(|line| iter::once(&line.focus).chain(&line.ancestors));
        let known = entries.enumerate().filter_map(|(place, entry)| {
            let known = entry.identity.as_ref()?.known()?;
            Some((known, place))
        });
        let (known, places) = known.unzip();
        Held {
            accepted,
            known,
            places,
        }
    }

    /// The commit: `focus` replaces the committed focus, its line joined to
    /// the held one at the entry the walk met, the held place `met`. A focus
    /// that is the same object keeps the late results; any other drops them,
    /// and every commit drops the old watch.
    fn commit(&mut self, generation: FocusGeneration, commit: Commit, reach: Reach) -> Lent {
        let Commit {
            focus,
            walked,
            met,
            accepted,
        } = commit;
        let held = std::mem::replace(&mut self.now, Now::Starting);
        let (held, late) = match held {
            Now::Starting => (None, BTreeMap::new()),
            Now::Live(live) => {
                let Live { line, late, .. } = *live;
                let same = match (&line.focus.identity, &focus.identity) {
                    (Some(held), Some(new)) => held.is(new),
                    _ => false,
                };
                (Some(line), if same { late } else { BTreeMap::new() })
            }
            Now::Detached(detached) => (Some(detached.line), BTreeMap::new()),
        };
        let entered = walked.iter().enumerate().rev().map(|(nearest, entry)| {
            let at = LineAt {
                of: generation,
                place: nearest.saturating_add(1),
            };
            let behaviours = entry.composed.behaviours();
            (
                AncestorNode(at),
                Entered::new(entry.presented()),
                behaviours,
            )
        });
        let entered = entered.collect();
        let node = match &reach {
            Reach::Watched { node, .. } => Some(node.clone()),
            Reach::Unfound => None,
        };
        let handle = FocusHandle {
            of: generation,
            node,
        };
        let gained = (
            handle,
            Gained::new(focus.presented()),
            focus.composed.behaviours(),
        );
        let mut ancestors = walked;
        if let (Some(held), Some(met)) = (held, met) {
            ancestors.extend(held.into_entries().skip(met));
        }
        self.now = Now::Live(Box::new(Live {
            generation,
            line: Line { focus, ancestors },
            reach,
            late,
        }));
        if let Some(token) = accepted {
            self.accepted = LastAccepted::Element { token };
        }
        Lent { gained, entered }
    }

    /// Keeps `ticket` in `slot` of the committed focus, if it is the commit
    /// `of`; otherwise gives it back.
    fn keep(&mut self, of: FocusGeneration, slot: FocusSlot, ticket: Ticket) -> Result<(), Ticket> {
        match &mut self.now {
            Now::Live(live) if live.generation == of => {
                live.late.insert(slot, ticket);
                Ok(())
            }
            Now::Live(_) | Now::Starting | Now::Detached(_) => Err(ticket),
        }
    }

    /// The reader `ended` ended: a focus whose node it kept keeps its line, and
    /// drops its node, its watch and its late results.
    pub(in crate::machinery) fn ended(&mut self, ended: PeerGeneration) {
        if self.reader() != Some(ended) {
            return;
        }
        let Now::Live(live) = std::mem::replace(&mut self.now, Now::Starting) else {
            return;
        };
        let Live {
            generation, line, ..
        } = *live;
        self.now = Now::Detached(Box::new(Detached { generation, line }));
    }
}

impl Line {
    /// Its entries, the focus first.
    fn into_entries(self) -> impl Iterator<Item = LineEntry> {
        iter::once(self.focus).chain(self.ancestors)
    }

    /// Each entry's program's name, the focus's first, then each
    /// ancestor's, nearest first.
    fn names(&self) -> impl Iterator<Item = &AppName> {
        iter::once(&self.focus)
            .chain(&self.ancestors)
            .map(|entry| &entry.app)
    }

    /// Whether `control` is its focus or one of its ancestors.
    fn holds(&self, control: &Identity) -> bool {
        let mut entries = iter::once(&self.focus).chain(&self.ancestors);
        entries.any(|entry| entry.identity.as_ref().is_some_and(|it| it.is(control)))
    }
}

impl Unnamed {
    fn of<N>(found: Found<ControlRead, N>) -> Self {
        Self {
            identity: found.identity,
            window: found.window,
            read: found.read,
        }
    }
}

impl LineEntry {
    /// A control read, of the program `app`, with its behaviours chosen, of
    /// which nothing was said yet.
    fn new(unnamed: Unnamed, app: AppName) -> Self {
        let Unnamed {
            identity,
            window,
            read,
        } = unnamed;
        let (read, class) = read.split(identity.as_ref());
        let chosen = behaviours::of(&class, &Rules::loaded());
        Self {
            identity,
            window,
            app,
            read,
            composed: Composed::new(chosen),
            reported: Reported::default(),
        }
    }

    /// What it is presented as.
    fn presented(&self) -> Presented {
        let behaviours = self.composed.behaviours();
        Presented::of(&self.read, Judged::chosen(behaviours), &Rules::loaded())
    }
}

/// A line entry's fields, as [`Focus::line_fields`] gives them.
#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct EntryFields {
    pub(crate) identity: Option<String>,
    pub(crate) window: u64,
    pub(crate) app: String,
    pub(crate) read: String,
    pub(crate) composed: String,
    pub(crate) reported: String,
}

/// What the focus job judges a focus by, read once.
#[derive(Debug, Default)]
struct Held {
    /// The last focus accepted.
    accepted: Option<IdRef<Token>>,
    /// The line's stopping points, for the walk.
    known: Vec<Known>,
    /// The place in the line of the entry each names.
    places: Vec<usize>,
}

/// Whether a UI Automation focus told with `checked` names an element with
/// no keyboard focus: NVDA drops one as it arrives, before it is queued
/// (`NVDAObjects/UIA/__init__.py` 1632 to 1636, judged at
/// `UIAHandler/__init__.py` 947), so that `isPendingEvents("gainFocus")`
/// never counts it (`eventHandler.py` 90 to 106). It needs no fact of Core's,
/// so the queue judges it at arrival.
pub(in crate::machinery) fn unfocused(checked: Option<&Checked>) -> bool {
    checked.and_then(|checked| checked.keyboard_focus) == Some(Read::Answered(false))
}

/// Whether a focus told with `checked` is dropped: its element has no
/// keyboard focus, or it is the last focus accepted, `accepted`, again.
fn drops(accepted: Option<&IdRef<Token>>, checked: Option<&Checked>) -> bool {
    let repeated = accepted.and_then(|token| checked?.kept.of(token));
    unfocused(checked) || repeated == Some(Read::Answered(true))
}

/// A control of the line as read, before the commit names its program.
struct Unnamed {
    identity: Option<Identity>,
    window: NodeWindow,
    read: ControlRead,
}

/// What a commit writes, besides its node: its entries `Unnamed` as read,
/// then `LineEntry`s once the commit has named each one's program.
struct Commit<E = LineEntry> {
    focus: E,
    /// The ancestors walked, nearest first.
    walked: Vec<E>,
    /// The place in the held line of the entry the walk met.
    met: Option<usize>,
    /// The last focus accepted, which a fixture commit leaves.
    accepted: Option<IdRef<Token>>,
}

impl Commit<Unnamed> {
    /// Names each entry's program by `name`, from its window's process.
    fn named(self, name: impl Fn(ProgramOf) -> AppName) -> Commit {
        let Self {
            focus,
            walked,
            met,
            accepted,
        } = self;
        let entry = |unnamed: Unnamed| {
            // The window's program, a console window's client, as NVDA
            // names it, not its serving process, which routes requests.
            let app = name(unnamed.window.program);
            LineEntry::new(unnamed, app)
        };
        Commit {
            focus: entry(focus),
            walked: walked.into_iter().map(entry).collect(),
            met,
            accepted,
        }
    }
}

/// What the commit lends the lists, with each control's behaviours.
struct Lent {
    gained: (FocusHandle, Gained, Behaviours),
    /// Outermost first.
    entered: Vec<(AncestorNode, Entered, Behaviours)>,
}

impl Shared {
    /// Commits the focus, found as `node` or not, with its watch, naming
    /// each entry's program from the program record, and tells the speech
    /// process the profile stack if that changed.
    fn commit_focus(
        &mut self,
        node: Option<IdRef<Node>>,
        commit: Commit<Unnamed>,
    ) -> (Lent, Vec<UtteranceId>) {
        let commit = commit.named(|process| self.app_name(process));
        let generation = self.core.focus.next();
        let reach = match node {
            Some(node) => {
                let handle = FocusHandle {
                    of: generation,
                    node: Some(node.clone()),
                };
                let each: Each = Box::new(move |tell| {
                    let event = Event::about(tell, On::Focus(handle.clone()));
                    Some(events::Job::new(event).into())
                });
                let watch = self.watch(&node, FollowGroup::Base, each);
                Reach::Watched { node, watch }
            }
            None => Reach::Unfound,
        };
        let before = self.core.stack();
        let committed = self.core.commit(generation, commit, reach);
        let after = self.core.stack();
        if after != before {
            self.tell_profiles(after);
        }
        committed
    }

    /// Keeps a late result about the commit `of` in `slot`, or drops it.
    pub(in crate::machinery) fn keep_for(
        &mut self,
        of: FocusGeneration,
        slot: FocusSlot,
        ticket: Ticket,
    ) {
        if let Err(ticket) = self.core.focus.keep(of, slot, ticket) {
            drop(ticket);
            self.log(Decision::NotFocused(slot));
        }
    }
}

impl crate::Core {
    /// The commit's transition: the focus's record, then the settings'
    /// hold, which judges the line before and after, then the judge of the
    /// focus speech not yet ended. The utterances it finds expired.
    fn commit(
        &mut self,
        generation: FocusGeneration,
        commit: Commit,
        reach: Reach,
    ) -> (Lent, Vec<UtteranceId>) {
        let before = self
            .focus
            .line()
            .map(|line| line.names().cloned().collect());
        let kept = self.focus.menu_item_under(&commit.focus);
        let lent = self.focus.commit(generation, commit, reach);
        let say_all = matches!(commands::say_all_reads(self), SayAllAtPress::Running(_));
        if let Some(line) = self.focus.line() {
            self.settings.committed(before, &line.focus.app, say_all);
        }
        (lent, self.expired(kept.as_ref()))
    }

    /// The focus utterances whose subject the line just committed no longer
    /// holds, NVDA's `_checkIfValid` (`eventHandler.py` 208 to 218): one is
    /// current while its control is the focus or one of its ancestors, or is
    /// the menu item `kept`. A control with no identity never is.
    // TODO(port): the foreground object's speech is kept too
    // (`isForegroundObject`), once Core has a foreground record
    // (`docs/parity/focus-events.md`, "When speech is cut off, and
    // cancellation of expired focus speech").
    fn expired(&self, kept: Option<&Identity>) -> Vec<UtteranceId> {
        let line = self.focus.line();
        self.utterances.expired(|subject| match subject {
            Announced::Control(id) => {
                line.is_some_and(|line| line.holds(id)) || kept.is_some_and(|kept| kept.is(id))
            }
            Announced::Unidentified => false,
        })
    }

    /// The focus's record.
    #[must_use]
    pub const fn focus(&self) -> &Focus {
        &self.focus
    }

    /// Commits a focus no reader read, for a test or the simulator: a line of
    /// one entry in `window`, with no identity and nothing read, found as the
    /// node with its watch's ticket or not found. The last focus accepted is
    /// left as it was.
    ///
    /// # Panics
    ///
    /// Never: every property is answered.
    #[cfg(any(test, feature = "sim"))]
    #[expect(clippy::expect_used, reason = "every property is answered")]
    pub fn commit_focus_fixture(
        &mut self,
        reach: Option<(IdRef<Node>, Ticket)>,
        window: NodeWindow,
    ) {
        let nothing = ControlRead::PROPERTIES.iter().map(|id| PropertyAnswer {
            id: *id,
            value: None,
        });
        let read = ControlRead::parse(PropertyValues(nothing.collect()));
        let read = read.expect("every property answered");
        // Core holds no program's name, and no listener told this
        // window's: it names none.
        let app = AppName::NotTold;
        let unnamed = Unnamed {
            identity: None,
            window,
            read,
        };
        let commit = Commit {
            focus: LineEntry::new(unnamed, app),
            walked: Vec::new(),
            met: None,
            accepted: None,
        };
        let reach = match reach {
            Some((node, watch)) => Reach::Watched { node, watch },
            None => Reach::Unfound,
        };
        let generation = self.focus.next();
        // A fixture's commit culls nothing: no job's speech awaits it.
        let _expired = self.commit(generation, commit, reach);
    }
}

impl FocusNode {
    /// A question about the focus.
    #[must_use]
    pub fn plan(&self) -> FocusPlan {
        FocusPlan {
            focus: self.clone(),
            plan: Plan::new(),
        }
    }

    /// A caret key's question about the focus, whose watch waits as `wait`
    /// says. Core writes the watch's step, about the focus's node, at place 0.
    #[must_use]
    pub fn after_key(&self, wait: CaretWait) -> (FocusAfterKey, Handle<CaretWatch>) {
        let (question, watch) = AfterKey::new(wait);
        let question = FocusAfterKey {
            focus: self.clone(),
            question,
        };
        (question, watch)
    }

    /// Its node, for a test that watches it beside the focus's own watch.
    #[cfg(test)]
    pub(crate) const fn test_node(&self) -> &IdRef<Node> {
        &self.node
    }

    /// A subject naming the focus's node, new for each step.
    fn subject(&self) -> Subject {
        Subject::from(&self.node)
    }
}

/// Implements the steps of a question about the focus.
macro_rules! about_focus {
    ($question:ident, $plan:ident) => {
        impl $question {
            /// Adds a step about the focus: `step` is given a subject naming
            /// its node, a new one for each step. Moving that subject into
            /// another question works against this, and no review allows it
            /// (`books/dev/src/reference/crates/verbatim-core-rewrite.md`,
            /// "The focus").
            pub fn about<S: Step>(&mut self, step: impl FnOnce(Subject) -> S) -> Handle<S> {
                let subject = self.focus.subject();
                self.$plan.add(step(subject))
            }

            /// Adds a step that names something else, such as an earlier
            /// step's answer.
            pub fn add<S: Step>(&mut self, step: S) -> Handle<S> {
                self.$plan.add(step)
            }

            /// How a later step names the step of `handle`.
            #[must_use]
            pub fn place<S>(&self, handle: &Handle<S>) -> StepPlace {
                self.$plan.place(handle)
            }

            /// What the step of `handle` answers, as a later step's subject.
            #[must_use]
            pub fn result<S>(&self, handle: &Handle<S>) -> Subject {
                self.$plan.result(handle)
            }

            /// A point of what the step of `handle` answers.
            #[must_use]
            pub fn point<S>(&self, handle: &Handle<S>, of: PointOf) -> Point {
                self.$plan.point(handle, of)
            }

            /// The focus it is about.
            #[must_use]
            pub const fn focus(&self) -> &FocusNode {
                &self.focus
            }
        }
    };
}

about_focus!(FocusPlan, plan);
about_focus!(FocusAfterKey, question);

impl FocusPlan {
    /// The request, and what it is about.
    pub(in crate::machinery) fn prepare(self) -> (Thing, FocusGeneration, Prepared<Answers>) {
        let about = Thing::from(&self.focus.node);
        (about, self.focus.of, self.plan.prepare())
    }
}

impl FocusAfterKey {
    /// The request, its watch about the focus's node, and what it is about.
    pub(in crate::machinery) fn prepare(self) -> (Thing, Prepared<Answers>) {
        let about = Thing::from(&self.focus.node);
        let subject = self.focus.subject();
        (about, self.question.prepare(subject))
    }
}

impl FocusHandle {
    /// Its node, when its program reports it focused and its reader runs.
    #[must_use]
    pub fn node(&self) -> Option<FocusNode> {
        let node = self.node.clone()?;
        Some(FocusNode { node, of: self.of })
    }

    pub(crate) const fn at(&self) -> LineAt {
        LineAt {
            of: self.of,
            place: 0,
        }
    }
}

impl AncestorNode {
    pub(crate) const fn at(&self) -> LineAt {
        self.0
    }
}

/// The focus job: what a UI Automation focus becomes.
#[derive(Debug)]
pub struct Job(Box<Event>);

impl Job {
    pub(in crate::machinery) fn new(event: Event) -> Self {
        Self(Box::new(event))
    }
}

impl From<Job> for features::Job {
    fn from(job: Job) -> Self {
        Self::Focus(job)
    }
}

impl Entry for Job {
    fn name(&self) -> &'static str {
        "focus"
    }

    fn run(self, cx: Cx) -> Running {
        Box::pin(gain(cx, *self.0))
    }
}

/// The focus job, in NVDA's order.
async fn gain(mut cx: Cx, event: Event) -> Result<(), GaveUp> {
    // A focus whose element its reader keeps nothing for cannot be read.
    let EventObject::Element(element) = event.object() else {
        return Ok(());
    };
    // Whether this job ran the committed focus's waiting watch items: once
    // at most, so a pumped item that moves the focus starts it again once.
    let mut pumped = false;
    loop {
        // Acceptance and the repeat test, judged together, writing nothing.
        // TODO(port): acceptance, NVDA's `shouldAcceptEvent`, `eventHandler.py` 481 to 599.
        // TODO(port): NVDA judges the repeat as the focus arrives, against
        // the last focus queued, `eventHandler.lastQueuedFocusObject`
        // (`UIAHandler/__init__.py` 902 to 917, `eventHandler.py` 177 to
        // 183), so a repeat never counts as a focus pending. Core holds no
        // last focus queued, only the last accepted, so the repeat is judged
        // here at the job's turn, and a waiting repeat ends a caret watch.
        // The queue judges only the keyboard focus as the tell arrives
        // (`unfocused`).
        let held = cx.read(|core| core.focus.held());
        if drops(held.accepted.as_ref(), event.checked()) {
            return Ok(());
        }
        // The read, its walk stopping at the line held.
        let heard = cx.read_event::<ControlRead>(element, held.known, MAX_DEPTH);
        let heard = heard.await?;
        // TODO(port): a failed walk commits the focus without its UI Automation
        // ancestors (docs/parity/focus-events.md, "A focus whose element is gone
        // before its read"); here it ends the job.
        let line = heard.line?;
        let met = met(&line, &held.places)?;
        // The narrow ordering rule (ADR 0003): a focus inside the committed
        // one comes after that focus's waiting changes, which another process
        // told.
        if !pumped
            && met == Some(0)
            && let Some((watch, walked_at)) = cx.read(pumped_watch)
        {
            pumped = true;
            cx.run_watch_pending(watch).await;
            // Read again by the same function, so the simulator's check
            // takes it as read after the pump.
            if cx.read(pumped_watch).map(|(_, now)| now) != Some(walked_at) {
                continue;
            }
        }
        // The node: the program's focus, when it is the element read.
        // TODO(port): find the element by its path first (ADR 0001, "The outpost's
        // own element"); until then a focus has no node when its program reports
        // another element as focused, as Start's search results do.
        let found = cx.ask_prepared(Thing::from(&event), focus_of::<()>());
        let node = match found.await {
            Ok(found) => match (&found.identity, &heard.element.identity) {
                (Some(focused), Some(read)) if focused.is(read) => Some(found.node),
                _ => None,
            },
            Err(NotRead::Unanswered(why @ (Unanswered::NotResponding | Unanswered::Left))) => {
                return Err(why.into());
            }
            Err(NotRead::Unanswered(_) | NotRead::Step(_)) => None,
        };
        // TODO(port): the application switch and its hooks (ADR 0003,
        // "Extensions"), and the foreground entry that empties the last focus
        // accepted (ADR 0003, "The ancestors Core already knows and leaving a
        // window").
        let walked = line.ancestors.into_iter().map(Unnamed::of).collect();
        let commit = Commit {
            focus: Unnamed::of(heard.element),
            walked,
            met,
            accepted: Some(element.token().clone()),
        };
        commit_and_run(&mut cx, node, commit).await;
        return Ok(());
    }
}

/// The committed focus's watch, with the number of the commit it watches,
/// which the focus job reads before its pump and again after it.
fn pumped_watch(core: &Core) -> Option<(Awaited, FocusGeneration)> {
    Some((core.focus.watch()?, core.focus.held_generation()?))
}

/// The place in the held line of the entry a walk met, `None` when it met
/// none.
fn met<N>(line: &Walked<ControlRead, N>, places: &[usize]) -> Result<Option<usize>, Unanswered> {
    // TODO(port): a walk that ends below the top is completed through the
    // program's reader (ADR 0003, "A UI Automation focus read"); until then it
    // enters only the ancestors read, and counts as meeting nothing.
    match line.end {
        WalkEnd::Met(place) => {
            let place = usize::try_from(place).ok();
            let met = place.and_then(|place| places.get(place).copied());
            Ok(Some(met.ok_or(Unanswered::Malformed)?))
        }
        WalkEnd::Top
        | WalkEnd::ProcessBoundary
        | WalkEnd::ContinueFrom(_)
        | WalkEnd::PlainFrom(_)
        | WalkEnd::DepthLimit => Ok(None),
    }
}

/// Commits the focus, cuts speech when the walk met nothing (NVDA's default
/// `event_foreground`, at a difference level of 1 or less) or else culls the
/// focus speech no longer current (`eventHandler.py` 388 to 400), then runs
/// the `FocusEntered` list for each ancestor entered, outermost first, and
/// the `GainFocus` list. A failure, logged by its entry, ends only its list; a
/// focus executed inside them ends the rest.
async fn commit_and_run(cx: &mut Cx, node: Option<IdRef<Node>>, commit: Commit<Unnamed>) {
    let cuts = commit.met.is_none();
    let (Lent { gained, entered }, expired) =
        cx.with(true, |shared| shared.commit_focus(node, commit));
    // A cut has already ended every utterance a cull would name.
    if cuts {
        cx.with(true, Shared::cut);
    } else if !expired.is_empty() {
        cx.with(true, |shared| shared.cull(expired));
    }
    let (focus, gained, behaviours) = gained;
    let entered = entered
        .into_iter()
        .map(|(ancestor, data, behaviours)| (On::Ancestor(ancestor), data.into(), behaviours));
    let gained = (On::Focus(focus), gained.into(), behaviours);
    for (on, what, behaviours) in entered.chain([gained]) {
        let number = cx.nesting.number();
        let behaviours = Judged::chosen(behaviours);
        match events::run(cx, &on, what, behaviours, Start::Top, number).await {
            Ok(()) | Err(Ended::GaveUp(_)) => {}
            Err(Ended::Refocused(_)) => return,
        }
    }
}

impl Cx {
    /// Commits `node` as the focus now and runs its lists, nested in this
    /// job: NVDA's `executeEvent("gainFocus", obj)`, which has neither the
    /// acceptance nor the repeat test (`eventHandler.py` 312 to 359), nor the
    /// pump of the old focus's watch. The readers' last focus is left as it
    /// was.
    ///
    /// # Errors
    ///
    /// Once it has committed, always [`Ended::Refocused`], so that `?` ends
    /// every event that ran it and no entry runs on a focus replaced; before,
    /// a read that failed, with the focus unchanged.
    pub async fn focus_now(&mut self, node: IdRef<Node>) -> Result<Infallible, Ended> {
        self.descend()?;
        let executed = execute(self, node).await;
        self.leave();
        executed?;
        self.log(Decision::Refocused(self.running()));
        Err(Ended::Refocused(Refocused::new()))
    }
}

/// Reads `node` and its ancestors up to the line held, and commits it.
async fn execute(cx: &mut Cx, node: IdRef<Node>) -> Result<(), GaveUp> {
    let held = cx.read(|core| core.focus.held());
    let mut plan = Plan::new();
    let read = plan.add(ReadStep::<ControlRead>::of(Subject::from(&node)).with_node());
    let line = plan.add(Ancestors::<ControlRead> {
        subject: Subject::from(&node),
        until: held.known,
        depth: MAX_DEPTH,
        set: PhantomData,
    });
    let mut got = cx.ask(&node, plan).await?;
    let found = got.get(read)?;
    // TODO(port): a failed walk commits the focus without its ancestors, as
    // the focus job's should.
    let line = got.get(line)?;
    let met = met(&line, &held.places)?;
    let walked = line.ancestors.into_iter().map(Unnamed::of).collect();
    let commit = Commit {
        focus: Unnamed::of(found),
        walked,
        met,
        accepted: None,
    };
    commit_and_run(cx, Some(node), commit).await;
    Ok(())
}

/// The job that moves the committed focus, by which the simulator finds a
/// focus handle carried across a pump: a fixture commit, not found, in the
/// committed focus's window, so a handle read before names an older commit.
#[cfg(feature = "sim")]
pub(crate) fn disturbance() -> features::Job {
    let job = crate::probe::Job::new("focus disturbance", |mut cx: Cx| async move {
        cx.change(|core| {
            if let Some(window) = core.focus.window().copied() {
                core.commit_focus_fixture(None, window);
            }
        });
        Ok(())
    });
    job.into()
}

// So a waiting focus job, and what a reaction is lent, hold no `Cx`.
const _: () = {
    const fn sent<T: Send>() {}
    sent::<Job>();
    sent::<FocusHandle>();
    sent::<FocusPlan>();
    sent::<FocusAfterKey>();
};
