//! Which control something is about: the object it was made or kept as, and the
//! identity that shows another object to be of the same control. NVDA makes an
//! object for each `gainFocus` and each ancestor its walk reads, keeps an
//! ancestor's while later walks meet it (`api.py` 126 to 140), and compares two
//! first with `is` (`NVDAObjects/__init__.py` 397 to 403). Here a focus has a number as
//! it is queued, [`Instance`], and a control another as it is entered in the table,
//! [`ControlNumber`]: a focus that only repeats the committed one is queued as another,
//! and enters none.

use std::num::NonZeroU64;

use verbatim_protocol::peer::Identity;

use crate::machinery::tracked_controls::ControlNumber;

/// One focus queued or executed, by its number: what stands for the object NVDA makes
/// for it. It names a focus through its read, its commit and a reattach, whatever
/// identity each read of it gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Instance(NonZeroU64);

/// Which object something is about, kept or compared without its record: that of
/// the number `N`, and its identity. Two of different numbers are not compared.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Which<N> {
    /// `None` for one that is known by its identity alone.
    number: Option<N>,
    /// `None` when its read gave none.
    identity: Option<Identity>,
}

/// Which control something is about: one of the table's.
pub(crate) type WhichControl = Which<ControlNumber>;

/// Which focus queued or executed something is about.
pub(crate) type WhichFocus = Which<Instance>;

impl<N: Copy + PartialEq> Which<N> {
    /// The object `number`, of the identity its read gave.
    pub(in crate::machinery) const fn object(number: N, identity: Option<Identity>) -> Self {
        Self {
            number: Some(number),
            identity,
        }
    }

    /// The control `identity` tells, of which no object is known: the same as
    /// no other when that is `None`.
    pub(in crate::machinery) const fn told(identity: Option<Identity>) -> Self {
        Self {
            number: None,
            identity,
        }
    }

    /// Whether it is the very object `number`, NVDA's `is`.
    pub(in crate::machinery) fn is_object(&self, number: N) -> bool {
        self.number == Some(number)
    }

    /// Whether both are the same control, NVDA's `==`: one object, or two of
    /// one identity (`NVDAObjects/__init__.py` 397 to 403).
    pub(in crate::machinery) fn is(&self, other: &Self) -> bool {
        (self.number.is_some() && self.number == other.number)
            || Identity::same(self.identity.as_ref(), other.identity.as_ref())
    }
}

/// The count of them, by which each is another.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Instances(NonZeroU64);

impl Instances {
    pub(super) const fn new() -> Self {
        Self(NonZeroU64::MIN)
    }

    /// A focus about to be queued or executed.
    #[expect(
        clippy::expect_used,
        reason = "a saturated count would make two objects one"
    )]
    pub(super) fn next(&mut self) -> Instance {
        let instance = Instance(self.0);
        self.0 = (self.0.checked_add(1)).expect("a 64-bit count of objects outlasts a run");
        instance
    }
}
