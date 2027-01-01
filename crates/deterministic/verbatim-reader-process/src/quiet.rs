//! A reader's root's saved form: written only while the root is quiet, with the crew's
//! [`Quiet`] token.
//!
//! - The listener's and an outpost's roots have no `Serialize` of their own
//!   (`remote = "Self"`), and their [`scope`] entry refuses outside a root's save, which
//!   only [`Saves::saved`] opens, after the root's own [`Quiets::quiet`] gave its token.
//!   The save of anything else ([`saved::saving`]) is not one.
//! - What a quiet turn leaves empty, a post's jobs and the crew's effects, is saved as
//!   nothing and refused if it holds anything ([`untaken`]).

use std::marker::PhantomData;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use verbatim_reading::saved::{self, Saved, Unsaved};

/// The mark of a root's save, which only [`Saves::saved`] makes.
struct OfRoot;

/// Proof that a reader's root is quiet: no post holds a job and no effect
/// waits. Only [`Crew::quiet`](crate::crew::Crew::quiet) makes one, so a
/// root is saved with no job under way.
#[derive(Debug)]
pub struct Quiet<'a>(PhantomData<&'a ()>);

impl Quiet<'_> {
    /// The token, made by the crew alone.
    pub(crate) const fn minted() -> Self {
        Self(PhantomData)
    }
}

/// A reader's root, which its live shell saves between two turns once a
/// checkpoint is due: the listener's and an outpost's.
pub trait Saves {
    /// Its part, when it is quiet.
    ///
    /// # Errors
    ///
    /// [`NotQuiet`] while a job is under way or effects wait.
    fn saved(&self) -> Result<Result<Saved, Unsaved>, NotQuiet>;
}

/// A reader's root, saved only through [`Saves::saved`], which asks its own
/// [`Quiets::quiet`] for the token and then opens the save's scope, the
/// only scope its [`Quiets::write`] writes in: no save takes a token, so
/// none of another crew's saves it.
pub trait Quiets {
    /// The token it is saved with, given only when it is quiet.
    ///
    /// # Errors
    ///
    /// [`NotQuiet`] while a job is under way or effects wait.
    fn quiet(&self) -> Result<Quiet<'_>, NotQuiet>;

    /// Writes its saved form, which refuses outside a save's scope
    /// ([`scope`]).
    ///
    /// # Errors
    ///
    /// What the serializer gives, or a record with no saved form.
    fn write<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error>;
}

impl<R: Quiets> Saves for R {
    fn saved(&self) -> Result<Result<Saved, Unsaved>, NotQuiet> {
        let _quiet = self.quiet()?;
        Ok(saved::saving_marked(OfRoot, |serializer| {
            self.write(serializer)
        }))
    }
}

/// The state a reader's root part holds: its root's saved form, as
/// written, and its shell's facts.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RootPart<'a> {
    /// The root's saved form.
    #[serde(borrow)]
    pub root: &'a serde_json::value::RawValue,
    /// The shell's facts.
    pub shell: ShellFacts,
}

/// What a reader's shell holds beside its root at a checkpoint: the places
/// of its pipe's next messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShellFacts {
    /// The place of Core's next message, which it reads.
    pub received: std::num::NonZeroU32,
    /// The place of its own next message, which it writes.
    pub sent: std::num::NonZeroU32,
}

impl RootPart<'_> {
    /// The root's saved form.
    #[must_use]
    pub fn saved(&self) -> Saved {
        Saved::from_text(self.root.get().to_owned())
    }
}

/// Why a root is not quiet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotQuiet {
    /// A post holds a job, running or waiting.
    Job,
    /// Effects the shell has not taken wait.
    Effects,
    /// The listener has no rules yet, or its hooks are being set.
    Starting,
    /// The listener's hook thread has not taken the newest refusals, so nothing says
    /// which it holds.
    Refusals,
}

/// The first entry of a root's saved form, which is written only in a
/// save's scope and read only in a restore's, so the root's own
/// `serialize`, which `remote` makes an inherent function, writes only
/// under [`Saves::saved`], and never inside a restore.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scoped(());

/// [`Scoped`]'s entry: `#[serde(with = "quiet::scope")]`.
pub mod scope {
    use super::{Deserialize, Deserializer, OfRoot, Scoped, Serializer, saved};

    /// Writes nothing, in a root's save alone.
    ///
    /// # Errors
    ///
    /// Outside a root's save.
    pub fn serialize<S: Serializer>(_: &Scoped, serializer: S) -> Result<S::Ok, S::Error> {
        if !saved::in_marked::<OfRoot>() {
            return Err(serde::ser::Error::custom(
                "a reader's root is saved only by `Saves::saved`",
            ));
        }
        serializer.serialize_unit()
    }

    /// Reads nothing, in a restore's scope alone.
    ///
    /// # Errors
    ///
    /// Outside a restore's scope.
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Scoped, D::Error> {
        <()>::deserialize(deserializer)?;
        saved::in_restore::<D::Error>()?;
        Ok(Scoped(()))
    }
}

/// What a quiet turn leaves empty, a collection or an idle stage: saved as
/// nothing, refused if it holds anything, and restored empty:
/// `#[serde(with = "quiet::untaken")]`.
pub mod untaken {
    use std::collections::VecDeque;

    use super::{Deserialize, Deserializer, Serializer};

    /// What may be empty, its default.
    pub trait Empty: Default {
        /// Whether it holds nothing.
        fn empty(&self) -> bool;
    }

    impl<T> Empty for Vec<T> {
        fn empty(&self) -> bool {
            self.is_empty()
        }
    }

    impl<T> Empty for VecDeque<T> {
        fn empty(&self) -> bool {
            self.is_empty()
        }
    }

    /// Writes nothing.
    ///
    /// # Errors
    ///
    /// It holds something, which only a turn that is not quiet leaves.
    pub fn serialize<T: Empty, S: Serializer>(held: &T, serializer: S) -> Result<S::Ok, S::Error> {
        if !held.empty() {
            return Err(serde::ser::Error::custom(
                "what a quiet turn leaves empty holds something",
            ));
        }
        serializer.serialize_unit()
    }

    /// Reads nothing, and gives it empty.
    ///
    /// # Errors
    ///
    /// What the deserializer gives.
    pub fn deserialize<'de, T: Empty, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<T, D::Error> {
        <()>::deserialize(deserializer)?;
        Ok(T::default())
    }
}

#[cfg(test)]
mod tests;
