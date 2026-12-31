//! An API declared by `api!`, recorded through [`Recorded`] into a writer
//! that keeps its lines, and answered again through [`Replayed`] from them.
//! The recorder's own lines and their loader are tested in the recording
//! crate.

mod callbacks;
mod objects;
mod passed;
mod turns;

use std::collections::BTreeSet;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::{Arc, Mutex, PoisonError};

use super::callback::{ReplayedSink, WinEventSink};
use super::msaa::Reached;
use super::others::LinkApi;
use super::program::{CaretAnswer, ProgramAnswer, StepAnswer, StepRead};
use super::uia::ElementsOr;
use super::{
    Call, Callback, Cd, Count, Counted, El, En, FilesObjects, Gate, Gated, I2, MenuObjects, Misses,
    MsaaObjects, Named, Ob, ObjectRef, Only, P, Pr, ProcessObjects, Pt, Reach, Recorded, Replayed,
    Rn, Rq, Source, Stamp, UiaObjects, Unmade, Wk, Writes,
};
use crate::blob::{BlobRef, Hash};
use crate::ids::PipePlace;
use crate::json::Json;
use crate::object::{ObjectId, RefId, ThreadNo, as_text};
use crate::start::FileRead;

/// Every API's kinds of object, which the test API's shapes name.
pub trait TestObjects:
    UiaObjects + MsaaObjects + ProcessObjects + MenuObjects + FilesObjects
{
}

impl<T: UiaObjects + MsaaObjects + ProcessObjects + MenuObjects + FilesObjects> TestObjects for T {}

api! {
    /// An API of windows that each hold one element, for these tests.
    pub trait TestApi, calls TestCall, kinds TestKind, in Test, gated, over TestObjects, recorded over FilesObjects<Blob = Vec<u8>> {
        /// The element of a window.
        ElementOf => fn element_of(window: P<isize>) -> Result<El, P<i32>>, reads, counts UiaConnecting;
        /// An element's name.
        NameOf => fn name_of(element: El) -> Result<P<String>, P<i32>>, reads, counts Uia;
        /// An element's children.
        Kids => fn kids(element: El) -> Vec<El>, reads, counts nothing;
        /// A window's file: its bytes, a blob, or an error.
        FileOf => fn file_of(window: P<isize>) -> super::others::Rd, reads, counts nothing;
        /// One object of each kind, in one answer.
        EachKind => fn each_kind() -> ((El, (Rn, (Rq, (Wk, (Cd, Pt))))), (Ob, (I2, (Pr, En)))), reads, counts nothing;
        /// The shapes that hold an API's objects inside a type of its own,
        /// of UI Automation's objects it is given.
        Holding => fn holding(ranges: Vec<Rn>, request: Rq, walker: Wk, condition: Cd, pattern: Pt) -> (Named, (Reach, super::program::Answered)), reads, counts nothing;
        /// One call taking each other kind.
        Others => fn others(object: Ob, ia2: I2, process: Pr, ending: En) -> P<()>, reads, counts nothing;
    }
}

/// A line the test writer keeps: the kinds of a recording's lines that
/// [`Writes`] writes, as the recording's own lines hold them
/// (`verbatim_recording_line::line::Kind`, which depends on this crate).
#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Typed(Typed),
    Returned(Returned),
    Copy(Copied),
    Release(Release),
    Released(NonZeroU64),
    Clock(Clock),
    Delivered(Delivered),
    Refused(Refused),
    Take(Stamp),
    Over,
}

