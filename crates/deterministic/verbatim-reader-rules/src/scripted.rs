//! A scripted world for the logic tests:
//! the API traits answered by key, a call's kind and arguments, never by
//! sequence, from facts a test writes at the level it thinks in. Each
//! helper of [`Script`] writes one fact and expands it once into the raw
//! answers of the calls that read it, so the tests run the real
//! compositions of [`Platform`] over [`Replayed`].
//!
//! A call no fact answers fails the test, as does a fact no call read. A
//! call answered by several facts takes them in order, the k-th call so
//! keyed the k-th answer, as the replay matches a recorded call; the last
//! answers every call after it. A few calls are answered by the world's own
//! rules, as Windows answers them: a cache request, a walker and a condition
//! are a local object per distinct call; a range's clone is a new range, which
//! the change made to it turns into the range the test scripted; the calls on
//! the ranges of a text scripted whole ([`Script::document_of`]) follow from
//! the text; an object whose identity was not scripted has none, and one not
//! scripted as the same as another is its own; and the gate refuses once a
//! test scripts a refused call.

mod document;
mod edit;
mod msaa;
pub(crate) mod rules;
mod uia;
mod windows;

pub(crate) use windows::window_now;

pub(crate) use edit::Edit;

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::fmt::{self, Debug};
use std::num::NonZeroU32;
use verbatim_windows_calls::api::uia::UiaPropertyId;

use serde::Serialize;

use verbatim_model::WindowHandle;
use verbatim_model::objects::{CHILDID_SELF, HeldIds};
use verbatim_protocol::peer::{AppName, FailureCode, ProcessKey, ProcessRun, Program, Time};
use verbatim_windows_calls::api::msaa::{Ia2Call, MsaaCall, Reached};
use verbatim_windows_calls::api::uia::{CachedFailure, ElementsOr, UiaCacheCall, UiaCall};
use verbatim_windows_calls::api::{Call, Replayed, Source, WindowsCall};
use verbatim_windows_calls::json::Json;
use verbatim_windows_calls::object::{ObjectId, ThreadNo};
use verbatim_windows_calls::raw::{F64Bits, Raw, RawAnswer};
use verbatim_windows_calls::utf16::Utf16;

use crate::node::AnswerPrograms;
pub(crate) use crate::platform::ReplayMayBlock as MayBlock;
use crate::platform::{
    Call as Answer, CallError, Condition, GoneBy, MsaaObject, Platform, ReadsBy, Runs, TextLength,
    Value,
};

thread_local! {
    /// The names a test's thread has used, in order: each name's id is its
    /// place.
    static NAMES: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

/// An id of thread `thread`'s, numbered `n` from 1.
#[track_caller]
fn id_of(thread: u32, n: usize) -> ObjectId {
    let n = u32::try_from(n).ok().and_then(NonZeroU32::new);
    let (Some(thread), Some(n)) = (NonZeroU32::new(thread), n) else {
        panic!("a scripted id past u32");
    };
    ObjectId {
        thread: ThreadNo(thread),
        n,
    }
}

/// The object the name `name` stands for, the same on every use on the
/// test's thread.
pub(crate) fn el(name: &'static str) -> ObjectId {
    NAMES.with_borrow_mut(|names| {
        let place = if let Some(place) = names.iter().position(|known| *known == name) {
            place
        } else {
            names.push(name);
            names.len() - 1
        };
        id_of(1, place + 1)
    })
}

/// The name the test gave `id`, for what a fact says and an identity.
#[track_caller]
fn name_of(id: ObjectId) -> &'static str {
    let place = usize::try_from(id.n.get())
        .ok()
        .and_then(|n| n.checked_sub(1));
    let name = place.and_then(|place| NAMES.with_borrow(|names| names.get(place).copied()));
    match (id.thread.0.get(), name) {
        (1, Some(name)) => name,
        _ => panic!("{id:?} is no object a test named"),
    }
}

/// At most `count` UTF-16 units.
#[track_caller]
pub(crate) fn most(count: usize) -> TextLength {
    TextLength::most(count).unwrap_or_else(|error| panic!("a count of {count}: {error:?}"))
}

