//! A reader's calls answered from a recording of Verbatim's own run
//! (`docs/design/recording.md`, section 5): each call is written as the
//! Windows platform records it, its kind and raw arguments, and its recorded
//! raw answer is parsed by the same shared parse the live platform uses
//! ([`crate::answers`]), so the replay and the product turn an answer into a
//! value the same way. Which recorded answer a call takes is the replay's to
//! decide ([`Answers`]); a call it has none for is a miss, answered here as
//! a failed read so that the replay runs on, and listed by the replay.

use std::cell::RefCell;
use std::fmt::Debug;
use std::rc::Rc;

use verbatim_model::peer::{AppFailure, ElementKey, HeldIds, MsaaIds, ProviderAnswer, Time};
use verbatim_model::{Pid, WindowHandle};
use verbatim_raw::ObjectId;
use verbatim_raw::raw::Raw;
use verbatim_raw::utf16::Utf16;

use crate::answers::windows::{self as compose, Composed, ProbeRaw, ProcessRaw, RawWindows};
use crate::answers::{self, Api, Named};
use crate::platform::{
    Access, Ancestor, Call, CallError, Condition, End, Field, Opens, PlainRead, Platform,
    RangeUnit, Step, Stepped, TextLength, ThreadWindows, Value, Walk, WindowFacts, Windows,
    element_key,
};
use crate::rig::Reference;
use crate::win_event::FilterReads;

/// What the replay answers a call with: the recorded raw answer it takes,
/// in the turn it is replaying (`docs/design/recording.md`, section 5.1).
pub trait Answers: Debug {
    /// The recorded raw answer to the call of `kind` made now with `args`;
    /// `None` for a miss, which it lists.
    fn answer(&mut self, kind: &str, args: Vec<Raw>) -> Option<Raw>;

    /// A clock read made now, on the run's clock, in microseconds.
    fn now(&mut self) -> u64;

    /// A recorded answer of `kind` whose shape no parse takes: a miss,
    /// which it lists.
    fn unparsed(&mut self, kind: &str, answer: &Raw);
}

/// The replay's answers, which every platform of one process shares.
pub type Shared = Rc<RefCell<dyn Answers>>;

/// An element as a reader holds it in the replay: its recording id, each
/// copy a reference of its own, counted as a COM reference is
/// ([`crate::rig::stepping`]).
#[derive(Clone, Debug)]
pub struct Element {
    id: ObjectId,
    _reference: Reference,
}

impl Element {
    /// The element a recording names `id`.
    #[must_use]
    pub const fn of(id: ObjectId) -> Self {
        Self {
            id,
            _reference: Reference,
        }
    }

    /// Its recording id.
    #[must_use]
    pub const fn id(&self) -> ObjectId {
        self.id
    }
}

/// A text range, by its recording id.
#[derive(Clone, Debug)]
pub struct Range {
    id: ObjectId,
}

/// How an MSAA object was acquired, as the live platform keeps it: by an
/// event's ids, or from another object with the identity string read as it
/// was reached.
#[derive(Clone, Debug)]
enum Acquired {
    ByEvent(MsaaIds),
    Reached(Option<Vec<u8>>),
}

/// An MSAA object: its recording id, the child id it holds, and how it was
/// acquired.
#[derive(Clone, Debug)]
pub struct Object {
    id: ObjectId,
    child: i32,
    acquired: Acquired,
}

/// An element, a range or an object is written in a hand-off's content as
/// its recording id, as the live platform writes it.
impl serde::Serialize for Element {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Raw::Object(self.id).serialize(serializer)
    }
}

impl serde::Serialize for Range {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Raw::Object(self.id).serialize(serializer)
    }
}

impl serde::Serialize for Object {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Raw::Object(self.id).serialize(serializer)
    }
}

/// The replay's proof that a thread may block: a worker's, the
/// registration stand-in's or a callback's.
#[derive(Clone, Copy, Debug)]
pub struct ReplayMayBlock;

impl Opens<Element> for ReplayMayBlock {}

/// One platform over the replay's answers.
#[derive(Clone, Debug)]
pub struct ReplayPlatform {
    answers: Shared,
}

/// A window handle, raw, as the live platform writes it.
fn window_raw(window: WindowHandle) -> Raw {
    Raw::handle(isize::from(window))
}

/// A string, raw.
fn text_raw(text: &str) -> Raw {
    Raw::Str(Utf16::from(text))
}

/// A cache request's property ids, raw.
fn ids_raw(ids: &[i32]) -> Raw {
    Raw::List(ids.iter().map(|id| Raw::Int(i64::from(*id))).collect())
}