impl Kind {
    /// The kind's name, as the recording's line names it.
    fn name(&self) -> &'static str {
        match self {
            Self::Typed(_) => "typed",
            Self::Returned(_) => "returned",
            Self::Copy(_) => "copy",
            Self::Release(_) => "release",
            Self::Released(_) => "released",
            Self::Clock(_) => "clock",
            Self::Delivered(_) => "delivered",
            Self::Refused(_) => "refused",
            Self::Take(_) => "take",
            Self::Over => "over",
        }
    }

    /// The kind's content, as the recording's line writes it.
    fn content(&self) -> Result<String, serde_json::Error> {
        match self {
            Self::Typed(Typed(call)) => serde_json::to_string(call),
            Self::Returned(Returned { call, answer }) => serde_json::to_string(&(call, answer)),
            Self::Copy(content) => serde_json::to_string(content),
            Self::Release(content) => serde_json::to_string(content),
            Self::Released(release) => serde_json::to_string(release),
            Self::Clock(content) => serde_json::to_string(content),
            Self::Delivered(content) => serde_json::to_string(content),
            Self::Refused(content) => serde_json::to_string(content),
            Self::Take(_) | Self::Over => Ok(self.name().to_owned()),
        }
    }
}

/// A call made.
#[derive(Clone, Debug, PartialEq)]
struct Typed(Call);

/// A call's answer.
#[derive(Clone, Debug, PartialEq)]
struct Returned {
    call: NonZeroU64,
    answer: Json,
}

/// A new reference to an object.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct Copied {
    #[serde(serialize_with = "as_text")]
    reference: RefId,
    object: ObjectId,
}

/// A reference dropped.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct Release {
    #[serde(serialize_with = "as_text")]
    reference: RefId,
    object: ObjectId,
}

/// A clock read.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct Clock {
    us: u64,
}

/// A callback delivered to a registration.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct Delivered {
    to: ObjectId,
    callback: Callback,
    trace: std::num::NonZeroU64,
}

/// A call the gate refused.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct Refused {}

