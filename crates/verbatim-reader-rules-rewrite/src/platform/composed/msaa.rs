//! MSAA's compositions: an object by its kind and child, its identity, and the
//! way from one object to another.

use std::fmt::{self, Debug};
use std::num::NonZeroI32;

use verbatim_log::{self as log, Category};
use verbatim_model::WindowHandle;
use verbatim_model::objects::{EventIds, HeldIds, MsaaIds};
use verbatim_protocol::peer::AppFailure;
use verbatim_windows_calls::api::msaa::{IntegerMessage, Reached, TextField};
use verbatim_windows_calls::api::{Missed, Objects, Unmade, WindowsApi};

use super::{Acquired, Apis, CHILDID_SELF, Platform, missed, unmade_error};
use crate::answers::{self, Api};
use crate::platform::{Call, CallError, CallErrorExt as _, Field, GoneBy, Step, Stepped, Value};

/// An MSAA object, plain or `IAccessible2`, with how it was acquired. Only
/// [`Platform::msaa_object`] makes one from a call's answer, which asks for
/// `IAccessible2` once, of an object at its own child id.
pub struct MsaaObject<A: Objects> {
    kind: MsaaKind<A>,
    acquired: Acquired,
}

/// What an MSAA object is: a plain one at a child id, or an `IAccessible2`
/// one, which is always the object itself, as NVDA asks for `IAccessible2`
/// only at `CHILDID_SELF` (#2558, `normalizeIAccessible`,
/// `nvda/source/IAccessibleHandler/__init__.py` 335 to 337). A plain object
/// is written at any child id:
///
/// ```
/// use std::num::NonZeroI32;
/// use verbatim_reader_rules_rewrite::platform::{ChildId, MsaaKind};
/// use verbatim_windows_calls::api::Replayed;
/// use verbatim_windows_calls::object::ObjectId;
///
/// fn at_child(object: ObjectId, child: NonZeroI32) -> MsaaKind<Replayed<()>> {
///     MsaaKind::Plain { object, child: ChildId::Child(child) }
/// }
/// ```
///
/// An `IAccessible2` object at a simple child cannot be:
///
/// ```compile_fail,E0559
/// use std::num::NonZeroI32;
/// use verbatim_reader_rules_rewrite::platform::{ChildId, MsaaKind};
/// use verbatim_windows_calls::api::Replayed;
/// use verbatim_windows_calls::object::ObjectId;
///
/// fn at_child(object: ObjectId, ia2: ObjectId, child: NonZeroI32) -> MsaaKind<Replayed<()>> {
///     MsaaKind::Ia2 { object, ia2, child: ChildId::Child(child) }
/// }
/// ```
pub enum MsaaKind<A: Objects> {
    /// A plain MSAA object, at a child id.
    Plain {
        /// Its `IAccessible`.
        object: A::Object,
        /// The child id its reads address.
        child: ChildId,
    },
    /// An `IAccessible2` object, at its own child id.
    Ia2 {
        /// Its `IAccessible`, which every MSAA call takes.
        object: A::Object,
        /// Its `IAccessible2`, which only an `IAccessible2` call takes.
        ia2: A::Ia2,
    },
}

/// The child id an MSAA object's reads address. MSAA's `CHILDID_SELF`, 0,
/// is its own variant, so that no 0 stands for a child:
///
/// ```compile_fail,E0308
/// use verbatim_reader_rules_rewrite::platform::ChildId;
///
/// let _ = ChildId::Child(0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

#[cfg(test)]
impl<A: Objects> MsaaObject<A> {
    /// An object as a test holds it, at its held child id, plain: by an
    /// event's ids; reached with the identity `identity`, for ids that name
    /// no window, which no event has; or reached with none.
    pub(crate) fn held(object: A::Object, held: HeldIds, identity: Vec<u8>) -> Self {
        let acquired = match held.event.map(EventIds::msaa_ids) {
            Some(Some(ids)) => Acquired::ByEvent(ids),
            Some(None) => Acquired::Reached(Some(identity)),
            None => Acquired::Reached(None),
        };
        Self {
            kind: MsaaKind::Plain {
                object,
                child: ChildId::from(held.held_child),
            },
            acquired,
        }
    }
}

