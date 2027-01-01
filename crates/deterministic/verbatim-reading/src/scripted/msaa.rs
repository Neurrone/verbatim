//! The answers a test scripts for MSAA's and `IAccessible2`'s calls.

use verbatim_model::WindowHandle;
use verbatim_model::objects::{CHILDID_SELF, EventIds, HeldIds, MsaaIds};
use verbatim_protocol::peer::AppFailure;
use verbatim_windows_calls::api::Call;
use verbatim_windows_calls::api::msaa::{Ia2Call, MsaaCall, Reached};
use verbatim_windows_calls::object::ObjectId;
use verbatim_windows_calls::utf16::Utf16;

use super::{By, Script, key, raw};
use crate::platform::{Call as Answer, CallError, Field, Step, Stepped, Value};

impl Script {
    /// How many times the object of `window` at `object` was fetched.
    #[track_caller]
    pub(crate) fn fetches(&self, window: WindowHandle, object: i32) -> usize {
        self.times(MsaaCall::ObjectFromEvent {
            window,
            object,
            child: CHILDID_SELF,
        })
    }

    /// The MSAA object an event's ids name.
    #[track_caller]
    pub(crate) fn object(&mut self, ids: MsaaIds, answer: Answer<ObjectId>) -> &mut Self {
        let MsaaIds {
            window,
            object,
            child,
        } = ids;
        let fact = self.fact(format!(
            "object({}, {object}, {child}): {answer:?}",
            window.get()
        ));
        let call = Call::Msaa(MsaaCall::ObjectFromEvent {
            window,
            object,
            child,
        });
        let made = answer.as_ref().ok().copied();
        let answer = answer.map(|object| {
            let id = object;
            let held = self
                .held
                .get(&id)
                .map_or(child, |(held, _)| held.held_child);
            (id, held)
        });
        let answer = Self::result(By::Msaa, answer);
        self.put(fact, &call, &answer);
        if let Some(made) = made {
            self.by_event.insert(made, key(&call));
            if let Some((held, fact)) = self.held.get(&made).copied() {
                self.hold(made, held.held_child, fact);
            }
        }
        self
    }

    /// `object`'s `IAccessible2`: none for a plain object, which is what
    /// an object not so scripted answers.
    #[track_caller]
    pub(crate) fn ia2(&mut self, object: ObjectId, answer: Answer<Option<ObjectId>>) -> &mut Self {
        let fact = self.fact(format!("ia2({object:?}): {answer:?}"));
        let answer = Self::result(By::Msaa, answer);
        let call = Call::Msaa(MsaaCall::Ia2Of { object });
        self.put(fact, &call, &answer);
        self
    }

    /// The answer of a call of an object's `IAccessible2`.
    #[track_caller]
    pub(crate) fn ia2_answers<T: serde::Serialize + std::fmt::Debug>(
        &mut self,
        call: Ia2Call,
        answer: Answer<T>,
    ) -> &mut Self {
        let fact = self.fact(format!("{call:?}: {answer:?}"));
        let answer = Self::result(By::Msaa, answer);
        self.put(fact, &Call::Ia2(call), &answer);
        self
    }

    /// The window `object` is in.
    #[track_caller]
    pub(crate) fn object_window(
        &mut self,
        object: ObjectId,
        answer: Answer<WindowHandle>,
    ) -> &mut Self {
        let fact = self.fact(format!("object_window({object:?}): {answer:?}"));
        let answer = Self::result(By::Msaa, answer.map(isize::from));
        let call = Call::Msaa(MsaaCall::WindowOf { object });
        self.put(fact, &call, &answer);
        self
    }

    /// `object`'s identity string.
    #[track_caller]
    pub(crate) fn object_identity(
        &mut self,
        object: ObjectId,
        answer: Option<Vec<u8>>,
    ) -> &mut Self {
        let fact = self.fact(format!("object_identity({object:?}): {answer:?}"));
        let query = Call::Msaa(MsaaCall::QueryIdentity { object });
        self.put(fact, &query, &Ok::<_, i32>(true));
        let call = Call::Msaa(MsaaCall::IdentityString { object });
        self.put(fact, &call, &Ok::<_, i32>(answer));
        self
    }

