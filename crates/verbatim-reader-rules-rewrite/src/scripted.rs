//! A scripted world for the logic tests (`books/dev/src/reference/testing.md`):
//! the API traits answered by key, a call's kind and arguments, never by
//! sequence, from facts a test writes at the level it thinks in. Each
//! helper of [`Script`] writes one fact and expands it once into the raw
//! answers of the calls that read it, so the tests run the real
//! compositions of [`Platform`] over [`Replayed`].
//!
//! A call no fact answers fails the test, as does a fact no call read. A
//! call answered by several facts takes them in order, the k-th call so
//! keyed the k-th answer, as the replay matches a recorded call; the last
//! answers every call after it. A few calls are answered by the world's own rules, as Windows
//! answers them: a cache request, a walker and a condition are a local
//! object per distinct call; a range's clone is a new range, which the
//! change made to it turns into the range the test scripted; an object
//! whose identity was not scripted has none; and the gate refuses once a
//! test scripts a refused call.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::fmt::{self, Debug};
use std::num::NonZeroU32;
use verbatim_windows_calls::api::uia::{UiaAttributeId, UiaPropertyId};
use verbatim_windows_calls::api::{GuiThreadOf, WindowOwner};

use serde::Serialize;

use verbatim_model::objects::{ElementKey, HeldIds, MsaaIds, ProviderAnswer};
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::{AppFailure, AppName, ProcessKey, Program, Time};
use verbatim_windows_calls::api::msaa::{IntegerMessage, MsaaCall, Reached, TextField};
use verbatim_windows_calls::api::program::{ProgramAnswer, ProgramFailure, Shapes};
use verbatim_windows_calls::api::uia::{
    CachedFailure, ERROR_INVALID_WINDOW_HANDLE, ERROR_TIMEOUT, ElementsOr, Endpoint,
    PROVIDER_ANSWER, Probe, TextUnit, TreeStep, UiaCall,
};
use verbatim_windows_calls::api::{Call, ProcessCall, Replayed, Source, WindowsCall};
use verbatim_windows_calls::json::Json;
use verbatim_windows_calls::object::{ObjectId, ThreadNo};
use verbatim_windows_calls::raw::{F64Bits, Raw, RawAnswer};
use verbatim_windows_calls::utf16::Utf16;

