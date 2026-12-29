//! A reader's saved forms (`books/dev/src/explanation/design/dumps.md`,
//! "Checkpoints"): its root's, saved only with the crew's [`Quiet`] token, a
//! worker's arena, and the registration thread's registrations. Each is JSON,
//! written by the records' derives; an element is its recording id, as a live
//! `Held<T>` serializes, and a replay's elements are those ids.
//!
//! - A type whose making is guarded has no `Deserialize` of its own: an
//!   element on its way, a lent element and an MSAA object are restored only
//!   through the `with` modules on their holders, which refuse outside a
//!   restore's scope ([`restore`]). An element on its way is restored with
//!   the `stray` the restore supplies.
//! - The listener's and an outpost's roots have no `Serialize` of their
//!   own (`remote = "Self"`), and their [`scope`] entry refuses outside a
//!   save's scope, which only [`Saves::saved`] opens for a root, after the
//!   root's own [`Quiets::quiet`] gave its [`Quiet`] token.
//! - What a quiet turn leaves empty, a post's jobs and the crew's effects,
//!   is saved as nothing and refused if it holds anything ([`untaken`]).

use std::any::Any;
use std::cell::RefCell;
use std::fmt;
use std::marker::PhantomData;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::platform::{Apis, UnopenedElement};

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
        Ok(saving(|serializer| self.write(serializer)))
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
        Saved(self.root.get().to_owned())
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

/// A saved form: its JSON text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved(String);

impl Saved {
    /// Its text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The saved form whose text is `text`, as a log holds it.
    #[must_use]
    pub const fn from_text(text: String) -> Self {
        Self(text)
    }
}

/// Why a record was not saved.
#[derive(Debug)]
pub struct Unsaved(serde_json::Error);

impl fmt::Display for Unsaved {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "a reader's record was not saved: {}", self.0)
    }
}

impl std::error::Error for Unsaved {}

/// Why a saved form was not restored.
#[derive(Debug)]
pub struct Unrestorable(serde_json::Error);

impl fmt::Display for Unrestorable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "a reader's saved form was not restored: {}",
            self.0
        )
    }
}

impl std::error::Error for Unrestorable {}

/// The scope of a save or a restore on this thread.
enum Scope {
    Saving,
    /// Restoring, with the `fn(E)` an element on its way strays to, if the
    /// restore supplies one.
    Restoring(Option<Box<dyn Any>>),
}

thread_local! {
    static SCOPE: RefCell<Option<Scope>> = const { RefCell::new(None) };
}

/// Runs `body` in `scope` on this thread; a save or a restore inside
/// another is refused.
fn scoped<T>(
    scope: Scope,
    body: impl FnOnce() -> Result<T, serde_json::Error>,
) -> Result<T, serde_json::Error> {
    /// Clears the scope, even as `body` unwinds.
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            SCOPE.with(|scope| scope.borrow_mut().take());
        }
    }
    let set = SCOPE.with(|cell| {
        let mut cell = cell.borrow_mut();
        if cell.is_some() {
            return false;
        }
        *cell = Some(scope);
        true
    });
    if !set {
        return Err(serde::ser::Error::custom(
            "a save or restore inside another",
        ));
    }
    let _clear = Clear;
    body()
}

/// What `write` writes in a save's scope: a root's only through
/// [`Saves::saved`].
pub(crate) fn saving(
    write: impl FnOnce(&mut serde_json::Serializer<&mut Vec<u8>>) -> Result<(), serde_json::Error>,
) -> Result<Saved, Unsaved> {
    let mut text = Vec::new();
    scoped(Scope::Saving, || {
        write(&mut serde_json::Serializer::new(&mut text))
    })
    .map_err(Unsaved)?;
    String::from_utf8(text)
        .map(Saved)
        .map_err(|error| Unsaved(serde::ser::Error::custom(error)))
}