    /// The event ids `object`'s identity names.
    #[track_caller]
    pub(crate) fn object_address(
        &mut self,
        object: ObjectId,
        answer: Option<impl Into<EventIds>>,
    ) -> &mut Self {
        let answer = answer.map(Into::into);
        let said = format!("object_address({object:?}): {answer:?}");
        // No address is what an object with no identity has, with no call.
        let fact = if answer.is_some() {
            self.fact(said)
        } else {
            self.world_fact(said)
        };
        self.address(fact, object, answer, false);
        self
    }

    /// Answers `object`'s identity and the address it names, by fact
    /// `fact`; `soft` when another fact may answer them instead.
    #[track_caller]
    fn address(&mut self, fact: usize, object: ObjectId, answer: Option<EventIds>, soft: bool) {
        let identity = self.identity_of(object);
        let query = Call::Msaa(MsaaCall::QueryIdentity { object });
        let call = Call::Msaa(MsaaCall::IdentityString { object });
        let address = answer.map(|ids| (ids.window.map_or(0, isize::from), ids.object, ids.child));
        let named = Call::Msaa(MsaaCall::AddressOf {
            identity: identity.clone(),
        });
        self.enter(fact, &query, &Ok::<_, i32>(true), soft);
        self.enter(fact, &call, &Ok::<_, i32>(Some(identity)), soft);
        self.enter(fact, &named, &Ok::<_, i32>(address), soft);
    }

    /// `object`'s held ids: for an object an event's ids made, the child id
    /// it is held by; for one reached from another, also its identity's
    /// address.
    #[track_caller]
    pub(crate) fn object_ids(&mut self, object: ObjectId, answer: HeldIds) -> &mut Self {
        // The platform holds an object's ids, and reads them by a call only
        // for one reached from another whose identity names an address:
        // a fact of the world, which no call need read.
        let fact = self.world_fact(format!("object_ids({object:?}): {answer:?}"));
        let id = object;
        self.held.insert(id, (answer, fact));
        self.hold(id, answer.held_child, fact);
        if answer.event.is_some() {
            self.address(fact, object, answer.event, true);
        }
        self
    }

    /// Whether `one` and `other` are the same object, by their canonical
    /// addresses.
    #[track_caller]
    pub(crate) fn same_object(&mut self, one: ObjectId, other: ObjectId, same: bool) -> &mut Self {
        let fact = self.fact(format!("same_object({one:?}, {other:?}): {same}"));
        let address = |object: ObjectId| usize::try_from(object.n.get()).ok();
        let first = address(one);
        let second = if same { first } else { address(other) };
        let call = |named: ObjectId| Call::Msaa(MsaaCall::Canonical { object: named });
        self.put(fact, &call(one), &first);
        self.put(fact, &call(other), &second);
        self
    }

    /// `object`'s `field`.
    #[track_caller]
    pub(crate) fn field(
        &mut self,
        object: ObjectId,
        field: Field,
        answer: Answer<Value>,
    ) -> &mut Self {
        let fact = self.fact(format!("field({object:?}, {field:?}): {answer:?}"));
        match field {
            Field::Text(field) => {
                let as_text = |value: Value| match value {
                    Value::Text(text) => Some(Utf16::from(text.as_str())),
                    Value::Absent => None,
                    other @ (Value::Bool(_)
                    | Value::I4(_)
                    | Value::R8(_)
                    | Value::I4s(_)
                    | Value::R8s(_)
                    | Value::Mixed) => panic!("a text field scripted as {other:?}"),
                };
                let answer = Self::result(By::Msaa, answer.map(as_text));
                let call = Call::Msaa(MsaaCall::TextField { object, field });
                self.put(fact, &call, &answer);
            }
            Field::Role | Field::State => {
                let answer = Self::result(By::Msaa, answer.map(|value| raw(&value)));
                let call = if field == Field::Role {
                    MsaaCall::Role { object }
                } else {
                    MsaaCall::State { object }
                };
                self.put(fact, &Call::Msaa(call), &answer);
            }
            Field::Location => {
                let answer = answer.map(|value| match value {
                    Value::I4s(edges) => match edges.as_slice() {
                        [left, top, width, height] => (*left, *top, *width, *height),
                        _ => panic!("a location of {edges:?}"),
                    },
                    other @ (Value::Absent
                    | Value::Bool(_)
                    | Value::I4(_)
                    | Value::R8(_)
                    | Value::Text(_)
                    | Value::R8s(_)
                    | Value::Mixed) => panic!("a location scripted as {other:?}"),
                });
                let answer = Self::result(By::Msaa, answer);
                self.put(fact, &Call::Msaa(MsaaCall::Location { object }), &answer);
            }
        }
        self
    }