thread_local! {
    /// Whether this thread's fake worker was abandoned.
    static ABANDONED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The calls a gate let through, in order.
#[derive(Debug, Default)]
struct Tally(Vec<Counted>);

impl Count for Tally {
    fn count(&mut self, counted: Counted) {
        self.0.push(counted);
    }
}

/// A writer that keeps its lines, numbered from 1, and mints the ids of
/// thread 1.
#[derive(Debug, Default)]
struct Written {
    lines: Mutex<Vec<Kind>>,
    minted: Mutex<u32>,
    /// The blob store: each stored content once, by its hash.
    blobs: Mutex<Vec<(Hash, Arc<[u8]>)>>,
    /// Whether the store fails, as a full disk makes it.
    store_fails: std::sync::atomic::AtomicBool,
}

impl Written {
    fn new() -> &'static Self {
        Box::leak(Box::default())
    }

    fn lines(&self) -> Vec<Kind> {
        self.lines
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The next number of thread 1's count.
    fn count(&self) -> NonZeroU32 {
        let mut minted = self.minted.lock().unwrap_or_else(PoisonError::into_inner);
        *minted += 1;
        NonZeroU32::new(*minted).unwrap()
    }

    fn push(&self, kind: Kind) -> NonZeroU64 {
        let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        lines.push(kind);
        NonZeroU64::new(lines.len() as u64).unwrap()
    }
}

impl Writes for Written {
    fn typed(&self, call: &mut dyn FnMut() -> Option<Call>, _: Only) -> Option<NonZeroU64> {
        Some(self.push(Kind::Typed(Typed(call()?))))
    }

    fn returned(&self, call: NonZeroU64, answer: Result<Json, serde_json::Error>, _: Only) {
        self.push(Kind::Returned(Returned {
            call,
            answer: answer.unwrap(),
        }));
    }

    fn mint(&self, _: Only) -> ObjectRef {
        ObjectRef::first(ObjectId {
            thread: ThreadNo(NonZeroU32::MIN),
            n: self.count(),
        })
    }

    fn copy(&self, of: ObjectRef, _: Only) -> ObjectRef {
        let ObjectRef::Id { object, .. } = of else {
            return ObjectRef::Off;
        };
        let reference = RefId::copied(ThreadNo(NonZeroU32::MIN), self.count());
        self.push(Kind::Copy(Copied { reference, object }));
        ObjectRef::Id { object, reference }
    }

    fn release(&self, held: ObjectRef, _: Only) -> Option<NonZeroU64> {
        let ObjectRef::Id { object, reference } = held else {
            return None;
        };
        Some(self.push(Kind::Release(Release { reference, object })))
    }

    fn released(&self, release: NonZeroU64, _: Only) {
        self.push(Kind::Released(release));
    }

    fn send(
        &self,
        _: super::route::Route,
        _: &mut dyn FnMut() -> Result<Json, serde_json::Error>,
        _: Only,
    ) -> Stamp {
        panic!("the API's tests hand nothing on")
    }

    fn pipe_send(&self, at: PipePlace, _: Only) {
        panic!("the API's tests write no pipe: {at:?}")
    }

    fn unwritten(&self, at: PipePlace, _: &std::io::Error, _: Only) {
        panic!("the API's tests write no pipe: {at:?}")
    }

    fn receive(
        &self,
        at: PipePlace,
        _: &mut dyn FnMut() -> Result<Json, serde_json::Error>,
        _: Only,
    ) -> Stamp {
        panic!("the API's tests read no pipe: {at:?}")
    }

    fn take(
        &self,
        stamp: Stamp,
        _: &mut dyn FnMut() -> Result<Json, serde_json::Error>,
        _: Only,
    ) -> Option<u64> {
        self.push(Kind::Take(stamp));
        None
    }

    fn timer(&self, _: u64, _: Only) -> Option<u64> {
        panic!("the API's tests step no timer")
    }

    fn due(&self, due: u64, _: Only) {
        panic!("the API's tests step no timer, due at {due}")
    }

    fn halt(&self, halt: super::Halt<'_>, _: Only) {
        panic!("the API's tests end no root: {halt:?}")
    }

    fn over(&self, _: &super::Over, _: Only) {
        self.push(Kind::Over);
    }

    fn frame(&self, _: std::num::NonZeroU32, _: &[u8], _: Only) -> Option<u64> {
        None
    }

    fn failed(&self, _: &std::io::Error, _: Only) {}

    fn clock(&self, us: u64, _: Only) {
        self.push(Kind::Clock(Clock { us }));
    }

    fn delivered(
        &self,
        to: ObjectRef,
        callback: &mut dyn FnMut() -> Callback,
        trace: std::num::NonZeroU64,
        _: Only,
    ) -> Option<NonZeroU64> {
        if let ObjectRef::Id { object: to, .. } = to {
            self.push(Kind::Delivered(Delivered {
                to,
                trace,
                callback: callback(),
            }));
        }
        None
    }

    fn left(&self, delivered: NonZeroU64, _: Only) {
        panic!("this recorder's `delivered` lines are given no number: {delivered}")
    }

    fn refused(&self, why: super::Refusal, _: Only) {
        assert_eq!(why, super::Refusal::Abandoned, "the gate's one");
        self.push(Kind::Refused(Refused {}));
    }

    /// Stores `bytes` under a test hash, their length and first bytes,
    /// since this crate computes no SHA-256; the recording crate's store
    /// is tested with the real hash.
    fn store(&self, bytes: &[u8], _: Only) -> BlobRef {
        if self.store_fails.load(std::sync::atomic::Ordering::Relaxed) {
            return BlobRef::Off;
        }
        let mut digest = [0_u8; 32];
        digest[0] = u8::try_from(bytes.len()).expect("a test's blob is short");
        for (to, from) in digest[1..].iter_mut().zip(bytes) {
            *to = *from;
        }
        let hash = Hash::new(digest);
        let mut blobs = self.blobs.lock().unwrap_or_else(PoisonError::into_inner);
        if !blobs.iter().any(|(stored, _)| *stored == hash) {
            blobs.push((hash, Arc::from(bytes)));
        }
        BlobRef::Stored(hash)
    }
}

/// [`TestApi::each_kind`]'s live answer: UI Automation's objects, then the
/// others'.
type EachKind = (
    (String, (String, (String, (String, (String, String))))),
    (String, (String, (String, String))),
);

/// A live API whose elements are their names.
#[derive(Debug)]
struct Fake;

impl Misses for Fake {
    type Miss = std::convert::Infallible;
}

impl super::Live for Fake {}

impl UiaObjects for Fake {
    type Element = String;
    type Range = String;
    type Request = String;
    type Walker = String;
    type Condition = String;
    type Pattern = String;
}

impl MsaaObjects for Fake {
    type Object = String;
    type Ia2 = String;
}

impl ProcessObjects for Fake {
    type Process = String;
}

impl MenuObjects for Fake {
    type Ending = String;
}

impl FilesObjects for Fake {
    type Blob = Vec<u8>;
}

impl TestApi for Fake {
    fn element_of(&mut self, window: &isize) -> Result<Result<String, i32>, Self::Miss> {
        Ok(match window {
            1 => Ok("list".to_owned()),
            _ => Err(-1),
        })
    }

    fn name_of(&mut self, element: &String) -> Result<Result<String, i32>, Self::Miss> {
        Ok(Ok(element.to_uppercase()))
    }

    fn kids(&mut self, element: &String) -> Result<Vec<String>, Self::Miss> {
        Ok(vec![format!("{element}.0"), format!("{element}.1")])
    }

    fn file_of(&mut self, window: &isize) -> Result<FileRead<Vec<u8>>, Self::Miss> {
        Ok(match window {
            0 => FileRead::Code(2),
            _ => FileRead::Blob(format!("file {window}").into_bytes()),
        })
    }

    fn each_kind(&mut self) -> Result<EachKind, Self::Miss> {
        let own = str::to_owned;
        let uia = (
            own("element"),
            (
                own("range"),
                (
                    own("request"),
                    (own("walker"), (own("condition"), own("pattern"))),
                ),
            ),
        );
        let others = (own("object"), (own("ia2"), (own("process"), own("ending"))));
        Ok((uia, others))
    }

    fn holding(
        &mut self,
        ranges: &Vec<String>,
        _: &String,
        _: &String,
        _: &String,
        _: &String,
    ) -> Result<(ElementsOr<String>, (Reached<String>, ProgramAnswer<String>)), Self::Miss> {
        let caret = CaretAnswer {
            has: Ok(true),
            range: Ok(ranges.first().cloned()),
            caret: Ok(None),
            empty: Ok(true),
            end: Ok(None),
            from_top: Ok(0),
            before: None,
        };
        let answer = ProgramAnswer {
            text: Ok(true),
            steps: vec![StepAnswer {
                ran: None,
                read: StepRead::Caret(caret),
            }],
        };
        let named = ElementsOr::Elements(vec!["one".to_owned(), "two".to_owned()]);
        Ok((named, (Reached::Object("reached".to_owned()), answer)))
    }

    fn others(&mut self, _: &String, _: &String, _: &String, _: &String) -> Result<(), Self::Miss> {
        Ok(())
    }
}

impl LinkApi for Fake {
    fn abandoned(&mut self) -> Result<bool, Self::Miss> {
        Ok(ABANDONED.get())
    }
}

/// The calls a recorded session makes: the names of a window's element
/// and of its first child, through a clone, then a failed read.
fn session<A: TestApi>(api: &mut A) -> Result<(String, String, i32), A::Miss> {
    let element = api.element_of(&1)?.unwrap();
    let name = api.name_of(&element)?.unwrap();
    let children = api.kids(&element)?;
    let first = children[0].clone();
    drop(children);
    let child = api.name_of(&first)?.unwrap();
    let failed = api.element_of(&2)?.unwrap_err();
    Ok((name, child, failed))
}

/// A source over a log's lines: each call answered by the first unused
/// recorded call equal to it.
#[derive(Debug)]
struct Lines {
    calls: Vec<(NonZeroU64, Call)>,
    /// The `refused` lines, by number.
    refusals: Vec<NonZeroU64>,
    /// The line last used.
    at: u64,
    answers: Vec<(NonZeroU64, Json)>,
    used: BTreeSet<NonZeroU64>,
    misses: Vec<String>,
    /// The sinks of the hooks replayed, by the hook's id.
    hooks: Vec<(ObjectId, WinEventSink)>,
    /// The sinks of the UI Automation handlers replayed, by the handler's
    /// id.
    handlers: Vec<(ObjectId, ReplayedSink)>,
    /// The blob store the writer kept.
    blobs: Vec<(Hash, Arc<[u8]>)>,
}

impl Lines {
    fn of(written: &Written) -> Self {
        let mut calls = Vec::new();
        let mut answers = Vec::new();
        let mut refusals = Vec::new();
        for (n, kind) in (1..).zip(written.lines()) {
            let n = NonZeroU64::new(n).unwrap();
            if let Kind::Refused(Refused {}) = &kind {
                refusals.push(n);
            } else if let Kind::Typed(Typed(call)) = &kind {
                calls.push((n, call.clone()));
            } else if let Kind::Returned(Returned { call: of, answer }) = &kind {
                answers.push((*of, answer.clone()));
            }
        }
        Self {
            calls,
            refusals,
            at: 0,
            answers,
            used: BTreeSet::new(),
            misses: Vec::new(),
            blobs: written
                .blobs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
            hooks: Vec::new(),
            handlers: Vec::new(),
        }
    }
}

impl Source for Lines {
    fn answer(&mut self, call: &Call) -> Option<Json> {
        let found = self
            .calls
            .iter()
            .find(|(n, recorded)| recorded == call && !self.used.contains(n))
            .map(|(n, _)| *n);
        let Some(n) = found else {
            self.misses.push(format!("{call:?}"));
            return None;
        };
        self.used.insert(n);
        self.at = n.get();
        self.answers
            .iter()
            .find(|(of, _)| *of == n)
            .map(|(_, answer)| answer.clone())
    }

    fn unparsed(&mut self, call: &Call, error: &serde_json::Error) {
        self.misses.push(format!("{call:?}: {error}"));
    }

    fn now(&mut self) -> Option<u64> {
        Some(0)
    }

    fn began(&mut self) -> Option<u64> {
        panic!("the API's tests replay no thread's turns");
    }

    fn timer(&mut self, due: u64) -> bool {
        panic!("the API's tests replay no timer, due at {due}");
    }

    fn due(&mut self, due: Option<u64>) -> bool {
        panic!("the API's tests replay no timer, due at {due:?}");
    }

    fn dropped(&mut self) -> Option<super::Refusal> {
        panic!("the API's tests read in no callback");
    }

    fn hooked(&mut self, hook: ObjectId, sink: WinEventSink) {
        self.hooks.push((hook, sink));
    }

    fn handled(&mut self, handler: ObjectId, sink: ReplayedSink) {
        self.handlers.push((handler, sink));
    }

    fn registering(&mut self, asked: &super::Asked) -> Option<ObjectId> {
        let mut unused = self.calls.iter().filter(|(n, _)| !self.used.contains(n));
        let found = unused.find_map(|(_, recorded)| {
            let Call::Registration(super::Registration::Sink { asked: of, id }) = recorded else {
                return None;
            };
            (of == asked).then_some(*id)
        });
        if found.is_none() {
            self.misses.push(format!("{asked:?}"));
        }
        found
    }

    fn handed(&self, _: super::route::Route, _: &str) -> Option<std::num::NonZeroU64> {
        None
    }

    fn refused(&mut self) -> bool {
        let next_call = self
            .calls
            .iter()
            .map(|(n, _)| n.get())
            .find(|n| *n > self.at)
            .unwrap_or(u64::MAX);
        let refusal = self
            .refusals
            .iter()
            .map(|n| n.get())
            .find(|n| *n > self.at && *n < next_call);
        if let Some(n) = refusal {
            self.at = n;
        }
        refusal.is_some()
    }

    fn unwritten(&mut self, _: std::num::NonZeroU32) -> Option<std::io::Error> {
        panic!("the API's tests write nothing to Core");
    }

    fn blob(&mut self, call: &Call, hash: Hash) -> Option<Arc<[u8]>> {
        let found = self.blobs.iter().find(|(stored, _)| *stored == hash);
        if found.is_none() {
            self.misses.push(format!("{call:?}: no blob {hash}"));
        }
        found.map(|(_, bytes)| Arc::clone(bytes))
    }
}

/// A file's bytes are stored once, by their hash, and the answer's line
/// names the hash, never the bytes; a second read of the same bytes stores
/// nothing more. The replay answers the read with the bytes the store
/// gave back, and a read whose blob the store lacks is a miss, never a
/// file of no bytes.
#[test]
fn a_blob_is_stored_once_and_replayed_from_the_store() {
    assert_eq!(TestKind::FileOf.counted(), None);
    let written = Written::new();
    let mut recorded = Recorded::new(Fake, written);
    let Ok(FileRead::Blob(kept)) = recorded.file_of(&7) else {
        panic!("a blob");
    };
    assert_eq!(kept.bytes(), b"file 7");
    let Ok(FileRead::Blob(again)) = recorded.file_of(&7) else {
        panic!("a blob");
    };
    assert_eq!(again.stored(), kept.stored());
    assert_eq!(recorded.file_of(&0), Ok(FileRead::Code(2)));
    let BlobRef::Stored(hash) = kept.stored() else {
        panic!("stored");
    };
    assert_eq!(written.blobs.lock().unwrap().len(), 1);
    let answers: Vec<String> = written
        .lines()
        .iter()
        .filter_map(|kind| match kind {
            Kind::Returned(returned) => Some(returned.answer.text().to_owned()),
            Kind::Release(_)
            | Kind::Released(_)
            | Kind::Clock(_)
            | Kind::Typed(_)
            | Kind::Copy(_)
            | Kind::Delivered(_)
            | Kind::Refused(_)
            | Kind::Take(_)
            | Kind::Over => None,
        })
        .collect();
    assert_eq!(
        answers,
        [
            format!("{{\"blob\":\"{hash}\"}}"),
            format!("{{\"blob\":\"{hash}\"}}"),
            "{\"code\":2}".to_owned()
        ]
    );
    let lines = written.lines();
    let Kind::Typed(Typed(call)) = &lines[0] else {
        panic!("a typed line");
    };
    let Kind::Returned(returned) = &lines[1] else {
        panic!("its answer");
    };
    assert_eq!(call.answered_blobs(&returned.answer).unwrap(), [hash]);

    let mut replayed = Replayed::new(Lines::of(written));
    let Ok(FileRead::Blob(bytes)) = replayed.file_of(&7) else {
        panic!("the bytes");
    };
    assert_eq!(&*bytes, b"file 7");
    replayed.source_mut().blobs.clear();
    assert!(replayed.file_of(&7).is_err());
    assert_eq!(replayed.source_mut().misses.len(), 1);
}

/// A blob the store could not keep is never named: its call's answer is
/// not written, as an object with no id is not, while the live run reads
/// its bytes unchanged.
#[test]
fn a_blob_not_stored_writes_no_answer() {
    let written = Written::new();
    written
        .store_fails
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let mut recorded = Recorded::new(Fake, written);
    let Ok(FileRead::Blob(kept)) = recorded.file_of(&7) else {
        panic!("a blob");
    };
    assert_eq!(kept.bytes(), b"file 7");
    assert_eq!(kept.stored(), BlobRef::Off);
    let kinds: Vec<&str> = written.lines().iter().map(Kind::name).collect();
    assert_eq!(kinds, ["typed"]);
}

/// The gate asks before each counted call and counts it as its kind says;
/// once the worker is abandoned it refuses, writing one `refused` line in
/// place of the call and asking no more, while a call counted as nothing is
/// still made. The replay's gate, over those lines, refuses at the same
/// call and counts the same.
#[test]
fn the_gate_refuses_once_abandoned_and_the_replay_refuses_there() {
    assert_eq!(TestKind::ElementOf.counted(), Some(Counted::UiaConnecting));
    assert_eq!(TestKind::NameOf.counted(), Some(Counted::Uia));
    assert_eq!(TestKind::Kids.counted(), None);
    ABANDONED.set(false);
    let written = Written::new();
    let mut gated = Gated::new(Recorded::new(Fake, written), Tally::default());
    let element = gated.element_of(&1).unwrap().unwrap();
    assert_eq!(gated.name_of(&element).unwrap(), Ok("LIST".to_owned()));
    ABANDONED.set(true);
    assert_eq!(gated.name_of(&element).unwrap_err(), Unmade::Refused);
    assert_eq!(gated.element_of(&1).unwrap_err(), Unmade::Refused);
    assert_eq!(gated.kids(&element).unwrap().len(), 2);
    assert_eq!(gated.gate(), Gate::Abandoned);
    assert_eq!(gated.count_mut().0, [Counted::UiaConnecting, Counted::Uia]);
    ABANDONED.set(false);
    drop(element);
    let kinds: Vec<&str> = written.lines().iter().map(Kind::name).collect();
    assert_eq!(
        kinds,
        [
            "typed", "returned", // element_of(1)
            "typed", "returned", // name_of
            "refused",  // name_of, refused; element_of, refused unasked
            "typed", "returned", // kids, made
            "release", "released", "release", "released", "release", "released",
        ]
    );

    let mut replayed = Gated::new(Replayed::new(Lines::of(written)), Tally::default());
    let element = replayed.element_of(&1).unwrap().unwrap();
    assert_eq!(replayed.name_of(&element).unwrap(), Ok("LIST".to_owned()));
    assert_eq!(replayed.name_of(&element).unwrap_err(), Unmade::Refused);
    assert_eq!(replayed.element_of(&1).unwrap_err(), Unmade::Refused);
    assert_eq!(replayed.kids(&element).unwrap().len(), 2);
    assert_eq!(
        replayed.count_mut().0,
        [Counted::UiaConnecting, Counted::Uia]
    );
    assert_eq!(replayed.source_mut().misses, Vec::<String>::new());
}

/// The replay's gate lets a call through where the recording holds no
/// `refused` line, so a recording made with the worker live replays live.
#[test]
fn the_replay_gate_is_open_where_no_refusal_was_recorded() {
    ABANDONED.set(false);
    let written = Written::new();
    let mut gated = Gated::new(Recorded::new(Fake, written), Tally::default());
    let element = gated.element_of(&1).unwrap().unwrap();
    drop(element);
    let mut replayed = Gated::new(Replayed::new(Lines::of(written)), Tally::default());
    assert!(replayed.element_of(&1).unwrap().is_ok());
    assert_eq!(replayed.gate(), Gate::Open);
}

/// Every call writes a `typed` line before it and a `returned` line after,
/// its objects as their ids; a clone writes a `copy` and each reference's
/// drop its own `release`.
#[test]
fn a_recorded_api_writes_each_call_and_answer() {
    let written = Written::new();
    let answered = session(&mut Recorded::new(Fake, written)).unwrap();
    assert_eq!(answered, ("LIST".to_owned(), "LIST.0".to_owned(), -1));
    let lines = written.lines();
    let kinds: Vec<&str> = lines.iter().map(Kind::name).collect();
    assert_eq!(
        kinds,
        [
            "typed", "returned", // element_of(1)
            "typed", "returned", // name_of
            "typed", "returned", // children
            "copy",     // the clone, then both children's release
            "release", "released", "release", "released", //
            "typed", "returned", // name_of(first)
            "typed", "returned", // element_of(2)
            "release", "released", "release", "released", // first, then the element
        ]
    );
    let content = |at: usize| lines[at].content().unwrap();
    assert_eq!(content(0), r#"["test element_of",1]"#);
    assert_eq!(content(1), r#"[1,{"Ok":"o1.1"}]"#);
    // The first child's clone, read and released after the child itself, by
    // the child's id, its own number in its copy and its release alone.
    assert_eq!(content(6), r#"{"reference":"r1.4","object":"o1.2"}"#);
    assert_eq!(content(7), r#"{"reference":"r1.2","object":"o1.2"}"#);
    assert_eq!(content(11), r#"["test name_of","o1.2"]"#);
    assert_eq!(content(14), r#"[14,{"Err":-1}]"#);
    assert_eq!(content(15), r#"{"reference":"r1.4","object":"o1.2"}"#);
}

/// The end of a release is written once the object is released, with what its own
/// release released inside it, and by its `release` line's number.
#[test]
fn a_releases_end_is_written_once_the_object_is_released() {
    /// An object whose release takes a line of its own, and may let go of another.
    struct Slow {
        written: &'static Written,
        _holds: Option<Box<super::Held<Self>>>,
    }
    impl Drop for Slow {
        fn drop(&mut self) {
            self.written.push(Kind::Clock(Clock { us: 7 }));
        }
    }
    let written = Written::new();
    let holding = |held| {
        super::Held::minted(
            Slow {
                written,
                _holds: held,
            },
            written,
        )
    };
    let inner = holding(None);
    drop(holding(Some(Box::new(inner))));
    let lines = written.lines();
    let kinds: Vec<&str> = lines.iter().map(Kind::name).collect();
    assert_eq!(
        kinds,
        [
            "release", "clock", "release", "clock", "released", "released"
        ]
    );
    let begun = |line: u64| Kind::Released(NonZeroU64::new(line).unwrap());
    assert_eq!(lines[4..], [begun(3), begun(1)]);
}

/// The replay answers every call of the same session as it was recorded,
/// with no miss.
#[test]
fn a_replayed_api_answers_as_recorded() {
    let written = Written::new();
    let recorded = session(&mut Recorded::new(Fake, written)).unwrap();
    let mut replayed = Replayed::new(Lines::of(written));
    assert_eq!(session(&mut replayed), Ok(recorded));
    assert_eq!(replayed.source().misses, Vec::<String>::new());
}

/// A call the recording lacks is a miss, listed, and the caller stops.
#[test]
fn a_call_the_recording_lacks_is_a_miss() {
    let written = Written::new();
    let mut recorded = Recorded::new(Fake, written);
    recorded.element_of(&1).unwrap().unwrap();
    let mut replayed = Replayed::new(Lines::of(written));
    assert!(replayed.element_of(&7).is_err());
    assert_eq!(replayed.source().misses.len(), 1);
}

/// A call is written `[kind, args...]` and read back as it was; a call
/// whose kind names no method, or whose arguments are one too few or too
/// many, is refused.
#[test]
fn a_call_is_its_kind_then_its_arguments() {
    let calls = [
        crate::api::Call::Test(TestCall::ElementOf { window: 1 }),
        crate::api::Call::Registration(crate::api::Registration::Sink {
            asked: crate::api::Asked::WinEvent {
                event: 0x8005,
                process: crate::api::HookScope::One(verbatim_model::Pid::of::<7>()),
            },
            id: "o3.2".parse().unwrap(),
        }),
        crate::api::Call::Registration(crate::api::Registration::UiaGroup {}),
    ];
    let texts: Vec<String> = calls
        .iter()
        .map(|call| serde_json::to_string(call).unwrap())
        .collect();
    assert_eq!(
        texts,
        [
            r#"["test element_of",1]"#,
            r#"["registration win_event",32773,{"one":7},"o3.2"]"#,
            r#"["registration uia_group"]"#,
        ]
    );
    for (call, text) in calls.iter().zip(&texts) {
        assert_eq!(
            &serde_json::from_str::<crate::api::Call>(text).unwrap(),
            call
        );
    }
    for bad in [
        r#"["test element_of"]"#,
        r#"["test element_of",1,2]"#,
        r#"["test elements",1]"#,
        r#"["testelement_of",1]"#,
        r#"["registration win_event",32773]"#,
        r#"["registration win_event",32773,"all_processes"]"#,
        r#"["registration uia_group",1]"#,
        r"[]",
    ] {
        assert!(
            serde_json::from_str::<crate::api::Call>(bad).is_err(),
            "{bad}"
        );
    }
}
