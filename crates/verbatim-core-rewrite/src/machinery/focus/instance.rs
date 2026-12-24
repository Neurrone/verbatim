//! Which queued or executed focus an object is: NVDA makes an object for each
//! `gainFocus`, and its caret handlers act only when theirs `is` the focus
//! object (`NVDAObjects/__init__.py` 1424 to 1429), which two objects of one
//! control are not.

use std::num::NonZeroU64;

/// One focus queued or executed, by its number: what stands for the object
/// NVDA makes for a `gainFocus`. It names the focus through its read and its
/// commit, whatever identity each read of it gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct Instance(NonZeroU64);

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
        reason = "a saturated count would make two focuses one"
    )]
    pub(super) fn next(&mut self) -> Instance {
        let instance = Instance(self.0);
        self.0 = (self.0.checked_add(1)).expect("a 64-bit count of focuses outlasts a run");
        instance
    }
}