    /// `object` told to take the focus.
    #[track_caller]
    pub(crate) fn take_focus(&mut self, object: ObjectId, answer: Answer<()>) -> &mut Self {
        let fact = self.fact(format!("take_focus({object:?}): {answer:?}"));
        let answer = Self::result(By::Msaa, answer);
        self.put(fact, &Call::Msaa(MsaaCall::TakeFocus { object }), &answer);
        self
    }

    /// `object`'s parent.
    #[track_caller]
    pub(crate) fn object_parent(
        &mut self,
        object: ObjectId,
        answer: Answer<Option<ObjectId>>,
    ) -> &mut Self {
        let fact = self.fact(format!("object_parent({object:?}): {answer:?}"));
        let answer = Self::result(By::Msaa, answer);
        let call = Call::Msaa(MsaaCall::Parent { object });
        self.put(fact, &call, &answer);
        self
    }

    /// `object`'s children.
    #[track_caller]
    pub(crate) fn object_children(
        &mut self,
        object: ObjectId,
        answer: Answer<Vec<ObjectId>>,
    ) -> &mut Self {
        let fact = self.fact(format!("object_children({object:?}): {answer:?}"));
        // The count, then the children of a count above zero: a failure is
        // the count's.
        let count = answer.as_ref().map(Vec::len).map_err(|error| *error);
        let count_answer =
            count.map(|count| i32::try_from(count).unwrap_or_else(|_| panic!("{count} children")));
        let count_call = Call::Msaa(MsaaCall::ChildCount { object });
        self.put(fact, &count_call, &Self::result(By::Msaa, count_answer));
        if let Ok(children) = answer
            && !children.is_empty()
        {
            let reached: Vec<_> = children
                .iter()
                .map(|child| self.reach(object, *child))
                .collect();
            let call = Call::Msaa(MsaaCall::Children {
                object,
                start: 0,
                count: children.len(),
            });
            self.put(fact, &call, &Ok::<_, i32>(reached));
        }
        self
    }

    /// `object`'s children from place `start`, `AccessibleChildren` asked for as many as
    /// each of `parts` holds, or as a part that fails says, from where the last ended.
    #[track_caller]
    pub(crate) fn object_children_in_parts(
        &mut self,
        object: ObjectId,
        mut start: i32,
        parts: Vec<Result<Vec<ObjectId>, usize>>,
    ) -> &mut Self {
        for part in parts {
            let fact = self.fact(format!("object_children_in_parts({object:?}): {part:?}"));
            let (count, answer) = match part {
                Ok(part) => {
                    let reached = part.iter().map(|child| self.reach(object, *child));
                    (part.len(), Ok(reached.collect::<Vec<_>>()))
                }
                Err(count) => (count, Err(CallError::Failed(AppFailure::Unreadable))),
            };
            let answer = Self::result(By::Msaa, answer);
            let call = Call::Msaa(MsaaCall::Children {
                object,
                start,
                count,
            });
            self.put(fact, &call, &answer);
            start += i32::try_from(count).expect("a short part");
        }
        self
    }

    /// `object`'s children, `AccessibleChildren` answering only `children`
    /// of the `reported` its `accChildCount` gave.
    #[track_caller]
    pub(crate) fn object_children_cut(
        &mut self,
        object: ObjectId,
        reported: usize,
        children: &[ObjectId],
    ) -> &mut Self {
        let fact = self.fact(format!(
            "object_children_cut({object:?}): {} of {reported}",
            children.len()
        ));
        let count = i32::try_from(reported).unwrap_or_else(|_| panic!("{reported} children"));
        let count_call = Call::Msaa(MsaaCall::ChildCount { object });
        self.put(fact, &count_call, &Self::result(By::Msaa, Ok(count)));
        let reached: Vec<_> = children
            .iter()
            .map(|child| self.reach(object, *child))
            .collect();
        let call = Call::Msaa(MsaaCall::Children {
            object,
            start: 0,
            count: reported,
        });
        self.put(fact, &call, &Ok::<_, i32>(reached));
        self
    }

