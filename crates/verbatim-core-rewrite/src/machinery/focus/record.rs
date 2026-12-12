//! The focus's record: the committed focus's lifecycle and its generation,
//! and the named transitions that write them. It
//! holds no job. It is the focus's record module for kept facts
//! (`docs/design/live-focus.md`, "Kept facts"): only it makes a [`Seal`],
//! so only it stamps, opens and judges an [`AsOf<Focus, T>`]. The focus job,
//! its walk and its commit's other steps are the focus module's.

use std::collections::BTreeMap;
use std::iter;

use verbatim_model::{Role, UtteranceId};
use verbatim_protocol::peer::batch::{Known, Subject, WalkEnd};
use verbatim_protocol::peer::{
    AppFailure, Identity, NodeRef, NodeWindow, Object, PeerGeneration, ProcessKey, ProcessRun,
    ServedBy, Unanswered,
};

use super::{Commit, KeptNode, Lent, Level, Unnamed, WatchPump};
use crate::core::{Core, NotSend};
use crate::features::announcement::{Presented, Reported, Shape};
use crate::features::behaviours::{self, Behaviours, Composed, Judged, Rules};
use crate::features::{FocusRead, FocusSlot, Placed};
use crate::machinery::as_of::{AsOf, FactOwner, Generation, JudgesIs, JudgesStill};
use crate::machinery::commands::LineNode;
use crate::machinery::cx::Judging;
use crate::machinery::failure::OrEmpty as _;
use crate::machinery::foreground::Foreground;
use crate::machinery::settings::AppName;
use crate::machinery::speech::{Announced, Utterances};
use crate::machinery::text::HeldRange;
use crate::machinery::thing::Thing;
use crate::machinery::tickets::{Awaited, Ticket};
use crate::machinery::what::{Entered, Gained};

/// What only this module makes: every stamp, opening and judgement of a
/// kept focus takes it.
#[derive(Debug)]
pub struct Seal(());

/// This module's seal.
const SEAL: Seal = Seal(());

impl FactOwner for Focus {
    type Seal = Seal;
    fn record(core: &Core) -> &Self {
        &core.focus
    }
}

/// The focus's record: the committed focus's lifecycle and its generation.
#[derive(Debug)]
pub struct Focus {
    now: Now,
    /// Bumped by every commit and reattach, never by a detach, which keeps
    /// its line: the starting state is the first generation.
    generation: Generation<Self>,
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
    Detached(Box<Line<()>>),
}

/// The committed focus.
#[derive(Debug)]
struct Live {
    /// The focus, then its ancestors, each with the node its program's
    /// outpost keeps for it; the focus's node is its reach's alone.
    line: Line<Kept>,
    reach: Reach,
    /// The late results begun for this focus, one place each.
    late: BTreeMap<FocusSlot, Ticket>,
}

/// The focus and its ancestors, nearest first, each ancestor with `N`. A
/// line cannot lack its focus.
#[derive(Debug)]
struct Line<N> {
    focus: LineEntry,
    ancestors: Vec<(LineEntry, N)>,
}

/// An ancestor's node, by which a later walk meets an MSAA ancestor, which
/// has no runtime id, by NVDA's equality (`api.py` 98 to 147).
#[derive(Debug)]
pub(super) enum Kept {
    /// The program's outpost keeps it as this node.
    Node(NodeRef),
    /// It was read by the listener, which keeps nothing for Core.
    Unkept,
}

