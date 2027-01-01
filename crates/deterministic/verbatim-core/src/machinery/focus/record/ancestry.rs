//! The focus ancestry, what it holds of its reader, and what a report tells of
//! it.

use std::collections::BTreeMap;
use std::iter;

use verbatim_control_protocol as protocol;
use verbatim_model::window::RawWindow;
use verbatim_protocol::peer::NodeRef;

use super::{Instance, LastSelection};
use crate::control_behaviours::behaviours::Through;
use crate::features::FocusSlot;
use crate::machinery::focus::rule_rounds::RuledControl;
use crate::machinery::jobs::tickets::Ticket;
use crate::machinery::tracked_controls::{ControlNumber, HeldRead, TrackedControls};

/// The focus and its ancestors, nearest first, each held in the table. An ancestry
/// cannot lack its focus.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Ancestry {
    #[serde(with = "crate::machinery::saved::held")]
    pub(super) focus: HeldRead,
    /// The focus queued or executed that it is of: the last that repeated it, or else
    /// the one committed. A reattach, being no focus of its own, keeps it.
    instance: Instance,
    /// Its ancestors.
    above: Vec<Above>,
    /// Whether its walk ended at [`MOST_ANCESTORS`](super::MOST_ANCESTORS), so
    /// that the desktop is above its outermost entry, whatever that one's window.
    pub(super) limited: bool,
    /// `None` once the reader that kept one of its nodes ended: it is detached, and the
    /// table keeps none of them.
    live: Option<Live>,
}

/// An ancestor, and how the one below it in the ancestry was reached from.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Above {
    #[serde(with = "crate::machinery::saved::held")]
    control: HeldRead,
    reached: ReachedBy,
}

/// Whether the walk that entered the control below an ancestor went on to that ancestor,
/// so that it may be the very object that NVDA's walk stored as the parent of the one
/// below (`api.py` 145 and 146, `NVDAObjects/__init__.py` 684 to 691). A group box is
/// reached so too, and is not the parent: what the program answers tells them apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) enum ReachedBy {
    /// It did.
    SameWalk,
    /// The walk met it where an older one had entered it, and the parent that NVDA
    /// stored is a second object, just made (`api.py` 120 to 139); or a later focus has
    /// repeated the one below, and NVDA's later object has read no parent.
    OlderWalk,
}

/// What goes with the nodes of a live ancestry.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Live {
    /// Whether the focus's was found.
    reach: Reach,
    /// The late results begun for this focus, one place each.
    late: BTreeMap<FocusSlot, Ticket>,
}

/// Whether the program's node of the focus was found, with what goes with it if it was.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery::focus) enum Reach<W = Watched> {
    /// It was, and is watched.
    Watched(W),
    /// Its program reports another element focused.
    Unfound,
    /// Its program stopped answering before it was found, so the next key asks
    /// for it again; with the ticket of the search that is out, if one is, which
    /// goes with this focus, and beside which none is begun.
    Unanswered(Option<Ticket>),
}

/// The same with the node itself, until the record takes the one and the table the other.
pub(in crate::machinery::focus) type FoundNow = Reach<(NodeRef, Watched)>;

/// What is kept of the focus while its node is watched.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery::focus) struct Watched {
    pub(in crate::machinery::focus) watch: Ticket,
    /// The selection last read of its text, from its announcement on.
    pub(in crate::machinery::focus) selection: Option<LastSelection>,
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

impl FoundNow {
    /// The node, and the rest.
    pub(super) fn apart(self) -> (Option<NodeRef>, Reach) {
        match self {
            Self::Watched((node, watched)) => (Some(node), Reach::Watched(watched)),
            Self::Unfound => (None, Reach::Unfound),
            Self::Unanswered(search) => (None, Reach::Unanswered(search)),
        }
    }
}

impl Ancestry {
    /// The ancestry of `focus`, committed as `instance` and reached by `reach`: above it
    /// what its walk took, `walked`, nearest first, then what `held` has from the place
    /// `met` on, where the walk met it. `most` is whether the walk took the most
    /// ancestors. `same` is whether `held` is of the same control, whose late results
    /// then stay.
    pub(super) fn join(
        (focus, instance, reach): (HeldRead, Instance, Reach),
        walked: Vec<HeldRead>,
        most: bool,
        (held, same): (Option<Self>, bool),
        met: Option<usize>,
    ) -> Self {
        let entered = |control, reached| Above { control, reached };
        let walked = walked.into_iter();
        let mut above: Vec<_> = walked.map(|it| entered(it, ReachedBy::SameWalk)).collect();
        let mut limited = most;
        let mut late = BTreeMap::new();
        if let Some(held) = held {
            if let Some(met) = met {
                limited = held.limited;
                let focus = entered(held.focus, ReachedBy::OlderWalk);
                let mut kept = iter::once(focus).chain(held.above).skip(met);
                let met = kept
                    .next()
                    .map(|it| entered(it.control, ReachedBy::OlderWalk));
                above.extend(met.into_iter().chain(kept));
            }
            if same && let Some(live) = held.live {
                late = after_a_repeat(live.late);
            }
        }
        Self {
            focus,
            instance,
            above,
            limited,
            live: Some(Live { reach, late }),
        }
    }

