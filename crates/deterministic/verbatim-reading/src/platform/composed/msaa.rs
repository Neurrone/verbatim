//! MSAA's compositions: an object by its kind and child, its identity, and the
//! way from one object to another.

use std::fmt::{self, Debug};
use std::num::NonZeroI32;

use verbatim_log::{self as log, Category};
use verbatim_model::objects::{CHILDID_SELF, EventIds, HeldIds, MsaaIds, objid};
use verbatim_model::{State, StateSet, WindowHandle};
use verbatim_protocol::peer::AppFailure;
use verbatim_protocol::peer::walk::NamedChild;
use verbatim_windows_calls::api::msaa::{IntegerMessage, Reached};
use verbatim_windows_calls::api::{Missed, MsaaObjects, Unmade};

use super::{Acquired, Apis, Platform, unmade_error};
use crate::answers::{self, Api};
use crate::platform::{Call, CallError, CallErrorExt as _, Field, Step, Stepped, Value};
use crate::values::roles::states_of_msaa;
use verbatim_window_facts::Read;

/// An MSAA object, plain or `IAccessible2`, with how it was acquired. Only
/// [`Platform::msaa_object`] makes one from a call's answer, which asks for
/// `IAccessible2` once, of an object at its own child id.
/// Made by no saved form of its own: its holder restores it through
/// [`saved_object`], in a restore's scope alone.
pub struct MsaaObject<A: MsaaObjects>(Form<A>);

/// What an MSAA object is. Only the object itself can be an `IAccessible2` one, as NVDA
/// asks for `IAccessible2` only at `CHILDID_SELF` (#2558, `normalizeIAccessible`,
/// `nvda/source/IAccessibleHandler/__init__.py` 335 to 337), and only a simple child can
/// be known by the object that named it.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "A::Object: serde::Serialize, A::Ia2: serde::Serialize",
    deserialize = "A::Object: serde::de::DeserializeOwned, A::Ia2: serde::de::DeserializeOwned"
))]
enum Form<A: MsaaObjects> {
    /// The object itself.
    Own {
        /// Its `IAccessible`, which every MSAA call takes.
        object: A::Object,
        /// Its `IAccessible2`, `None` for a plain object.
        ia2: Option<Ia2<A>>,
        acquired: Acquired,
    },
    /// A simple child of it, which its reads address by `child`.
    Child {
        object: A::Object,
        child: NonZeroI32,
        acquired: AcquiredChild,
    },
}

/// An object's `IAccessible2`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "A::Ia2: serde::Serialize",
    deserialize = "A::Ia2: serde::de::DeserializeOwned"
))]
struct Ia2<A: MsaaObjects> {
    /// It, which only an `IAccessible2` call takes.
    object: A::Ia2,
    /// Its `uniqueID`, read once as it is made, as NVDA's is
    /// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 823 to 827):
    /// `None` for one that answered 0, which is no id, or failed.
    unique_id: Option<NonZeroI32>,
}

/// How a simple child was acquired.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
enum AcquiredChild {
    /// As any object is.
    As(Acquired),
    /// From the object that these ids of an event made, with its identity string as
    /// [`Acquired::Reached`] has it. That object at child 0 is its parent, which no call
    /// says: Qt's objects have no identity string.
    Of(MsaaIds, Option<Vec<u8>>),
}

/// The child id an MSAA object's reads address. MSAA's `CHILDID_SELF`,
/// is its own variant, so that no 0 stands for a child.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ChildId {
    /// `CHILDID_SELF`: the object itself.
    Own,
    /// A simple child, by its id.
    Child(NonZeroI32),
}

impl ChildId {
    /// The child id Windows' calls take.
    #[must_use]
    pub const fn get(self) -> i32 {
        match self {
            Self::Own => CHILDID_SELF,
            Self::Child(child) => child.get(),
        }
    }
}

impl From<i32> for ChildId {
    fn from(child: i32) -> Self {
        NonZeroI32::new(child).map_or(Self::Own, Self::Child)
    }
}