/// A recorded object id.
const fn object_of(raw: &Raw) -> Option<ObjectId> {
    match raw {
        Raw::Object(id) => Some(*id),
        Raw::Int(_)
        | Raw::Uint(_)
        | Raw::Float(_)
        | Raw::Bool(_)
        | Raw::Str(_)
        | Raw::Bytes(_)
        | Raw::Hresult(_)
        | Raw::Variant(_)
        | Raw::Operand(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized
        | Raw::List(_) => None,
    }
}

/// A recorded answer that may be null for none: `Some(None)` for null,
/// else what `parse` reads of it.
#[expect(
    clippy::option_option,
    reason = "the outer `None` is an answer of another shape, a miss; the inner a null answer"
)]
fn nullable<T>(raw: &Raw, parse: impl FnOnce(&Raw) -> Option<T>) -> Option<Option<T>> {
    if let Raw::Null = raw {
        return Some(None);
    }
    parse(raw).map(Some)
}

/// A recorded answer that may be a failure's code: `Err` with the code,
/// else what `parse` reads of it.
fn failable<T>(raw: &Raw, parse: impl FnOnce(&Raw) -> Option<T>) -> Option<Result<T, i32>> {
    if let Raw::Hresult(code) = raw {
        return Some(Err(*code));
    }
    parse(raw).map(Ok)
}