/// The APIs a logic test's platform runs over.
pub(crate) type Apis = Replayed<Script>;

/// The program of [`window_now`]'s window, known as an answer that has placed it
/// knows it: a read of one fact alone is of a window placed already.
fn of_the_window() -> AnswerPrograms {
    let pid = window_now().program;
    let program = Program {
        key: ProcessKey::Run(ProcessRun { pid, created: 1 }),
        name: AppName::of("notepad"),
    };
    AnswerPrograms::seeded(pid, Some(program))
}

/// A platform over a scripted world.
pub(crate) type Scripted = Platform<Apis>;

/// A platform over a world with nothing in it, reading by plain calls.
pub(crate) fn scripted() -> Scripted {
    scripted_reading(ReadsBy::Calls)
}

/// A platform over a world with nothing in it, reading as `reads` says.
pub(crate) fn scripted_reading(reads: ReadsBy) -> Scripted {
    let mut platform = Platform::new(Replayed::new(Script::new()), Runs::Outpost(reads));
    platform.judge_by(rules::rules(), of_the_window());
    platform
}

/// The listener's platform over a world with nothing in it.
pub(crate) fn scripted_listener() -> Scripted {
    let mut platform = Platform::new(Replayed::new(Script::new()), Runs::Listener);
    platform.judge_by(rules::rules(), of_the_window());
    platform
}

impl Scripted {
    /// Its world, to script.
    pub(crate) fn world(&mut self) -> &mut Script {
        self.api().source_mut()
    }
}

/// One fact a test wrote: what it says, whether a call must read it, and
/// whether one did.
struct Fact {
    said: String,
    required: bool,
    read: bool,
}

/// A call's answer, the facts that gave it, whether a call read it,
/// whether a later fact may replace it before it is read (a fact of the
/// world's, or an answer one fact implies of another's call), and for a
/// change of a range's clone, the range it makes the clone.
struct Entry {
    answer: String,
    facts: Vec<usize>,
    read: bool,
    soft: bool,
    becomes: Option<ObjectId>,
}

/// The scripted world: each call's answer by its key.
pub(crate) struct Script {
    /// Each call's answers by its key: the k-th call so keyed takes the
    /// k-th, as the replay matches a recorded call, and the last answers every call after it.
    answers: BTreeMap<String, VecDeque<Entry>>,
    facts: Vec<Fact>,
    /// The local objects made, by their calls' keys.
    locals: BTreeMap<String, ObjectId>,
    /// Each clone of a range, with the range it was cloned from.
    clones: BTreeMap<ObjectId, ObjectId>,
    /// The range each changed clone now names.
    aliases: BTreeMap<ObjectId, ObjectId>,
    /// Each element's text a test scripted whole, by [`Script::document_of`].
    documents: BTreeMap<ObjectId, document::Document>,
    /// The ranges of those texts.
    spans: BTreeMap<ObjectId, document::Span>,
    /// The key of the event's call that made each object.
    by_event: BTreeMap<ObjectId, String>,
    /// What each element's cache was asked to hold, by [`Script::requested`].
    requested: BTreeMap<ObjectId, Vec<UiaPropertyId>>,
    /// The ids each object is held by, with their fact.
    held: BTreeMap<ObjectId, (HeldIds, usize)>,
    /// The time the clock reads, with its fact.
    now: Option<(u64, usize)>,
    /// The time it reads once it was read so many times more.
    later: Option<(usize, u64)>,
    /// How many counted calls the gate lets through before it refuses,
    /// until it has refused.
    refuse_from: Option<usize>,
    /// How many times the gate was asked.
    asks: usize,
    /// How many calls it answered.
    made: Vec<String>,
}

impl Debug for Script {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Script")
            .field("unread", &self.unread())
            .finish_non_exhaustive()
    }
}