/// The places in an object's list of children that it was not yet asked for, in order
/// ([`Platform::child_places`]).
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct ChildPlaces {
    /// The first of them.
    next: usize,
    /// How many there are.
    left: usize,
}

impl ChildPlaces {
    /// Those of a list of `count`.
    pub(crate) const fn of(count: usize) -> Self {
        Self {
            next: 0,
            left: count,
        }
    }

    /// Whether none is left.
    pub(crate) const fn is_empty(&self) -> bool {
        self.left == 0
    }

    /// Takes the first `most` of them, or all where they are fewer: the place of the
    /// first, and how many.
    fn take(&mut self, most: usize) -> (usize, usize) {
        let (first, count) = (self.next, self.left.min(most));
        // No sum here is past the count it was made of.
        self.next = first.saturating_add(count);
        self.left = self.left.saturating_sub(count);
        (first, count)
    }
}

/// An MSAA object's saved form: `#[serde(with = "...::saved_object")]` on its holder.
pub(crate) mod saved_object {
    use serde::de::DeserializeOwned;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use verbatim_windows_calls::api::MsaaObjects;

    use super::{Form, MsaaObject};

    pub(crate) fn serialize<A, S>(object: &MsaaObject<A>, serializer: S) -> Result<S::Ok, S::Error>
    where
        A: MsaaObjects<Object: Serialize, Ia2: Serialize>,
        S: Serializer,
    {
        object.0.serialize(serializer)
    }

    pub(crate) fn deserialize<'de, A, D>(deserializer: D) -> Result<MsaaObject<A>, D::Error>
    where
        A: MsaaObjects<Object: DeserializeOwned, Ia2: DeserializeOwned>,
        D: Deserializer<'de>,
    {
        let form = Form::deserialize(deserializer)?;
        crate::saved::in_restore::<D::Error>()?;
        Ok(MsaaObject(form))
    }
}

#[cfg(test)]
impl<A: MsaaObjects> MsaaObject<A> {
    /// An object as a test holds it, at its held child id, plain: by an
    /// event's ids; reached with the identity `identity`, for ids that name
    /// no window, which no event has; or reached with none.
    pub(crate) fn held(object: A::Object, held: HeldIds, identity: Vec<u8>) -> Self {
        let acquired = match held.event.map(EventIds::msaa_ids) {
            Some(Some(ids)) => Acquired::ByEvent(ids),
            Some(None) => Acquired::Reached(Some(identity)),
            None => Acquired::Reached(None),
        };
        Self(match ChildId::from(held.held_child) {
            ChildId::Own => Form::Own {
                object,
                ia2: None,
                acquired,
            },
            ChildId::Child(child) => Form::Child {
                object,
                child,
                acquired: AcquiredChild::As(acquired),
            },
        })
    }
}

impl<A: MsaaObjects> MsaaObject<A> {
    /// Its `IAccessible`, which every MSAA call takes.
    pub(super) const fn object(&self) -> &A::Object {
        match &self.0 {
            Form::Own { object, .. } | Form::Child { object, .. } => object,
        }
    }

    /// The child id its reads address.
    pub(crate) const fn child(&self) -> ChildId {
        match &self.0 {
            Form::Own { .. } => ChildId::Own,
            Form::Child { child, .. } => ChildId::Child(*child),
        }
    }

    /// The event ids it was acquired by, its own address with no call;
    /// `None` for one reached from another object.
    pub(crate) const fn event_ids(&self) -> Option<MsaaIds> {
        match &self.0 {
            Form::Own {
                acquired: Acquired::ByEvent(ids),
                ..
            }
            | Form::Child {
                acquired: AcquiredChild::As(Acquired::ByEvent(ids)),
                ..
            } => Some(*ids),
            Form::Own { .. } | Form::Child { .. } => None,
        }
    }

    /// Whether it is an `IAccessible2` object.
    pub(crate) const fn is_ia2(&self) -> bool {
        self.ia2().is_some()
    }

    /// Its `IAccessible2`, none for a plain object.
    pub(crate) const fn ia2(&self) -> Option<&A::Ia2> {
        match &self.0 {
            Form::Own { ia2: Some(ia2), .. } => Some(&ia2.object),
            Form::Own { ia2: None, .. } | Form::Child { .. } => None,
        }
    }

