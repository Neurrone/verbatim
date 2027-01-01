//! The focus ancestry, what it holds of its reader, and what a report tells of
//! it.

use std::collections::BTreeMap;
use std::iter;

use verbatim_control_protocol as protocol;
use verbatim_model::window::RawWindow;
use verbatim_protocol::peer::NodeRef;

use super::{Instance, LastSelection, Review};
use crate::control_behaviours::behaviours::Through;
use crate::features::FocusSlot;
use crate::features::announcement::Reported;
use crate::machinery::control::Reached;
use crate::machinery::focus::rule_rounds::RuledControl;
use crate::machinery::focus::{Subject, WhichControl};
use crate::machinery::jobs::tickets::Ticket;
use crate::machinery::object::Control;

/// The focus and its ancestors, nearest first. An ancestry cannot lack its
/// focus. What was read of them stands apart from their nodes, so that it is
/// kept when their reader ends.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Ancestry {
    pub(super) focus: AncestryEntry,
    /// Its ancestors.
    above: Vec<AncestryEntry>,
    /// Whether its walk ended at [`MOST_ANCESTORS`](super::MOST_ANCESTORS), so
    /// that the desktop is above its outermost entry, whatever that one's window.
    pub(super) limited: bool,
    /// `None` once the reader that kept one of them ended: it is detached.
    pub(super) nodes: Option<Nodes>,
}

/// What a live ancestry holds of its reader, and what goes with that.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Nodes {
    /// The focus's.
    pub(super) reach: Reach,
    /// The ancestors', nearest first. One past its end is not kept.
    above: Vec<Kept>,
    /// The late results begun for this focus, one place each.
    pub(super) late: BTreeMap<FocusSlot, Ticket>,
}

/// An ancestor's node, by which a later walk meets an MSAA ancestor, which
/// has no runtime id, by NVDA's equality (`api.py` 98 to 147).
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery::focus) enum Kept {
    /// The program's outpost keeps it as this node.
    Node(#[serde(with = "crate::machinery::saved::held")] NodeRef),
    /// It was read by the listener, which keeps nothing for Core.
    Unkept,
}

/// Whether the program's node of the focus was found.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery::focus) enum Reach {
    /// It was, and is watched.
    Watched(Watched),
    /// Its program reports another element focused.
    Unfound,
    /// Its program stopped answering before it was found, so the next key asks
    /// for it again; with the ticket of the search that is out, if one is, which
    /// goes with this focus, and beside which none is begun.
    Unanswered(Option<Ticket>),
}

/// The focus's node, with what is kept of it while it is watched.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery::focus) struct Watched {
    #[serde(with = "crate::machinery::saved::held")]
    pub(in crate::machinery::focus) node: NodeRef,
    pub(in crate::machinery::focus) watch: Ticket,
    /// The review position in it.
    pub(in crate::machinery::focus) review: Review,
    /// The selection last read of its text, from its announcement on.
    pub(in crate::machinery::focus) selection: Option<LastSelection>,
}

/// One control of the ancestry, and what was said of it.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct AncestryEntry {
    /// Which object it is. Another commit that keeps it keeps this, as a
    /// reattach does, being no focus of its own.
    instance: Instance,
    /// It as it was read, with what the rules made of it.
    pub(super) control: RuledControl,
    pub(super) reported: Reported,
    /// Whether the walk of a later focus met it, so that an MSAA event of it is
    /// no longer the ancestor's: NVDA's walk made a second object of it, which
    /// took its place in `liveNVDAObjectTable`, though the first stays the
    /// focus ancestor (`api.py` 111 to 135).
    pub(super) met_again: bool,
}