    /// How many children `object` has.
    #[track_caller]
    pub(crate) fn object_child_count(
        &mut self,
        object: ObjectId,
        answer: Answer<i32>,
    ) -> &mut Self {
        let fact = self.fact(format!("object_child_count({object:?}): {answer:?}"));
        let answer = Self::result(By::Msaa, answer);
        let call = Call::Msaa(MsaaCall::ChildCount { object });
        self.put(fact, &call, &answer);
        self
    }

    /// The object with the focus inside `object`: itself, another, or none.
    #[track_caller]
    pub(crate) fn object_focus(
        &mut self,
        object: ObjectId,
        answer: Answer<Option<ObjectId>>,
    ) -> &mut Self {
        let fact = self.fact(format!("object_focus({object:?}): {answer:?}"));
        let reach = answer.map(|focus| focus.map(|focus| (focus, self.reach(object, focus))));
        let answer = reach.map(|focus| match focus {
            None => Reached::Nothing,
            Some((focus, _)) if focus == object => Reached::Child(0),
            Some((_, reached)) => reached,
        });
        let answer = Self::result(By::Msaa, answer);
        let call = Call::Msaa(MsaaCall::Focus { object });
        self.put(fact, &call, &answer);
        self
    }

    /// The first selected child of `object`, by its child id or as an object
    /// of its own.
    #[track_caller]
    pub(crate) fn object_selection(
        &mut self,
        object: ObjectId,
        answer: Answer<Reached<ObjectId>>,
    ) -> &mut Self {
        let fact = self.fact(format!("object_selection({object:?}): {answer:?}"));
        let answer = Self::result(By::Msaa, answer);
        let call = Call::Msaa(MsaaCall::SelectedChild { object });
        self.put(fact, &call, &answer);
        self
    }

    /// The object `object`'s `IAccessible` names at `child`.
    #[track_caller]
    pub(crate) fn object_child(
        &mut self,
        object: ObjectId,
        child: i32,
        answer: ObjectId,
    ) -> &mut Self {
        let fact = self.fact(format!("object_child({object:?}, {child}): {answer:?}"));
        let call = Call::Msaa(MsaaCall::WithChild { object, child });
        self.put(fact, &call, &answer);
        self
    }

    /// A step from `object`.
    #[track_caller]
    pub(crate) fn object_step(
        &mut self,
        object: ObjectId,
        step: Step,
        answer: Answer<Stepped<ObjectId>>,
    ) -> &mut Self {
        let fact = self.fact(format!("object_step({object:?}, {step:?}): {answer:?}"));
        let answer = answer.map(|stepped| match stepped {
            Stepped::Nothing => Reached::Nothing,
            Stepped::Child(child) => Reached::Child(child),
            Stepped::Object(reached) => Reached::Object(reached),
        });
        let answer = Self::result(By::Msaa, answer);
        // A first or last child is read as one child of `AccessibleChildren`;
        // the last child's place is after a count, of one child when one
        // is reached and of none when none is.
        let start = match step {
            Step::Navigate(navdir) => {
                let call = Call::Msaa(MsaaCall::Navigate { object, navdir });
                self.put(fact, &call, &answer);
                return self;
            }
            Step::FirstOfChildren => 0,
            Step::LastOfChildren => {
                let count = i32::from(!matches!(answer, Ok(Reached::Nothing)));
                let call = Call::Msaa(MsaaCall::ChildCount { object });
                self.put(fact, &call, &Ok::<_, i32>(count));
                if count == 0 {
                    return self;
                }
                0
            }
        };
        let children = answer.map(|reached| match reached {
            Reached::Nothing => Vec::new(),
            reached @ (Reached::Child(_) | Reached::Object(_) | Reached::Other) => vec![reached],
        });
        let call = Call::Msaa(MsaaCall::Children {
            object,
            start,
            count: 1,
        });
        self.put(fact, &call, &children);
        self
    }
}