/// What `read` reads of `saved` in a restore's scope, whose elements on
/// their way stray to `stray`, if supplied.
fn restoring<T>(
    saved: &Saved,
    stray: Option<Box<dyn Any>>,
    read: impl FnOnce(
        &mut serde_json::Deserializer<serde_json::de::StrRead<'_>>,
    ) -> Result<T, serde_json::Error>,
) -> Result<T, Unrestorable> {
    scoped(Scope::Restoring(stray), || {
        let mut deserializer = serde_json::Deserializer::from_str(&saved.0);
        let read = read(&mut deserializer)?;
        deserializer.end()?;
        Ok(read)
    })
    .map_err(Unrestorable)
}

/// A root restored from `saved` by `read`, its elements on their way
/// straying to `stray`: the replay's platform's
/// ([`CallbackApis::stray`](crate::platform::CallbackApis::stray)).
///
/// # Errors
///
/// [`Unrestorable`] when `saved` is not the form `read` reads.
pub fn restore<E: 'static, T>(
    saved: &Saved,
    stray: fn(E),
    read: impl FnOnce(
        &mut serde_json::Deserializer<serde_json::de::StrRead<'_>>,
    ) -> Result<T, serde_json::Error>,
) -> Result<T, Unrestorable> {
    restoring(saved, Some(Box::new(stray)), read)
}

/// A part with no element on its way, restored from `saved` by `read`.
pub(crate) fn restore_part<T>(
    saved: &Saved,
    read: impl FnOnce(
        &mut serde_json::Deserializer<serde_json::de::StrRead<'_>>,
    ) -> Result<T, serde_json::Error>,
) -> Result<T, Unrestorable> {
    restoring(saved, None, read)
}

/// Refuses outside a restore's scope: what only a restore makes.
pub(crate) fn in_restore<E: serde::de::Error>() -> Result<(), E> {
    SCOPE.with(|scope| match &*scope.borrow() {
        Some(Scope::Restoring(_)) => Ok(()),
        Some(Scope::Saving) | None => Err(E::custom("restored only by a reader's restore")),
    })
}

/// An element a restore restores: the replay's, a recording id.
pub trait Element: DeserializeOwned + 'static {}

impl<E: DeserializeOwned + 'static> Element for E {}

/// A platform whose objects are saved: each as its recording id.
pub trait SavesObjects:
    Apis<
        Element: Serialize,
        Range: Serialize,
        Object: Serialize,
        Ia2: Serialize,
        Request: Serialize,
        Walker: Serialize,
    >
{
}

impl<P> SavesObjects for P where
    P: Apis<
            Element: Serialize,
            Range: Serialize,
            Object: Serialize,
            Ia2: Serialize,
            Request: Serialize,
            Walker: Serialize,
        >
{
}

/// A platform whose objects are restored: the replay's.
pub trait RestoresObjects:
    Apis<
        Element: DeserializeOwned,
        Range: DeserializeOwned,
        Object: DeserializeOwned,
        Ia2: DeserializeOwned,
        Request: DeserializeOwned,
        Walker: DeserializeOwned,
    >
{
}

impl<P> RestoresObjects for P where
    P: Apis<
            Element: DeserializeOwned,
            Range: DeserializeOwned,
            Object: DeserializeOwned,
            Ia2: DeserializeOwned,
            Request: DeserializeOwned,
            Walker: DeserializeOwned,
        >
{
}

/// The first entry of a root's saved form, which is written only in a
/// save's scope and read only in a restore's, so the root's own
/// `serialize`, which `remote` makes an inherent function, writes only
/// under [`Saves::saved`], and never inside a restore.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scoped(());

/// [`Scoped`]'s entry: `#[serde(with = "saved::scope")]`.
pub mod scope {
    use super::{Deserialize, Deserializer, SCOPE, Scope, Scoped, Serializer};

