//! A reader's saved forms (`books/dev/src/explanation/design/dumps.md`,
//! "Checkpoints"), such as a worker's arena. Each is JSON, written by the records'
//! derives; an element is its recording id, as a live `Held<T>` serializes, and a
//! replay's elements are those ids.
//!
//! - A type whose making is guarded has no `Deserialize` of its own: an
//!   element on its way, a lent element, the window an object was read in and
//!   an MSAA object are restored only
//!   through the `with` modules on their holders, which refuse outside a
//!   restore's scope ([`restore`]). An element on its way is restored with
//!   the `stray` the restore supplies.

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::platform::{Apis, UnopenedElement};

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
    /// Saving, with the type of its mark, if it has one ([`saving_marked`]).
    Saving(Option<TypeId>),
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

/// What `write` writes, in a save's scope, which refuses another inside it.
///
/// # Errors
///
/// [`Unsaved`] when a record has no saved form.
pub fn saving(write: impl FnOnce(&mut Json<'_>) -> Written) -> Result<Saved, Unsaved> {
    saving_as(None, write)
}

/// The same, whose scope is marked by `_mark`: what may be written in such a save alone
/// asks for it by the mark's type ([`in_marked`]), so a crate whose mark no other can
/// make says when that is.
///
/// # Errors
///
/// As [`saving`].
pub fn saving_marked<M: 'static>(
    _mark: M,
    write: impl FnOnce(&mut Json<'_>) -> Written,
) -> Result<Saved, Unsaved> {
    saving_as(Some(TypeId::of::<M>()), write)
}

/// Whether this thread is in a save marked by an `M`.
#[must_use]
pub fn in_marked<M: 'static>() -> bool {
    let mark = Some(TypeId::of::<M>());
    SCOPE.with(|scope| matches!(&*scope.borrow(), Some(Scope::Saving(by)) if *by == mark))
}

/// What a save writes to.
type Json<'a> = serde_json::Serializer<&'a mut Vec<u8>>;

/// How a write ends.
type Written = Result<(), serde_json::Error>;

fn saving_as(
    mark: Option<TypeId>,
    write: impl FnOnce(&mut Json<'_>) -> Written,
) -> Result<Saved, Unsaved> {
    let mut text = Vec::new();
    scoped(Scope::Saving(mark), || {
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
///
/// # Errors
///
/// [`Unrestorable`] when `saved` is not the form `read` reads.
pub fn restore_part<T>(
    saved: &Saved,
    read: impl FnOnce(
        &mut serde_json::Deserializer<serde_json::de::StrRead<'_>>,
    ) -> Result<T, serde_json::Error>,
) -> Result<T, Unrestorable> {
    restoring(saved, None, read)
}

/// Refuses outside a restore's scope: what only a restore makes.
///
/// # Errors
///
/// Outside a restore's scope.
pub fn in_restore<E: serde::de::Error>() -> Result<(), E> {
    SCOPE.with(|scope| match &*scope.borrow() {
        Some(Scope::Restoring(_)) => Ok(()),
        Some(Scope::Saving(_)) | None => Err(E::custom("restored only by a reader's restore")),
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
        Some(Scope::Restoring(None) | Scope::Saving(_)) | None => None,
    });
    let stray = stray.ok_or_else(|| {
        serde::de::Error::custom("an element on its way is restored only with its stray")
    })?;
    Ok(UnopenedElement::restored(element, stray))
}

/// An element on its way: `#[serde(with = "crate::saved::unopened")]`.
pub mod unopened {
    use super::{Deserializer, Element, Serialize, Serializer, UnopenedElement};

    /// Writes it as its recording id.
    ///
    /// # Errors
    ///
    /// What the serializer gives.
    pub fn serialize<E: Serialize, S: Serializer>(
        element: &UnopenedElement<E>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        element.serialize(serializer)
    }

    /// Reads it back, in a restore's scope alone.
    ///
    /// # Errors
    ///
    /// Outside a restore's scope, and what the deserializer gives.
    pub fn deserialize<'de, E: Element, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<UnopenedElement<E>, D::Error> {
        super::on_its_way(deserializer)
    }
}

/// A lent element: `#[serde(with = "crate::saved::lent")]`.
pub mod lent {
    use verbatim_protocol::peer::NodeWindow;

    use super::{Deserialize, Deserializer, Element, Serialize, Serializer};
    use crate::arena::{Lent, ReadIn};

    /// The same, read back.
    #[derive(Deserialize)]
    #[serde(bound(deserialize = "E: Element"))]
    struct Form<E: Element> {
        #[serde(deserialize_with = "super::on_its_way")]
        element: crate::platform::UnopenedElement<E>,
        window: NodeWindow,
    }

    /// Writes it as its recording id.
    ///
    /// # Errors
    ///
    /// What the serializer gives.
    pub fn serialize<E: Serialize, S: Serializer>(
        lent: &Lent<E>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        lent.serialize(serializer)
    }

    /// Reads it back, in a restore's scope alone.
    ///
    /// # Errors
    ///
    /// Outside a restore's scope, and what the deserializer gives.
    pub fn deserialize<'de, E: Element, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Lent<E>, D::Error> {
        let Form { element, window } = Form::deserialize(deserializer)?;
        Ok(Lent::new(element, ReadIn::found(window)))
    }
}

/// The window an object was read in, if in any:
/// `#[serde(with = "crate::saved::read_in")]`.
pub mod read_in {
    use verbatim_protocol::peer::NodeWindow;

    use super::{Deserialize, Deserializer, Serialize, Serializer, in_restore};
    use crate::arena::ReadIn;

    /// Writes it as the window.
    ///
    /// # Errors
    ///
    /// What the serializer gives.
    pub fn serialize<S: Serializer>(
        read_in: &Option<ReadIn>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        read_in.serialize(serializer)
    }

    /// Reads it back, in a restore's scope alone.
    ///
    /// # Errors
    ///
    /// Outside a restore's scope, and what the deserializer gives.
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<ReadIn>, D::Error> {
        let window = Option::<NodeWindow>::deserialize(deserializer)?;
        in_restore::<D::Error>()?;
        Ok(window.map(ReadIn::found))
    }
}

#[cfg(test)]
mod tests;
