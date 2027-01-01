//! Core's saved form: its root, [`Core`], serialized by its derives, and
//! what is not plain data, handled here
//! (`books/dev/src/explanation/design/dumps.md`, "What is saved").
//!
//! - The drop tokens, [`Ticket`](super::jobs::tickets::Ticket), `Due`, `HeldKey`
//!   and `Open`, are saved by their numbers; the sender to the reducer they
//!   hold, and a `Backlog`'s and `Timers`' own, are saved as nothing ([`notices`]), and
//!   `Open`'s `stray` too ([`stray`]). The restore supplies the reducer's
//!   new sender and the replay's `stray`.
//! - The harness's idle waiters' replies are saved as nothing; each is
//!   restored by its waiter's request number from the replay's answer sink
//!   ([`answer`]).
//! - The references Core holds, [`CoreRef`], the node references and an
//!   `Out`'s names, are saved by an index into one table of the objects
//!   they share, keyed by the `Arc`'s pointer ([`held`]): two references to
//!   one record share one after a restore, and two records of one id stay
//!   two. `HeldObjects` is saved as its run alone and rebuilt from the
//!   records the restore made ([`held_objects`]). A reference is restored
//!   only from the protocol's `RestoredObjects`, the table read back.
//! - A generation of the rules, which an event and Core's own record share,
//!   is saved by its number, into one table of those the save met, whole.
//! - What holds a control of the [table](super::tracked_controls), a `HeldControl`, is
//!   saved as its number, and counts on its entry again after a restore, which fails
//!   where there is none ([`controls`]).
//! - A press ([`Pressed`](super::commands_and_events::commands::Pressed)), with its command by
//!   name, and a kept fact's stamp, [`AsOf`](super::focus::still_current::AsOf) and
//!   [`Generation`](super::focus::still_current::Generation), have no serde of their own:
//!   each is a [`Held`], which nothing outside the crate can name, saved
//!   only in a save's scope and made only in a restore's ([`saving`],
//!   [`restoring`]).
//!
//! The table and what a restore supplies are in a scope of this thread's,
//! set by [`Core::save`] and [`Reducer::restore`](super::reducer::Reducer::restore) for their call alone;
//! outside one, saving or restoring any of these is an error, and so is
//! saving or restoring [`Core`], which has no `Serialize` of its own
//! (`NotSend`'s entry, [`scope`]).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::value::RawValue;
use verbatim_protocol::peer::{
    ActionNodeRef, CoreRef, HeldObjects, KeptRef, MsaaNodeRef, NodeRef, Object, PeerGeneration,
    RequestNumber, RestoredObject, RestoredObjects, TextNodeRef,
};
use verbatim_rule_types::RulesGeneration;

use super::jobs::tickets::Notice;
use super::reducer::harness::{Answered, Idleness, Reply};
use super::settings_apps_and_rules::rules::Generation;
use super::tracked_controls::Restored as RestoredControls;
use crate::core::{Core, NotSend};

/// The saved form of Core's root: JSON, the objects its references share
/// and then the root.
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

/// Why Core was not saved: a record holds what has no saved form, as a
/// closure a timer's job holds in a test.
#[derive(Debug)]
pub struct Unsaved(serde_json::Error);

impl fmt::Display for Unsaved {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Core was not saved: {}", self.0)
    }
}

impl std::error::Error for Unsaved {}

/// Why a saved form was not restored.
#[derive(Debug)]
pub struct Unrestorable(serde_json::Error);

impl fmt::Display for Unrestorable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Core's saved form was not restored: {}", self.0)
    }
}

impl std::error::Error for Unrestorable {}

/// What a drop of a restored `Open` undischarged does: the replay's `stray`.
pub type RestoredStray = Arc<dyn Fn(PeerGeneration) + Send + Sync>;

/// Where a restored idle waiter's reply goes: the replay's answer sink,
/// given the waiter's request number.
pub type AnswerSink = Arc<dyn Fn(RequestNumber, Answered<Idleness>) + Send + Sync>;