    /// Writes nothing, in a save's scope alone.
    ///
    /// # Errors
    ///
    /// Outside a save's scope.
    pub fn serialize<S: Serializer>(_: &Scoped, serializer: S) -> Result<S::Ok, S::Error> {
        let saving = SCOPE.with(|scope| matches!(&*scope.borrow(), Some(Scope::Saving)));
        if !saving {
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
        super::in_restore::<D::Error>()?;
        Ok(Scoped(()))
    }
}

/// A map keyed by a type with fields, saved as its pairs in order, since
/// JSON keys a map by text: `#[serde(with = "saved::pairs")]`.
pub mod pairs {
    use std::collections::BTreeMap;

    use super::{Deserialize, Deserializer, Serialize, Serializer};

    /// Writes the pairs in order.
    ///
    /// # Errors
    ///
    /// What the serializer gives.
    pub fn serialize<K: Serialize, V: Serialize, S: Serializer>(
        map: &BTreeMap<K, V>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(map)
    }

    /// Reads the pairs back.
    ///
    /// # Errors
    ///
    /// What the deserializer gives.
    pub fn deserialize<'de, K, V, D>(deserializer: D) -> Result<BTreeMap<K, V>, D::Error>
    where
        K: Ord + Deserialize<'de>,
        V: Deserialize<'de>,
        D: Deserializer<'de>,
    {
        let pairs = Vec::<(K, V)>::deserialize(deserializer)?;
        Ok(pairs.into_iter().collect())
    }
}

/// What a quiet turn leaves empty, a collection or an idle stage: saved as
/// nothing, refused if it holds anything, and restored empty:
/// `#[serde(with = "saved::untaken")]`.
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

/// The element an element on its way holds, as it serializes.
#[derive(Deserialize)]
struct OnItsWay<E> {
    element: E,
}

/// An element on its way, restored with the restore's `stray`.
fn on_its_way<'de, E: Element, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<UnopenedElement<E>, D::Error> {
    let OnItsWay { element } = OnItsWay::<E>::deserialize(deserializer)?;
    in_restore::<D::Error>()?;
    let stray = SCOPE.with(|scope| match &*scope.borrow() {
        Some(Scope::Restoring(Some(stray))) => stray.downcast_ref::<fn(E)>().copied(),
        Some(Scope::Restoring(None) | Scope::Saving) | None => None,
    });
    let stray = stray.ok_or_else(|| {
        serde::de::Error::custom("an element on its way is restored only with its stray")
    })?;
    Ok(UnopenedElement::restored(element, stray))
}

/// An element on its way: `#[serde(with = "crate::saved::unopened")]`.
pub(crate) mod unopened {
    use super::{Deserializer, Element, Serialize, Serializer, UnopenedElement};

    pub(crate) fn serialize<E: Serialize, S: Serializer>(
        element: &UnopenedElement<E>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        element.serialize(serializer)
    }

    pub(crate) fn deserialize<'de, E: Element, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<UnopenedElement<E>, D::Error> {
        super::on_its_way(deserializer)
    }
}

/// A lent element: `#[serde(with = "crate::saved::lent")]`.
pub(crate) mod lent {
    use verbatim_protocol::peer::NodeWindow;

    use super::{Deserialize, Deserializer, Element, Serialize, Serializer};
    use crate::arena::Lent;

    /// The same, read back.
    #[derive(Deserialize)]
    #[serde(bound(deserialize = "E: Element"))]
    struct Form<E: Element> {
        #[serde(deserialize_with = "super::on_its_way")]
        element: crate::platform::UnopenedElement<E>,
        window: NodeWindow,
    }

    pub(crate) fn serialize<E: Serialize, S: Serializer>(
        lent: &Lent<E>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        lent.serialize(serializer)
    }

    pub(crate) fn deserialize<'de, E: Element, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Lent<E>, D::Error> {
        let Form { element, window } = Form::deserialize(deserializer)?;
        Ok(Lent::new(element, window))
    }
}

#[cfg(test)]
mod tests;