/// A line as held, live or detached.
#[derive(Clone, Copy, Debug)]
enum HeldLine<'a> {
    Live(&'a Line<Kept>),
    Detached(&'a Line<()>),
}

/// What was read of one control of the line, its behaviours, and what was
/// said of it. It holds no reader's id, so it outlives the reader that read
/// it.
#[derive(Debug)]
pub(super) struct LineEntry {
    identity: Option<Identity>,
    window: NodeWindow,
    /// The name of the program serving its window, as of the commit.
    app: AppName,
    read: FocusRead,
    /// What its place alone reads.
    placed: Placed,
    composed: Composed,
    reported: Reported,
}

/// Whether the program's node of the focus was found.
#[derive(Debug)]
pub(super) enum Reach {
    /// It was, and is watched; the review position in it is `review`.
    Watched {
        node: NodeRef,
        watch: Ticket,
        review: Review,
    },
    /// Its program reports another element focused.
    Unfound,
}

/// The review position in the committed focus, which is the navigator
/// while the navigator follows the focus and no object navigation is built
/// (`api.py` 189 to 190 and 235 to 291): it belongs to one commit, which
/// starts it `Unset`, as NVDA's `setNavigatorObject(obj, isFocus=True)`
/// drops the review position at every focus (332 to 334). The range's
/// node is the reach's own.
#[derive(Clone, Debug)]
pub enum Review {
    /// None is stored, NVDA's `reviewPosition` of `None`: a press makes one
    /// from the caret, else the start (`review.py` 19 to 38).
    Unset,
    /// This range of the focus's text, boxed so that an unset position
    /// costs the focus's record no room.
    Text {
        /// The range.
        range: Box<HeldRange>,
    },
}

/// The committed focus, as the control plane's focus report shows it.
#[derive(Clone, Debug)]
pub enum Committed {
    /// None is committed yet.
    None,
    /// One is committed, by this commit's number.
    Live(u64, ReportedLine),
    /// Its reader ended, after this commit.
    Detached(u64, ReportedLine),
}

/// The focus and its ancestors, nearest first, as reported.
#[derive(Clone, Debug)]
pub struct ReportedLine {
    /// The focus.
    focus: ReportedEntry,
    /// Its ancestors, nearest first.
    ancestors: Vec<ReportedEntry>,
}

/// What was read of one control of the line, as reported: each of its
/// role, name, value and states a read, a failure kept apart from none, as
/// a dumped node's are ([`crate::DumpedNode`]; Dickson, 2026-12-10).
#[derive(Clone, Debug)]
pub struct ReportedEntry {
    /// Its role's read.
    role: Result<Option<Role>, AppFailure>,
    /// Its name's read.
    name: Result<Option<String>, AppFailure>,
    /// Its value's read.
    value: Result<Option<String>, AppFailure>,
    /// Its states' read.
    states: Result<Option<verbatim_model::StateSet>, AppFailure>,
    /// Its window.
    window: NodeWindow,
    /// Its program's name, as of the commit.
    app: AppName,
}

impl ReportedLine {
    /// The focus.
    #[must_use]
    pub const fn focus(&self) -> &ReportedEntry {
        &self.focus
    }

    /// Its ancestors, nearest first.
    #[must_use]
    pub fn ancestors(&self) -> &[ReportedEntry] {
        &self.ancestors
    }
}

impl ReportedEntry {
    /// Its role's read.
    #[must_use]
    pub const fn role(&self) -> &Result<Option<Role>, AppFailure> {
        &self.role
    }

    /// Its name's read.
    #[must_use]
    pub const fn name(&self) -> &Result<Option<String>, AppFailure> {
        &self.name
    }

    /// Its value's read.
    #[must_use]
    pub const fn value(&self) -> &Result<Option<String>, AppFailure> {
        &self.value
    }

    /// Its states' read.
    #[must_use]
    pub const fn states(&self) -> &Result<Option<verbatim_model::StateSet>, AppFailure> {
        &self.states
    }

    /// Its window.
    #[must_use]
    pub const fn window(&self) -> &NodeWindow {
        &self.window
    }

    /// Its program's name, as of the commit.
    #[must_use]
    pub const fn app(&self) -> &AppName {
        &self.app
    }

    fn of(entry: &LineEntry) -> Self {
        Self {
            role: entry.read.role().map(Option::<&_>::copied),
            name: entry.read.name().map(Option::<&_>::cloned),
            value: entry.read.value().map(Option::<&_>::cloned),
            states: entry.read.states().map(Option::<&_>::copied),
            window: entry.window.clone(),
            app: entry.app.clone(),
        }
    }
}

// The kinds of kept focus (`docs/design/live-focus.md`, "Kept facts", the
// table of meanings per `T`).

/// An event's control that is the committed focus: its identity, and its
/// node if found. Judged by `is` and `still`.
#[derive(Clone, Debug)]
pub struct Handled {
    identity: Option<Identity>,
    node: Option<NodeRef>,
}

/// The committed focus's identity and node. Judged by `is` and `still`.
#[derive(Clone, Debug)]
pub struct Located {
    identity: Option<Identity>,
    node: NodeRef,
}

/// An entry's place in one commit's line: 0 for the focus, 1 for the
/// nearest ancestor. A place has no identity, so it is judged by `still`
/// alone.
#[derive(Clone, Copy, Debug)]
pub struct Place(usize);

/// The place in the held line of each stopping point a walk was given,
/// judged only inside the commit, which refuses a stale one.
#[derive(Debug)]
pub struct Held {
    places: Vec<usize>,
}

/// Core's reference to one committed focus's node. Only Core makes one,
/// and no question names it but its own.
pub type FocusNode = AsOf<Focus, Located>;

/// The committed focus as an event's control, with its node when found.
/// Only Core makes one.
pub type FocusHandle = AsOf<Focus, Handled>;

/// An ancestor of the committed focus as an event's control: its place in
/// the line of one commit. Only Core makes one.
pub type AncestorNode = AsOf<Focus, Place>;

/// One commit of the focus, with nothing of it: what a result about the
/// focus is kept for, dropped by the next commit. Only Core makes one.
pub type FocusCommit = AsOf<Focus, ()>;

impl<T> AsOf<Focus, T> {
    /// The commit it is of.
    pub(in crate::machinery) const fn commit(&self) -> FocusCommit {
        self.restamp((), &SEAL)
    }
}

/// The proof of a commit's bump of the generation, made only by
/// [`Focus::next`] as it bumps, and spent by [`Focus::commit`] in the same
/// step: what the commit hands out is stamped with it.
#[derive(Debug)]
pub(super) struct Next(AsOf<Focus, ()>);

/// The proof of a reattach's bump, made only by [`Focus::next_reattach`]
/// as it bumps and takes the detached line, which it carries to
/// [`Focus::reattach`] in the same step, so a reattach has no line to miss.
#[derive(Debug)]
pub(super) struct Reattach {
    at: AsOf<Focus, ()>,
    line: Box<Line<()>>,
}

/// What the focus job walks a focus's line by, read once: the line's
/// stopping points for the walk, with the place in the held line of the
/// entry each names, kept.
#[derive(Debug)]
pub(super) struct Walk {
    /// The line's stopping points, for the walk.
    pub(super) until: Vec<Known>,
    /// The place of each.
    pub(super) held: AsOf<Focus, Held>,
}

impl Default for Focus {
    fn default() -> Self {
        Self {
            now: Now::Starting,
            generation: Generation::first(&SEAL),
            _not_send: NotSend::default(),
        }
    }
}

impl Focus {
    /// The committed focus's node, while it is found and its reader runs.
    #[must_use]
    pub fn node(&self) -> Option<FocusNode> {
        let Now::Live(live) = &self.now else {
            return None;
        };
        let Reach::Watched { node, .. } = &live.reach else {
            return None;
        };
        let identity = live.line.focus.identity.clone();
        let node = node.clone();
        Some(self.stamp(Located { identity, node }))
    }

    /// The committed focus's nearest window, also after its reader ended:
    /// read by the reducer's check in its own step.
    #[must_use]
    pub(in crate::machinery) fn window(&self) -> Option<&NodeWindow> {
        self.line().map(|line| &line.focus().window)
    }

    /// The committed focus as an event's control.
    pub(in crate::machinery) fn handle(&self) -> Option<FocusHandle> {
        let node = match &self.now {
            Now::Starting => return None,
            Now::Live(live) => match &live.reach {
                Reach::Watched { node, .. } => Some(node.clone()),
                Reach::Unfound => None,
            },
            Now::Detached(_) => None,
        };
        let identity = self.line()?.focus().identity.clone();
        Some(self.stamp(Handled { identity, node }))
    }

    /// The subject of an announcement of `focus`, said now: always marked,
    /// since a handle names a control that was committed and announced, as
    /// NVDA keeps `wasGainFocusObj` set on an object announced while it was
    /// the focus (`eventHandler.py` 196 to 206, 234 to 235); `None`, so
    /// that the speech is dropped at the Say, when it is already stale by
    /// [`Focus::expired`]'s test, where NVDA's manager finds its command
    /// cancelled as it reaches it (`speech/manager.py` 501).
    // TODO(port): NVDA sets `wasGainFocusObj` only on an object that is the
    // focus as its speech is made, and never cancels one that never had it
    // (`eventHandler.py` 196 to 206, 211); every handle is taken as
    // announced here until focus speech, build 3 of `docs/design/live-focus.md`,
    // keeps that mark.
    pub(in crate::machinery) fn mark(&self, focus: &FocusHandle) -> Option<AsOf<Self, Announced>> {
        let identity = focus.open(&SEAL).identity.clone();
        let subject = identity.map_or(Announced::Unidentified, Announced::Control);
        let subject = focus.restamp(subject, &SEAL);
        // TODO(port): no menu item is kept at the Say, NVDA's
        // `isMenuItemOfCurrentFocus` (`eventHandler.py` 216, 244 to
        // 293), until build 3 of `docs/design/live-focus.md` judges it here.
        self.current(&subject, None).then_some(subject)
    }

    /// The subject of an announcement of the line entry `at`, an ancestor
    /// the focus entered, said now: marked by its identity, `None` when its
    /// commit is no longer held or it is already stale.
    pub(in crate::machinery) fn mark_entry(
        &self,
        at: &AsOf<Self, Place>,
    ) -> Option<AsOf<Self, Announced>> {
        let identity = self.entry(at)?.identity.clone();
        let subject = identity.map_or(Announced::Unidentified, Announced::Control);
        let subject = at.restamp(subject, &SEAL);
        self.current(&subject, None).then_some(subject)
    }

    /// The focus utterances whose subject the line just committed no longer
    /// holds, NVDA's `_checkIfValid` (`eventHandler.py` 208 to 218): one is
    /// current while its control is the focus or one of its ancestors, or is
    /// the menu item `kept`, or is the foreground object, NVDA's
    /// `isForegroundObject` (`eventHandler.py` 240 to 242), judged before
    /// the commit's foreground steps write it, as NVDA's removal runs before
    /// `setForegroundObject`.
    pub(in crate::machinery) fn expired(
        &self,
        utterances: &Utterances,
        kept: Option<&Identity>,
        foreground: &Foreground,
    ) -> Vec<UtteranceId> {
        utterances.expired(|subject| {
            self.current(subject, kept)
                || match subject.open(&SEAL) {
                    Announced::Control(id) => foreground.is(id),
                    Announced::Unidentified => false,
                }
        })
    }

    /// Whether a focus utterance's subject is current: its control is the
    /// focus or an ancestor, by NVDA's `==` (`eventHandler.py` 229 to 232
    /// and 237 to 238), or the menu item `kept`. A control with no identity
    /// is current only while nothing was committed since it was said.
    fn current(&self, subject: &AsOf<Self, Announced>, kept: Option<&Identity>) -> bool {
        match subject.open(&SEAL) {
            Announced::Control(id) => {
                self.line().is_some_and(|line| line.holds(id))
                    || kept.is_some_and(|kept| kept.is(id))
            }
            Announced::Unidentified => self.generation.still(subject, &SEAL),
        }
    }

    /// The focus held, when the commit of `new` keeps its speech though it
    /// leaves the line: an MSAA menu item, with `new` among its ancestors and
    /// an MSAA popup menu, as NVDA's `isMenuItemOfCurrentFocus`
    /// (`eventHandler.py` 244 to 293) keeps a submenu's item announced
    /// before its menu's focus.
    pub(super) fn menu_item_under(&self, new: &LineEntry) -> Option<Identity> {
        let line = self.line()?;
        let focus = line.focus();
        let item = focus.identity.as_ref()?;
        let menu = new.identity.as_ref()?;
        let is_item =
            focus.read.role().or_empty() == Some(&Role::MenuItem) && item.msaa_ids().is_some();
        let is_menu = new.read.role().or_empty() == Some(&Role::Menu) && menu.msaa_ids().is_some();
        let mut ancestors = line.entries().skip(1);
        let under = ancestors.any(|entry| entry.identity.as_ref().is_some_and(|it| it.is(menu)));
        (is_item && is_menu && under).then(|| item.clone())
    }

    /// What the committed focus's watch's items wait in the queue as, while
    /// it is watched.
    fn watch(&self) -> Option<Awaited> {
        match &self.now {
            Now::Live(live) => match &live.reach {
                Reach::Watched { watch, .. } => Some(watch.of()),
                Reach::Unfound => None,
            },
            Now::Starting | Now::Detached(_) => None,
        }
    }

    /// The committed focus's watch, as the focus job's pump runs its items,
    /// kept to judge by `still` once the pump is done.
    pub(in crate::machinery) fn watch_mark(&self) -> Option<AsOf<Self, WatchPump>> {
        Some(self.stamp(WatchPump(self.watch()?)))
    }

    /// The line entry `at` names, while its commit is held: a place kept
    /// from one commit's line is read by `still` alone, as NVDA reads its
    /// held object's properties where Verbatim reads what one commit's line
    /// kept, by place.
    fn entry(&self, at: &AsOf<Self, Place>) -> Option<&LineEntry> {
        let place = self.place(at)?;
        self.line()?.entries().nth(place)
    }

    /// The same, to change.
    fn entry_mut(&mut self, at: &AsOf<Self, Place>) -> Option<&mut LineEntry> {
        let place = self.place(at)?;
        match &mut self.now {
            Now::Starting => None,
            Now::Live(live) => live.line.entries_mut().nth(place),
            Now::Detached(line) => line.entries_mut().nth(place),
        }
    }

    /// The place `at` names in the line held, while it is still that line.
    fn place(&self, at: &AsOf<Self, Place>) -> Option<usize> {
        let still = self.generation.still(at, &SEAL);
        still.then_some(at.open(&SEAL).0)
    }

    /// What the presentability rules read of the line entry `at`, while
    /// its commit is held.
    pub(crate) fn shape_at(&self, at: &AsOf<Self, Place>) -> Option<Shape> {
        self.entry(at).map(LineEntry::shape)
    }

    /// The process serving the line entry `at`'s window, while its commit
    /// is held.
    pub(crate) fn served_at(&self, at: &AsOf<Self, Place>) -> Option<ServedBy> {
        self.entry(at).map(|entry| entry.window.process)
    }

    /// What the line entry `at` names is presented as, from what was last
    /// read of it.
    pub(crate) fn presented_at(&self, at: &AsOf<Self, Place>) -> Option<Presented> {
        self.entry(at).map(LineEntry::presented)
    }

    /// The behaviours of the line entry `at` names, kept since its commit.
    pub(crate) fn behaviours_at(&self, at: &AsOf<Self, Place>) -> Option<Behaviours> {
        self.entry(at).map(|entry| entry.composed.behaviours())
    }

    /// Each control of the line, the focus then its ancestors, nearest first,
    /// with its behaviours and their facts, also after the focus's reader
    /// ended: what commands are found among as a key is pressed.
    pub(crate) fn line_behaviours(&self) -> Vec<(LineNode, &Composed)> {
        let (Some(focus), Some(line)) = (self.handle(), self.line()) else {
            return Vec::new();
        };
        let ancestors = (1..).zip(line.entries().skip(1)).map(|(place, entry)| {
            let ancestor = self.stamp(Place(place));
            (LineNode::Ancestor(ancestor), &entry.composed)
        });
        let focus = (LineNode::Focus(focus), &line.focus().composed);
        iter::once(focus).chain(ancestors).collect()
    }

    /// The committed focus's behaviours with their facts, also after its
    /// reader ended.
    #[must_use]
    pub fn composed(&self) -> Option<&Composed> {
        self.line().map(|line| &line.focus().composed)
    }

    /// What was last read of the line entry `at` names, for Core to write a
    /// told change into as it makes the change's event, with its behaviours.
    pub(in crate::machinery) fn read_at_mut(
        &mut self,
        at: &AsOf<Self, Place>,
    ) -> Option<(&mut FocusRead, &Placed, Behaviours)> {
        let entry = self.entry_mut(at)?;
        Some((&mut entry.read, &entry.placed, entry.composed.behaviours()))
    }

    /// What was last said of the line entry `at` names.
    pub(crate) fn reported(&self, at: &AsOf<Self, Place>) -> Option<Reported> {
        self.entry(at).map(|entry| entry.reported.clone())
    }

    /// The same, for the announcement to write as it speaks.
    pub(crate) fn reported_mut(&mut self, at: &AsOf<Self, Place>) -> Option<&mut Reported> {
        self.entry_mut(at).map(|entry| &mut entry.reported)
    }

    /// What was read of the committed focus, then of each ancestor, nearest
    /// first, also after its reader ended.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn reads(&self) -> Vec<&FocusRead> {
        let line = self.line().into_iter();
        line.flat_map(HeldLine::entries)
            .map(|entry| &entry.read)
            .collect()
    }

    /// Each line entry's every field, focus first, as the tests compare the
    /// record whole: its identity, window, program, read, what its place
    /// read, behaviours and what was said of it, the last four as their
    /// `Debug` text.
    #[cfg(test)]
    pub(crate) fn line_fields(&self) -> Vec<EntryFields> {
        let line = self.line().into_iter();
        let entries = line.flat_map(HeldLine::entries);
        entries
            .map(|entry| EntryFields {
                identity: entry.identity.as_ref().map(|it| format!("{it:?}")),
                window: entry.window.handle.0,
                app: format!("{:?}", entry.app),
                read: format!("{:?}", entry.read),
                placed: format!("{:?}", entry.placed),
                composed: format!("{:?}", entry.composed),
                reported: format!("{:?}", entry.reported),
            })
            .collect()
    }

    /// The reference each ancestor of a live line holds, nearest first, by
    /// its id: `None` for one the listener read.
    #[cfg(test)]
    pub(crate) fn kept_ids(&self) -> Vec<Option<verbatim_protocol::peer::Id>> {
        let Now::Live(live) = &self.now else {
            return Vec::new();
        };
        let kept = live.line.ancestors.iter().map(|(_, kept)| match kept {
            Kept::Node(node) => Some(node.id()),
            Kept::Unkept => None,
        });
        kept.collect()
    }

    /// Every id of a reader's object the focus record holds: the committed
    /// focus's node and each node kept for an ancestor. Once a replay is quiet these are all Core
    /// needs, so its leak check judges Core's references by them.
    #[cfg(feature = "sim")]
    #[must_use]
    pub fn held_ids(
        &self,
    ) -> std::collections::BTreeSet<(PeerGeneration, verbatim_protocol::peer::Id)> {
        fn of(held: &NodeRef) -> Option<(PeerGeneration, verbatim_protocol::peer::Id)> {
            Some((held.object()?.of(), held.id()))
        }
        let mut ids = std::collections::BTreeSet::new();
        if let Now::Live(live) = &self.now {
            if let Reach::Watched { node, .. } = &live.reach {
                ids.extend(of(node));
            }
            for (_, kept) in &live.line.ancestors {
                if let Kept::Node(node) = kept {
                    ids.extend(of(node));
                }
            }
        }
        ids
    }

    /// The generation of the commit held, live or detached, for a dump.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub const fn generation(&self) -> Option<&Generation<Self>> {
        match self.now {
            Now::Starting => None,
            Now::Live(_) | Now::Detached(_) => Some(&self.generation),
        }
    }

    /// The committed focus as an event's control, for a replay's test to
    /// speak about it as its announcement does.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn focus_handle(&self) -> Option<FocusHandle> {
        self.handle()
    }

    /// Whether a focus has been committed since Core started, a fact of
    /// its readiness (`docs/design/protocol.md`, change 2).
    #[must_use]
    pub(in crate::machinery) const fn committed(&self) -> bool {
        !matches!(self.now, Now::Starting)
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
        Some(node.open(&SEAL).node.object()?.of())
    }

    /// Whether the live line holds a reference of the reader `run`: its
    /// focus's node, or an ancestor's.
    fn holds_of(&self, run: PeerGeneration) -> bool {
        let Now::Live(live) = &self.now else {
            return false;
        };
        let of = |node: &NodeRef| node.object().map(Object::of) == Some(run);
        let focus = match &live.reach {
            Reach::Watched { node, .. } => of(node),
            Reach::Unfound => false,
        };
        let mut ancestors = live.line.ancestors.iter();
        focus
            || ancestors.any(|(_, kept)| match kept {
                Kept::Node(node) => of(node),
                Kept::Unkept => false,
            })
    }

    /// The committed focus's window, whether its reader lives or ended;
    /// `None` before the first commit.
    pub(in crate::machinery) fn committed_window(&self) -> Option<NodeWindow> {
        self.line().map(|line| line.focus().window.clone())
    }

    /// The committed focus, as the control plane's focus report shows it,
    /// by the number of its commit: read only by the reducer's report, in
    /// its own step (the sealing check), so that no job keeps the number.
    pub(in crate::machinery) fn control_report(&self) -> Committed {
        let reported = |held: HeldLine<'_>| ReportedLine {
            focus: ReportedEntry::of(held.focus()),
            // The focus is the line's first entry.
            ancestors: held.entries().skip(1).map(ReportedEntry::of).collect(),
        };
        // The record's start is the first generation and each commit and
        // reattach the next, so the first commit reports 1, as the control
        // protocol's number has always counted.
        let number = self.generation.number(&SEAL).get() - 1;
        match &self.now {
            Now::Starting => Committed::None,
            Now::Live(live) => Committed::Live(number, reported(HeldLine::Live(&live.line))),
            Now::Detached(line) => Committed::Detached(number, reported(HeldLine::Detached(line))),
        }
    }

    /// The program names of the line held, the focus's first, then each
    /// ancestor's, nearest first: the stack's application layers.
    pub(crate) fn app_names(&self) -> impl Iterator<Item = &AppName> {
        self.line().into_iter().flat_map(HeldLine::names)
    }

    /// The line held, live or detached.
    const fn line(&self) -> Option<HeldLine<'_>> {
        match &self.now {
            Now::Starting => None,
            Now::Live(live) => Some(HeldLine::Live(&live.line)),
            Now::Detached(line) => Some(HeldLine::Detached(line)),
        }
    }

    /// `value`, as of the commit held.
    const fn stamp<T>(&self, value: T) -> AsOf<Self, T> {
        self.generation.stamp(value, &SEAL)
    }

    /// What the focus job walks a new focus's line by: the stopping points
    /// of the line held, however it was committed, as
    /// NVDA compares a new focus with whatever ancestors it holds (`api.py`
    /// 98 to 147).
    /// Each entry is given by its runtime id when its identity has one, and
    /// otherwise by the node kept for it, which a walk meets by NVDA's
    /// equality; an entry with neither stops no walk.
    pub(super) fn held(&self) -> Walk {
        let mut until = Vec::new();
        let mut places = Vec::new();
        let mut stop = |place: usize, entry: &LineEntry, node: Option<&NodeRef>| {
            let by_id = entry.identity.as_ref().and_then(Identity::known);
            if let Some(stop) = by_id.or_else(|| node.cloned().map(Known::Node)) {
                until.push(stop);
                places.push(place);
            }
        };
        match &self.now {
            Now::Starting => {}
            Now::Live(live) => {
                let node = match &live.reach {
                    Reach::Watched { node, .. } => Some(node),
                    Reach::Unfound => None,
                };
                stop(0, &live.line.focus, node);
                for (place, (entry, kept)) in (1..).zip(&live.line.ancestors) {
                    let node = match kept {
                        Kept::Node(node) => Some(node),
                        Kept::Unkept => None,
                    };
                    stop(place, entry, node);
                }
            }
            Now::Detached(line) => {
                stop(0, &line.focus, None);
                for (place, (entry, ())) in (1..).zip(&line.ancestors) {
                    stop(place, entry, None);
                }
            }
        }
        Walk {
            until,
            held: self.stamp(Held { places }),
        }
    }

    /// The commit of `commit`, allowed only while the line its walk was
    /// given is still the one held; otherwise the walk starts again. NVDA's
    /// walk makes no wait (`api.py` 98 to 147), so has no line to go stale
    /// across; a walk here asks, and the line can be committed again
    /// meanwhile. Allowed, it bumps the generation at once: the commit
    /// follows in the same step, with nothing between that can refuse it.
    pub(super) fn next(&mut self, commit: &Commit) -> Option<Next> {
        if !self.generation.still(&commit.held, &SEAL) {
            return None;
        }
        self.generation.bump(&SEAL);
        Some(Next(self.stamp(())))
    }

    /// The commit: `focus` replaces the committed focus, its line joined to
    /// the held one at the entry the walk met, the held place `met`. A focus
    /// that is the same object keeps the late results; any other drops them,
    /// and every commit drops the old watch.
    pub(super) fn commit(&mut self, next: Next, commit: Commit, reach: Reach) -> Lent {
        let Commit {
            focus,
            walked,
            met,
            end,
            held: _,
        } = commit;
        let Next(_bumped) = next;
        let level = self.level(&focus, &walked, met, end);
        let held = std::mem::replace(&mut self.now, Now::Starting);
        let (held, late) = match held {
            Now::Starting => (None, BTreeMap::new()),
            Now::Live(live) => {
                let Live {
                    line, late, reach, ..
                } = *live;
                let same = match (&line.focus.identity, &focus.identity) {
                    (Some(held), Some(new)) => held.is(new),
                    _ => false,
                };
                // The old focus's node, its watch dropped, stays its entry's
                // if the new line keeps it.
                let node = match reach {
                    Reach::Watched { node, .. } => Kept::Node(node),
                    Reach::Unfound => Kept::Unkept,
                };
                let entries = iter::once((line.focus, node)).chain(line.ancestors);
                let mut late = if same { late } else { BTreeMap::new() };
                late.retain(|slot, _| slot.outlives_a_repeat());
                (Some(entries.collect::<Vec<_>>()), late)
            }
            Now::Detached(line) => {
                let ancestors = line.ancestors.into_iter();
                let entries = iter::once(line.focus).chain(ancestors.map(|(entry, ())| entry));
                let entries = entries.map(|entry| (entry, Kept::Unkept));
                (Some(entries.collect()), BTreeMap::new())
            }
        };
        let entered = walked
            .iter()
            .enumerate()
            .rev()
            .map(|(nearest, (entry, _))| {
                let at = self.stamp(Place(nearest.saturating_add(1)));
                let behaviours = entry.composed.behaviours();
                (
                    at,
                    Entered::new(entry.presented(), entry.shape()),
                    behaviours,
                )
            });
        let entered = entered.collect();
        let node = match &reach {
            Reach::Watched { node, .. } => Some(node.clone()),
            Reach::Unfound => None,
        };
        let identity = focus.identity.clone();
        let handle = self.stamp(Handled { identity, node });
        let gained = (
            handle,
            Gained::new(focus.presented()),
            focus.composed.behaviours(),
        );
        let mut ancestors = walked;
        if let (Some(held), Some(met)) = (held, met) {
            ancestors.extend(held.into_iter().skip(met));
        }
        let outermost = ancestors.last().map_or(&focus, |(entry, _)| entry);
        let outermost = (outermost.identity.clone(), outermost.window.clone());
        self.now = Now::Live(Box::new(Live {
            line: Line { focus, ancestors },
            reach,
            late,
        }));
        Lent {
            gained,
            entered,
            level,
            outermost,
        }
    }

    /// NVDA's focus difference level for the commit of `focus`, whose walk
    /// took `walked` and met the line held at `met`, ending at `end`, as far
    /// as the foreground steps need it (`docs/design/live-focus.md`,
    /// section 6.4, step 1): 1 when the walk met nothing and NVDA's chain
    /// would go on to the desktop, or the top-level window changed.
    fn level(
        &self,
        focus: &LineEntry,
        walked: &[(LineEntry, Kept)],
        met: Option<usize>,
        end: WalkEnd,
    ) -> Level {
        if met.is_some() {
            return Level::Deeper;
        }
        let last = walked
            .last()
            .map_or(&focus.window, |(entry, _)| &entry.window);
        let to_desktop = match end {
            WalkEnd::Top | WalkEnd::ParentFailed { from: None, .. } => true,
            // The parent of a top-level window is the desktop.
            WalkEnd::ParentFailed { from: Some(_), .. } => last.handle == last.top_level,
            WalkEnd::ProcessBoundary
            | WalkEnd::PlainFrom(_)
            | WalkEnd::Msaa(_)
            | WalkEnd::Met(_) => false,
        };
        let old = self.line().map(|line| {
            let outermost = line.entries().last().unwrap_or(line.focus());
            // An old line that ended below its top-level window, at a
            // process boundary, holds no entry a walk to the desktop could
            // meet; NVDA's chain went on, and met it at that window.
            let cut = outermost.window.handle != outermost.window.top_level;
            (line.focus().window.top_level, cut)
        });
        let same_top = |old_top: verbatim_model::WindowHandle| old_top == focus.window.top_level;
        match old {
            Some((old_top, true)) if same_top(old_top) => Level::Deeper,
            Some((old_top, false)) if !to_desktop && same_top(old_top) => Level::Deeper,
            Some(_) | None => Level::One,
        }
    }

    /// The commit held now, or the record's start before the first.
    pub(crate) const fn this_commit(&self) -> FocusCommit {
        self.stamp(())
    }

    /// The commit held live, `None` before the first and while detached.
    pub(in crate::machinery) fn live_commit(&self) -> Option<FocusCommit> {
        match &self.now {
            Now::Live(_) => Some(self.stamp(())),
            Now::Starting | Now::Detached(_) => None,
        }
    }

    /// Keeps `ticket` in `slot` of the committed focus, if `of` is still
    /// its commit, in the step of the ask; otherwise gives it back.
    pub(in crate::machinery) fn keep(
        &mut self,
        of: &FocusCommit,
        slot: FocusSlot,
        ticket: Ticket,
    ) -> Result<(), Ticket> {
        let still = self.generation.still(of, &SEAL);
        match &mut self.now {
            Now::Live(live) if still => {
                live.late.insert(slot, ticket);
                Ok(())
            }
            Now::Live(_) | Now::Starting | Now::Detached(_) => Err(ticket),
        }
    }

    /// The committed focus's node with its review position, read together
    /// from one commit, while the node is found and its reader runs.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn review(&self) -> Option<(FocusNode, Review)> {
        let Now::Live(live) = &self.now else {
            return None;
        };
        let node = self.node()?;
        match &live.reach {
            Reach::Watched { review, .. } => Some((node, review.clone())),
            Reach::Unfound => None,
        }
    }

    /// Writes `review` as the review position of the committed focus, if
    /// `of` is still its node; otherwise gives it back. NVDA compares the
    /// navigator with `==` (`review.py` 175), which `still` matches here,
    /// since every commit starts the position unset and a range is anchored
    /// in one commit's node.
    pub(in crate::machinery) fn review_to(
        &mut self,
        of: &FocusNode,
        review: Review,
    ) -> Result<(), Review> {
        let still = self.generation.still(of, &SEAL);
        match &mut self.now {
            Now::Live(live) if still => match &mut live.reach {
                Reach::Watched { review: held, .. } => {
                    *held = review;
                    Ok(())
                }
                Reach::Unfound => Err(review),
            },
            Now::Live(_) | Now::Starting | Now::Detached(_) => Err(review),
        }
    }

    /// The commit held detached, by its focus's window, when that window is
    /// served by `run`.
    pub(in crate::machinery) fn detached_on(
        &self,
        run: ProcessRun,
    ) -> Option<AsOf<Self, NodeWindow>> {
        let Now::Detached(line) = &self.now else {
            return None;
        };
        let window = &line.focus.window;
        (window.process.key() == Some(ProcessKey::Run(run))).then(|| self.stamp(window.clone()))
    }

    /// The reattach of the commit `detached`, allowed while it is still the
    /// detached one held and its focus is `identity`, the rewrite's own
    /// rule. Allowed, it bumps the generation and takes the detached line,
    /// which the token carries to [`Focus::reattach`] in the same step; the
    /// watch made between reads no focus.
    pub(super) fn next_reattach(
        &mut self,
        detached: &AsOf<Self, NodeWindow>,
        identity: Option<&Identity>,
    ) -> Option<Reattach> {
        let still = self.generation.still(detached, &SEAL);
        match std::mem::replace(&mut self.now, Now::Starting) {
            Now::Detached(line)
                if still
                    && line
                        .focus
                        .identity
                        .as_ref()
                        .is_some_and(|held| identity.is_some_and(|read| held.is(read))) =>
            {
                self.generation.bump(&SEAL);
                Some(Reattach {
                    at: self.stamp(()),
                    line,
                })
            }
            now @ (Now::Starting | Now::Live(_) | Now::Detached(_)) => {
                self.now = now;
                None
            }
        }
    }

    /// The detached focus becomes live as `reattach` allowed, reached by
    /// `reach`; its ancestors keep no node, its review position starts
    /// unset and it has no late results, as after a detach.
    pub(super) fn reattach(&mut self, reattach: Reattach, reach: Reach) {
        let Reattach { at: _, line } = reattach;
        let line = *line;
        let ancestors = line.ancestors.into_iter();
        self.now = Now::Live(Box::new(Live {
            line: Line {
                focus: line.focus,
                ancestors: ancestors.map(|(entry, ())| (entry, Kept::Unkept)).collect(),
            },
            reach,
            late: BTreeMap::new(),
        }));
    }

    /// The reader `ended` ended: a focus whose line holds a node it kept,
    /// the focus's or an ancestor's, keeps its line, and drops every node,
    /// its watch and its late results. Every reference a live line holds is
    /// of one run of one outpost: a walk never crosses a process, and a
    /// run's end runs in turn before any later run is served.
    pub(in crate::machinery) fn ended(&mut self, ended: PeerGeneration) {
        if self.holds_of(ended) {
            self.detach();
        }
    }

    /// The live focus keeps its line and drops every node, its watch and
    /// its late results. It writes no new focus, so its generation stays.
    pub(in crate::machinery) fn detach(&mut self) {
        self.now = match std::mem::replace(&mut self.now, Now::Starting) {
            Now::Live(live) => {
                let Live { line, .. } = *live;
                let ancestors = line.ancestors.into_iter();
                Now::Detached(Box::new(Line {
                    focus: line.focus,
                    ancestors: ancestors.map(|(entry, _kept)| (entry, ())).collect(),
                }))
            }
            // A focus with no node to drop stays as it is.
            now @ (Now::Starting | Now::Detached(_)) => now,
        };
    }

    /// Whether `identity` is the committed focus's, by NVDA's `==`.
    fn is_focus(&self, identity: Option<&Identity>) -> bool {
        let held = self.line().and_then(|line| line.focus().identity.as_ref());
        matches!((held, identity), (Some(held), Some(kept)) if held.is(kept))
    }
}