/// What a restore supplies that the saved form holds nothing of.
pub struct Restoring {
    /// What a drop of a restored `Open` undischarged does.
    stray: RestoredStray,
    /// Where a restored idle waiter's reply goes.
    answers: AnswerSink,
}

impl Restoring {
    /// A restore whose `Open`s, dropped undischarged, go to `stray`, and
    /// whose idle waiters' replies go to `answers`.
    #[must_use]
    pub fn new(stray: RestoredStray, answers: AnswerSink) -> Self {
        Self { stray, answers }
    }
}

impl fmt::Debug for Restoring {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Restoring")
    }
}

/// The scope of a save or a restore on this thread.
enum Scope {
    /// Saving: the table of shared records, by pointer.
    Saving {
        index: BTreeMap<*const Object, usize>,
        objects: Vec<Arc<Object>>,
        rules: BTreeMap<RulesGeneration, Arc<Generation>>,
    },
    /// Restoring: the records the save shared, and what the restore
    /// supplies.
    Restoring {
        objects: RestoredObjects,
        rules: BTreeMap<RulesGeneration, Arc<Generation>>,
        controls: RestoredControls,
        notices: Sender<Notice>,
        supplied: Restoring,
    },
}

thread_local! {
    static SCOPE: RefCell<Option<Scope>> = const { RefCell::new(None) };
}

/// Sets `scope` for the run of `body` on this thread, and gives back what
/// `body` gave with the scope as `body` left it; a save or a restore inside
/// another is refused.
fn scoped<T>(
    scope: Scope,
    body: impl FnOnce() -> Result<T, serde_json::Error>,
) -> Result<(T, Option<Scope>), serde_json::Error> {
    /// Clears the scope, even as `body` unwinds.
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            SCOPE.with(|scope| scope.borrow_mut().take());
        }
    }
    let mut scope = Some(scope);
    let set = SCOPE.with(|cell| {
        let mut cell = cell.borrow_mut();
        if cell.is_some() {
            return false;
        }
        *cell = scope.take();
        true
    });
    if !set {
        return Err(serde::ser::Error::custom(
            "a save or restore inside another",
        ));
    }
    let clear = Clear;
    let made = body();
    let left = SCOPE.with(|scope| scope.borrow_mut().take());
    drop(clear);
    made.map(|made| (made, left))
}

/// Runs `with` on the scope set, if any.
fn in_scope<T>(with: impl FnOnce(Option<&mut Scope>) -> T) -> T {
    SCOPE.with(|scope| with(scope.borrow_mut().as_mut()))
}

/// The form the saved text has.
#[derive(Serialize)]
struct Form<'a> {
    objects: Vec<&'a Object>,
    rules: Vec<&'a Generation>,
    core: &'a RawValue,
}

/// The same, read back.
#[derive(Deserialize)]
struct Read<'a> {
    objects: RestoredObjects,
    rules: Vec<Generation>,
    #[serde(borrow)]
    core: &'a RawValue,
}

impl Core {
    /// Its saved form. Only the reducer gives a [`Quiet`](super::reducer::Quiet),
    /// and only at a quiet turn, so Core is saved with no job under way.
    /// Core has no `Serialize` of its own, so it is saved no other way.
    ///
    /// Its generated `Core::serialize`, which `remote` makes an inherent
    /// function, refuses outside a save's scope.
    ///
    /// # Errors
    ///
    /// [`Unsaved`] when a record holds what has no saved form. The quiet
    /// turn rules out every closure a request's owner holds; a test's or a
    /// replay's probe job held by a timer is the one left.
    pub fn save(&self, _quiet: super::reducer::Quiet<'_>) -> Result<Saved, Unsaved> {
        saved_form(|serializer| Self::serialize(self, serializer)).map_err(Unsaved)
    }