impl<A: Objects> MsaaObject<A> {
    /// Its `IAccessible`, which every MSAA call takes.
    pub(super) const fn object(&self) -> &A::Object {
        match &self.kind {
            MsaaKind::Plain { object, .. } | MsaaKind::Ia2 { object, .. } => object,
        }
    }

    /// The child id its reads address.
    pub(crate) const fn child(&self) -> ChildId {
        match &self.kind {
            MsaaKind::Plain { child, .. } => *child,
            MsaaKind::Ia2 { .. } => ChildId::Own,
        }
    }

    /// Whether it is an `IAccessible2` object.
    pub(crate) const fn is_ia2(&self) -> bool {
        matches!(self.kind, MsaaKind::Ia2 { .. })
    }

    /// The same `IAccessible`, made at `child` with no call: a plain object
    /// at a simple child, or this object itself at its own.
    fn at(&self, child: ChildId) -> MsaaKind<A> {
        let object = self.object().clone();
        match (child, &self.kind) {
            (ChildId::Own, MsaaKind::Ia2 { ia2, .. }) => MsaaKind::Ia2 {
                object,
                ia2: ia2.clone(),
            },
            (ChildId::Own | ChildId::Child(_), MsaaKind::Plain { .. } | MsaaKind::Ia2 { .. }) => {
                MsaaKind::Plain { object, child }
            }
        }
    }
}

impl<A: Objects> Clone for MsaaKind<A> {
    fn clone(&self) -> Self {
        match self {
            Self::Plain { object, child } => Self::Plain {
                object: object.clone(),
                child: *child,
            },
            Self::Ia2 { object, ia2 } => Self::Ia2 {
                object: object.clone(),
                ia2: ia2.clone(),
            },
        }
    }
}

impl<A: Objects> Debug for MsaaKind<A> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Plain { object, child } => formatter
                .debug_struct("Plain")
                .field("object", object)
                .field("child", child)
                .finish(),
            Self::Ia2 { object, ia2 } => formatter
                .debug_struct("Ia2")
                .field("object", object)
                .field("ia2", ia2)
                .finish(),
        }
    }
}

impl<A: Objects> Clone for MsaaObject<A> {
    fn clone(&self) -> Self {
        Self {
            kind: self.kind.clone(),
            acquired: self.acquired.clone(),
        }
    }
}

impl<A: Objects> Debug for MsaaObject<A> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MsaaObject")
            .field("kind", &self.kind)
            .field("acquired", &self.acquired)
            .finish()
    }
}

/// An MSAA object is written in a hand-off's content as its API object
/// (`docs/design/recording.md`, section 3.3).
impl<A: Objects> serde::Serialize for MsaaObject<A>
where
    A::Object: serde::Serialize,
{
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.object().serialize(serializer)
    }
}