impl Drop for Script {
    /// The test's end: every fact a call must read was read.
    #[expect(
        clippy::disallowed_methods,
        reason = "a test that already failed is not failed again: a second panic would abort every test"
    )]
    fn drop(&mut self) {
        let unread = self.unread();
        assert!(
            std::thread::panicking() || unread.is_empty(),
            "scripted facts never read: {unread:?}"
        );
        assert!(
            std::thread::panicking() || self.refuse_from.is_none(),
            "a scripted refusal never came"
        );
    }
}

/// A call's key: its JSON.
#[track_caller]
fn key(call: &Call) -> String {
    serde_json::to_string(call).unwrap_or_else(|error| panic!("{call:?} has no JSON: {error}"))
}

/// An answer's JSON.
#[track_caller]
fn json(answer: &impl Serialize) -> String {
    serde_json::to_string(answer).unwrap_or_else(|error| panic!("an answer has no JSON: {error}"))
}

/// `UIA_E_ELEMENTNOTAVAILABLE`.
const UIA_GONE: i32 = 0x8004_0201_u32.cast_signed();
/// The error of a UI Automation call scripted as gone.
pub(crate) fn uia_gone() -> CallError {
    let code = FailureCode::try_from(UIA_GONE).expect("a failure code");
    CallError::Gone(GoneBy::Answer(code))
}
/// `RPC_E_DISCONNECTED`.
const MSAA_GONE: i32 = 0x8001_0108_u32.cast_signed();
/// `E_ACCESSDENIED`.
const ACCESS_DENIED: i32 = 0x8007_0005_u32.cast_signed();
/// `ERROR_INVALID_PARAMETER` as an `HRESULT`.
const INVALID_PARAMETER: i32 = 0x8007_0057_u32.cast_signed();
/// The console window's class.
const CONSOLE: &str = "ConsoleWindowClass";
/// `WS_VISIBLE`.
const VISIBLE: isize = 0x1000_0000;
/// `WS_DISABLED`.
const DISABLED: isize = 0x0800_0000;
/// `ES_MULTILINE`.
const MULTILINE: isize = 0x0004;
/// `WS_EX_TOPMOST`.
const TOPMOST: u32 = 0x8;
/// `ERROR_INVALID_WINDOW_HANDLE` as an `HRESULT`.
const ERROR_INVALID_WINDOW_HANDLE_CODE: i32 = 0x8007_0578_u32.cast_signed();
/// `ERROR_ACCESS_DENIED`: a probe that failed.
const ERROR_ACCESS_DENIED: u32 = 5;

/// The most calls a script answers, many times what a test's own make: a
/// search that would never end fails its test there. A call that no fact
/// answers, and the time, are not counted, so one of those alone goes on.
const MOST_CALLS: usize = 10_000;

/// Which API a failure is told by.
#[derive(Clone, Copy)]
enum By {
    Uia,
    Msaa,
}

/// A value as its `VARIANT`.
fn raw(value: &Value) -> Raw {
    let (vt, v) = match value {
        Value::Absent => (0, Raw::Null),
        Value::Bool(value) => (11, Raw::Bool(*value)),
        Value::I4(value) => (3, Raw::Int(i64::from(*value))),
        Value::R8(value) => (5, Raw::Float(F64Bits::of(*value))),
        Value::Text(value) => (8, Raw::Str(Utf16::from(value.as_str()))),
        Value::I4s(values) => (
            0x2003,
            Raw::List(
                values
                    .iter()
                    .map(|value| Raw::Int(i64::from(*value)))
                    .collect(),
            ),
        ),
        Value::R8s(values) => (
            0x2005,
            Raw::List(
                values
                    .iter()
                    .map(|value| Raw::Float(F64Bits::of(*value)))
                    .collect(),
            ),
        ),
        Value::Mixed => (13, Raw::Mixed),
    };
    Raw::Variant(Box::new(RawAnswer { vt, v }))
}

impl Script {
    fn new() -> Self {
        Self {
            answers: BTreeMap::new(),
            facts: Vec::new(),
            locals: BTreeMap::new(),
            clones: BTreeMap::new(),
            aliases: BTreeMap::new(),
            documents: BTreeMap::new(),
            spans: BTreeMap::new(),
            by_event: BTreeMap::new(),
            requested: BTreeMap::new(),
            held: BTreeMap::new(),
            now: None,
            later: None,
            refuse_from: None,
            asks: 0,
            made: Vec::new(),
        }
    }