    /// Its `IAccessible2`'s unique id, none for one with none and for a plain
    /// object.
    pub(crate) const fn unique_id(&self) -> Option<NonZeroI32> {
        match &self.0 {
            Form::Own { ia2: Some(ia2), .. } => ia2.unique_id,
            Form::Own { ia2: None, .. } | Form::Child { .. } => None,
        }
    }
}

impl<A: MsaaObjects> Clone for Ia2<A> {
    fn clone(&self) -> Self {
        Self {
            object: self.object.clone(),
            unique_id: self.unique_id,
        }
    }
}

impl<A: MsaaObjects> Clone for MsaaObject<A> {
    fn clone(&self) -> Self {
        Self(match &self.0 {
            Form::Own {
                object,
                ia2,
                acquired,
            } => Form::Own {
                object: object.clone(),
                ia2: ia2.clone(),
                acquired: acquired.clone(),
            },
            Form::Child {
                object,
                child,
                acquired,
            } => Form::Child {
                object: object.clone(),
                child: *child,
                acquired: acquired.clone(),
            },
        })
    }
}

impl<A: MsaaObjects> Debug for MsaaObject<A> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut written = formatter.debug_struct("MsaaObject");
        written.field("object", self.object());
        match &self.0 {
            Form::Own { ia2, acquired, .. } => {
                let ia2 = ia2.as_ref().map(|ia2| (&ia2.object, ia2.unique_id));
                written.field("ia2", &ia2).field("acquired", acquired)
            }
            Form::Child {
                child, acquired, ..
            } => written.field("child", child).field("acquired", acquired),
        }
        .finish()
    }
}

/// An MSAA object is written in a hand-off's content as its API object.
impl<A: MsaaObjects> serde::Serialize for MsaaObject<A>
where
    A::Object: serde::Serialize,
{
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.object().serialize(serializer)
    }
}

/// An MSAA call's answer, none for one that failed or was refused, its failure
/// logged here as `taken`; a replay's miss is passed on.
fn answered_or_none<T>(
    answered: Result<Result<T, i32>, Unmade<impl Into<Missed>>>,
    taken: &'static str,
) -> Read<Option<T>> {
    let error = match answered {
        Ok(Ok(answer)) => return Ok(Some(answer)),
        Ok(Err(code)) => answers::failure(Api::Msaa, code),
        Err(Unmade::Refused) => CallError::Refused,
        Err(Unmade::Missed(miss)) => return Err(miss.into()),
    };
    error.log_taken(taken);
    Ok(None)
}

#[expect(
    clippy::missing_errors_doc,
    reason = "every call fails alike, as `CallError` says"
)]
impl<A: Apis> Platform<A> {
    /// Sends a window a message whose parameters and answer are integers. A
    /// send that failed is the window's end when `IsWindow` says the window
    /// is gone, since `SMTO_ERRORONEXIT` fails a send whose window's thread
    /// ended, and the application's failure otherwise.
    pub fn message(
        &mut self,
        window: WindowHandle,
        sent: IntegerMessage,
        w: u64,
        l: i64,
    ) -> Call<i64> {
        // Conversions a 64-bit target never fails: a failure is a defect.
        let (Ok(w), Ok(l)) = (usize::try_from(w), isize::try_from(l)) else {
            log::defect!(
                Category::Msaa,
                w,
                l,
                "a window message's parameters do not fit the platform's"
            );
            return Err(CallError::Defect);
        };
        let read = self.api.send_message(&window, &sent, &w, &l);
        let answer = self.sent(window, read)?;
        i64::try_from(answer).map_err(|error| {
            log::defect!(Category::Msaa, answer, %error,
                "a window message's answer does not fit an i64");
            CallError::Defect
        })
    }

    /// The MSAA object an event's ids name.
    pub fn object(&mut self, ids: MsaaIds) -> Call<MsaaObject<A>> {
        let read = self
            .api
            .object_from_event(&ids.window, &ids.object, &ids.child);
        let (object, child) = Self::msaa(read)?;
        Ok(self.msaa_object(object, child, Acquired::ByEvent(ids))?)
    }

