//! The table of the controls that Core keeps: what was read of each, what was last
//! said of it, and the node by which its program's outpost is asked about it.
//!
//! An entry lives while a record holds it by a [`HeldControl`], which counts itself, and
//! goes as its last holder does: [`Holders::change`] is the one way to change a record
//! that holds any, and sweeps the table as it returns. So a request sent later in the
//! same step tells the reader that the entry's node is gone. A node goes with its
//! entry, or as its reader's run ends; what was read and said then stays.
//!
//! What only names a control, as a job, an event or an utterance does, has its
//! [`ControlNumber`], which keeps nothing and may find nothing.

mod holders;

use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::sync::{Arc, Weak};

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use verbatim_model::objects::EventIds;
use verbatim_protocol::peer::{Identity, NodeRef, NodeWindow, PeerGeneration};

pub(crate) use holders::Holders;
pub(in crate::machinery) use holders::Tracked;

use crate::core::NotSend;
use crate::features::announcement::Reported;
use crate::machinery::control::ControlRef;
use crate::machinery::focus::rule_rounds::RuledControl;
use crate::machinery::saved::{self, Held};

/// Names a control of the table, and keeps nothing. No two controls of a run of Core
/// have the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct ControlNumber(NonZeroU64);

/// Keeps an entry of the table while it lives. The table alone makes one. It belongs in
/// Core's records alone, and is not `Send`, so that [`Holders::change`] gives none back;
/// the compiler does not stop a change that puts one in a variable of its caller.
#[derive(Debug)]
pub(crate) struct HeldControl {
    number: ControlNumber,
    /// Counts the holders: nothing reads what it points to.
    alive: Arc<()>,
    _not_send: NotSend,
}

/// Keeps an entry whose control was read whole, as the focus and its ancestors are.
#[derive(Debug)]
pub(crate) struct HeldRead(HeldControl);

/// One control, as it is kept.
#[derive(Debug, Serialize, Deserialize)]
pub(in crate::machinery) enum TrackedControl {
    /// Its identity and window alone: a foreground object read live.
    Named(ControlRef<()>),
    /// It was read whole.
    Read(Box<ReadControl>),
}

/// A control read whole.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct ReadControl {
    /// It as it was read, with what the rules made of it.
    control: RuledControl,
    /// What was last said of it.
    reported: Reported,
    /// Its program's outpost keeps it as this, `None` where none was found, the
    /// listener read it, which keeps nothing for Core, or its reader ended.
    #[serde(with = "crate::machinery::saved::held")]
    node: Option<NodeRef>,
}

/// An entry of the table.
#[derive(Debug)]
struct Entry {
    control: TrackedControl,
    /// Its holders' count.
    alive: Weak<()>,
}

/// The table.
#[derive(Debug)]
pub(crate) struct TrackedControls {
    entries: BTreeMap<ControlNumber, Entry>,
    /// The newest control made with each MSAA event's ids, NVDA's
    /// `liveNVDAObjectTable` (`IAccessibleHandler/__init__.py` 73,
    /// `NVDAObjects/IAccessible/__init__.py` 861): none once that one goes, though an
    /// older one of the ids stays, or once a commit gave the ids up.
    made_with: BTreeMap<EventIds, ControlNumber>,
    /// The next entry's.
    next: ControlNumber,
}

impl Default for TrackedControls {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            made_with: BTreeMap::new(),
            next: ControlNumber(NonZeroU64::MIN),
        }
    }
}

impl ReadControl {
    /// It as it was read.
    pub(crate) const fn control(&self) -> &RuledControl {
        &self.control
    }

    /// The same, to change.
    pub(in crate::machinery) const fn control_mut(&mut self) -> &mut RuledControl {
        &mut self.control
    }

    /// What was last said of it.
    pub(crate) const fn reported(&self) -> &Reported {
        &self.reported
    }

    /// The same, to change.
    pub(in crate::machinery) const fn reported_mut(&mut self) -> &mut Reported {
        &mut self.reported
    }

    /// Its node, while one is kept.
    pub(in crate::machinery) const fn node(&self) -> Option<&NodeRef> {
        self.node.as_ref()
    }
}

impl TrackedControl {
    /// Its identity, `None` when nothing tells it from another.
    pub(in crate::machinery) fn identity(&self) -> Option<&Identity> {
        match self {
            Self::Named(control) => control.identity(),
            Self::Read(read) => read.control.identity.as_ref(),
        }
    }

    /// Its window.
    pub(in crate::machinery) fn window(&self) -> &NodeWindow {
        match self {
            Self::Named(control) => control.window(),
            Self::Read(read) => read.control.window(),
        }
    }

    fn as_read(&self) -> Option<&ReadControl> {
        match self {
            Self::Read(read) => Some(read),
            Self::Named(_) => None,
        }
    }