    /// Has the gate let `through` counted calls through, then refuse: the
    /// worker abandoned there. A refused call is never made, so it is not
    /// scripted.
    pub(crate) fn refuse_from(&mut self, through: usize) {
        self.refuse_from = Some(through);
    }

    /// How many calls it answered.
    pub(crate) const fn answered(&self) -> usize {
        self.made.len()
    }

    /// The calls answered so far, in order.
    pub(crate) fn made(&self) -> &[String] {
        &self.made
    }

    /// How many times it answered `call`.
    #[track_caller]
    pub(crate) fn times(&self, call: MsaaCall) -> usize {
        self.count(&Call::Msaa(call))
    }

    #[track_caller]
    fn count(&self, call: &Call) -> usize {
        let call = key(call);
        self.made.iter().filter(|made| **made == call).count()
    }

    /// Notes that it answers `call`.
    #[track_caller]
    fn answers(&mut self, call: String) {
        assert!(
            self.made.len() < MOST_CALLS,
            "{MOST_CALLS} calls answered, which no search that ends makes: {call}"
        );
        self.made.push(call);
    }

    /// The facts a call must read that none read.
    fn unread(&self) -> Vec<&str> {
        self.facts
            .iter()
            .filter(|fact| fact.required && !fact.read)
            .map(|fact| fact.said.as_str())
            .collect()
    }

    /// The MSAA object `object` as a test holds it, by the ids its
    /// `object_ids` fact gives, which this reads; one with none is held at
    /// child 0 with no identity.
    pub(crate) fn object_of(&mut self, object: ObjectId) -> MsaaObject<Apis> {
        let held = match self.held.get(&object) {
            Some((held, fact)) => {
                self.facts[*fact].read = true;
                *held
            }
            None => HeldIds {
                event: None,
                held_child: CHILDID_SELF,
            },
        };
        MsaaObject::held(object, held, self.identity_of(object))
    }

    /// Whether every fact a call must read was read.
    pub(crate) fn done(&self) -> bool {
        self.unread().is_empty()
    }

    /// Starts a fact that says `said`, which a call must read.
    fn fact(&mut self, said: String) -> usize {
        self.facts.push(Fact {
            said,
            required: true,
            read: false,
        });
        self.facts.len() - 1
    }

    /// Starts a fact of the world that says `said`, which no call need read.
    fn world_fact(&mut self, said: String) -> usize {
        let fact = self.fact(said);
        self.facts[fact].required = false;
        fact
    }

    /// Answers `call` with `answer`, by fact `fact`.
    #[track_caller]
    fn put(&mut self, fact: usize, call: &Call, answer: &impl Serialize) {
        self.enter(fact, call, answer, false);
    }

    /// Answers `call` with `answer`, by fact `fact`, unless another fact
    /// answers it; a later fact may replace it.
    #[track_caller]
    fn put_soft(&mut self, fact: usize, call: &Call, answer: &impl Serialize) {
        self.enter(fact, call, answer, true);
    }

    /// Answers `call` with `answer` after the answers it has, by fact
    /// `fact`: a soft answer gives way to any other, and is dropped beside
    /// one not read.
    fn enter(&mut self, fact: usize, call: &Call, answer: &impl Serialize, soft: bool) {
        self.enter_change(fact, call, answer, soft, None);
    }

    fn enter_change(
        &mut self,
        fact: usize,
        call: &Call,
        answer: &impl Serialize,
        soft: bool,
        becomes: Option<ObjectId>,
    ) {
        let (call, answer) = (key(call), json(answer));
        let queue = self.answers.entry(call).or_default();
        let entry = Entry {
            answer,
            facts: vec![fact],
            read: false,
            soft,
            becomes,
        };
        match queue.back_mut() {
            Some(last) if last.soft && !last.read => *last = entry,
            Some(last) if soft && !last.read => {}
            Some(_) | None => queue.push_back(entry),
        }
    }