/// What was read of one control of the ancestry, as a report tells it, a failed
/// read apart from none, and what the rules changed of it. Its program's name is as of the commit.
pub(super) fn entry_report(entry: &RuledControl) -> protocol::AncestryEntry {
    // Both classes are of the one read, so a window has both or neither.
    let window_read = |window: &RawWindow| protocol::EntryWindow {
        class: (window.class.name().zip(entry.class.window_class())).map(|(real, seen)| {
            protocol::WindowClass {
                seen: seen.to_owned(),
                real: real.to_owned(),
            }
        }),
        control_id: window.control_id,
    };
    protocol::AncestryEntry {
        role: entry.read.role().map(Option::<&_>::copied),
        name: entry.read.name().map(Option::<&_>::cloned),
        value: entry.read.value().map(Option::<&_>::cloned),
        states: entry.read.states().map(Option::<&_>::copied),
        description: entry.read.description().map(Option::<&_>::cloned),
        level: (entry.placed.level_read())
            .map_or(protocol::LevelRead::NotAsked, protocol::LevelRead::Read),
        position_in_set: entry.read.position_in_set().map(Option::<&_>::copied),
        set_size: entry.read.set_size().map(Option::<&_>::copied),
        changed_by: entry.changed_by(),
        window: entry.window().handle,
        served_by: entry.window().process,
        app: entry.app().clone(),
        window_read: (entry.read.raw_window()).map(|window| window.map(window_read)),
        identity: match entry.class.through() {
            Through::Uia(facts) => protocol::ControlIdentity::Uia {
                automation_id: facts.automation_id().clone(),
                class_name: facts.class_name().clone(),
                framework: facts.framework().clone(),
                control_type: entry.read.control_type().map(Option::<&_>::copied),
            },
            Through::Msaa { .. } => protocol::ControlIdentity::Msaa,
            Through::Ia2 => protocol::ControlIdentity::Ia2 {
                attributes: entry.read.ia2_attributes().map(Option::<&_>::cloned),
            },
            Through::Window => protocol::ControlIdentity::Window,
        },
    }
}

impl Ancestry {
    /// The ancestry of `focus`, reached by `reach`: above it what its walk took,
    /// `walked`, nearest first, then what `held` has from the place `met` on,
    /// where the walk met it. `most` is whether the walk took the most ancestors.
    /// This alone joins the two lists, so that a node stays at its entry's place.
    /// The late results stay with a focus that is the same control.
    pub(super) fn join(
        (focus, reach): (AncestryEntry, Reach),
        walked: Vec<(AncestryEntry, Kept)>,
        most: bool,
        held: Option<Self>,
        met: Option<usize>,
    ) -> Self {
        let (mut above, mut kept): (Vec<_>, Vec<_>) = walked.into_iter().unzip();
        let mut limited = most;
        let mut late = BTreeMap::new();
        if let Some(held) = held {
            // A focus that was itself in the ancestry held is met first, and
            // NVDA's walk goes no further.
            let is_focus = |held: &AncestryEntry| held.control.is_same_as(&focus.control);
            let met_again = !held.entries().any(is_focus);
            let same = is_focus(&held.focus);
            if let Some(met) = met {
                limited = held.limited;
                let mut entries = iter::once(held.focus).chain(held.above).skip(met);
                above.extend(entries.next().map(|mut entry| {
                    entry.met_again |= met_again;
                    entry
                }));
                above.extend(entries);
            }
            if let Some(nodes) = held.nodes {
                // The old focus's node, its watch dropped, stays its entry's
                // if the new ancestry keeps it.
                let node = match nodes.reach {
                    Reach::Watched(watched) => Kept::Node(watched.node),
                    Reach::Unfound | Reach::Unanswered(_) => Kept::Unkept,
                };
                if let Some(met) = met {
                    kept.extend(iter::once(node).chain(nodes.above).skip(met));
                }
                if same {
                    late = after_a_repeat(nodes.late);
                }
            }
        }
        let nodes = Some(Nodes {
            reach,
            above: kept,
            late,
        });
        Self {
            focus,
            above,
            limited,
            nodes,
        }
    }

    /// Whether its focus, if queued as `last`, reads as `control` and its node was found.
    pub(super) fn is_repeated(&self, last: Instance, control: &Control) -> bool {
        self.focus.instance() == last
            && matches!(self.reach(), Some(Reach::Watched(_)))
            && self.focus.control.reads_the_same(control)
    }