/// `isLastFocusObj` (`eventHandler.py` 229 to 232), NVDA's
/// `obj == api.getFocusObject()`: the same commit, or the same control
/// committed since, by its identity. A kept focus with no identity is the
/// focus only while still.
/// Implements `JudgesIs` for each kind that carries the focus's identity.
macro_rules! judges_is {
    ($($kind:ty),*) => {$(
        impl JudgesIs<$kind> for Focus {
            fn is(&self, kept: &AsOf<Self, $kind>, _: &Judging) -> bool {
                self.generation.still(kept, &SEAL)
                    || self.is_focus(kept.open(&SEAL).identity.as_ref())
            }
        }
    )*};
}

judges_is!(Handled, Located);

/// Implements `JudgesStill` for each kind judged by `still`.
macro_rules! judges_still {
    ($($kind:ty),*) => {$(
        impl JudgesStill<$kind> for Focus {
            fn still(&self, kept: &AsOf<Self, $kind>, _: &Judging) -> bool {
                self.generation.still(kept, &SEAL)
            }
        }
    )*};
}

judges_still!((), Handled, Located, Place, WatchPump);

impl AsOf<Focus, Held> {
    /// The place in the held line of the entry a walk that ended at `end`
    /// met, `None` when it met none.
    pub(in crate::machinery) fn met(&self, end: WalkEnd) -> Result<Option<usize>, Unanswered> {
        let places = &self.open(&SEAL).places;
        match end {
            WalkEnd::Met(place) => {
                let place = usize::try_from(place).ok();
                let met = place.and_then(|place| places.get(place).copied());
                Ok(Some(met.ok_or(Unanswered::Malformed)?))
            }
            // A walk the listener ended at an MSAA window is completed before
            // it is judged; one ending below the top otherwise enters only the
            // ancestors read, and meets nothing.
            WalkEnd::Top
            | WalkEnd::ProcessBoundary
            | WalkEnd::Msaa(_)
            | WalkEnd::ParentFailed { .. }
            | WalkEnd::PlainFrom(_) => Ok(None),
        }
    }
}