    /// Answers `window`'s style word with `bits` set, by fact `fact`: the
    /// one word a window's facts and its plain facts both read.
    #[track_caller]
    fn put_style(&mut self, fact: usize, window: WindowHandle, bits: isize) {
        let call = Call::Windows(WindowsCall::Style { window });
        let found = self
            .answers
            .get_mut(&key(&call))
            .and_then(VecDeque::back_mut);
        if let Some(entry) = found
            && !entry.read
        {
            let known: Result<isize, i32> = serde_json::from_str(&entry.answer)
                .unwrap_or_else(|error| panic!("a style word: {error}"));
            let known = known.unwrap_or_else(|code| panic!("a failed style read: {code}"));
            entry.answer = json(&Ok::<_, i32>(known | bits));
            entry.facts.push(fact);
            return;
        }
        self.put(fact, &call, &Ok::<_, i32>(bits));
    }

    /// The local object `call` makes, the same for the same call.
    fn local(&mut self, call: &Call) -> ObjectId {
        let next = self.locals.len() + 1;
        *self
            .locals
            .entry(key(call))
            .or_insert_with(|| id_of(2, next))
    }

    /// The cache request of `ids`.
    fn request(&mut self, ids: &[UiaPropertyId]) -> ObjectId {
        self.local(&Call::Uia(UiaCall::CacheRequest {
            properties: ids.to_vec(),
        }))
    }

    /// The walker of `view`, as the platform makes it.
    fn walker(&mut self, view: &Condition) -> ObjectId {
        match view {
            Condition::Raw => self.local(&Call::Uia(UiaCall::RawViewWalker {})),
            Condition::Control => self.local(&Call::Uia(UiaCall::ControlViewWalker {})),
            condition @ (Condition::Property(..) | Condition::Not(_)) => {
                let condition = self.condition(condition);
                self.local(&Call::Uia(UiaCall::TreeWalker { condition }))
            }
        }
    }

    fn condition(&mut self, condition: &Condition) -> ObjectId {
        match condition {
            Condition::Raw => self.local(&Call::Uia(UiaCall::RawCondition {})),
            Condition::Control => self.local(&Call::Uia(UiaCall::ControlCondition {})),
            Condition::Property(property, value) => {
                self.local(&Call::Uia(UiaCall::PropertyCondition {
                    property: *property,
                    value: value.clone(),
                }))
            }
            Condition::Not(inner) => {
                let condition = self.condition(inner);
                self.local(&Call::Uia(UiaCall::NotCondition { condition }))
            }
        }
    }

    /// The text pattern of `element`.
    fn pattern(&mut self, element: ObjectId) -> ObjectId {
        self.local(&Call::Uia(UiaCall::TextPattern { element }))
    }

    /// The code a failed call answers for `error`; a refusal also refuses
    /// the gate.
    #[track_caller]
    fn code(by: By, error: CallError) -> i32 {
        match (error, by) {
            (CallError::Gone(GoneBy::Answer(code)), _) => code.get(),
            (CallError::Gone(GoneBy::Check), By::Uia) => UIA_GONE,
            (CallError::Gone(GoneBy::Check), By::Msaa) => MSAA_GONE,
            (CallError::Failed(failure), _) => failure.code(),
            (CallError::Refused, _) => panic!(
                "a refused call is never made, so it has no answer: script the gate with refuse_from"
            ),
            (CallError::Defect, _) => panic!("no call into an application answers a defect"),
            (CallError::Missed(_), _) => panic!("a miss is no answer: script no answer instead"),
        }
    }

    /// A call's answer, its failure as its code.
    #[track_caller]
    fn result<T: Serialize>(by: By, answer: Answer<T>) -> Result<T, i32> {
        answer.map_err(|error| Self::code(by, error))
    }

    /// `call` with each range it names as the range it now stands for.
    fn canonical(&self, call: &Call) -> Call {
        let mut call = call.clone();
        call.objects_mut(&mut |id: &mut ObjectId| {
            if let Some(alias) = self.aliases.get(id) {
                *id = *alias;
            } else if let Some(origin) = self.clones.get(id) {
                *id = *origin;
            }
        });
        call
    }