    /// The one constructor of an MSAA object from a call's answer, but for a simple child
    /// known by the object that named it: `object` at `child`, acquired as `acquired`. An object at its own child id is
    /// asked for its `IAccessible2`, as NVDA's `normalizeIAccessible` asks
    /// (`nvda/source/IAccessibleHandler/__init__.py` 326 to 348); a simple
    /// child is never asked (#2558). A failed or refused ask, or a null
    /// answer, is no `IAccessible2`, as NVDA's bare `except` takes any
    /// failure (340 to 346); a replay's miss is passed on. An `IAccessible2`
    /// is asked its unique id at once.
    fn msaa_object(
        &mut self,
        object: A::Object,
        child: i32,
        acquired: Acquired,
    ) -> Read<MsaaObject<A>> {
        if let ChildId::Child(child) = ChildId::from(child) {
            return Ok(MsaaObject(Form::Child {
                object,
                child,
                acquired: AcquiredChild::As(acquired),
            }));
        }
        let ia2 = match self.ia2_of(&object)? {
            Some(ia2) => {
                let taken = "a failed unique id read is no unique id";
                let unique_id = answered_or_none(self.api.ia2_unique_id(&ia2), taken)?;
                Some(Ia2 {
                    object: ia2,
                    unique_id: unique_id.and_then(NonZeroI32::new),
                })
            }
            None => None,
        };
        Ok(MsaaObject(Form::Own {
            object,
            ia2,
            acquired,
        }))
    }

    /// `object`'s `IAccessible2`, none for none or for an ask that failed,
    /// which is logged here, its taker.
    fn ia2_of(&mut self, object: &A::Object) -> Read<Option<A::Ia2>> {
        let asked = self.api.ia2_of(object);
        Ok(answered_or_none(asked, "a failed IAccessible2 ask is no IAccessible2")?.flatten())
    }

    /// The window an MSAA object is in.
    pub fn object_window(&mut self, object: &MsaaObject<A>) -> Call<WindowHandle> {
        let read = self.api.window_of(object.object());
        // An object that names no window is one no reader can place.
        Self::msaa(read)?.ok_or(CallError::Failed(AppFailure::Unreadable))
    }

    /// An MSAA object's event ids and the child id it holds.
    pub fn object_ids(&mut self, object: &MsaaObject<A>) -> Read<HeldIds> {
        let event = match object.event_ids() {
            Some(ids) => Some(ids.event_ids()),
            None => self.object_address(object)?,
        };
        Ok(HeldIds {
            event,
            held_child: object.child().get(),
        })
    }

    /// An MSAA object's identity string, `None` for one with none, or whose
    /// read failed.
    pub fn object_identity(&mut self, object: &MsaaObject<A>) -> Read<Option<Vec<u8>>> {
        match &object.0 {
            Form::Own { acquired, .. }
            | Form::Child {
                acquired: AcquiredChild::As(acquired),
                ..
            } => match acquired {
                Acquired::ByEvent(_) => self.read_identity(object.object()),
                Acquired::Reached(identity) => Ok(identity.clone()),
            },
            Form::Child {
                acquired: AcquiredChild::Of(_, identity),
                ..
            } => Ok(identity.clone()),
        }
    }

    /// The identity string `object` gives, read now: its query for
    /// `IAccIdentity`, then, when it has one, the string, each a call into
    /// the application, as NVDA's are
    /// (`nvda/source/IAccessibleHandler/__init__.py` 1110 to 1112). A
    /// failure is logged here, its taker, and is none, as NVDA's identity
    /// read takes a failure as none
    /// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 798 to 801). A
    /// replay's miss is passed on.
    fn read_identity(&mut self, object: &A::Object) -> Read<Option<Vec<u8>>> {
        let taken = "an MSAA identity read is no identity";
        if answered_or_none(self.api.query_identity(object), taken)? != Some(true) {
            return Ok(None);
        }
        Ok(answered_or_none(self.api.identity_string(object), taken)?.flatten())
    }