    fn as_read_mut(&mut self) -> Option<&mut ReadControl> {
        match self {
            Self::Read(read) => Some(read),
            Self::Named(_) => None,
        }
    }
}

impl HeldControl {
    /// Its control's number.
    pub(in crate::machinery) const fn number(&self) -> ControlNumber {
        self.number
    }

    /// One holder more of the same entry.
    fn shared(&self) -> Self {
        Self {
            number: self.number,
            alive: Arc::clone(&self.alive),
            _not_send: NotSend::default(),
        }
    }
}

impl HeldRead {
    /// Its control's number.
    pub(in crate::machinery) const fn number(&self) -> ControlNumber {
        self.0.number()
    }

    /// One holder more of the same entry.
    pub(in crate::machinery) fn shared(&self) -> Self {
        Self(self.0.shared())
    }

    /// It for a holder which needs no more than a control's identity and window.
    pub(in crate::machinery) fn into_any(self) -> HeldControl {
        self.0
    }
}

impl TrackedControls {
    /// A new entry of a control read whole, with its node if one is kept: nothing was
    /// said of it yet.
    pub(in crate::machinery) fn enter(
        &mut self,
        control: RuledControl,
        node: Option<NodeRef>,
    ) -> HeldRead {
        HeldRead(self.add(TrackedControl::Read(Box::new(ReadControl {
            control,
            reported: Reported::default(),
            node,
        }))))
    }

    /// A new entry of a control of which nothing more was read.
    pub(in crate::machinery) fn enter_named(&mut self, control: ControlRef<()>) -> HeldControl {
        self.add(TrackedControl::Named(control))
    }

    /// A new entry, which takes its event ids from any made with them before.
    #[expect(
        clippy::expect_used,
        reason = "a saturated count would make two controls one"
    )]
    fn add(&mut self, control: TrackedControl) -> HeldControl {
        let number = self.next;
        let after = number.0.checked_add(1);
        self.next = ControlNumber(after.expect("a 64-bit count of controls outlasts a run"));
        if let Some(ids) = control.identity().and_then(Identity::event_ids) {
            self.made_with.insert(ids, number);
        }
        let alive = Arc::new(());
        let entry = Entry {
            control,
            alive: Arc::downgrade(&alive),
        };
        self.entries.insert(number, entry);
        HeldControl {
            number,
            alive,
            _not_send: NotSend::default(),
        }
    }

    /// The control that `held` keeps.
    pub(in crate::machinery) fn control(&self, held: &HeldControl) -> &TrackedControl {
        self.kept(held, Some)
    }

    /// The same, of one read whole.
    pub(in crate::machinery) fn read(&self, held: &HeldRead) -> &ReadControl {
        self.kept(&held.0, TrackedControl::as_read)
    }

    /// What `held` keeps, as `form` has it.
    #[expect(
        clippy::expect_used,
        reason = "only the sweep removes an entry, and never one held, and only `enter` and a \
                  restore, which checks it, make a `HeldRead`"
    )]
    fn kept<'a, T: ?Sized>(
        &'a self,
        held: &HeldControl,
        form: impl Fn(&'a TrackedControl) -> Option<&'a T>,
    ) -> &'a T {
        let entry = self.entries.get(&held.number);
        (entry.and_then(|entry| form(&entry.control))).expect("a control held has its entry")
    }

    /// The control `number`, if it is kept still and was read whole.
    fn read_as(&self, number: ControlNumber) -> Option<&ReadControl> {
        self.entries.get(&number)?.control.as_read()
    }

    /// The control `number` to change, if it is kept still and was read whole.
    pub(in crate::machinery) fn read_mut(
        &mut self,
        number: ControlNumber,
    ) -> Option<&mut ReadControl> {
        self.entries.get_mut(&number)?.control.as_read_mut()
    }

    /// The program's outpost keeps the control of `held` as `node` now, or not at all.
    pub(in crate::machinery) fn kept_as(&mut self, held: &HeldRead, node: Option<NodeRef>) {
        if let Some(read) = self.read_mut(held.number()) {
            read.node = node;
        }
    }

    /// The newest control made with the event ids `ids`, unless they were given up.
    pub(in crate::machinery) fn made_with(&self, ids: EventIds) -> Option<ControlNumber> {
        self.made_with.get(&ids).copied()
    }

    /// Nobody has the event ids of the control of `held` from now on, whichever control
    /// was made with them last.
    pub(in crate::machinery) fn give_up_ids(&mut self, held: &HeldRead) {
        let identity = self.read(held).control.identity.as_ref();
        if let Some(ids) = identity.and_then(Identity::event_ids) {
            self.made_with.remove(&ids);
        }
    }

    /// The reader's run `ended` ended, and with it each node that it gave.
    fn reader_ended(&mut self, ended: PeerGeneration) {
        for entry in self.entries.values_mut() {
            if let Some(read) = entry.control.as_read_mut() {
                read.node.take_if(|node| node.object().of() == ended);
            }
        }
    }

    /// Removes each entry that nothing holds, with its node and its event ids.
    fn sweep(&mut self) {
        self.entries
            .retain(|_, entry| entry.alive.strong_count() > 0);
        let entries = &self.entries;
        self.made_with
            .retain(|_, number| entries.contains_key(number));
    }

    /// How many entries it has.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// What a restore has of the controls it met so far, the entries and their holders in