    /// Core restored from `saved`, its tokens sending `notices`, with what
    /// `supplied` supplies, and the objects of each run held as the restore
    /// makes them.
    pub(super) fn restore(
        saved: &Saved,
        notices: Sender<Notice>,
        supplied: Restoring,
    ) -> Result<Self, Unrestorable> {
        restored_form(saved, notices, supplied, |deserializer| {
            Self::deserialize(deserializer)
        })
    }
}

/// The saved form `write` writes in a save's scope, after the table of the
/// records its references share.
fn saved_form(
    write: impl FnOnce(&mut serde_json::Serializer<&mut Vec<u8>>) -> Result<(), serde_json::Error>,
) -> Result<Saved, serde_json::Error> {
    let saving = Scope::Saving {
        index: BTreeMap::new(),
        objects: Vec::new(),
        rules: BTreeMap::new(),
    };
    let mut text = Vec::new();
    let ((), left) = scoped(saving, || {
        write(&mut serde_json::Serializer::new(&mut text))
    })?;
    let Some(Scope::Saving { objects, rules, .. }) = left else {
        return Err(serde::ser::Error::custom("a save's scope was taken"));
    };
    let core = String::from_utf8(text).map_err(<serde_json::Error as serde::ser::Error>::custom)?;
    let core = RawValue::from_string(core)?;
    let form = Form {
        objects: objects.iter().map(AsRef::as_ref).collect(),
        rules: rules.values().map(AsRef::as_ref).collect(),
        core: &core,
    };
    serde_json::to_string(&form).map(Saved)
}

/// What `read` reads of `saved` in a restore's scope, its tokens sending
/// `notices`, with what `supplied` supplies.
fn restored_form<T>(
    saved: &Saved,
    notices: Sender<Notice>,
    supplied: Restoring,
    read: impl FnOnce(
        &mut serde_json::Deserializer<serde_json::de::StrRead<'_>>,
    ) -> Result<T, serde_json::Error>,
) -> Result<T, Unrestorable> {
    let form: Read<'_> = serde_json::from_str(&saved.0).map_err(Unrestorable)?;
    let restoring = Scope::Restoring {
        objects: form.objects,
        rules: (form.rules.into_iter())
            .map(|each| (each.number(), Arc::new(each)))
            .collect(),
        controls: RestoredControls::default(),
        notices,
        supplied,
    };
    let (restored, left) = scoped(restoring, || {
        read(&mut serde_json::Deserializer::from_str(form.core.get()))
    })
    .map_err(Unrestorable)?;
    let Some(Scope::Restoring { controls, .. }) = left else {
        let taken = serde::de::Error::custom("a restore's scope was taken");
        return Err(Unrestorable(taken));
    };
    (controls.checked()).map_err(|why| Unrestorable(serde::de::Error::custom(why)))?;
    Ok(restored)
}

/// Refuses outside a save's scope: what only Core's save writes.
pub(crate) fn saving<E: serde::ser::Error>() -> Result<(), E> {
    in_scope(|scope| match scope {
        Some(Scope::Saving { .. }) => Ok(()),
        Some(Scope::Restoring { .. }) | None => Err(E::custom("saved only by Core::save")),
    })
}

/// Refuses outside a restore's scope: what only Core's restore makes.
pub(crate) fn restoring<E: serde::de::Error>() -> Result<(), E> {
    in_scope(|scope| match scope {
        Some(Scope::Restoring { .. }) => Ok(()),
        Some(Scope::Saving { .. }) | None => Err(E::custom("restored only by Core's reducer")),
    })
}

/// What `with` makes of the controls that the restore met so far, its entries of the
/// table and their holders.
pub(super) fn controls<T, E: serde::de::Error>(
    with: impl FnOnce(&mut RestoredControls) -> T,
) -> Result<T, E> {
    in_scope(|scope| match scope {
        Some(Scope::Restoring { controls, .. }) => Ok(with(controls)),
        Some(Scope::Saving { .. }) | None => {
            Err(E::custom("a control is restored only by Core's reducer"))
        }
    })
}