    /// Answers a change of a clone of a range, `call` naming the range
    /// itself, which makes the clone `to`.
    #[track_caller]
    fn change(&mut self, fact: usize, call: &Call, answer: &impl Serialize, to: Option<ObjectId>) {
        self.enter_change(fact, call, answer, false, to);
    }

    /// The identity string scripted for `object`, or its name's.
    fn identity_of(&self, object: ObjectId) -> Vec<u8> {
        let call = Call::Msaa(MsaaCall::IdentityString { object });
        self.answers
            .get(&key(&call))
            .and_then(VecDeque::back)
            .and_then(|entry| {
                serde_json::from_str::<Result<Option<Vec<u8>>, i32>>(&entry.answer).ok()
            })
            .and_then(|identity| identity.ok().flatten())
            .unwrap_or_else(|| name_of(object).as_bytes().to_vec())
    }

    /// The range `call` changed, its first object and a clone, is now `to`.
    fn becomes(&mut self, call: &Call, to: Option<ObjectId>) {
        if let (Some(to), Some(clone)) = (to, call.objects().first()) {
            self.aliases.insert(*clone, to);
        }
    }

    /// What a read of an element's cache answers by what the cache was
    /// [`Self::requested`] to hold: a property outside it is not there, whatever
    /// the element has of it, and one in it the test says nothing of has no value.
    fn of_cache(&self, call: &Call, found: &str) -> Option<Json> {
        let (element, property, absent) = match call {
            Call::UiaCache(UiaCacheCall::Cached {
                element, property, ..
            }) => (element, property, json(&Ok::<_, i32>(raw(&Value::Absent)))),
            Call::Uia(UiaCall::CachedElements { element, property }) => {
                let absent = ElementsOr::<ObjectId>::Value(raw(&Value::Absent));
                (element, property, json(&Ok::<_, i32>(absent)))
            }
            _ => return None,
        };
        let cache = self.requested.get(element)?;
        if !cache.contains(property) {
            return Json::of(&Err::<Raw, _>(CachedFailure::NotRequested)).ok();
        }
        let said = self.answers.contains_key(found);
        (!said).then(|| Json::parse(absent.as_bytes()).ok())?
    }

    /// How `object` answers a step that reached `reached`: an object held
    /// at a child id of its own, by its `object_ids` fact, is that child of
    /// `object`'s, as `accFocus` and `AccessibleChildren` answer a simple
    /// child; itself is its child 0; any other is an object of its own.
    fn reach(&mut self, object: ObjectId, reached: ObjectId) -> Reached<ObjectId> {
        if reached == object {
            return Reached::Child(CHILDID_SELF);
        }
        match self.held.get(&reached) {
            Some((held, fact)) if held.held_child != CHILDID_SELF => {
                let (child, fact) = (held.held_child, *fact);
                let call = Call::Msaa(MsaaCall::WithChild { object, child });
                self.put_soft(fact, &call, &reached);
                Reached::Child(child)
            }
            Some(_) | None => Reached::Object(reached),
        }
    }

    /// Answers the event's call that made `object` with the child id it is
    /// held by, by fact `fact`.
    fn hold(&mut self, object: ObjectId, child: i32, fact: usize) {
        let Some(call) = self.by_event.get(&object) else {
            return;
        };
        let Some(queue) = self.answers.get_mut(call) else {
            return;
        };
        for entry in queue {
            let made = serde_json::from_str::<Result<(ObjectId, i32), i32>>(&entry.answer);
            if let Ok(Ok((made, _))) = made
                && made == object
            {
                entry.answer = json(&Ok::<_, i32>((object, child)));
                entry.facts.push(fact);
            }
        }
    }
}

impl Source for Script {
    fn blob(
        &mut self,
        call: &Call,
        hash: verbatim_windows_calls::blob::Hash,
    ) -> Option<std::sync::Arc<[u8]>> {
        panic!("{call:?}: a reader reads no file, yet named the blob {hash}");
    }