    /// The event ids an MSAA object's identity string names, `None` for
    /// none. Its object and child ids are its own where it names window 0,
    /// as NVDA's are (`NVDAObjects/IAccessible/__init__.py` 802 to 807).
    pub fn object_address(&mut self, object: &MsaaObject<A>) -> Read<Option<EventIds>> {
        let identity = self.object_identity(object)?;
        self.address_in(identity.as_ref())
    }

    /// The event ids that `identity` names.
    fn address_in(&mut self, identity: Option<&Vec<u8>>) -> Read<Option<EventIds>> {
        let Some(identity) = identity else {
            return Ok(None);
        };
        let (window, object, child) = match self.api.address_of(identity).map_err(Into::into)? {
            Ok(Some(address)) => address,
            Ok(None) => return Ok(None),
            // Taken as no address, as NVDA takes any failure of its read.
            Err(code) => {
                log::defect!(
                    Category::Msaa,
                    code,
                    "oleacc's services could not be made on a reader's thread"
                );
                return Ok(None);
            }
        };
        Ok(Some(EventIds {
            window: WindowHandle::new(window),
            object,
            child,
        }))
    }

    /// Whether two MSAA objects are the same, by their canonical
    /// `IUnknown`.
    pub fn same_object(&mut self, one: &MsaaObject<A>, other: &MsaaObject<A>) -> Read<bool> {
        let mut canonical = |object: &MsaaObject<A>| -> Read<_> {
            self.api.canonical(object.object()).map_err(Into::into)
        };
        Ok(match (canonical(one)?, canonical(other)?) {
            (Some(one), Some(other)) => one == other,
            _ => false,
        })
    }

    /// An MSAA object's field.
    pub fn field(&mut self, object: &MsaaObject<A>, field: Field) -> Call<Value> {
        match field {
            Field::Text(field) => {
                let read = self.api.text_field(object.object(), &field);
                let text = Self::msaa(read)?;
                Ok(text.map_or(Value::Absent, |text| Value::Text(text.lossy())))
            }
            Field::Role => {
                let read = self.api.role(object.object());
                answers::value(&Self::msaa(read)?)
            }
            Field::State => {
                let read = self.api.state(object.object());
                answers::value(&Self::msaa(read)?)
            }
            Field::Location => {
                let read = self.api.location(object.object());
                let (left, top, width, height) = Self::msaa(read)?;
                Ok(Value::I4s(vec![left, top, width, height]))
            }
        }
    }

    /// `role` of an object's `IAccessible2`.
    pub(crate) fn ia2_role(&mut self, ia2: &A::Ia2) -> Call<i32> {
        let read = self.api.ia2_role(ia2);
        Self::msaa(read)
    }

    /// `states` of an object's `IAccessible2`.
    pub(crate) fn ia2_states(&mut self, ia2: &A::Ia2) -> Call<i32> {
        let read = self.api.ia2_states(ia2);
        Self::msaa(read)
    }

    /// `groupPosition` of an object's `IAccessible2`: its level, the size of
    /// its group and its place in it, each 0 for none.
    pub(crate) fn ia2_group_position(&mut self, ia2: &A::Ia2) -> Call<(i32, i32, i32)> {
        let read = self.api.ia2_group_position(ia2);
        Ok(Self::msaa(read)?.unwrap_or_default())
    }

    /// `attributes` of an object's `IAccessible2`, as written.
    pub(crate) fn ia2_attributes(&mut self, ia2: &A::Ia2) -> Call<String> {
        let read = self.api.ia2_attributes(ia2);
        Self::msaa(read)
    }

    /// `object` at `child`, reached from another object, its identity read
    /// once.
    fn reached(&mut self, object: A::Object, child: i32) -> Read<MsaaObject<A>> {
        let identity = self.read_identity(&object)?;
        self.msaa_object(object, child, Acquired::Reached(identity))
    }