/// `NotSend`'s entry in Core's root, which is saved as unit and restored
/// only in a save's or a restore's scope.
pub(crate) mod scope {
    use super::{Deserialize, Deserializer, NotSend, Serializer, in_scope};

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's `with` passes the field by reference"
    )]
    pub(crate) fn serialize<S: Serializer>(_: &NotSend, serializer: S) -> Result<S::Ok, S::Error> {
        if in_scope(|scope| scope.is_none()) {
            return Err(serde::ser::Error::custom(
                "Core is saved only by Core::save",
            ));
        }
        serializer.serialize_unit()
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<NotSend, D::Error> {
        <()>::deserialize(deserializer)?;
        if in_scope(|scope| scope.is_none()) {
            return Err(serde::de::Error::custom(
                "Core is restored only by its reducer",
            ));
        }
        Ok(NotSend::default())
    }
}

/// The sender to the reducer a token holds, and `Timers`' own: saved as
/// nothing, restored as the reducer's new one.
pub(crate) mod notices {
    use super::{Deserialize, Deserializer, Notice, Scope, Sender, Serializer, in_scope};

    pub(crate) fn serialize<S: Serializer>(
        _: &Sender<Notice>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_unit()
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Sender<Notice>, D::Error> {
        <()>::deserialize(deserializer)?;
        in_scope(|scope| match scope {
            Some(Scope::Restoring { notices, .. }) => Ok(notices.clone()),
            Some(Scope::Saving { .. }) | None => Err(serde::de::Error::custom(
                "a token is restored only by its reducer",
            )),
        })
    }
}

/// What a drop of an `Open` undischarged does: saved as nothing, restored
/// as the replay's.
pub(crate) mod stray {
    use super::{Deserialize, Deserializer, PeerGeneration, Scope, Serializer, in_scope};

    type Stray = Option<Box<dyn FnOnce(PeerGeneration) + Send>>;

    pub(crate) fn serialize<S: Serializer>(_: &Stray, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_unit()
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Stray, D::Error> {
        <()>::deserialize(deserializer)?;
        in_scope(|scope| match scope {
            Some(Scope::Restoring { supplied, .. }) => {
                let stray = std::sync::Arc::clone(&supplied.stray);
                let stray: Box<dyn FnOnce(PeerGeneration) + Send> =
                    Box::new(move |generation| stray(generation));
                Ok(Some(stray))
            }
            Some(Scope::Saving { .. }) | None => Err(serde::de::Error::custom(
                "a pipe is restored only by its reducer",
            )),
        })
    }
}

/// The reply of the idle waiter `number`, restored: it answers into the
/// replay's answer sink.
pub(crate) fn answer<E: serde::de::Error>(number: RequestNumber) -> Result<Reply<Idleness>, E> {
    in_scope(|scope| match scope {
        Some(Scope::Restoring { supplied, .. }) => {
            let answers = Arc::clone(&supplied.answers);
            Ok(Reply::new(move |answered| answers(number, answered)))
        }
        Some(Scope::Saving { .. }) | None => {
            Err(E::custom("a waiter is restored only by its reducer"))
        }
    })
}

/// What a `HeldObjects` holds, saved as its run alone and restored from the
/// records the restore made of that run.
pub(crate) mod held_objects {
    use super::{Deserialize, Deserializer, HeldObjects, PeerGeneration, Scope, Serializer};
    use serde::Serialize;

