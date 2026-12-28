//! Which control something is about: the object it was made or kept as, and the
//! identity that shows another object to be of the same control. NVDA makes an
//! object for each `gainFocus` and each ancestor its walk reads, keeps an
//! ancestor's while later walks meet it (`api.py` 126 to 140), and compares two
//! first with `is` (`NVDAObjects/__init__.py` 397 to 403).

use std::num::NonZeroU64;

use verbatim_protocol::peer::Identity;

/// One focus queued or executed, or one ancestor entered, by its number: what
/// stands for the object NVDA makes for it. It names a focus through its read,
/// its commit and a reattach, whatever identity each read of it gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct Instance(NonZeroU64);

/// Which control something is about, kept or compared without its record.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct WhichControl {
    /// The object it is, `None` for one that no focus or ancestry had.
    instance: Option<Instance>,
    /// `None` when its read gave none.
    identity: Option<Identity>,
}

impl WhichControl {
    /// The object `instance`, of the identity its read gave: a focus queued, or
    /// an entry of the ancestry.
    pub(in crate::machinery) const fn object(
        instance: Instance,
        identity: Option<Identity>,
    ) -> Self {
        Self {
            instance: Some(instance),
            identity,
        }
    }

    /// The control `identity` tells, of which no object is known: the same as
    /// no other when that is `None`.
    pub(in crate::machinery) const fn told(identity: Option<Identity>) -> Self {
        Self {
            instance: None,
            identity,
        }
    }

    /// Whether it is the very object `instance`, NVDA's `is`.
    pub(in crate::machinery) fn is_object(&self, instance: Instance) -> bool {
        self.instance == Some(instance)
    }

    /// Whether both are the same control, NVDA's `==`: one object, or two of
    /// one identity (`NVDAObjects/__init__.py` 397 to 403).
    pub(in crate::machinery) fn is(&self, other: &Self) -> bool {
        (self.instance.is_some() && self.instance == other.instance)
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

    /// A focus about to be queued or executed, or an ancestor entered.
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