impl AsOf<Focus, WatchPump> {
    /// The watch to pump.
    pub(in crate::machinery) const fn pump(&self) -> WatchPump {
        *self.open(&SEAL)
    }
}

impl AsOf<Focus, NodeWindow> {
    /// What the reattach job asks: the detached focus's window.
    pub(in crate::machinery) fn asked(&self) -> Thing {
        Thing::from(self.open(&SEAL))
    }
}

impl Next {
    /// The new focus as an event's control, `identity`, found as `node`:
    /// what its watch's events are about.
    pub(super) fn handle(&self, identity: Option<Identity>, node: NodeRef) -> FocusHandle {
        handle(&self.0, identity, node)
    }
}

impl Reattach {
    /// As [`Next::handle`].
    pub(super) fn handle(&self, identity: Option<Identity>, node: NodeRef) -> FocusHandle {
        handle(&self.at, identity, node)
    }
}

/// The focus a write stamped `at` makes, `identity`, found as `node`.
fn handle(at: &AsOf<Focus, ()>, identity: Option<Identity>, node: NodeRef) -> FocusHandle {
    let node = Some(node);
    at.restamp(Handled { identity, node }, &SEAL)
}

impl FocusNode {
    /// Its node, for a test that watches it beside the focus's own watch.
    #[cfg(test)]
    pub(crate) fn test_node(&self) -> &NodeRef {
        &self.open(&SEAL).node
    }