    #[track_caller]
    fn answer(&mut self, call: &Call) -> Option<Json> {
        let made = |id: ObjectId| Json::of(&Ok::<_, i32>(id)).ok();
        match call {
            Call::Uia(
                UiaCall::CacheRequest { .. }
                | UiaCall::RawViewWalker {}
                | UiaCall::ControlViewWalker {}
                | UiaCall::RawCondition {}
                | UiaCall::ControlCondition {}
                | UiaCall::PropertyCondition { .. }
                | UiaCall::NotCondition { .. }
                | UiaCall::TreeWalker { .. },
            ) => return made(self.local(call)),
            Call::Uia(UiaCall::CloneRange { range }) => {
                let origin = self
                    .aliases
                    .get(range)
                    .or_else(|| self.clones.get(range))
                    .copied()
                    .unwrap_or(*range);
                let clone = id_of(3, self.clones.len() + 1);
                self.clones.insert(clone, origin);
                return made(clone);
            }
            Call::Windows(_)
            | Call::Uia(_)
            | Call::UiaCache(_)
            | Call::Msaa(_)
            | Call::Ia2(_)
            | Call::Process(_)
            | Call::Program(_) => {}
            Call::Registration(_) => panic!("the test scripted no hook"),
            Call::Files(_) => panic!("a reader reads no file while it runs"),
            Call::Menu(_) => panic!("a reader pops no menu"),
            Call::Shell(_) | Call::Clipboard(_) => {
                panic!("a reader makes no call of Core's shell")
            }
            Call::Outside(_) => panic!("no replayed code makes an outside call"),
        }
        let named = self.canonical(call);
        let found = key(&named);
        if let Some(answer) = self.of_cache(call, &found) {
            return Some(answer);
        }
        if !self.answers.contains_key(&found)
            && let Some((answer, becomes)) = self.of_document(&named)
        {
            self.answers(found);
            self.becomes(call, becomes);
            return Some(answer);
        }
        let Some(queue) = self
            .answers
            .get_mut(&found)
            .filter(|queue| !queue.is_empty())
        else {
            if let Call::Msaa(MsaaCall::QueryIdentity { .. }) = call {
                // An object with no identity scripted has no interface.
                return Json::of(&Ok::<bool, i32>(false)).ok();
            }
            if let Call::Msaa(MsaaCall::Canonical { object }) = call {
                // An object not scripted as another's is its own.
                return Json::of(&usize::try_from(object.n.get()).ok()).ok();
            }
            if let Call::Msaa(MsaaCall::Ia2Of { .. }) = call {
                // An object not scripted as `IAccessible2` is plain.
                return Json::of(&Ok::<Option<ObjectId>, i32>(None)).ok();
            }
            if let Call::Ia2(Ia2Call::UniqueId { .. }) = call {
                // An object not scripted a unique id has none.
                return Json::of(&Ok::<i32, i32>(0)).ok();
            }
            panic!("a call the test did not script: {found}");
        };
        // The front answers this call; it stays to answer the ones after it
        // when it is the last.
        if queue.len() > 1 && queue.front().is_some_and(|entry| entry.read) {
            queue.pop_front();
        }
        let Some(entry) = queue.front_mut() else {
            panic!("a call the test did not script: {found}");
        };
        entry.read = true;
        let (answer, becomes) = (Json::parse(entry.answer.as_bytes()).ok(), entry.becomes);
        for fact in entry.facts.clone() {
            self.facts[fact].read = true;
        }
        self.answers(found);
        self.becomes(call, becomes);
        answer
    }

    #[track_caller]
    fn unparsed(&mut self, call: &Call, error: &serde_json::Error) {
        panic!("{call:?}'s scripted answer is not its type: {error}");
    }

    #[track_caller]
    fn now(&mut self) -> Option<u64> {
        let Some((now, fact)) = self.now else {
            panic!("the test scripted no time");
        };
        self.facts[fact].read = true;
        match &mut self.later {
            Some((0, later)) => return Some(*later),
            Some((reads, _)) => *reads -= 1,
            None => {}
        }
        Some(now)
    }