    /// The child `child` of `object`, reached from it: the object itself where a list
    /// names it among its own children.
    fn reached_child(&mut self, object: &MsaaObject<A>, child: i32) -> Read<MsaaObject<A>> {
        let made = self
            .api
            .with_child(object.object(), &child)
            .map_err(Into::into)?;
        let Form::Own {
            acquired: Acquired::ByEvent(ids),
            ..
        } = &object.0
        else {
            return self.reached(made, child);
        };
        match ChildId::from(child) {
            ChildId::Own => self.msaa_object(made, child, Acquired::ByEvent(*ids)),
            ChildId::Child(child) => {
                let identity = self.read_identity(&made)?;
                Ok(MsaaObject(Form::Child {
                    object: made,
                    child,
                    acquired: AcquiredChild::Of(*ids, identity),
                }))
            }
        }
    }

    /// What a step reached from `object`, as an object of its own.
    fn reach(
        &mut self,
        object: &MsaaObject<A>,
        reached: Reached<A::Object>,
    ) -> Read<Option<MsaaObject<A>>> {
        Ok(match reached {
            Reached::Nothing | Reached::Other => None,
            Reached::Child(child) => Some(self.reached_child(object, child)?),
            Reached::Object(reached) => Some(self.reached(reached, CHILDID_SELF)?),
        })
    }

    /// An MSAA object's parent.
    pub fn object_parent(&mut self, object: &MsaaObject<A>) -> Call<Option<MsaaObject<A>>> {
        let read = self.api.parent(object.object());
        match Self::msaa(read)? {
            Some(parent) => Ok(Some(self.reached(parent, CHILDID_SELF)?)),
            None => Ok(None),
        }
    }

    /// An MSAA object's children, as [`child_places`](Self::child_places) and
    /// [`children_at`](Self::children_at) give them.
    pub fn object_children(&mut self, object: &MsaaObject<A>) -> Call<Vec<MsaaObject<A>>> {
        let mut places = self.child_places(object)?;
        self.objects_at(object, &mut places, usize::MAX)
    }

    /// The places of an MSAA object's children, by its `accChildCount`. A count that
    /// failed in the application is none, as in NVDA's `_get_children`
    /// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 1372 to 1380). A
    /// simple child has none, since its object's children are its parent's.
    pub(crate) fn child_places(&mut self, object: &MsaaObject<A>) -> Call<ChildPlaces> {
        if object.child() != ChildId::Own {
            return Ok(ChildPlaces::of(0));
        }
        let count = self.child_count_or_none(object)?;
        // One below 0 is no count, and no children.
        Ok(ChildPlaces::of(usize::try_from(count).unwrap_or(0)))
    }

    /// The next children of `object`, `most` at most, at the first of `places`, which
    /// they are then taken from: one `AccessibleChildren`, or no call where no place is
    /// left. All of them asked for at once is NVDA's `accessibleChildren(ia, 0,
    /// ia.accChildCount)`. Each child costs a call into some applications, as in one
    /// made with Qt, so what looks at few of a long list asks for few.
    ///
    /// Fewer children than there are places for are kept as answered, end the list and
    /// are logged as handled.
    pub(crate) fn children_at(
        &mut self,
        object: &MsaaObject<A>,
        places: &mut ChildPlaces,
        most: usize,
    ) -> Call<Vec<Reached<A::Object>>> {
        let (start, count) = places.take(most);
        if count == 0 {
            return Ok(Vec::new());
        }
        // An `accChildCount` is an `i32`, so each place below one fits.
        let Ok(start) = i32::try_from(start) else {
            log::defect!(Category::Msaa, start, "a child's place does not fit an i32");
            return Err(CallError::Defect);
        };
        let read = self.api.children(object.object(), &start, &count);
        let children = Self::msaa(read)?;
        if children.len() < count {
            // An application laying itself out can answer fewer than it
            // counted, as Notepad's Open dialog does; NVDA's one read has
            // the same exposure, so the read is kept as it came.
            log::handled!(
                Category::Msaa,
                reported = count,
                obtained = children.len(),
                "AccessibleChildren answered fewer children than accChildCount"
            );
            *places = ChildPlaces::of(0);
        }
        Ok(children)
    }

    /// The same children, each as an object.
    pub(crate) fn objects_at(
        &mut self,
        object: &MsaaObject<A>,
        places: &mut ChildPlaces,
        most: usize,
    ) -> Call<Vec<MsaaObject<A>>> {
        let mut objects = Vec::new();
        for child in self.children_at(object, places, most)? {
            objects.extend(self.reach(object, child)?);
        }
        Ok(objects)
    }