    /// Its node without its stamp, for say-all to read whatever is focused
    /// since.
    #[must_use]
    pub fn keep(self) -> KeptNode {
        KeptNode {
            node: self.open(&SEAL).node.clone(),
        }
    }

    /// A subject naming the focus's node, new for each step.
    pub(super) fn subject(&self) -> Subject<NodeRef> {
        Subject::<NodeRef>::from(&self.open(&SEAL).node)
    }

    /// The focus's node, for a step that takes a narrower subject.
    pub(super) fn node_ref(&self) -> &NodeRef {
        &self.open(&SEAL).node
    }

    /// What a question about it is about.
    pub(super) fn thing(&self) -> Thing {
        Thing::from(&self.open(&SEAL).node)
    }
}

impl FocusHandle {
    /// Its node, when its program reports it focused and its reader runs.
    #[must_use]
    pub fn node(&self) -> Option<FocusNode> {
        let handled = self.open(&SEAL);
        let identity = handled.identity.clone();
        let node = handled.node.clone()?;
        Some(self.restamp(Located { identity, node }, &SEAL))
    }

    /// Its line entry, the focus's place in its commit's line.
    pub(crate) fn at(&self) -> AsOf<Focus, Place> {
        self.restamp(Place(0), &SEAL)
    }
}