    pub(crate) fn serialize<S: Serializer>(
        objects: &HeldObjects,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        objects.run().serialize(serializer)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<HeldObjects, D::Error> {
        let run = PeerGeneration::deserialize(deserializer)?;
        super::in_scope(|scope| match scope {
            Some(Scope::Restoring { objects, .. }) => Ok(HeldObjects::restored(run, objects)),
            Some(Scope::Saving { .. }) | None => Err(serde::de::Error::custom(
                "held objects are restored only by their reducer",
            )),
        })
    }
}

/// What a field is saved as whose type has no serde of its own: a shared
/// reference, a press or a kept fact's stamp ([`held`]). It is the crate's
/// alone, so outside code has no way to save or make one.
pub(crate) trait Held: Sized {
    fn save<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error>;
    fn restore<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error>;
}

/// The index of `object` in the save's table, added if new.
fn index_of<E: serde::ser::Error>(object: &Arc<Object>) -> Result<usize, E> {
    in_scope(|scope| match scope {
        Some(Scope::Saving { index, objects, .. }) => {
            let next = objects.len();
            let at = *index.entry(Arc::as_ptr(object)).or_insert(next);
            if at == next {
                objects.push(Arc::clone(object));
            }
            Ok(at)
        }
        Some(Scope::Restoring { .. }) | None => {
            Err(E::custom("a reference is saved only by Core::save"))
        }
    })
}

/// What `make` makes of the record at `at` in the restore's table.
fn object_at<T, E: serde::de::Error>(
    at: usize,
    make: impl FnOnce(&RestoredObject) -> Result<T, E>,
) -> Result<T, E> {
    in_scope(|scope| match scope {
        Some(Scope::Restoring { objects, .. }) => objects
            .get(at)
            .ok_or_else(|| E::custom(format!("no saved object {at}")))
            .and_then(make),
        Some(Scope::Saving { .. }) | None => {
            Err(E::custom("a reference is restored only by its reducer"))
        }
    })
}

impl Held for Arc<Object> {
    fn save<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        index_of(self)?.serialize(serializer)
    }

    fn restore<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        object_at(usize::deserialize(deserializer)?, |object| {
            Ok(Arc::clone(object.shared()))
        })
    }
}

impl Held for Arc<Generation> {
    fn save<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        in_scope(|scope| match scope {
            Some(Scope::Saving { rules, .. }) => {
                rules
                    .entry(self.number())
                    .or_insert_with(|| Self::clone(self));
                Ok(())
            }
            Some(Scope::Restoring { .. }) | None => Err(serde::ser::Error::custom(
                "a generation of the rules is saved only by Core::save",
            )),
        })?;
        self.number().serialize(serializer)
    }

    fn restore<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let number = RulesGeneration::deserialize(deserializer)?;
        in_scope(|scope| match scope {
            Some(Scope::Restoring { rules, .. }) => rules
                .get(&number)
                .map(Self::clone)
                .ok_or_else(|| D::Error::custom(format!("no saved rules {number}"))),
            Some(Scope::Saving { .. }) | None => Err(D::Error::custom(
                "a generation of the rules is restored only by Core's reducer",
            )),
        })
    }
}

/// A reference's saved form: its record's index, and the variants that lead
/// to it.
#[derive(Serialize)]
struct SavedRef {
    object: usize,
    path: Vec<&'static str>,
}

/// The same, read back.
#[derive(Deserialize)]
struct ReadRef {
    object: usize,
    path: Vec<String>,
}

/// Implements [`Held`] for references, by [`KeptRef`].
macro_rules! kept_refs {
    ($([$($generic:ident)?] $kept:ty),+ $(,)?) => {
        $(
            impl<$($generic)?> Held for $kept {
                fn save<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                    let mut path = Vec::new();
                    let object = index_of(self.shared(&mut path))?;
                    SavedRef { object, path }.serialize(serializer)
                }

                fn restore<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                    let read = ReadRef::deserialize(deserializer)?;
                    object_at(read.object, |object| {
                        <$kept as KeptRef>::restored(&read.path, object).ok_or_else(|| {
                            D::Error::custom(format!("no reference at {:?}", read.path))
                        })
                    })
                }
            }
        )+
    };
}

kept_refs!([T] CoreRef<T>, [] NodeRef, [] MsaaNodeRef, [] ActionNodeRef, [] TextNodeRef);

/// One of a field's shared references, saved by [`Held`].
struct By<'a, T>(&'a T);