impl<A: Apis> MsaaObject<A> {
    /// The event ids it was acquired by, its own address with no call;
    /// `None` for one reached from another object.
    pub(crate) const fn event_ids(&self) -> Option<MsaaIds> {
        match &self.acquired {
            Acquired::ByEvent(ids) => Some(*ids),
            Acquired::Reached(_) => None,
        }
    }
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
        match self.api.send_message(&window, &sent, &w, &l) {
            Ok(Ok(answer)) => i64::try_from(answer).map_err(|error| {
                log::defect!(Category::Msaa, answer, %error,
                    "a window message's answer does not fit an i64");
                CallError::Defect
            }),
            Ok(Err(code)) => match self.api.is_window(&window) {
                Ok(true) => Err(CallError::Failed(AppFailure::of_code(code))),
                Ok(false) => Err(CallError::Gone(GoneBy::Check)),
                Err(miss) => Err(missed(miss)),
            },
            Err(unmade) => Err(unmade_error(unmade)),
        }
    }

    /// The MSAA object an event's ids name.
    pub fn object(&mut self, ids: MsaaIds) -> Call<MsaaObject<A>> {
        let read = self
            .api
            .object_from_event(&ids.window, &ids.object, &ids.child);
        let (object, child) = Self::msaa(read)?;
        Ok(self.msaa_object(object, ChildId::from(child), Acquired::ByEvent(ids)))
    }

    /// The one constructor of an MSAA object from a call's answer: `object`
    /// at `child`, acquired as `acquired`. An object at its own child id is
    /// asked for its `IAccessible2`, as NVDA's `normalizeIAccessible` asks
    /// (`nvda/source/IAccessibleHandler/__init__.py` 326 to 348); a simple
    /// child is never asked (#2558). A failed, refused or missed ask, or a
    /// null answer, is no `IAccessible2`, as NVDA's bare `except` takes
    /// any failure (340 to 346).
    fn msaa_object(
        &mut self,
        object: A::Object,
        child: ChildId,
        acquired: Acquired,
    ) -> MsaaObject<A> {
        let kind = match child {
            ChildId::Child(_) => MsaaKind::Plain { object, child },
            ChildId::Own => match self.ia2_of(&object) {
                Some(ia2) => MsaaKind::Ia2 { object, ia2 },
                None => MsaaKind::Plain { object, child },
            },
        };
        MsaaObject { kind, acquired }
    }

    /// `object`'s `IAccessible2`, none for none or for an ask that failed,
    /// which is logged here, its taker.
    fn ia2_of(&mut self, object: &A::Object) -> Option<A::Ia2> {
        match self.api.ia2_of(object) {
            Ok(Ok(ia2)) => ia2,
            Ok(Err(code)) => {
                answers::failure(Api::Msaa, code)
                    .log_taken("a failed IAccessible2 ask is no IAccessible2");
                None
            }
            Err(Unmade::Refused) => {
                CallError::Refused.log_taken("a refused IAccessible2 ask is no IAccessible2");
                None
            }
            Err(Unmade::Missed(miss)) => {
                let Missed = miss.into();
                None
            }
        }
    }

    /// The window an MSAA object is in.
    pub fn object_window(&mut self, object: &MsaaObject<A>) -> Call<WindowHandle> {
        let read = self.api.window_of(object.object());
        // An object that names no window is one no reader can place.
        Self::msaa(read)?.ok_or(CallError::Failed(AppFailure::Unreadable))
    }

    /// An MSAA object's event ids and the child id it holds.
    pub fn object_ids(&mut self, object: &MsaaObject<A>) -> HeldIds {
        let event = match &object.acquired {
            Acquired::ByEvent(ids) => Some(ids.event_ids()),
            Acquired::Reached(_) => self.object_address(object),
        };
        HeldIds {
            event,
            held_child: object.child().get(),
        }
    }

    /// An MSAA object's identity string, `None` for one with none, or whose
    /// read failed.
    pub fn object_identity(&mut self, object: &MsaaObject<A>) -> Option<Vec<u8>> {
        match &object.acquired {
            Acquired::ByEvent(_) => self.read_identity(object.object()),
            Acquired::Reached(identity) => identity.clone(),
        }
    }

    /// The identity string `object` gives, read now: its query for
    /// `IAccIdentity`, then, when it has one, the string, each a call into
    /// the application, as NVDA's are
    /// (`nvda/source/IAccessibleHandler/__init__.py` 1110 to 1112). A
    /// failure is logged here, its taker, and is none, as NVDA's identity
    /// read takes a failure as none
    /// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 798 to 801). A
    /// miss answers none.
    fn read_identity(&mut self, object: &A::Object) -> Option<Vec<u8>> {
        match self.api.query_identity(object) {
            Ok(Ok(true)) => {}
            Ok(Ok(false)) => return None,
            Ok(Err(code)) => {
                answers::failure(Api::Msaa, code).log_taken("an MSAA identity read is no identity");
                return None;
            }
            Err(Unmade::Refused) => {
                CallError::Refused.log_taken("an MSAA identity read is no identity");
                return None;
            }
            Err(Unmade::Missed(miss)) => {
                let Missed = miss.into();
                return None;
            }
        }
        match self.api.identity_string(object) {
            Ok(Ok(identity)) => identity,
            Ok(Err(code)) => {
                answers::failure(Api::Msaa, code).log_taken("an MSAA identity read is no identity");
                None
            }
            Err(Unmade::Refused) => {
                CallError::Refused.log_taken("an MSAA identity read is no identity");
                None
            }
            Err(Unmade::Missed(miss)) => {
                let Missed = miss.into();
                None
            }
        }
    }

    /// The event ids an MSAA object's identity string names, `None` for
    /// none. Its object and child ids are its own where it names window 0,
    /// as NVDA's are (`NVDAObjects/IAccessible/__init__.py` 802 to 807). A
    /// miss answers none.
    pub fn object_address(&mut self, object: &MsaaObject<A>) -> Option<EventIds> {
        let identity = self.object_identity(object)?;
        let (window, object, child) = match self.api.address_of(&identity) {
            Ok(Ok(address)) => address?,
            // Taken as no address, as NVDA takes any failure of its read.
            Ok(Err(code)) => {
                log::defect!(
                    Category::Msaa,
                    code,
                    "oleacc's services could not be made on a reader's thread"
                );
                return None;
            }
            Err(miss) => {
                let Missed = miss.into();
                return None;
            }
        };
        Some(EventIds {
            window: WindowHandle::new(window),
            object,
            child,
        })
    }

    /// Whether two MSAA objects are the same, by their canonical
    /// `IUnknown`. A miss answers that they are not.
    pub fn same_object(&mut self, one: &MsaaObject<A>, other: &MsaaObject<A>) -> bool {
        let mut canonical = |object: &MsaaObject<A>| match self.api.canonical(object.object()) {
            Ok(address) => address,
            Err(miss) => {
                let Missed = miss.into();
                None
            }
        };
        match (canonical(one), canonical(other)) {
            (Some(one), Some(other)) => one == other,
            _ => false,
        }
    }

    /// An MSAA object's field.
    pub fn field(&mut self, object: &MsaaObject<A>, field: Field) -> Call<Value> {
        let text = |platform: &mut Self, field| {
            let read = platform.api.text_field(object.object(), &field);
            Ok(Value::Text(Self::msaa(read)?.lossy()))
        };
        match field {
            Field::Name => text(self, TextField::Name),
            Field::Value => text(self, TextField::Value),
            Field::Description => text(self, TextField::Description),
            Field::Shortcut => text(self, TextField::Shortcut),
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

    /// `object` at `child`, reached from another object, its identity read
    /// once.
    fn reached(&mut self, object: A::Object, child: ChildId) -> MsaaObject<A> {
        let identity = self.read_identity(&object);
        self.msaa_object(object, child, Acquired::Reached(identity))
    }

    /// The child `child` of `object`, reached from it.
    fn reached_child(&mut self, object: &MsaaObject<A>, child: i32) -> MsaaObject<A> {
        match self.api.with_child(object.object(), &child) {
            Ok(made) => self.reached(made, ChildId::from(child)),
            Err(miss) => miss_as_child(object, child, miss),
        }
    }

    /// What a step reached from `object`, as an object of its own.
    fn reach(
        &mut self,
        object: &MsaaObject<A>,
        reached: Reached<A::Object>,
    ) -> Option<MsaaObject<A>> {
        match reached {
            Reached::Nothing | Reached::Other => None,
            Reached::Child(child) => Some(self.reached_child(object, child)),
            Reached::Object(reached) => Some(self.reached(reached, ChildId::Own)),
        }
    }

    /// An MSAA object's parent.
    pub fn object_parent(&mut self, object: &MsaaObject<A>) -> Call<Option<MsaaObject<A>>> {
        let read = self.api.parent(object.object());
        Ok(Self::msaa(read)?.map(|parent| self.reached(parent, ChildId::Own)))
    }

    /// An MSAA object's children: `accChildCount`, then, for a count above
    /// zero, `AccessibleChildren` of that many from the first, as NVDA's
    /// `accessibleChildren(ia, 0, ia.accChildCount)`. A count that failed
    /// in the application is none, as in NVDA's `_get_children`
    /// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 1372 to 1380). A
    /// simple child has none, since its object's children are its parent's.
    pub fn object_children(&mut self, object: &MsaaObject<A>) -> Call<Vec<MsaaObject<A>>> {
        if object.child() != ChildId::Own {
            return Ok(Vec::new());
        }
        // A count of zero or below names no child, so nothing is asked.
        let Some(count) = usize::try_from(self.child_count_or_none(object)?)
            .ok()
            .filter(|count| *count > 0)
        else {
            return Ok(Vec::new());
        };
        let read = self.api.children(object.object(), &0, &count);
        let children = Self::msaa(read)?;
        Ok(children
            .into_iter()
            .filter_map(|child| self.reach(object, child))
            .collect())
    }

    /// An MSAA object's `accChildCount` as NVDA's child reads take it: one
    /// that failed in the application is none, as NVDA's `COMError` gives
    /// 0, but one refused or missed is no fact about it.
    fn child_count_or_none(&mut self, object: &MsaaObject<A>) -> Call<i32> {
        match self.api.child_count(object.object()) {
            Ok(Ok(count)) => Ok(count),
            Ok(Err(code)) => {
                answers::failure(Api::Msaa, code)
                    .log_taken("a failed MSAA child count is no children");
                Ok(0)
            }
            Err(unmade) => Err(unmade_error(unmade)),
        }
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
            | Reached::Other) => self.reach(object, reached),
        })
    }

    /// A step from an MSAA object.
    pub fn object_step(
        &mut self,
        object: &MsaaObject<A>,
        step: Step,
    ) -> Call<Stepped<MsaaObject<A>>> {
        let reached = match step {
            Step::Navigate(direction) => {
                let read = self.api.navigate(object.object(), &direction);
                Self::msaa(read)?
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
            Reached::Nothing | Reached::Other => Stepped::Nothing,
            Reached::Child(child) => Stepped::Child(child),
            Reached::Object(reached) => Stepped::Object(self.reached(reached, ChildId::Own)),
        })
    }

    /// The one child `AccessibleChildren` gives from place `start`, nothing
    /// for none.
    fn only_child(&mut self, object: &MsaaObject<A>, start: i32) -> Call<Reached<A::Object>> {
        let read = self.api.children(object.object(), &start, &1);
        Ok(match Self::msaa(read)?.into_iter().next() {
            Some(child) => child,
            // No child at that place, as NVDA's empty list.
            None => Reached::Nothing,
        })
    }

    /// The MSAA object `object`'s `IAccessible` names at child id `child`,
    /// as NVDA makes an object of another's `IAccessible` and a child id:
    /// no call into the application.
    pub fn object_child(&mut self, object: &MsaaObject<A>, child: i32) -> MsaaObject<A> {
        let made = match self.api.with_child(object.object(), &child) {
            Ok(made) => made,
            Err(miss) => return miss_as_child(object, child, miss),
        };
        match &object.acquired {
            Acquired::ByEvent(ids) => {
                let acquired = Acquired::ByEvent(MsaaIds { child, ..*ids });
                self.msaa_object(made, ChildId::from(child), acquired)
            }
            Acquired::Reached(_) => self.reached(made, ChildId::from(child)),
        }
    }
}

/// A miss of an object at another child id, answered with the object
/// itself at that child id, so the replay runs on.
fn miss_as_child<A: Apis>(object: &MsaaObject<A>, child: i32, miss: A::Miss) -> MsaaObject<A> {
    let Missed = miss.into();
    MsaaObject {
        kind: object.at(ChildId::from(child)),
        acquired: object.acquired.clone(),
    }
}