impl AncestorNode {
    /// Its place in the line: 1 for the nearest ancestor.
    #[cfg(test)]
    pub(crate) fn place(&self) -> usize {
        self.open(&SEAL).0
    }
}

impl<N> Line<N> {
    /// Its entries, the focus first, to change.
    fn entries_mut(&mut self) -> impl Iterator<Item = &mut LineEntry> {
        let ancestors = self.ancestors.iter_mut().map(|(entry, _)| entry);
        iter::once(&mut self.focus).chain(ancestors)
    }
}

impl<'a> HeldLine<'a> {
    /// Its focus.
    const fn focus(self) -> &'a LineEntry {
        match self {
            Self::Live(line) => &line.focus,
            Self::Detached(line) => &line.focus,
        }
    }

    /// Its entries, the focus first, then each ancestor, nearest first.
    fn entries(self) -> Box<dyn Iterator<Item = &'a LineEntry> + 'a> {
        match self {
            Self::Live(line) => {
                let ancestors = line.ancestors.iter().map(|(entry, _)| entry);
                Box::new(iter::once(&line.focus).chain(ancestors))
            }
            Self::Detached(line) => {
                let ancestors = line.ancestors.iter().map(|(entry, ())| entry);
                Box::new(iter::once(&line.focus).chain(ancestors))
            }
        }
    }

    /// Each entry's program's name, the focus's first, then each
    /// ancestor's, nearest first.
    fn names(self) -> impl Iterator<Item = &'a AppName> {
        self.entries().map(|entry| &entry.app)
    }

    /// Whether `control` is its focus or one of its ancestors.
    fn holds(self, control: &Identity) -> bool {
        let mut entries = self.entries();
        entries.any(|entry| entry.identity.as_ref().is_some_and(|it| it.is(control)))
    }
}