    /// The focus queued or executed that it is of.
    pub(super) const fn instance(&self) -> Instance {
        self.instance
    }

    /// Its focus stands for the later focus `instance` too, which was the same
    /// and is not committed: the late results go as at a commit of the same
    /// control. Its parent is no longer the ancestor above it.
    pub(super) fn repeated_as(&mut self, instance: Instance) {
        self.instance = instance;
        if let Some(above) = self.above.first_mut() {
            above.reached = ReachedBy::OlderWalk;
        }
        if let Some(live) = &mut self.live {
            live.late = after_a_repeat(std::mem::take(&mut live.late));
        }
    }

    /// What holds its controls, the focus first, then each ancestor, nearest first.
    pub(super) fn held(&self) -> impl DoubleEndedIterator<Item = &HeldRead> {
        iter::once(&self.focus).chain(self.above.iter().map(|above| &above.control))
    }

    /// The ancestor that the walk which entered the control `below` went on to, if that is
    /// the next one up.
    pub(super) fn walked_above(&self, below: ControlNumber) -> Option<&HeldRead> {
        let place = self.held().position(|held| held.number() == below)?;
        let above = self.above.get(place)?;
        match above.reached {
            ReachedBy::SameWalk => Some(&above.control),
            ReachedBy::OlderWalk => None,
        }
    }

    /// How each ancestor was reached, nearest first, for a test.
    #[cfg(test)]
    pub(super) fn reached_by(&self) -> Vec<ReachedBy> {
        self.above.iter().map(|above| above.reached).collect()
    }

    /// The outermost of them.
    pub(super) fn outermost(&self) -> &HeldRead {
        self.above
            .last()
            .map_or(&self.focus, |above| &above.control)
    }

    /// Whether it is live: its reader runs.
    pub(super) const fn is_live(&self) -> bool {
        self.live.is_some()
    }

    /// Whether its focus's node was found, `None` while it is detached.
    pub(super) fn reach(&self) -> Option<&Reach> {
        self.live.as_ref().map(|live| &live.reach)
    }

    /// The same, to change what goes with it.
    pub(super) fn reach_mut(&mut self) -> Option<&mut Reach> {
        self.live.as_mut().map(|live| &mut live.reach)
    }

    /// The late results kept for its focus, `None` while it is detached.
    pub(super) fn late_mut(&mut self) -> Option<&mut BTreeMap<FocusSlot, Ticket>> {
        self.live.as_mut().map(|live| &mut live.late)
    }

    /// The late results kept, by slot, for a test.
    #[cfg(any(test, feature = "sim"))]
    pub(super) fn late(&self) -> impl Iterator<Item = FocusSlot> {
        self.live.iter().flat_map(|live| live.late.keys().copied())
    }

    /// Its focus is reached as `found` from now on: the table takes the node, and it the
    /// rest. One detached is live again, with no late results.
    pub(super) fn reached(&mut self, controls: &mut TrackedControls, found: FoundNow) {
        let (node, reach) = found.apart();
        controls.kept_as(&self.focus, node);
        if let Some(live) = &mut self.live {
            live.reach = reach;
        } else {
            let late = BTreeMap::new();
            self.live = Some(Live { reach, late });
        }
    }

    /// It is detached: its controls keep no node, and its watch and its late results go.
    pub(super) fn detach(&mut self, controls: &mut TrackedControls) {
        for held in self.held() {
            controls.kept_as(held, None);
        }
        self.live = None;
    }
}

/// The late results of `late` that another focus on the same control leaves.
fn after_a_repeat(mut late: BTreeMap<FocusSlot, Ticket>) -> BTreeMap<FocusSlot, Ticket> {
    late.retain(|slot, _| slot.outlives_a_repeat());
    late
}

/// An ancestry entry's fields, as
/// [`FocusView::ancestry_fields`](super::FocusView::ancestry_fields) gives them.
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