    /// Its focus stands for the later focus `instance` too, which was the same
    /// and is not committed: the late results go as at a commit of the same
    /// control.
    pub(super) fn repeated_as(&mut self, instance: Instance) {
        self.focus.instance = instance;
        if let Some(nodes) = &mut self.nodes {
            nodes.late = after_a_repeat(std::mem::take(&mut nodes.late));
        }
    }

    /// Its entries, the focus first, then each ancestor, nearest first.
    pub(super) fn entries(&self) -> impl DoubleEndedIterator<Item = &AncestryEntry> {
        iter::once(&self.focus).chain(&self.above)
    }

    /// The same, to change.
    pub(super) fn entries_mut(&mut self) -> impl Iterator<Item = &mut AncestryEntry> {
        iter::once(&mut self.focus).chain(&mut self.above)
    }

    /// Whether its focus's node was found, `None` while it is detached.
    pub(super) fn reach(&self) -> Option<&Reach> {
        self.nodes.as_ref().map(|nodes| &nodes.reach)
    }

    /// The node of the entry at `place`, while one is kept.
    pub(super) fn node(&self, place: usize) -> Option<&NodeRef> {
        self.nodes.as_ref()?.each().nth(place)?
    }
}

/// The late results of `late` that another focus on the same control leaves.
fn after_a_repeat(mut late: BTreeMap<FocusSlot, Ticket>) -> BTreeMap<FocusSlot, Ticket> {
    late.retain(|slot, _| slot.outlives_a_repeat());
    late
}

impl Nodes {
    /// Those of a focus attached again, reached by `reach`: its ancestors keep
    /// none.
    pub(super) const fn reattached(reach: Reach) -> Self {
        Self {
            reach,
            above: Vec::new(),
            late: BTreeMap::new(),
        }
    }

    /// Each node kept, by the places of the ancestry's entries.
    pub(super) fn each(&self) -> impl Iterator<Item = Option<&NodeRef>> {
        let focus = match &self.reach {
            Reach::Watched(watched) => Some(&watched.node),
            Reach::Unfound | Reach::Unanswered(_) => None,
        };
        let above = self.above.iter().map(|kept| match kept {
            Kept::Node(node) => Some(node),
            Kept::Unkept => None,
        });
        iter::once(focus).chain(above)
    }
}

impl Reach {
    /// The focus's node, as a handle to it has it.
    pub(super) fn found(&self) -> Reached {
        match self {
            Self::Watched(watched) => Some(watched.node.clone()).into(),
            Self::Unfound => Reached::NoNode,
            Self::Unanswered(_) => Reached::Unanswered,
        }
    }
}

impl AncestryEntry {
    /// The object `instance`, read as `control`, of which nothing was said yet.
    pub(super) fn new(instance: Instance, control: RuledControl) -> Self {
        Self {
            instance,
            control,
            reported: Reported::default(),
            met_again: false,
        }
    }

    /// Which object it is.
    pub(super) const fn instance(&self) -> Instance {
        self.instance
    }

    /// Which control it is.
    pub(crate) fn which(&self) -> WhichControl {
        WhichControl::object(self.instance, self.control.identity.clone())
    }

    /// It as what an utterance is about.
    pub(in crate::machinery) fn subject(&self) -> Subject {
        Subject::new(self.which(), self.control.lasting.menu_item.clone())
    }

    /// It as it was read.
    pub(crate) const fn control(&self) -> &RuledControl {
        &self.control
    }

    /// What was last said of it.
    pub(crate) const fn reported(&self) -> &Reported {
        &self.reported
    }
}

/// An ancestry entry's fields, as
/// [`Focus::ancestry_fields`](super::Focus::ancestry_fields) gives them.
#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct EntryFields {
    pub(crate) identity: Option<String>,
    pub(crate) window: u64,
    pub(crate) app: String,
    pub(crate) read: String,
    pub(crate) text: Option<String>,
    pub(crate) placed: String,
    pub(crate) composed: String,
    pub(crate) reported: String,
}