impl LineEntry {
    /// A control read, of the program `app`, with its behaviours chosen, of
    /// which nothing was said yet.
    pub(super) fn new(unnamed: Unnamed, app: AppName) -> Self {
        let Unnamed {
            identity,
            window,
            read,
            placed,
            class,
        } = unnamed;
        let chosen = behaviours::of(&class, &Rules::loaded());
        Self {
            identity,
            window,
            app,
            read,
            placed,
            composed: Composed::new(chosen),
            reported: Reported::default(),
        }
    }

    /// Its identity, for the commit to watch its node by.
    pub(in crate::machinery) fn identity(&self) -> Option<Identity> {
        self.identity.clone()
    }

    /// What the presentability rules read of it: by its identity, the API
    /// that read it, with UI Automation's content flag or MSAA's address and
    /// its window's system menu, a failed read of either taken as absent.
    fn shape(&self) -> Shape {
        let flag = |read: Result<Option<&bool>, _>| read.or_empty() == Some(&true);
        match self.identity.as_ref().map(Identity::msaa_ids) {
            Some(Some(at)) => Shape::Object {
                at,
                system_menu: flag(self.read.system_menu()),
            },
            Some(None) => Shape::Element {
                content: flag(self.read.is_content()),
            },
            None => Shape::Unknown,
        }
    }

    /// What it is presented as.
    fn presented(&self) -> Presented {
        let behaviours = self.composed.behaviours();
        let behaviours = Judged::chosen(behaviours);
        Presented::of(&self.read, &self.placed, behaviours, &Rules::loaded())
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
    pub(crate) placed: String,
    pub(crate) composed: String,
    pub(crate) reported: String,
}

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::fixtures;

    use super::super::fixture_commit;
    use super::{Focus, Reach};

    /// A walk's line is the commit's it was held from: a commit made since
    /// refuses it, so the job walks again (`docs/design/live-focus.md`,
    /// "Kept facts").
    #[test]
    fn a_commit_refuses_a_line_held_before_the_last_commit() {
        let mut focus = Focus::default();
        let stale = fixture_commit(&focus, fixtures::window(1));
        let first = fixture_commit(&focus, fixtures::window(1));
        let next = focus.next(&first).expect("its line is the one held");
        let _lent = focus.commit(next, first, Reach::Unfound);
        assert!(focus.next(&stale).is_none());
        let fresh = fixture_commit(&focus, fixtures::window(1));
        assert!(focus.next(&fresh).is_some());
    }
}