    /// `child`, which `parent` listed, unless its `accState` alone tells that it is
    /// neither focused nor selected: NVDA reads a child's states after it has made an
    /// object of each (`nvda/source/NVDAObjects/IAccessible/qt.py` 28 to 32), and what
    /// else an object is asked for is no part of those two. A state that failed is none, as in
    /// NVDA. The own object of a window tells nothing of itself, since NVDA takes that
    /// window's client object for it (`NVDAObjects/IAccessible/__init__.py` 1398 to
    /// 1414), so a child that is an object is asked for its identity too. With it, its
    /// `accState`, `None` where that is no number.
    pub(crate) fn maybe_active_child(
        &mut self,
        parent: &MsaaObject<A>,
        child: Reached<A::Object>,
    ) -> Call<Option<(MsaaObject<A>, Option<i32>)>> {
        let made;
        let (object, own) = match &child {
            Reached::Nothing | Reached::Other => return Ok(None),
            Reached::Child(id) => {
                let with_child = self.api.with_child(parent.object(), id);
                let with_child: Read<_> = with_child.map_err(Into::into);
                made = with_child?;
                (&made, None)
            }
            Reached::Object(object) => (object, Some(object)),
        };
        let state = self.api.state(object);
        let state = Self::answered(state, "a failed accState is no states")?;
        let state = match state.map(|raw| answers::value(&raw)) {
            Some(Ok(Value::I4(bits))) => Some(bits),
            Some(_) | None => None,
        };
        let states = state.map_or_else(StateSet::default, states_of_msaa);
        if states.contains(State::Focused) || states.contains(State::Selected) {
            return Ok(self.reach(parent, child)?.map(|object| (object, state)));
        }
        let Some(object) = own else {
            return Ok(None);
        };
        let identity = self.read_identity(object)?;
        let is_window = self.address_in(identity.as_ref())?.is_some_and(|ids| {
            ids.object == objid::WINDOW && ids.child == CHILDID_SELF && ids.window.is_some()
        });
        if !is_window {
            return Ok(None);
        }
        let object = object.clone();
        let object = self.msaa_object(object, CHILDID_SELF, Acquired::Reached(identity))?;
        Ok(Some((object, state)))
    }

    /// An MSAA object's `accChildCount` as NVDA's child reads take it: one
    /// that failed in the application is none, as NVDA's `COMError` gives
    /// 0, but one refused or missed is no fact about it.
    fn child_count_or_none(&mut self, object: &MsaaObject<A>) -> Call<i32> {
        let read = self.api.child_count(object.object());
        let count = Self::answered(read, "a failed MSAA child count is no children")?;
        Ok(count.unwrap_or(0))
    }

    /// How many children an MSAA object has.
    pub fn object_child_count(&mut self, object: &MsaaObject<A>) -> Call<i32> {
        let read = self.api.child_count(object.object());
        Self::msaa(read)
    }

    /// The object with the focus inside an MSAA object.
    pub fn object_focus(&mut self, object: &MsaaObject<A>) -> Call<Option<MsaaObject<A>>> {
        let read = self.api.focus(object.object());
        Ok(match Self::msaa(read)? {
            // The object itself has the focus.
            Reached::Child(CHILDID_SELF) => Some(object.clone()),
            reached @ (Reached::Nothing
            | Reached::Child(_)
            | Reached::Object(_)
            | Reached::Other) => self.reach(object, reached)?,
        })
    }

    /// Whether an MSAA object names something but itself as having the focus.
    pub fn object_focus_inside(&mut self, object: &MsaaObject<A>) -> Call<bool> {
        let read = self.api.focus(object.object());
        Ok(match Self::msaa(read)? {
            Reached::Nothing | Reached::Child(CHILDID_SELF) => false,
            Reached::Child(_) | Reached::Object(_) | Reached::Other => true,
        })
    }