/// A recorded integer that fits `T`.
fn int_of<T: TryFrom<i64>>(raw: &Raw) -> Option<T> {
    match raw {
        Raw::Int(value) => T::try_from(*value).ok(),
        Raw::Uint(_)
        | Raw::Float(_)
        | Raw::Bool(_)
        | Raw::Str(_)
        | Raw::Bytes(_)
        | Raw::Object(_)
        | Raw::Hresult(_)
        | Raw::Variant(_)
        | Raw::Operand(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized
        | Raw::List(_) => None,
    }
}

/// A recorded unsigned integer that fits `T`.
fn uint_of<T: TryFrom<u64>>(raw: &Raw) -> Option<T> {
    match raw {
        Raw::Uint(value) => T::try_from(*value).ok(),
        Raw::Int(_)
        | Raw::Float(_)
        | Raw::Bool(_)
        | Raw::Str(_)
        | Raw::Bytes(_)
        | Raw::Object(_)
        | Raw::Hresult(_)
        | Raw::Variant(_)
        | Raw::Operand(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized
        | Raw::List(_) => None,
    }
}

/// A recorded boolean.
const fn bool_of(raw: &Raw) -> Option<bool> {
    match raw {
        Raw::Bool(value) => Some(*value),
        Raw::Int(_)
        | Raw::Uint(_)
        | Raw::Float(_)
        | Raw::Str(_)
        | Raw::Bytes(_)
        | Raw::Object(_)
        | Raw::Hresult(_)
        | Raw::Variant(_)
        | Raw::Operand(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized
        | Raw::List(_) => None,
    }
}

/// A recorded string, lossily, as the live platform's string is Rust's.
fn text_of(raw: &Raw) -> Option<String> {
    match raw {
        Raw::Str(text) => Some(text.lossy()),
        Raw::Int(_)
        | Raw::Uint(_)
        | Raw::Float(_)
        | Raw::Bool(_)
        | Raw::Bytes(_)
        | Raw::Object(_)
        | Raw::Hresult(_)
        | Raw::Variant(_)
        | Raw::Operand(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized
        | Raw::List(_) => None,
    }
}

/// A recorded list.
fn list_of(raw: &Raw) -> Option<&[Raw]> {
    match raw {
        Raw::List(items) => Some(items),
        Raw::Int(_)
        | Raw::Uint(_)
        | Raw::Float(_)
        | Raw::Bool(_)
        | Raw::Str(_)
        | Raw::Bytes(_)
        | Raw::Object(_)
        | Raw::Hresult(_)
        | Raw::Variant(_)
        | Raw::Operand(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized => None,
    }
}

/// What a recorded answer came to: a value, or a failure's code, or no
/// answer at all.
enum Answered {
    Value(Raw),
    Failed(i32),
    Missed,
}

impl ReplayPlatform {
    /// A platform over `answers`.
    #[must_use]
    pub fn new(answers: Shared) -> Self {
        Self { answers }
    }

    /// The raw reads of windows over the same answers.
    #[must_use]
    pub fn raw_windows(&self) -> ReplayRaw {
        ReplayRaw {
            answers: Rc::clone(&self.answers),
        }
    }

    fn ask(&self, kind: &str, args: Vec<Raw>) -> Answered {
        match self.answers.borrow_mut().answer(kind, args) {
            Some(Raw::Hresult(code)) => Answered::Failed(code),
            Some(raw) => Answered::Value(raw),
            None => Answered::Missed,
        }
    }

    /// The calling thread's gate, read for an `E_ABORT`, as the live
    /// platform reads it.
    fn gate(&self) -> bool {
        let read = self.answers.borrow_mut().answer("gate", Vec::new());
        read.as_ref().and_then(bool_of).unwrap_or(false)
    }

    /// A call into an application of `api`, its answer parsed by `parse`.
    /// A miss is answered as the failed read a gone element gives
    /// (`docs/design/recording.md`, section 4.2); one whose shape no parse
    /// takes is a miss too.
    fn call<T>(
        &self,
        api: Api,
        kind: &str,
        args: Vec<Raw>,
        parse: impl FnOnce(&Raw) -> Option<Call<T>>,
    ) -> Call<T> {
        match self.ask(kind, args) {
            Answered::Value(raw) => parse(&raw).unwrap_or_else(|| {
                self.answers.borrow_mut().unparsed(kind, &raw);
                Err(CallError::Gone)
            }),
            Answered::Failed(code) => Err(answers::failure(api, code, || self.gate())),
            Answered::Missed => Err(CallError::Gone),
        }
    }

    /// A UI Automation call whose answer is an element, by id.
    fn uia_element(&self, kind: &str, args: Vec<Raw>) -> Call<Element> {
        self.call(Api::Uia, kind, args, |raw| {
            object_of(raw).map(|id| Ok(Element::of(id)))
        })
    }

    /// A UI Automation call whose answer is a `VARIANT`.
    fn uia_value(&self, kind: &str, args: Vec<Raw>) -> Call<Value> {
        self.call(Api::Uia, kind, args, |raw| match raw {
            Raw::Variant(_) => Some(answers::value(raw)),
            Raw::Int(_)
            | Raw::Uint(_)
            | Raw::Float(_)
            | Raw::Bool(_)
            | Raw::Str(_)
            | Raw::Bytes(_)
            | Raw::Object(_)
            | Raw::Hresult(_)
            | Raw::Operand(_)
            | Raw::Null
            | Raw::NotSupported
            | Raw::Mixed
            | Raw::Unrecognized
            | Raw::List(_) => None,
        })
    }

    /// A text pattern's recording id, or none for an element without one.
    fn text_pattern(&self, element: &Element) -> Call<Option<ObjectId>> {
        let args = vec![Raw::Object(element.id)];
        self.call(Api::Uia, "uia text pattern", args, |raw| {
            nullable(raw, object_of).map(Ok)
        })
    }

    /// A list of ranges, by id.
    fn ranges(&self, kind: &str, pattern: ObjectId) -> Call<Vec<Range>> {
        self.call(Api::Uia, kind, vec![Raw::Object(pattern)], |raw| {
            let items = list_of(raw)?;
            let ids: Option<Vec<_>> = items.iter().map(object_of).collect();
            ids.map(|ids| Ok(ids.into_iter().map(|id| Range { id }).collect()))
        })
    }

    /// A copy of `range`, changed by the call of `kind` with `args` after
    /// the copy's id, as the live platform clones a range and changes the
    /// clone; the change's answer parsed by `parse`.
    fn changed<T>(
        &self,
        range: &Range,
        kind: &str,
        args: Vec<Raw>,
        parse: impl FnOnce(&Raw) -> Option<Call<T>>,
    ) -> Call<(Range, T)> {
        let copy = self.call(
            Api::Uia,
            "uia clone range",
            vec![Raw::Object(range.id)],
            |raw| object_of(raw).map(|id| Ok(Range { id })),
        )?;
        let mut all = vec![Raw::Object(copy.id)];
        all.extend(args);
        let answer = self.call(Api::Uia, kind, all, parse)?;
        Ok((copy, answer))
    }

    /// The identity string of an object reached from another, read inside
    /// the call that gave it with no object named, as the live platform
    /// reads it; a failed read is none, as NVDA takes it.
    fn reached_identity(&self) -> Option<Vec<u8>> {
        identity_of(self.ask("msaa identity string", Vec::new()))
    }

    /// An object an MSAA call gave from `from`: written as its id and the
    /// child id it holds. The same id as `from` is `from` itself at that
    /// child; another is reached, its identity read as it was.
    fn made(&self, from: &Object, raw: &Raw) -> Option<Object> {
        let [id, child] = list_of(raw)? else {
            return None;
        };
        let id = object_of(id)?;
        let child = int_of(child)?;
        if id == from.id {
            return Some(Object {
                id,
                child,
                acquired: from.acquired.clone(),
            });
        }
        Some(Object {
            id,
            child,
            acquired: Acquired::Reached(self.reached_identity()),
        })
    }

    /// An MSAA call on `object` that gives an object or none.
    fn msaa_reached(&self, kind: &str, object: &Object) -> Call<Option<Object>> {
        self.call(Api::Msaa, kind, vec![Raw::Object(object.id)], |raw| {
            nullable(raw, |made| self.made(object, made)).map(Ok)
        })
    }
}

/// What an identity read answered: the bytes, or none.
fn identity_of(answered: Answered) -> Option<Vec<u8>> {
    match answered {
        Answered::Value(Raw::Bytes(bytes)) => Some(bytes.0),
        Answered::Value(_) | Answered::Failed(_) | Answered::Missed => None,
    }
}

impl Platform for ReplayPlatform {
    type Element = Element;
    type Range = Range;
    type Object = Object;
    type MayBlock = ReplayMayBlock;

    /// Counts the stray for [`crate::rig::unstrayed`], and keeps its
    /// reference, as the replay has no registration thread to release it on.
    fn stray(element: Element) {
        crate::rig::count_stray();
        std::mem::forget(element);
    }

    fn now(&mut self) -> Time {
        Time(self.answers.borrow_mut().now())
    }

    fn focused(&mut self, cache: &[i32]) -> Call<Element> {
        self.uia_element("uia focused", vec![ids_raw(cache)])
    }

    fn window_element(&mut self, window: WindowHandle, cache: &[i32]) -> Call<Element> {
        let args = vec![window_raw(window), ids_raw(cache)];
        self.uia_element("uia element from handle", args)
    }

    fn refresh(&mut self, element: &Element, cache: &[i32]) -> Call<Element> {
        let args = vec![Raw::Object(element.id), ids_raw(cache)];
        self.uia_element("uia build updated cache", args)
    }

    fn cached(&mut self, element: &Element, property: i32, access: Access) -> Call<Value> {
        let ignore = access == Access::IgnoreDefault;
        let args = vec![
            Raw::Object(element.id),
            Raw::Int(i64::from(property)),
            Raw::Bool(ignore),
        ];
        let kind = "uia cached";
        match self.ask(kind, args) {
            Answered::Value(raw @ Raw::Variant(_)) => answers::value(&raw),
            // The live platform's read of a property its request did not
            // hold, a defect.
            Answered::Value(Raw::Str(_)) => Err(CallError::Defect),
            Answered::Value(raw) => {
                self.answers.borrow_mut().unparsed(kind, &raw);
                Err(CallError::Gone)
            }
            Answered::Failed(code) => Err(answers::failure(Api::Uia, code, || self.gate())),
            Answered::Missed => Err(CallError::Gone),
        }
    }

    fn current(&mut self, element: &Element, property: i32, access: Access) -> Call<Value> {
        let ignore = access == Access::IgnoreDefault;
        let args = vec![
            Raw::Object(element.id),
            Raw::Int(i64::from(property)),
            Raw::Bool(ignore),
        ];
        self.uia_value("uia current", args)
    }

    fn elements(&mut self, element: &Element, property: i32) -> Call<Vec<Element>> {
        let args = vec![Raw::Object(element.id), Raw::Int(i64::from(property))];
        let count = self.call(Api::Uia, "uia current elements", args, |raw| {
            Some(answers::named_elements(raw))
        })?;
        let count = match count {
            Named::None => 0,
            Named::Elements(count) => count,
        };
        let mut built = Vec::with_capacity(count);
        for index in (0u64..).take(count) {
            let args = vec![
                Raw::Object(element.id),
                Raw::Int(i64::from(property)),
                Raw::Uint(index),
            ];
            built.push(self.uia_element("uia build updated cache of a named element", args)?);
        }
        Ok(built)
    }

    fn runtime_id(&mut self, element: &Element) -> Call<ElementKey> {
        let args = vec![Raw::Object(element.id)];
        let parts = self.call(Api::Uia, "uia runtime id", args, |raw| {
            let items = list_of(raw)?;
            items
                .iter()
                .map(int_of)
                .collect::<Option<Vec<i32>>>()
                .map(Ok)
        })?;
        element_key(parts)
    }

    fn same(&mut self, one: &Element, other: &Element) -> Call<bool> {
        let args = vec![Raw::Object(one.id), Raw::Object(other.id)];
        self.call(Api::Uia, "uia compare elements", args, |raw| {
            bool_of(raw).map(Ok)
        })
    }

    fn walk(
        &mut self,
        from: &Element,
        to: Walk,
        view: &Condition,
        cache: &[i32],
    ) -> Call<Option<Element>> {
        let args = vec![
            Raw::Object(from.id),
            text_raw(&format!("{to:?}")),
            text_raw(&format!("{view:?}")),
            ids_raw(cache),
        ];
        self.call(Api::Uia, "uia walk", args, |raw| {
            nullable(raw, |found| object_of(found).map(Element::of)).map(Ok)
        })
    }

    fn document(&mut self, element: &Element) -> Call<Option<Range>> {
        let Some(pattern) = self.text_pattern(element)? else {
            return Ok(None);
        };
        let args = vec![Raw::Object(pattern)];
        self.call(Api::Uia, "uia document range", args, |raw| {
            object_of(raw).map(|id| Ok(Some(Range { id })))
        })
    }

    fn selection(&mut self, element: &Element) -> Call<Option<Vec<Range>>> {
        let Some(pattern) = self.text_pattern(element)? else {
            return Ok(None);
        };
        self.ranges("uia selection", pattern).map(Some)
    }

    fn visible(&mut self, element: &Element) -> Call<Option<Vec<Range>>> {
        let Some(pattern) = self.text_pattern(element)? else {
            return Ok(None);
        };
        self.ranges("uia visible ranges", pattern).map(Some)
    }

    fn text(&mut self, range: &Range, length: TextLength) -> Call<Vec<u16>> {
        let most = match length {
            TextLength::Most(most) => most.signed(),
            TextLength::Whole => -1,
        };
        let args = vec![Raw::Object(range.id), Raw::Int(i64::from(most))];
        self.call(Api::Uia, "uia text", args, |raw| match raw {
            Raw::Str(text) => Some(Ok(text.units().to_vec())),
            Raw::Int(_)
            | Raw::Uint(_)
            | Raw::Float(_)
            | Raw::Bool(_)
            | Raw::Bytes(_)
            | Raw::Object(_)
            | Raw::Hresult(_)
            | Raw::Variant(_)
            | Raw::Operand(_)
            | Raw::Null
            | Raw::NotSupported
            | Raw::Mixed
            | Raw::Unrecognized
            | Raw::List(_) => None,
        })
    }

    fn compare(&mut self, range: &Range, end: End, other: &Range, other_end: End) -> Call<i64> {
        let args = vec![
            Raw::Object(range.id),
            text_raw(&format!("{end:?}")),
            Raw::Object(other.id),
            text_raw(&format!("{other_end:?}")),
        ];
        self.call(Api::Uia, "uia compare endpoints", args, |raw| {
            int_of::<i64>(raw).map(Ok)
        })
    }

    fn expand(&mut self, range: &Range, unit: RangeUnit) -> Call<Range> {
        let args = vec![text_raw(&format!("{unit:?}"))];
        let kind = "uia expand to enclosing unit";
        let (copy, ()) = self.changed(range, kind, args, |raw| {
            matches!(raw, Raw::Null).then_some(Ok(()))
        })?;
        Ok(copy)
    }

    fn move_by(&mut self, range: &Range, unit: RangeUnit, count: i32) -> Call<(Range, i32)> {
        let args = vec![text_raw(&format!("{unit:?}")), Raw::Int(i64::from(count))];
        self.changed(range, "uia move", args, |raw| int_of::<i32>(raw).map(Ok))
    }

    fn extend(&mut self, range: &Range, characters: i32) -> Call<Range> {
        let args = vec![Raw::Int(i64::from(characters))];
        let kind = "uia move endpoint by unit";
        let (copy, _) = self.changed(range, kind, args, |raw| int_of::<i32>(raw).map(Ok))?;
        Ok(copy)
    }

    fn set_end(&mut self, range: &Range, end: End, other: &Range, other_end: End) -> Call<Range> {
        let args = vec![
            text_raw(&format!("{end:?}")),
            Raw::Object(other.id),
            text_raw(&format!("{other_end:?}")),
        ];
        let kind = "uia move endpoint by range";
        let (copy, ()) = self.changed(range, kind, args, |raw| {
            matches!(raw, Raw::Null).then_some(Ok(()))
        })?;
        Ok(copy)
    }

    fn attribute(&mut self, range: &Range, attribute: i32) -> Call<Value> {
        let args = vec![Raw::Object(range.id), Raw::Int(i64::from(attribute))];
        self.uia_value("uia attribute value", args)
    }

    fn locale(&mut self, id: i32) -> Option<String> {
        match self.ask("locale name", vec![Raw::Int(i64::from(id))]) {
            Answered::Value(raw) => text_of(&raw),
            Answered::Failed(_) | Answered::Missed => None,
        }
    }

    fn select(&mut self, range: &Range) -> Call<()> {
        let args = vec![Raw::Object(range.id)];
        self.call(Api::Uia, "uia select", args, |raw| {
            matches!(raw, Raw::Null).then_some(Ok(()))
        })
    }

    fn set_focus(&mut self, element: &Element) -> Call<()> {
        let args = vec![Raw::Object(element.id)];
        self.call(Api::Uia, "uia set focus", args, |raw| {
            matches!(raw, Raw::Null).then_some(Ok(()))
        })
    }

    fn take_focus(&mut self, object: &Object) -> Call<()> {
        let args = vec![Raw::Object(object.id)];
        self.call(Api::Msaa, "msaa select take focus", args, |raw| {
            matches!(raw, Raw::Null).then_some(Ok(()))
        })
    }

    fn program(&mut self, process: Pid) -> Option<verbatim_model::peer::Program> {
        compose::program(&mut self.raw_windows(), process)
    }

    fn provider(&mut self, window: WindowHandle) -> Call<ProviderAnswer> {
        let kind = "uia provider probe";
        let probe = match self.ask(kind, vec![window_raw(window)]) {
            Answered::Value(Raw::Null) => ProbeRaw::Refused,
            Answered::Value(raw) => {
                let parsed = list_of(&raw).and_then(|items| match items {
                    [sent, answer, last_error] => Some(ProbeRaw::Sent {
                        sent: bool_of(sent)?,
                        answer: int_of(answer)?,
                        last_error: uint_of(last_error)?,
                    }),
                    _ => None,
                });
                let Some(parsed) = parsed else {
                    self.answers.borrow_mut().unparsed(kind, &raw);
                    return Err(CallError::Gone);
                };
                parsed
            }
            Answered::Failed(_) | Answered::Missed => return Err(CallError::Gone),
        };
        compose::provider(probe)
    }

    fn hung(&mut self, window: WindowHandle) -> bool {
        compose::hang_state(&mut self.raw_windows(), window).is_hung()
    }

    /// A miss is the failed open a missing answer stands for elsewhere in
    /// the replay (`docs/design/recording.md`, section 4.2), listed as one.
    fn input_desktop_opens(&mut self) -> bool {
        match self.ask("open input desktop", Vec::new()) {
            Answered::Value(Raw::Bool(opens)) => opens,
            Answered::Value(raw) => {
                self.answers
                    .borrow_mut()
                    .unparsed("open input desktop", &raw);
                false
            }
            Answered::Failed(_) | Answered::Missed => false,
        }
    }

    fn message(&mut self, window: WindowHandle, message: u32, w: u64, l: i64) -> Call<i64> {
        let (Ok(w), Ok(l)) = (usize::try_from(w), isize::try_from(l)) else {
            return Err(CallError::Defect);
        };
        let args = vec![
            window_raw(window),
            Raw::Uint(u64::from(message)),
            Raw::size(w),
            Raw::handle(l),
        ];
        match self.ask("send message", args) {
            Answered::Value(Raw::Str(other)) if other.lossy() == "Gone" => Err(CallError::Gone),
            Answered::Value(Raw::Str(other)) if other.lossy() == "Abandoned" => {
                Err(CallError::Refused)
            }
            Answered::Value(raw) => int_of::<i64>(&raw).ok_or_else(|| {
                self.answers.borrow_mut().unparsed("send message", &raw);
                CallError::Gone
            }),
            Answered::Failed(code) => Err(CallError::Failed(AppFailure::of_code(code))),
            Answered::Missed => Err(CallError::Gone),
        }
    }

    fn object(&mut self, ids: MsaaIds) -> Call<Object> {
        let args = vec![
            window_raw(ids.window),
            Raw::Int(i64::from(ids.object)),
            Raw::Int(i64::from(ids.child)),
        ];
        self.call(Api::Msaa, "msaa object from event", args, |raw| {
            let [id, child] = list_of(raw)? else {
                return None;
            };
            Some(Ok(Object {
                id: object_of(id)?,
                child: int_of(child)?,
                acquired: Acquired::ByEvent(ids),
            }))
        })
    }

    fn object_window(&mut self, object: &Object) -> Call<WindowHandle> {
        let args = vec![Raw::Object(object.id)];
        self.call(
            Api::Msaa,
            "msaa window from accessible object",
            args,
            |raw| {
                let window = nullable(raw, int_of::<isize>)?;
                Some(
                    window
                        .map(WindowHandle::from)
                        .ok_or(CallError::Failed(AppFailure::Unreadable)),
                )
            },
        )
    }

    fn object_ids(&mut self, object: &Object) -> HeldIds {
        let event = match &object.acquired {
            Acquired::ByEvent(ids) => Some(*ids),
            Acquired::Reached(_) => self.object_address(object),
        };
        HeldIds {
            event,
            held_child: object.child,
        }
    }

    fn object_identity(&mut self, object: &Object) -> Option<Vec<u8>> {
        match &object.acquired {
            Acquired::ByEvent(_) => {
                identity_of(self.ask("msaa identity string", vec![Raw::Object(object.id)]))
            }
            Acquired::Reached(identity) => identity.clone(),
        }
    }

    fn object_address(&mut self, object: &Object) -> Option<MsaaIds> {
        let identity = self.object_identity(object)?;
        let args = vec![Raw::Bytes(verbatim_raw::raw::Bytes(identity))];
        let Answered::Value(raw) = self.ask("msaa address of identity", args) else {
            return None;
        };
        let [window, object, child] = list_of(&raw)? else {
            return None;
        };
        Some(MsaaIds {
            window: WindowHandle::from(int_of::<isize>(window)?),
            object: int_of(object)?,
            child: int_of(child)?,
        })
    }

    fn same_object(&mut self, one: &Object, other: &Object) -> bool {
        let canonical = |object: &Object| match self
            .ask("msaa canonical unknown", vec![Raw::Object(object.id)])
        {
            Answered::Value(Raw::Uint(address)) => Some(address),
            Answered::Value(_) | Answered::Failed(_) | Answered::Missed => None,
        };
        match (canonical(one), canonical(other)) {
            (Some(one), Some(other)) => one == other,
            _ => false,
        }
    }

    fn field(&mut self, object: &Object, field: Field) -> Call<Value> {
        let id = Raw::Object(object.id);
        let text = |name: &str| {
            let args = vec![id.clone(), text_raw(name)];
            self.call(Api::Msaa, "msaa text field", args, |raw| {
                text_of(raw).map(|text| Ok(Value::Text(text)))
            })
        };
        let variant = |kind: &str| {
            self.call(Api::Msaa, kind, vec![id.clone()], |raw| match raw {
                Raw::Variant(_) => Some(answers::value(raw)),
                Raw::Int(_)
                | Raw::Uint(_)
                | Raw::Float(_)
                | Raw::Bool(_)
                | Raw::Str(_)
                | Raw::Bytes(_)
                | Raw::Object(_)
                | Raw::Hresult(_)
                | Raw::Operand(_)
                | Raw::Null
                | Raw::NotSupported
                | Raw::Mixed
                | Raw::Unrecognized
                | Raw::List(_) => None,
            })
        };
        match field {
            Field::Name => text("Name"),
            Field::Value => text("Value"),
            Field::Description => text("Description"),
            Field::Shortcut => text("Shortcut"),
            Field::Role => variant("msaa role"),
            Field::State => variant("msaa state"),
            Field::Location => self.call(Api::Msaa, "msaa location", vec![id.clone()], |raw| {
                let edges = list_of(raw)?;
                let edges: Option<Vec<i32>> = edges.iter().map(int_of).collect();
                edges.map(|edges| Ok(Value::I4s(edges)))
            }),
        }
    }

    fn object_parent(&mut self, object: &Object) -> Call<Option<Object>> {
        self.msaa_reached("msaa parent", object)
    }

    fn object_children(&mut self, object: &Object) -> Call<Vec<Object>> {
        let args = vec![Raw::Object(object.id)];
        self.call(Api::Msaa, "msaa children", args, |raw| {
            let items = list_of(raw)?;
            let mut children = Vec::with_capacity(items.len());
            for item in items {
                children.extend(nullable(item, |made| self.made(object, made))?);
            }
            Some(Ok(children))
        })
    }

    fn object_child_count(&mut self, object: &Object) -> Call<i32> {
        let args = vec![Raw::Object(object.id)];
        self.call(Api::Msaa, "msaa child count", args, |raw| {
            int_of::<i32>(raw).map(Ok)
        })
    }

    fn object_focus(&mut self, object: &Object) -> Call<Option<Object>> {
        self.msaa_reached("msaa focus", object)
    }

    fn object_step(&mut self, object: &Object, step: Step) -> Call<Stepped<Object>> {
        let (kind, args) = match step {
            Step::Navigate(direction) => (
                "msaa navigate",
                vec![
                    Raw::Object(object.id),
                    Raw::Int(i64::from(direction.navdir())),
                ],
            ),
            Step::FirstOfChildren => ("msaa first of children", vec![Raw::Object(object.id)]),
            Step::LastOfChildren => ("msaa last of children", vec![Raw::Object(object.id)]),
        };
        self.call(Api::Msaa, kind, args, |raw| {
            if let Raw::Int(child) = raw {
                return i32::try_from(*child)
                    .ok()
                    .map(|child| Ok(Stepped::Child(child)));
            }
            let made = nullable(raw, |made| self.made(object, made))?;
            Some(Ok(made.map_or(Stepped::Nothing, Stepped::Object)))
        })
    }

    fn object_child(&mut self, object: &Object, child: i32) -> Object {
        let args = vec![Raw::Object(object.id), Raw::Int(i64::from(child))];
        let kind = "msaa child";
        let made = match self.ask(kind, args) {
            Answered::Value(raw) => {
                let made = list_of(&raw).and_then(|items| match items {
                    [id, held] => Some((object_of(id)?, int_of::<i32>(held)?)),
                    _ => None,
                });
                if made.is_none() {
                    self.answers.borrow_mut().unparsed(kind, &raw);
                }
                made
            }
            Answered::Failed(_) | Answered::Missed => None,
        };
        // A miss, already listed, is answered with the object itself at
        // that child, so that the replay runs on.
        let (id, held) = made.unwrap_or((object.id, child));
        let acquired = match &object.acquired {
            Acquired::ByEvent(ids) => Acquired::ByEvent(MsaaIds { child, ..*ids }),
            Acquired::Reached(_) => Acquired::Reached(self.reached_identity()),
        };
        Object {
            id,
            child: held,
            acquired,
        }
    }
}

impl Windows for ReplayPlatform {
    fn window(&mut self, window: WindowHandle) -> Option<WindowFacts> {
        Composed(self.raw_windows()).window(window)
    }

    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> Option<WindowHandle> {
        Composed(self.raw_windows()).ancestor(window, which)
    }

    fn desktop(&mut self) -> Option<WindowHandle> {
        Composed(self.raw_windows()).desktop()
    }

    fn foreground(&mut self) -> Option<WindowHandle> {
        Composed(self.raw_windows()).foreground()
    }

    fn foreground_thread(&mut self) -> Option<ThreadWindows> {
        Composed(self.raw_windows()).foreground_thread()
    }

    fn plain(&mut self, window: WindowHandle) -> PlainRead {
        Composed(self.raw_windows()).plain(window)
    }
}

/// Windows' raw reads answered from the recording, as the live raw half
/// records them; the reads of Core's shell and a reader's alike. A miss,
/// which the replay lists, is answered as nothing found.
#[derive(Clone, Debug)]
pub struct ReplayRaw {
    answers: Shared,
}

impl ReplayRaw {
    /// The raw reads over `answers`.
    #[must_use]
    pub fn new(answers: Shared) -> Self {
        Self { answers }
    }

    /// The answer to `kind` with `args`, parsed by `parse`; `None` for a
    /// miss or an answer of another shape, which is listed.
    fn read<T>(
        &self,
        kind: &str,
        args: Vec<Raw>,
        parse: impl FnOnce(&Raw) -> Option<T>,
    ) -> Option<T> {
        let raw = self.answers.borrow_mut().answer(kind, args)?;
        let parsed = parse(&raw);
        if parsed.is_none() {
            self.answers.borrow_mut().unparsed(kind, &raw);
        }
        parsed
    }

    fn handle(&self, kind: &str, args: Vec<Raw>) -> isize {
        self.read(kind, args, int_of::<isize>).unwrap_or(0)
    }
}

impl RawWindows for ReplayRaw {
    fn exists(&mut self, handle: WindowHandle) -> bool {
        self.read("is window", vec![window_raw(handle)], bool_of)
            .unwrap_or(false)
    }

    fn class_name(&mut self, handle: WindowHandle) -> String {
        self.read("window class", vec![window_raw(handle)], text_of)
            .unwrap_or_default()
    }

    fn owner(&mut self, handle: WindowHandle) -> (u32, u32) {
        let parse = |raw: &Raw| match list_of(raw)? {
            [thread, process] => Some((uint_of(thread)?, uint_of(process)?)),
            _ => None,
        };
        self.read("window owner", vec![window_raw(handle)], parse)
            .unwrap_or((0, 0))
    }

    fn console_host(&mut self, client: u32) -> Option<u32> {
        let parse = |raw: &Raw| nullable(raw, uint_of);
        self.read("console host", vec![Raw::Uint(u64::from(client))], parse)
            .flatten()
    }

    fn visible(&mut self, handle: WindowHandle) -> bool {
        self.read("is window visible", vec![window_raw(handle)], bool_of)
            .unwrap_or(false)
    }

    fn ex_style(&mut self, handle: WindowHandle) -> u32 {
        self.read("window ex style", vec![window_raw(handle)], uint_of)
            .unwrap_or(0)
    }

    fn style(&mut self, handle: WindowHandle) -> isize {
        self.handle("window style", vec![window_raw(handle)])
    }

    fn text(&mut self, handle: WindowHandle) -> String {
        self.read("window text", vec![window_raw(handle)], text_of)
            .unwrap_or_default()
    }

    fn ancestor(&mut self, handle: WindowHandle, which: Ancestor) -> isize {
        let args = vec![window_raw(handle), text_raw(&format!("{which:?}"))];
        self.handle("window ancestor", args)
    }

    fn desktop(&mut self) -> isize {
        self.handle("desktop window", Vec::new())
    }

    fn foreground(&mut self) -> isize {
        self.handle("foreground window", Vec::new())
    }

    fn gui_thread(&mut self, thread: u32) -> Option<(isize, isize)> {
        let parse = |raw: &Raw| {
            nullable(raw, |read| match list_of(read)? {
                [active, focus] => Some((int_of(active)?, int_of(focus)?)),
                _ => None,
            })
        };
        self.read("gui thread info", vec![Raw::Uint(u64::from(thread))], parse)
            .flatten()
    }

    fn ghost_of(&mut self, handle: WindowHandle) -> isize {
        self.handle("ghost of hung window", vec![window_raw(handle)])
    }

    fn hung_of_ghost(&mut self, handle: WindowHandle) -> isize {
        self.handle("hung window of ghost", vec![window_raw(handle)])
    }

    fn hung_app(&mut self, handle: WindowHandle) -> bool {
        self.read("is hung app window", vec![window_raw(handle)], bool_of)
            .unwrap_or(false)
    }

    fn process(&mut self, pid: Pid) -> ProcessRaw {
        let parse = |raw: &Raw| match failable(raw, |opened| list_of(opened).map(<[Raw]>::to_vec))?
        {
            Err(code) => Some(ProcessRaw::Unopened(code)),
            Ok(opened) => match opened.as_slice() {
                [exit, created, image] => Some(ProcessRaw::Opened {
                    exit: failable(exit, uint_of)?,
                    created: failable(created, uint_of)?,
                    image: failable(image, text_of)?,
                }),
                _ => None,
            },
        };
        self.read("open process", vec![Raw::Uint(u64::from(pid.0))], parse)
            // A miss, listed, reads as a process that cannot be opened.
            .unwrap_or(ProcessRaw::Unopened(compose::E_ACCESSDENIED))
    }
}

impl FilterReads for ReplayRaw {
    fn desktop(&mut self) -> isize {
        RawWindows::desktop(self)
    }

    fn foreground(&mut self) -> isize {
        RawWindows::foreground(self)
    }

    fn class(&mut self, window: isize) -> String {
        self.read("window class", vec![Raw::handle(window)], text_of)
            .unwrap_or_default()
    }
}