pub(crate) use crate::platform::ReplayMayBlock as MayBlock;
use crate::platform::{
    Access, Ancestor, Call as Answer, CallError, Condition, Field, MsaaObject, PlainRead, Platform,
    ReadsBy, Runs, Step, Stepped, TextLength, ThreadWindows, Value, WindowFacts,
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

/// A platform over a scripted world.
pub(crate) type Scripted = Platform<Apis>;

/// A platform over a world with nothing in it, reading by plain calls.
pub(crate) fn scripted() -> Scripted {
    scripted_reading(ReadsBy::Calls)
}

/// A platform over a world with nothing in it, reading as `reads` says.
pub(crate) fn scripted_reading(reads: ReadsBy) -> Scripted {
    Platform::new(Replayed::new(Script::new()), Runs::Outpost(reads))
}

/// The listener's platform over a world with nothing in it.
pub(crate) fn scripted_listener() -> Scripted {
    Platform::new(Replayed::new(Script::new()), Runs::Listener)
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
    /// k-th, as the replay matches a recorded call (`docs/design/recording.md`,
    /// section 5.1), and the last answers every call after it.
    answers: BTreeMap<String, VecDeque<Entry>>,
    facts: Vec<Fact>,
    /// The local objects made, by their calls' keys.
    locals: BTreeMap<String, ObjectId>,
    /// Each clone of a range, with the range it was cloned from.
    clones: BTreeMap<ObjectId, ObjectId>,
    /// The range each changed clone now names.
    aliases: BTreeMap<ObjectId, ObjectId>,
    /// The key of the event's call that made each object.
    by_event: BTreeMap<ObjectId, String>,
    /// The ids each object is held by, with their fact.
    held: BTreeMap<ObjectId, (HeldIds, usize)>,
    /// The time the clock reads, with its fact.
    now: Option<(u64, usize)>,
    /// How many counted calls the gate lets through before it refuses,
    /// until it has refused.
    refuse_from: Option<usize>,
    /// How many times the gate was asked.
    asks: usize,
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
/// `RPC_E_DISCONNECTED`.
const MSAA_GONE: i32 = 0x8001_0108_u32.cast_signed();
/// `UIA_E_TIMEOUT`.
const TIMED_OUT: i32 = 0x8013_1505_u32.cast_signed();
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
/// `WS_EX_TOPMOST`.
const TOPMOST: u32 = 0x8;
/// `ERROR_INVALID_WINDOW_HANDLE` as an `HRESULT`.
const ERROR_INVALID_WINDOW_HANDLE_CODE: i32 = 0x8007_0578_u32.cast_signed();
/// `ERROR_ACCESS_DENIED`: a probe that failed.
const ERROR_ACCESS_DENIED: u32 = 5;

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
            by_event: BTreeMap::new(),
            held: BTreeMap::new(),
            now: None,
            refuse_from: None,
            asks: 0,
        }
    }

    /// Has the gate let `through` counted calls through, then refuse: the
    /// worker abandoned there. A refused call is never made, so it is not
    /// scripted.
    pub(crate) fn refuse_from(&mut self, through: usize) {
        self.refuse_from = Some(through);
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
                held_child: 0,
            },
        };
        MsaaObject::held(object, held)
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
            (CallError::Gone, By::Uia) => UIA_GONE,
            (CallError::Gone, By::Msaa) => MSAA_GONE,
            (CallError::Failed(AppFailure::TimedOut), _) => TIMED_OUT,
            (CallError::Failed(AppFailure::Unreadable), _) => 0,
            (CallError::Failed(AppFailure::Code(code)), _) => code.get(),
            (CallError::Refused, _) => panic!(
                "a refused call is never made, so it has no answer: script the gate with refuse_from"
            ),
            (CallError::Defect, _) => panic!("no call into an application answers a defect"),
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

    /// How `object` answers a step that reached `reached`: an object held
    /// at a child id of its own, by its `object_ids` fact, is that child of
    /// `object`'s, as `accFocus` and `AccessibleChildren` answer a simple
    /// child; any other is an object of its own.
    fn reach(&mut self, object: ObjectId, reached: ObjectId) -> Reached<ObjectId> {
        match self.held.get(&reached) {
            Some((held, fact)) if held.held_child != 0 => {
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
            Call::Windows(_) | Call::Uia(_) | Call::Msaa(_) | Call::Process(_) => {}
            Call::Registration(_) => panic!("the test scripted no hook"),
            Call::Files(_) => panic!("a reader reads no file while it runs"),
            Call::Menu(_) => panic!("a reader pops no menu"),
            Call::Shell(_) => panic!("a reader makes no call of Core's shell"),
        }
        let found = key(&self.canonical(call));
        let Some(queue) = self
            .answers
            .get_mut(&found)
            .filter(|queue| !queue.is_empty())
        else {
            if let Call::Msaa(MsaaCall::QueryIdentity { .. }) = call {
                // An object with no identity scripted has no interface.
                return Json::of(&Ok::<bool, i32>(false)).ok();
            }
            if let Call::Msaa(MsaaCall::Ia2Of { .. }) = call {
                // An object not scripted as `IAccessible2` is plain.
                return Json::of(&Ok::<Option<ObjectId>, i32>(None)).ok();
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
        // The change's range is its first object: the clone.
        if let (Some(to), Some(clone)) = (becomes, call.objects().first()) {
            self.aliases.insert(*clone, to);
        }
        answer
    }

    #[track_caller]
    fn unparsed(&mut self, call: &Call, error: &serde_json::Error) {
        panic!("{call:?}'s scripted answer is not its type: {error}");
    }

    #[track_caller]
    fn now(&mut self) -> u64 {
        let Some((now, fact)) = self.now else {
            panic!("the test scripted no time");
        };
        self.facts[fact].read = true;
        now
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
}

/// The facts a test scripts, each at the level of a reader's call, and
/// expanded once into the raw answers of the calls that read it.
impl Script {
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

    /// `element` caches `value` of `property`: a fact of the world, which
    /// no call need read.
    #[track_caller]
    pub(crate) fn caches(
        &mut self,
        element: &'static str,
        property: UiaPropertyId,
        value: &Value,
    ) -> &mut Self {
        let fact = self.world_fact(format!("{element} caches {}: {value:?}", property.0));
        for ignore_default in [false, true] {
            let call = Call::Uia(UiaCall::Cached {
                element: el(element),
                property,
                ignore_default,
            });
            self.put_soft(fact, &call, &Ok::<_, i32>(raw(value)));
        }
        self
    }

    /// `element`'s cache, read for `property`, which its request did not
    /// hold: a defect of the reader's, the one a cached read can make.
    #[track_caller]
    pub(crate) fn not_requested(
        &mut self,
        element: &'static str,
        property: UiaPropertyId,
    ) -> &mut Self {
        let fact = self.fact(format!("{element} did not request {property}"));
        for ignore_default in [false, true] {
            let call = Call::Uia(UiaCall::Cached {
                element: el(element),
                property,
                ignore_default,
            });
            let answer = Err::<Raw, _>(CachedFailure::NotRequested);
            self.put(fact, &call, &answer);
        }
        self
    }

    /// The focus, read with `cache` cached.
    #[track_caller]
    pub(crate) fn focused(
        &mut self,
        cache: &[UiaPropertyId],
        answer: Answer<ObjectId>,
    ) -> &mut Self {
        let fact = self.fact(format!("focused({cache:?}): {answer:?}"));
        let request = self.request(cache);
        let answer = Self::result(By::Uia, answer);
        self.put(fact, &Call::Uia(UiaCall::Focused { request }), &answer);
        self
    }

    /// `window`'s element, read with `cache` cached.
    #[track_caller]
    pub(crate) fn window_element(
        &mut self,
        window: WindowHandle,
        cache: &[UiaPropertyId],
        answer: Answer<ObjectId>,
    ) -> &mut Self {
        let fact = self.fact(format!(
            "window_element({}, {cache:?}): {answer:?}",
            window.0
        ));
        let request = self.request(cache);
        let answer = Self::result(By::Uia, answer);
        let call = Call::Uia(UiaCall::ElementFromHandle { window, request });
        self.put(fact, &call, &answer);
        self
    }

    /// `element` read again with `cache` cached.
    #[track_caller]
    pub(crate) fn refresh(
        &mut self,
        element: ObjectId,
        cache: &[UiaPropertyId],
        answer: Answer<ObjectId>,
    ) -> &mut Self {
        let fact = self.fact(format!("refresh({element:?}, {cache:?}): {answer:?}"));
        let request = self.request(cache);
        let answer = Self::result(By::Uia, answer);
        let call = Call::Uia(UiaCall::Refill { element, request });
        self.put(fact, &call, &answer);
        self
    }

    /// `element`'s current `property`.
    #[track_caller]
    pub(crate) fn current(
        &mut self,
        element: ObjectId,
        property: UiaPropertyId,
        access: Access,
        answer: Answer<Value>,
    ) -> &mut Self {
        let fact = self.fact(format!(
            "current({element:?}, {property}, {access:?}): {answer:?}"
        ));
        let answer = Self::result(By::Uia, answer.map(|value| raw(&value)));
        let call = Call::Uia(UiaCall::Current {
            element,
            property,
            ignore_default: access == Access::IgnoreDefault,
        });
        self.put(fact, &call, &answer);
        self
    }

    /// The elements `element`'s `property` names, each read with its window
    /// cached.
    #[track_caller]
    pub(crate) fn elements(
        &mut self,
        element: ObjectId,
        property: UiaPropertyId,
        answer: Answer<Vec<ObjectId>>,
    ) -> &mut Self {
        let fact = self.fact(format!("elements({element:?}, {property}): {answer:?}"));
        let call = Call::Uia(UiaCall::CurrentElements { element, property });
        match answer {
            Ok(named) if named.is_empty() => {
                let none: Result<ElementsOr<ObjectId>, i32> =
                    Ok(ElementsOr::Value(raw(&Value::Absent)));
                self.put(fact, &call, &none);
            }
            Ok(named) => {
                let answer: Result<_, i32> = Ok(ElementsOr::Elements(named.clone()));
                self.put(fact, &call, &answer);
                let request = self.request(&[crate::values::uia::NATIVE_WINDOW]);
                for id in named {
                    let call = Call::Uia(UiaCall::Refill {
                        element: id,
                        request,
                    });
                    self.put(fact, &call, &Ok::<_, i32>(id));
                }
            }
            Err(error) => {
                let answer: Result<ElementsOr<ObjectId>, i32> = Err(Self::code(By::Uia, error));
                self.put(fact, &call, &answer);
            }
        }
        self
    }

    /// `element`'s runtime id.
    #[track_caller]
    pub(crate) fn runtime_id(
        &mut self,
        element: ObjectId,
        answer: Answer<ElementKey>,
    ) -> &mut Self {
        let fact = self.fact(format!("runtime_id({element:?}): {answer:?}"));
        let answer = Self::result(By::Uia, answer.map(|key| key.runtime_id().0.clone()));
        let call = Call::Uia(UiaCall::RuntimeId { element });
        self.put(fact, &call, &answer);
        self
    }

    /// A step from `from` through `view`'s tree, with `cache` cached.
    #[track_caller]
    pub(crate) fn walk(
        &mut self,
        from: ObjectId,
        to: TreeStep,
        view: &Condition,
        cache: &[UiaPropertyId],
        answer: Answer<Option<ObjectId>>,
    ) -> &mut Self {
        let fact = self.fact(format!(
            "walk({from:?}, {to:?}, {view:?}, {cache:?}): {answer:?}"
        ));
        let walker = self.walker(view);
        let request = self.request(cache);
        let answer = Self::result(By::Uia, answer);
        let call = Call::Uia(UiaCall::Walk {
            walker,
            from,
            step: to,
            request,
        });
        self.put(fact, &call, &answer);
        self
    }

    /// `element`'s text pattern, none for `None`, answering `read` of it.
    #[track_caller]
    fn pattern_read<T: Serialize + Debug>(
        &mut self,
        element: ObjectId,
        what: &str,
        answer: Answer<Option<T>>,
        read: impl FnOnce(ObjectId) -> UiaCall,
    ) -> &mut Self {
        let fact = self.fact(format!("{what}({element:?}): {answer:?}"));
        let call = Call::Uia(UiaCall::TextPattern { element });
        match answer {
            Ok(None) => self.put(fact, &call, &Ok::<Option<ObjectId>, i32>(None)),
            Ok(Some(answer)) => {
                let pattern = self.pattern(element);
                self.put(fact, &call, &Ok::<_, i32>(Some(pattern)));
                self.put(fact, &Call::Uia(read(pattern)), &Ok::<_, i32>(answer));
            }
            Err(error) => {
                let code = Self::code(By::Uia, error);
                self.put(fact, &call, &Err::<Option<ObjectId>, i32>(code));
            }
        }
        self
    }

    /// `element`'s document range.
    #[track_caller]
    pub(crate) fn document(
        &mut self,
        element: ObjectId,
        answer: Answer<Option<ObjectId>>,
    ) -> &mut Self {
        self.pattern_read(element, "document", answer, |pattern| {
            UiaCall::DocumentRange { pattern }
        })
    }

    /// `element`'s selection.
    #[track_caller]
    pub(crate) fn selection(
        &mut self,
        element: ObjectId,
        answer: Answer<Option<Vec<ObjectId>>>,
    ) -> &mut Self {
        self.pattern_read(element, "selection", answer, |pattern| UiaCall::Selection {
            pattern,
        })
    }

    /// `element`'s visible ranges.
    #[track_caller]
    pub(crate) fn visible(
        &mut self,
        element: ObjectId,
        answer: Answer<Option<Vec<ObjectId>>>,
    ) -> &mut Self {
        self.pattern_read(element, "visible", answer, |pattern| {
            UiaCall::VisibleRanges { pattern }
        })
    }

    /// `range`'s text.
    #[track_caller]
    pub(crate) fn text(
        &mut self,
        range: ObjectId,
        length: TextLength,
        answer: Answer<Vec<u16>>,
    ) -> &mut Self {
        let fact = self.fact(format!("text({range:?}, {length:?}): {answer:?}"));
        let most = match length {
            TextLength::Most(most) => most.signed(),
            TextLength::Whole => -1,
        };
        let answer = Self::result(By::Uia, answer.map(Utf16::new));
        let call = Call::Uia(UiaCall::Text { range, most });
        self.put(fact, &call, &answer);
        self
    }

    /// Where `range`'s `end` lies against `other`'s `other_end`.
    #[track_caller]
    pub(crate) fn compare(
        &mut self,
        range: ObjectId,
        end: Endpoint,
        other: ObjectId,
        other_end: Endpoint,
        answer: Answer<i64>,
    ) -> &mut Self {
        let fact = self.fact(format!(
            "compare({range:?}, {end:?}, {other:?}, {other_end:?}): {answer:?}"
        ));
        let answer = answer
            .map(|order| i32::try_from(order).unwrap_or_else(|_| panic!("an order of {order}")));
        let answer = Self::result(By::Uia, answer);
        let call = Call::Uia(UiaCall::CompareEndpoints {
            range,
            end,
            other,
            other_end,
        });
        self.put(fact, &call, &answer);
        self
    }

    /// `range` expanded to `to`.
    #[track_caller]
    pub(crate) fn expand(
        &mut self,
        range: ObjectId,
        to: TextUnit,
        answer: Answer<ObjectId>,
    ) -> &mut Self {
        let fact = self.fact(format!("expand({range:?}, {to:?}): {answer:?}"));
        let call = Call::Uia(UiaCall::ExpandToEnclosingUnit { range, unit: to });
        let made = answer.as_ref().ok().copied();
        let answer = Self::result(By::Uia, answer.map(drop));
        self.change(fact, &call, &answer, made);
        self
    }

    /// `range` moved by `count` units of `by`.
    #[track_caller]
    pub(crate) fn move_by(
        &mut self,
        range: ObjectId,
        by: TextUnit,
        count: i32,
        answer: Answer<(ObjectId, i32)>,
    ) -> &mut Self {
        let fact = self.fact(format!("move_by({range:?}, {by:?}, {count}): {answer:?}"));
        let call = Call::Uia(UiaCall::Move {
            range,
            unit: by,
            count,
        });
        let made = answer.as_ref().ok().map(|(made, _)| *made);
        let answer = Self::result(By::Uia, answer.map(|(_, moved)| moved));
        self.change(fact, &call, &answer, made);
        self
    }

    /// `range` with its end moved by `characters`.
    #[track_caller]
    pub(crate) fn extend(
        &mut self,
        range: ObjectId,
        characters: i32,
        answer: Answer<ObjectId>,
    ) -> &mut Self {
        let fact = self.fact(format!("extend({range:?}, {characters}): {answer:?}"));
        let call = Call::Uia(UiaCall::MoveEndpointByUnit {
            range,
            end: Endpoint::End,
            unit: TextUnit::Character,
            count: characters,
        });
        let made = answer.as_ref().ok().copied();
        let answer = Self::result(By::Uia, answer.map(|_| characters));
        self.change(fact, &call, &answer, made);
        self
    }

    /// `range` with its `end` moved to `other`'s `other_end`.
    #[track_caller]
    pub(crate) fn set_end(
        &mut self,
        range: ObjectId,
        end: Endpoint,
        other: ObjectId,
        other_end: Endpoint,
        answer: Answer<ObjectId>,
    ) -> &mut Self {
        let fact = self.fact(format!(
            "set_end({range:?}, {end:?}, {other:?}, {other_end:?}): {answer:?}"
        ));
        let call = Call::Uia(UiaCall::MoveEndpointByRange {
            range,
            end,
            other,
            other_end,
        });
        let made = answer.as_ref().ok().copied();
        let answer = Self::result(By::Uia, answer.map(drop));
        self.change(fact, &call, &answer, made);
        self
    }

    /// A text attribute's value over `range`.
    #[track_caller]
    pub(crate) fn attribute(
        &mut self,
        range: ObjectId,
        attribute: UiaAttributeId,
        answer: Answer<Value>,
    ) -> &mut Self {
        let fact = self.fact(format!("attribute({range:?}, {attribute}): {answer:?}"));
        let answer = Self::result(By::Uia, answer.map(|value| raw(&value)));
        let call = Call::Uia(UiaCall::AttributeValue { range, attribute });
        self.put(fact, &call, &answer);
        self
    }

    /// Locale `id`'s name.
    #[track_caller]
    pub(crate) fn locale(&mut self, id: i32, answer: Option<&str>) -> &mut Self {
        let fact = self.fact(format!("locale({id}): {answer:?}"));
        let locale = u32::try_from(id).unwrap_or_else(|_| panic!("a locale of {id}"));
        let answer = answer.map(Utf16::from);
        self.put(fact, &Call::Uia(UiaCall::LocaleName { locale }), &answer);
        self
    }

    /// `range` selected.
    #[track_caller]
    pub(crate) fn select(&mut self, range: ObjectId, answer: Answer<()>) -> &mut Self {
        let fact = self.fact(format!("select({range:?}): {answer:?}"));
        let answer = Self::result(By::Uia, answer);
        let call = Call::Uia(UiaCall::Select { range });
        self.put(fact, &call, &answer);
        self
    }

    /// `element`'s `SetFocus` answers `answer`.
    #[track_caller]
    pub(crate) fn set_focus(&mut self, element: ObjectId, answer: Answer<()>) -> &mut Self {
        let fact = self.fact(format!("set_focus({element:?}): {answer:?}"));
        let answer = Self::result(By::Uia, answer);
        let call = Call::Uia(UiaCall::SetFocus { element });
        self.put(fact, &call, &answer);
        self
    }

    /// A remote program of `shapes` run on `element`'s text with `ranges`
    /// imported, answered as `answer`: its registers, or its failure's
    /// kind.
    #[track_caller]
    pub(crate) fn ran(
        &mut self,
        (element, ranges): (ObjectId, Vec<ObjectId>),
        shapes: &Shapes,
        answer: &Result<ProgramAnswer<ObjectId>, ProgramFailure>,
    ) -> &mut Self {
        let fact = self.fact(format!(
            "run({element:?}, {ranges:?}, {shapes:?}): {answer:?}"
        ));
        let call = Call::Uia(UiaCall::Run {
            element,
            ranges,
            shapes: shapes.clone(),
        });
        self.put(fact, &call, answer);
        self
    }

    /// The program process `pid` runs, `None` for one that has ended.
    #[track_caller]
    pub(crate) fn program(&mut self, pid: Pid, answer: Option<Program>) -> &mut Self {
        let fact = self.fact(format!("program({}): {answer:?}", pid.0));
        let open = Call::Process(ProcessCall::Open { pid });
        let Some(Program { key, name }) = answer else {
            self.put(fact, &open, &Err::<ObjectId, i32>(INVALID_PARAMETER));
            return self;
        };
        let run = match key {
            ProcessKey::Run(run) => run,
            ProcessKey::Unopenable(_) => {
                self.put(fact, &open, &Err::<ObjectId, i32>(ACCESS_DENIED));
                return self;
            }
        };
        let process = id_of(4, usize::try_from(pid.0).unwrap_or(usize::MAX));
        self.put(fact, &open, &Ok::<_, i32>(process));
        let image = match name {
            AppName::Read(name) => format!("C:\\{}.exe", name.as_str()),
            AppName::NotRead => String::new(),
        };
        // A wait of zero on a process that runs times out.
        let wait = Call::Process(ProcessCall::Wait {
            process,
            timeout: 0,
        });
        self.put(fact, &wait, &Ok::<bool, i32>(false));
        let created = Call::Process(ProcessCall::Created { process });
        self.put(fact, &created, &Ok::<_, i32>(run.created));
        let read = Call::Process(ProcessCall::Image { process });
        self.put(fact, &read, &Ok::<_, i32>(Utf16::from(image.as_str())));
        self
    }

    /// What `window`'s provider is.
    #[track_caller]
    pub(crate) fn provider(
        &mut self,
        window: WindowHandle,
        answer: Answer<ProviderAnswer>,
    ) -> &mut Self {
        let fact = self.fact(format!("provider({}): {answer:?}", window.0));
        let probe = match answer {
            Ok(ProviderAnswer::Provider) => Probe::Answered(PROVIDER_ANSWER),
            Ok(ProviderAnswer::NoProvider) => Probe::Answered(0),
            Ok(ProviderAnswer::TimedOut) => Probe::Failed(ERROR_TIMEOUT),
            Ok(ProviderAnswer::Failed) => Probe::Failed(ERROR_ACCESS_DENIED),
            Err(CallError::Gone) => Probe::Failed(ERROR_INVALID_WINDOW_HANDLE),
            Err(error @ (CallError::Refused | CallError::Failed(_) | CallError::Defect)) => {
                panic!(
                    "no probe answers {error:?}: a refused call is never made, so script the gate with refuse_from"
                )
            }
        };
        let call = Call::Uia(UiaCall::ProviderProbe { window });
        self.put(fact, &call, &probe);
        self
    }

    /// Whether `window` is hung.
    #[track_caller]
    pub(crate) fn hung(&mut self, window: WindowHandle, hung: bool) -> &mut Self {
        let fact = self.fact(format!("hung({}): {hung}", window.0));
        self.put(
            fact,
            &Call::Windows(WindowsCall::GhostOf { window }),
            &None::<WindowHandle>,
        );
        self.put(fact, &Call::Windows(WindowsCall::HungApp { window }), &hung);
        self
    }

    /// A window message's answer.
    #[track_caller]
    pub(crate) fn message(
        &mut self,
        window: WindowHandle,
        message: IntegerMessage,
        w: u64,
        l: i64,
        answer: Answer<i64>,
    ) -> &mut Self {
        let fact = self.fact(format!(
            "message({}, {message:?}, {w}, {l}): {answer:?}",
            window.0
        ));
        // A failed send is followed by `IsWindow`, which tells a gone
        // window from a failure.
        let (sent, exists) = match answer {
            Ok(answer) => {
                let answer =
                    isize::try_from(answer).unwrap_or_else(|_| panic!("an answer of {answer}"));
                (Ok(answer), None)
            }
            Err(CallError::Gone) => (Err(ERROR_INVALID_WINDOW_HANDLE_CODE), Some(false)),
            Err(CallError::Failed(AppFailure::Code(code))) => (Err(code.get()), Some(true)),
            Err(error @ (CallError::Refused | CallError::Failed(_) | CallError::Defect)) => {
                panic!("no message answers {error:?}")
            }
        };
        let call = Call::Msaa(MsaaCall::SendMessage {
            window,
            message,
            w: usize::try_from(w).unwrap_or_else(|_| panic!("a parameter of {w}")),
            l: isize::try_from(l).unwrap_or_else(|_| panic!("a parameter of {l}")),
        });
        let sent: Result<isize, i32> = sent;
        self.put(fact, &call, &sent);
        if let Some(exists) = exists {
            let call = Call::Windows(WindowsCall::IsWindow { window });
            self.put(fact, &call, &exists);
        }
        self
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
            window.0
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
        answer: Option<MsaaIds>,
    ) -> &mut Self {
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
    fn address(&mut self, fact: usize, object: ObjectId, answer: Option<MsaaIds>, soft: bool) {
        let identity = self.identity_of(object);
        let query = Call::Msaa(MsaaCall::QueryIdentity { object });
        let call = Call::Msaa(MsaaCall::IdentityString { object });
        let address = answer.map(|ids| (isize::from(ids.window), ids.object, ids.child));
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
        let as_text = |value: Value| match value {
            Value::Text(text) => Utf16::from(text.as_str()),
            // A field the object gives no text for reads as empty.
            Value::Absent => Utf16::from(""),
            other @ (Value::Bool(_)
            | Value::I4(_)
            | Value::R8(_)
            | Value::I4s(_)
            | Value::R8s(_)
            | Value::Mixed) => panic!("a text field scripted as {other:?}"),
        };
        let text = match field {
            Field::Name => Some(TextField::Name),
            Field::Value => Some(TextField::Value),
            Field::Description => Some(TextField::Description),
            Field::Shortcut => Some(TextField::Shortcut),
            Field::Role | Field::State | Field::Location => None,
        };
        if let Some(text) = text {
            let answer = Self::result(By::Msaa, answer.map(as_text));
            let call = Call::Msaa(MsaaCall::TextField {
                object,
                field: text,
            });
            self.put(fact, &call, &answer);
            return self;
        }
        match field {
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
            Field::Name | Field::Value | Field::Description | Field::Shortcut => {
                unreachable!("a text field is answered above")
            }
        }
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

    /// `window`'s facts, none for a window that does not exist.
    #[track_caller]
    pub(crate) fn window(&mut self, window: WindowHandle, facts: Option<WindowFacts>) -> &mut Self {
        let fact = self.fact(format!("window({}): {facts:?}", window.0));
        let w = window;
        let Some(facts) = facts else {
            self.put(
                fact,
                &Call::Windows(WindowsCall::IsWindow { window: w }),
                &false,
            );
            return self;
        };
        self.put(
            fact,
            &Call::Windows(WindowsCall::IsWindow { window: w }),
            &true,
        );
        let class = Utf16::from(facts.class.as_str());
        self.put(
            fact,
            &Call::Windows(WindowsCall::ClassName { window: w }),
            &Ok::<_, i32>(class),
        );
        let owner = Some(WindowOwner {
            thread: facts.thread,
            process: facts.program,
        });
        self.put(
            fact,
            &Call::Windows(WindowsCall::Owner { window: w }),
            &owner,
        );
        if facts.class == CONSOLE {
            let host = match facts.process {
                ServingProcess::Process(host) => Some(host),
                ServingProcess::UnreadConsole => None,
            };
            let client = facts.program;
            self.put(
                fact,
                &Call::Windows(WindowsCall::ConsoleHost { client }),
                &host,
            );
        }
        let visible = facts.visible;
        self.put(
            fact,
            &Call::Windows(WindowsCall::Visible { window: w }),
            &visible,
        );
        let ex_style = if facts.topmost { TOPMOST } else { 0 };
        self.put(
            fact,
            &Call::Windows(WindowsCall::ExStyle { window: w }),
            &Ok::<_, i32>(ex_style),
        );
        let style = isize::try_from(facts.style.0).unwrap_or_else(|_| panic!("a style word"));
        self.put_style(fact, w, style);
        self
    }

    /// `window`'s plain facts.
    #[track_caller]
    pub(crate) fn plain(&mut self, window: WindowHandle, read: PlainRead) -> &mut Self {
        let fact = self.fact(format!("plain({}): {read:?}", window.0));
        let w = window;
        let PlainRead::Found(facts) = read else {
            self.put(
                fact,
                &Call::Windows(WindowsCall::IsWindow { window: w }),
                &false,
            );
            return self;
        };
        self.put(
            fact,
            &Call::Windows(WindowsCall::IsWindow { window: w }),
            &true,
        );
        let visible = if facts.visible { VISIBLE } else { 0 };
        let disabled = if facts.disabled { DISABLED } else { 0 };
        self.put_style(fact, w, visible | disabled);
        let text = Utf16::from(facts.text.as_str());
        self.put(
            fact,
            &Call::Windows(WindowsCall::Text { window: w }),
            &Ok::<_, i32>(text),
        );
        self
    }

    /// `window`'s ancestor `which`.
    #[track_caller]
    pub(crate) fn ancestor(
        &mut self,
        window: WindowHandle,
        which: Ancestor,
        answer: Option<WindowHandle>,
    ) -> &mut Self {
        let fact = self.fact(format!("ancestor({}, {which:?}): {answer:?}", window.0));
        let call = Call::Windows(WindowsCall::Ancestor { window, which });
        self.put(fact, &call, &answer);
        self
    }

    /// The desktop window.
    #[track_caller]
    pub(crate) fn desktop(&mut self, answer: Option<WindowHandle>) -> &mut Self {
        let fact = self.fact(format!("desktop(): {answer:?}"));
        self.put(fact, &Call::Windows(WindowsCall::Desktop {}), &answer);
        self
    }

    /// The foreground window.
    #[track_caller]
    pub(crate) fn foreground(&mut self, answer: Option<WindowHandle>) -> &mut Self {
        let fact = self.fact(format!("foreground(): {answer:?}"));
        self.put(fact, &Call::Windows(WindowsCall::Foreground {}), &answer);
        self
    }

    /// The foreground thread's windows.
    #[track_caller]
    pub(crate) fn foreground_thread(&mut self, answer: Option<ThreadWindows>) -> &mut Self {
        let fact = self.fact(format!("foreground_thread(): {answer:?}"));
        let call = Call::Windows(WindowsCall::GuiThread {
            thread: GuiThreadOf::Foreground,
        });
        self.put(fact, &call, &answer);
        self
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::WindowHandle;

    use super::scripted;
    use crate::platform::Windows as _;

    /// A call the test did not script fails it.
    #[test]
    #[should_panic(expected = "a call the test did not script")]
    fn an_unscripted_call_fails_the_test() {
        let mut platform = scripted();
        let _ = platform.window(WindowHandle(31));
    }

    /// A fact no call read fails the test at its end.
    #[test]
    #[should_panic(expected = "scripted facts never read: [\"hung(31): false\"]")]
    fn a_fact_never_read_fails_the_test() {
        let mut platform = scripted();
        platform.world().hung(WindowHandle(31), false);
    }

    /// The k-th call so keyed takes the k-th answer, and the last answers
    /// every call after it.
    #[test]
    fn a_calls_answers_are_taken_in_order_and_the_last_kept() {
        let mut platform = scripted();
        platform.world().hung(WindowHandle(31), true);
        platform.world().hung(WindowHandle(31), false);
        assert!(platform.hung(WindowHandle(31)));
        assert!(!platform.hung(WindowHandle(31)));
        assert!(!platform.hung(WindowHandle(31)));
    }

    /// An answer no call reached fails the test at its end.
    #[test]
    #[should_panic(expected = "scripted facts never read: [\"hung(31): false\"]")]
    fn an_answer_no_call_reached_fails_the_test() {
        let mut platform = scripted();
        platform.world().hung(WindowHandle(31), true);
        platform.world().hung(WindowHandle(31), false);
        assert!(platform.hung(WindowHandle(31)));
    }
}

/// Each line a test's code logs: on the defect target or not, and its
/// level.
#[derive(Default)]
pub(crate) struct Lines(std::sync::Mutex<Vec<(bool, tracing::Level)>>);

impl Lines {
    pub(crate) fn taken(&self) -> Vec<(bool, tracing::Level)> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl tracing::Subscriber for Lines {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let metadata = event.metadata();
        let line = (
            metadata.target() == verbatim_model::DEFECT_TARGET,
            *metadata.level(),
        );
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(line);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// Runs `work` with every line it logs taken by the returned [`Lines`].
pub(crate) fn logged<T>(work: impl FnOnce() -> T) -> (T, Vec<(bool, tracing::Level)>) {
    let lines = std::sync::Arc::new(Lines::default());
    let got = tracing::subscriber::with_default(std::sync::Arc::clone(&lines), work);
    (got, lines.taken())
}