/// any order, so that each holder of one counts on the entry's own count.
#[derive(Debug, Default)]
pub(in crate::machinery) struct Restored(BTreeMap<ControlNumber, Met>);

/// One of them.
#[derive(Debug, Default)]
struct Met {
    alive: Arc<()>,
    held: HeldAs,
    entry: Option<EntryForm>,
}

/// What its holders need of it: the most that one does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum HeldAs {
    #[default]
    Nothing,
    Any,
    Read,
}

/// How its entry keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EntryForm {
    Named,
    Read,
}

impl Restored {
    /// Whether each holder met has its entry, as it needs it.
    ///
    /// # Errors
    ///
    /// What is wrong of the first that has not.
    pub(in crate::machinery) fn checked(&self) -> Result<(), String> {
        for (ControlNumber(number), met) in &self.0 {
            match (met.held, met.entry) {
                (HeldAs::Nothing, _)
                | (HeldAs::Any, Some(_))
                | (HeldAs::Read, Some(EntryForm::Read)) => {}
                (HeldAs::Any | HeldAs::Read, None) => {
                    return Err(format!("the control {number} held has no entry"));
                }
                (HeldAs::Read, Some(EntryForm::Named)) => {
                    return Err(format!("the control {number} held was not read whole"));
                }
            }
        }
        Ok(())
    }

    /// One holder of `number`, which needs it `held`.
    fn holder(&mut self, number: ControlNumber, held: HeldAs) -> HeldControl {
        let met = self.0.entry(number).or_default();
        met.held = met.held.max(held);
        HeldControl {
            number,
            alive: Arc::clone(&met.alive),
            _not_send: NotSend::default(),
        }
    }

    /// The entry of `number`.
    fn entry(&mut self, number: ControlNumber, control: TrackedControl) -> Entry {
        let met = self.0.entry(number).or_default();
        met.entry = Some(match &control {
            TrackedControl::Named(_) => EntryForm::Named,
            TrackedControl::Read(_) => EntryForm::Read,
        });
        Entry {
            control,
            alive: Arc::downgrade(&met.alive),
        }
    }
}

/// Saved as its number. A restore fails whole where the control has no entry.
impl Held for HeldControl {
    fn save<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        saved::saving()?;
        self.number.serialize(serializer)
    }

    fn restore<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let number = ControlNumber::deserialize(deserializer)?;
        saved::controls(|restored| restored.holder(number, HeldAs::Any))
    }
}

impl Held for HeldRead {
    fn save<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.save(serializer)
    }

    fn restore<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let number = ControlNumber::deserialize(deserializer)?;
        saved::controls(|restored| restored.holder(number, HeldAs::Read)).map(Self)
    }
}

/// The table's saved form, its maps as their pairs.
#[derive(Serialize)]
struct SavedTable<'a> {
    entries: Vec<(ControlNumber, &'a TrackedControl)>,
    made_with: Vec<(EventIds, ControlNumber)>,
    next: ControlNumber,
}

/// The same, read back.
#[derive(Deserialize)]
struct ReadTable {
    entries: Vec<(ControlNumber, TrackedControl)>,
    made_with: Vec<(EventIds, ControlNumber)>,
    next: ControlNumber,
}

impl Held for TrackedControls {
    fn save<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        saved::saving()?;
        let entries = self.entries.iter();
        SavedTable {
            entries: entries.map(|(at, entry)| (*at, &entry.control)).collect(),
            made_with: self.made_with.iter().map(|(ids, at)| (*ids, *at)).collect(),
            next: self.next,
        }
        .serialize(serializer)
    }

    fn restore<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let read = ReadTable::deserialize(deserializer)?;
        if read.entries.iter().any(|(number, _)| *number >= read.next) {
            return Err(D::Error::custom("a control's number would be given again"));
        }
        let entries = read.entries.into_iter();
        Ok(Self {
            entries: saved::controls(|restored| {
                let entered = |(number, control)| (number, restored.entry(number, control));
                entries.map(entered).collect()
            })?,
            made_with: read.made_with.into_iter().collect(),
            next: read.next,
        })
    }
}

#[cfg(test)]
mod tests;