    /// The child an MSAA object names as `which`, `None` when it names none or
    /// itself.
    pub fn object_named_child(
        &mut self,
        object: &MsaaObject<A>,
        which: NamedChild,
    ) -> Call<Option<MsaaObject<A>>> {
        let read = match which {
            NamedChild::Focused => self.api.focus(object.object()),
            NamedChild::Selected => self.api.selected_child(object.object()),
        };
        Ok(match Self::msaa(read)? {
            Reached::Child(CHILDID_SELF) => None,
            reached @ (Reached::Nothing
            | Reached::Child(_)
            | Reached::Object(_)
            | Reached::Other) => self.reach(object, reached)?,
        })
    }

    /// A step from an MSAA object. A call that failed in the application
    /// names nothing, as NVDA's `accNavigate` and `accessibleChildren` take
    /// it (`nvda/source/IAccessibleHandler/__init__.py` 380 to 387 and 493
    /// to 499), and so does the number 0.
    pub fn object_step(
        &mut self,
        object: &MsaaObject<A>,
        step: Step,
    ) -> Call<Stepped<MsaaObject<A>>> {
        let reached = match step {
            Step::Navigate(direction) => {
                let read = self.api.navigate(object.object(), &direction);
                Self::answered(read, "a failed accNavigate names nothing")?
                    .unwrap_or(Reached::Nothing)
            }
            // NVDA's `accessibleChildren(obj, 0, 1)`.
            Step::FirstOfChildren => self.only_child(object, 0)?,
            Step::LastOfChildren => {
                // NVDA's `accChildCount`, then `accessibleChildren` from
                // the last place for one.
                let count = self.child_count_or_none(object)?;
                match count.checked_sub(1).filter(|last| *last >= 0) {
                    Some(last) => self.only_child(object, last)?,
                    None => Reached::Nothing,
                }
            }
        };
        Ok(match reached {
            Reached::Nothing | Reached::Other | Reached::Child(CHILDID_SELF) => Stepped::Nothing,
            Reached::Child(child) => Stepped::Child(child),
            Reached::Object(reached) => Stepped::Object(self.reached(reached, CHILDID_SELF)?),
        })
    }

    /// The one child `AccessibleChildren` gives from place `start`, nothing
    /// for none.
    fn only_child(&mut self, object: &MsaaObject<A>, start: i32) -> Call<Reached<A::Object>> {
        let read = self.api.children(object.object(), &start, &1);
        let children = Self::answered(read, "a failed AccessibleChildren names nothing")?;
        // No child at that place, as NVDA's empty list, is nothing too.
        let first = children.and_then(|children| children.into_iter().next());
        Ok(first.unwrap_or(Reached::Nothing))
    }

    /// What a call of a step answered, none for one that failed in the
    /// application, which is logged here as `taken`; one refused or missed is no
    /// fact about it.
    fn answered<T>(
        read: Result<Result<T, i32>, Unmade<A::Miss>>,
        taken: &'static str,
    ) -> Call<Option<T>> {
        match read {
            Ok(Ok(answer)) => Ok(Some(answer)),
            Ok(Err(code)) => {
                answers::failure(Api::Msaa, code).log_taken(taken);
                Ok(None)
            }
            Err(unmade) => Err(unmade_error(unmade)),
        }
    }

    /// The MSAA object `object`'s `IAccessible` names at child id `child`,
    /// as NVDA makes an object of another's `IAccessible` and a child id:
    /// no call into the application.
    pub fn object_child(&mut self, object: &MsaaObject<A>, child: i32) -> Read<MsaaObject<A>> {
        let made = self
            .api
            .with_child(object.object(), &child)
            .map_err(Into::into)?;
        if let Some(ids) = object.event_ids() {
            let acquired = Acquired::ByEvent(MsaaIds { child, ..ids });
            return self.msaa_object(made, child, acquired);
        }
        match &object.0 {
            Form::Child {
                acquired: AcquiredChild::Of(ids, _),
                ..
            } if child == CHILDID_SELF => self.msaa_object(made, child, Acquired::ByEvent(*ids)),
            Form::Own { .. } | Form::Child { .. } => self.reached(made, child),
        }
    }
}
