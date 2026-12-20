//! Kept facts: a fact one record of Core's owns that other code keeps, across a
//! wait or in a record of its own, is handed out only as an [`AsOf`], the value
//! stamped with its owner's [`Generation`]. NVDA
//! keeps the object and compares it with `==` when it decides
//! (`NVDAObjects/__init__.py` 397 to 411; an event is handed the focus's own
//! instance whenever its object equals it, `IAccessibleHandler/__init__.py` 678
//! to 681 and `UIAHandler/__init__.py` 808 to 818). Verbatim keeps a value,
//! which only the owner's record module opens, so a kept value is judged only
//! by asking its owner at the moment of deciding: [`Cx::is`](super::cx::Cx::is)
//! ports `==`, and [`Cx::still`](super::cx::Cx::still), unchanged since, serves
//! a value that exists only within one version, which NVDA never needs since it
//! holds the object.
//!
//! The traits are public only in name: this module is the machinery's, so
//! nothing outside the crate can name them, and the sealing check keeps an
//! owner's `Seal` in its record module and `Judging` in the job's context
//! (`xtask/src/sealing.rs`).

use std::any::type_name;
use std::fmt;
use std::marker::PhantomData;
use std::num::NonZeroU64;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::cx::Judging;
use super::saved::{self, Held};
use crate::core::Core;

/// A record of Core's that owns a fact other code keeps. Its `Seal` is a
/// struct with a private field, made only in the owner's record module.
pub trait FactOwner: Sized {
    /// What only the owner's record module makes: every stamp, opening and
    /// judgement of the owner's kept values takes it.
    type Seal;
    /// The owner's record in Core.
    fn record(core: &Core) -> &Self;
}

/// The owner's count of its writes of the fact: one private field of the
/// owner, and the stamp in every [`AsOf`] it makes. It has no `Clone`, so
/// the owner's count is never copied out but inside a stamp, and no serde
/// of its own: Core's save writes it and its restore makes it, through
/// [`Held`](super::saved::Held), which nothing outside the crate can name.
pub struct Generation<O: FactOwner> {
    number: NonZeroU64,
    owner: PhantomData<fn() -> O>,
}

impl<O: FactOwner> Generation<O> {
    /// The owner's first version of the fact.
    pub(crate) const fn first(_: &O::Seal) -> Self {
        Self {
            number: NonZeroU64::MIN,
            owner: PhantomData,
        }
    }

    /// The next version, at a write of the fact.
    #[expect(
        clippy::expect_used,
        reason = "a saturated count would make a stale value still"
    )]
    pub(crate) fn bump(&mut self, _: &O::Seal) {
        self.number = self
            .number
            .checked_add(1)
            .expect("a 64-bit count of writes is not exhausted within a run");
    }

    /// `value`, as of this version.
    pub(crate) const fn stamp<T>(&self, value: T, _: &O::Seal) -> AsOf<O, T> {
        AsOf {
            value,
            at: Self {
                number: self.number,
                owner: PhantomData,
            },
        }
    }

    /// Whether `kept` is of this version: nothing was written since its
    /// stamp.
    pub(crate) fn still<T>(&self, kept: &AsOf<O, T>, _: &O::Seal) -> bool {
        kept.at.number == self.number
    }

    /// The version's number, for a report to show.
    pub(crate) const fn number(&self, _: &O::Seal) -> NonZeroU64 {
        self.number
    }
}

impl<O: FactOwner> fmt::Debug for Generation<O> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Generation<{}>({})", short::<O>(), self.number)
    }
}

/// A value of the fact `O` owns, as of one of its generations. It has no
/// equality, order or hash, so two kept values are never compared or keyed
/// without their owner. It has no serde of its own, as [`Generation`]:
///
/// ```compile_fail,E0277
/// fn sent(kept: &verbatim_core_rewrite::FocusHandle) -> String {
///     serde_json::to_string(kept).unwrap()
/// }
/// ```
///
/// ```compile_fail,E0277
/// fn made(text: &str) -> verbatim_core_rewrite::FocusHandle {
///     serde_json::from_str(text).unwrap()
/// }
/// ```
pub struct AsOf<O: FactOwner, T> {
    value: T,
    at: Generation<O>,
}

impl<O: FactOwner, T> AsOf<O, T> {
    /// The value, for the owner's record module to judge or use.
    pub(crate) const fn open(&self, _: &O::Seal) -> &T {
        &self.value
    }

    /// `value`, as of the same version as this.
    pub(crate) const fn restamp<U>(&self, value: U, _: &O::Seal) -> AsOf<O, U> {
        AsOf {
            value,
            at: Generation {
                number: self.at.number,
                owner: PhantomData,
            },
        }
    }
}

/// A clone carries the same stamp, and is judged the same way.
impl<O: FactOwner, T: Clone> Clone for AsOf<O, T> {
    fn clone(&self) -> Self {
        Self {
            value: self.value.clone(),
            at: Generation {
                number: self.at.number,
                owner: PhantomData,
            },
        }
    }
}

/// The owner and the kind only, never the generation or the value: so the
/// text of a kept value is no key or comparison, and a read whose answer
/// keeps one finds the same text across a wait.
impl<O: FactOwner, T> fmt::Debug for AsOf<O, T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "AsOf<{}, {}>", short::<O>(), short::<T>())
    }
}

/// A generation saved as its number, only in Core's save, and restored
/// only in its restore.
impl<O: FactOwner> Held for Generation<O> {
    fn save<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        saved::saving()?;
        self.number.serialize(serializer)
    }

    fn restore<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let number = NonZeroU64::deserialize(deserializer)?;
        saved::restoring()?;
        Ok(Self {
            number,
            owner: PhantomData,
        })
    }
}

/// A kept value saved as its value and its stamp, as [`Generation`].
impl<O: FactOwner, T: Serialize + DeserializeOwned> Held for AsOf<O, T> {
    fn save<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        saved::saving()?;
        (&self.value, self.at.number).serialize(serializer)
    }

    fn restore<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (value, number) = <(T, NonZeroU64)>::deserialize(deserializer)?;
        saved::restoring()?;
        Ok(Self {
            value,
            at: Generation {
                number,
                owner: PhantomData,
            },
        })
    }
}

/// The last segment of a type's path.
fn short<T>() -> &'static str {
    let name = type_name::<T>();
    name.rsplit("::").next().unwrap_or(name)
}

/// What `Cx::is` asks: whether a kept value is the owner's current one.
/// Implemented only for the `T` that carry an identity. Its `Judging` is
/// made only in `machinery/cx.rs`, so only `Cx::is` calls it.
pub trait JudgesIs<T>: FactOwner {
    /// Whether `kept` is the owner's current value.
    fn is(&self, kept: &AsOf<Self, T>, _: &Judging) -> bool;
}

/// What `Cx::still` asks: whether the owner has written nothing since.
pub trait JudgesStill<T>: FactOwner {
    /// Whether the owner wrote nothing since `kept`'s stamp.
    fn still(&self, kept: &AsOf<Self, T>, _: &Judging) -> bool;
}