impl<T: Held> Serialize for By<'_, T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.save(serializer)
    }
}

/// The same, restored.
struct Restored<T>(T);

impl<'de, T: Held> Deserialize<'de> for Restored<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::restore(deserializer).map(Self)
    }
}

impl<T: Held> Held for Option<T> {
    fn save<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.as_ref().map(By).serialize(serializer)
    }

    fn restore<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let restored = Option::<Restored<T>>::deserialize(deserializer)?;
        Ok(restored.map(|each| each.0))
    }
}

/// A reference with plain data beside it, as the probe keeps an event's
/// element with its identity.
impl<T: Held, D: Serialize + for<'de> Deserialize<'de>> Held for (T, D) {
    fn save<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (By(&self.0), &self.1).serialize(serializer)
    }

    fn restore<'de, De: Deserializer<'de>>(deserializer: De) -> Result<Self, De::Error> {
        let (held, data) = <(Restored<T>, D)>::deserialize(deserializer)?;
        Ok((held.0, data))
    }
}

impl<T: Held> Held for Vec<T> {
    fn save<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter().map(By))
    }

    fn restore<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let restored = Vec::<Restored<T>>::deserialize(deserializer)?;
        Ok(restored.into_iter().map(|each| each.0).collect())
    }
}

/// A field of shared references: `#[serde(with = "saved::held")]`.
pub(crate) mod held {
    use super::{Deserializer, Held, Serializer};

    pub(crate) fn serialize<T: Held, S: Serializer>(
        value: &T,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        value.save(serializer)
    }

    pub(crate) fn deserialize<'de, T: Held, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<T, D::Error> {
        T::restore(deserializer)
    }
}

/// A map keyed by a type with fields, saved as its pairs in order, since
/// JSON keys a map by text: `#[serde(with = "saved::pairs")]`.
pub(crate) mod pairs {
    use std::collections::BTreeMap;

    use super::{Deserialize, Deserializer, Serialize, Serializer};

    pub(crate) fn serialize<K: Serialize, V: Serialize, S: Serializer>(
        map: &BTreeMap<K, V>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(map)
    }

    pub(crate) fn deserialize<'de, K, V, D>(deserializer: D) -> Result<BTreeMap<K, V>, D::Error>
    where
        K: Ord + Deserialize<'de>,
        V: Deserialize<'de>,
        D: Deserializer<'de>,
    {
        let pairs = Vec::<(K, V)>::deserialize(deserializer)?;
        Ok(pairs.into_iter().collect())
    }
}

/// `value` saved, restored and saved again, for a record's test: the
/// restored value, after the check that its saved form is the same. Its
/// tokens send to a reducer's channel no one reads, and what the restore
/// supplies does nothing.
#[cfg(test)]
#[track_caller]
pub(crate) fn round_trip<T: Serialize + for<'de> Deserialize<'de>>(value: &T) -> T {
    let saved = saved_form(|serializer| value.serialize(serializer)).expect("saved");
    let restored: T = restore_changed(value, str::to_owned).expect("restored");
    let again = saved_form(|serializer| restored.serialize(serializer)).expect("saved again");
    assert_eq!(again, saved, "saved again, the same");
    restored
}

/// `value` saved, and restored from what `change` makes of the saved form.
#[cfg(test)]
pub(crate) fn restore_changed<T: Serialize + for<'de> Deserialize<'de>>(
    value: &T,
    change: impl FnOnce(&str) -> String,
) -> Result<T, Unrestorable> {
    let saved = saved_form(|serializer| value.serialize(serializer)).expect("saved");
    let saved = Saved::from_text(change(saved.as_str()));
    let (notices, _unread) = std::sync::mpsc::channel();
    let supplied = Restoring::new(Arc::new(|_| {}), Arc::new(|_, _| {}));
    restored_form(&saved, notices, supplied, |deserializer| {
        T::deserialize(deserializer)
    })
}

#[cfg(test)]
mod tests;