    /// A script answers a reader's calls, never its loop's.
    fn began(&mut self) -> Option<u64> {
        panic!("no turn");
    }

    fn timer(&mut self, due: u64) -> bool {
        panic!("no timer, due at {due}");
    }

    fn due(&mut self, _: Option<u64>) -> bool {
        false
    }

    fn dropped(&mut self) -> Option<verbatim_windows_calls::api::Refusal> {
        None
    }

    /// A script sets no hook: its facts are a reader's calls, and the
    /// hook's registration answers none of them.
    fn hooked(&mut self, _: ObjectId, _: verbatim_windows_calls::api::WinEventSink) {
        panic!("the test scripted no hook");
    }

    /// A script registers no UI Automation handler, as it sets no hook.
    fn handled(&mut self, _: ObjectId, _: verbatim_windows_calls::api::ReplayedSink) {
        panic!("the test scripted no handler");
    }

    fn registering(&mut self, asked: &verbatim_windows_calls::api::Asked) -> Option<ObjectId> {
        panic!("no registration is asked for: {asked:?}");
    }

    fn handed(
        &self,
        _: verbatim_windows_calls::api::route::Route,
        _: &str,
    ) -> Option<std::num::NonZeroU64> {
        None
    }

    /// Refuses from the counted call a test named by [`Script::refuse_from`]
    /// on: the gate is asked once before each counted call while open.
    fn refused(&mut self) -> bool {
        let refuses = self.refuse_from.is_some_and(|from| self.asks >= from);
        self.asks += 1;
        if refuses {
            self.refuse_from = None;
        }
        refuses
    }

    /// A script's reader writes nothing to Core: its tests step workers.
    fn unwritten(&mut self, _: std::num::NonZeroU32) -> Option<std::io::Error> {
        panic!("the test scripted no write to Core");
    }
}

/// The facts a test scripts, each at the level of a reader's call, and
/// expanded once into the raw answers of the calls that read it.
impl Script {
    /// The clock reads `later` once it was read `reads` times more.
    pub(crate) const fn now_after(&mut self, reads: usize, later: Time) -> &mut Self {
        self.later = Some((reads, later.0));
        self
    }

    /// The clock reads `now`, from now on.
    #[track_caller]
    pub(crate) fn now(&mut self, now: Time) -> &mut Self {
        match self.now {
            Some((known, _)) if known == now.0 => {}
            Some((known, fact)) if !self.facts[fact].read => {
                panic!(
                    "the time scripted twice before it was read: {known} and {}",
                    now.0
                )
            }
            Some(_) | None => {
                let fact = self.fact(format!("now(): {now:?}"));
                self.now = Some((now.0, fact));
            }
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::WindowHandle;

    use super::scripted;
    use verbatim_window_facts::Windows as _;

    /// A call the test did not script fails it.
    #[test]
    #[should_panic(expected = "a call the test did not script")]
    fn an_unscripted_call_fails_the_test() {
        let mut platform = scripted();
        let _ = platform.window(WindowHandle::of::<31>());
    }

    /// The k-th call so keyed takes the k-th answer, and the last answers
    /// every call after it.
    #[test]
    fn a_calls_answers_are_taken_in_order_and_the_last_kept() {
        let mut platform = scripted();
        platform.world().hung(WindowHandle::of::<31>(), true);
        platform.world().hung(WindowHandle::of::<31>(), false);
        assert_eq!(platform.hung(WindowHandle::of::<31>()), Ok(true));
        assert_eq!(platform.hung(WindowHandle::of::<31>()), Ok(false));
        assert_eq!(platform.hung(WindowHandle::of::<31>()), Ok(false));
    }

    /// An answer no call reached fails the test at its end.
    #[test]
    #[should_panic(expected = "scripted facts never read: [\"hung(31): false\"]")]
    fn an_answer_no_call_reached_fails_the_test() {
        let mut platform = scripted();
        platform.world().hung(WindowHandle::of::<31>(), true);
        platform.world().hung(WindowHandle::of::<31>(), false);
        assert_eq!(platform.hung(WindowHandle::of::<31>()), Ok(true));
    }
}
