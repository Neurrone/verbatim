//! An API declared by `api!`, recorded through [`Recorded`] into a writer
//! that keeps its lines, and answered again through [`Replayed`] from them.
//! The recorder's own lines and their loader are tested in the recording
//! crate.

mod callbacks;
mod objects;

use std::collections::BTreeSet;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::{Arc, Mutex, PoisonError};

use super::callback::{Handled, ReplayedSink, TreeScope, UiaCallback, UiaSink, WinEventSink};
use super::others::LinkApi;
use super::uia::UiaPropertyId;
use super::{
    Call, Callback, Copies, Count, Counted, El, Gate, Gated, Missed, ObjectRef, Objects, Only, P,
    Recorded, Replayed, Source, Unmade, Writes,
};
use crate::blob::{BlobRef, Hash};
use crate::json::Json;
use crate::object::{ObjectId, ThreadNo};
use crate::start::FileRead;

use super::callback::UiaEventApi;
use callbacks::{FOLLOW, UIA_SINKS, names};
use objects::{ids_of, object};

api! {
    /// An API of windows that each hold one element, for these tests.
    pub trait TestApi, calls TestCall, kinds TestKind, in Test, gated {
        /// The element of a window.
        ElementOf => fn element_of(window: P<isize>) -> Result<El, P<i32>>, counts UiaConnecting;
        /// An element's name.
        NameOf => fn name_of(element: El) -> Result<P<String>, P<i32>>, counts Uia;
        /// An element's children.
        Kids => fn kids(element: El) -> Vec<El>, counts nothing;
        /// A window's file: its bytes, a blob, or an error.
        FileOf => fn file_of(window: P<isize>) -> super::others::Rd, counts nothing;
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
    Clock(Clock),
    Delivered(Delivered),
    Refused(Refused),
}

impl Kind {
    /// The kind's name, as the recording's line names it.
    fn name(&self) -> &'static str {
        match self {
            Self::Typed(_) => "typed",
            Self::Returned(_) => "returned",
            Self::Copy(_) => "copy",
            Self::Release(_) => "release",
            Self::Clock(_) => "clock",
            Self::Delivered(_) => "delivered",
            Self::Refused(_) => "refused",
        }
    }

    /// The kind's content, as the recording's line writes it.
    fn content(&self) -> Result<String, serde_json::Error> {
        match self {
            Self::Typed(Typed(call)) => serde_json::to_string(call),
            Self::Returned(Returned { call, answer }) => serde_json::to_string(&(call, answer)),
            Self::Copy(content) => serde_json::to_string(content),
            Self::Release(content) => serde_json::to_string(content),
            Self::Clock(content) => serde_json::to_string(content),
            Self::Delivered(content) => serde_json::to_string(content),
            Self::Refused(content) => serde_json::to_string(content),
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
    object: ObjectId,
    of: ObjectId,
}

/// A reference dropped.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct Release {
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
        let mut minted = self.minted.lock().unwrap_or_else(PoisonError::into_inner);
        *minted += 1;
        ObjectRef::Id(ObjectId {
            thread: ThreadNo(NonZeroU32::MIN),
            n: NonZeroU32::new(*minted).unwrap(),
        })
    }

    fn copy(&self, of: ObjectRef, only: Only) -> ObjectRef {
        let ObjectRef::Id(of) = of else {
            return ObjectRef::Off;
        };
        let minted = self.mint(only);
        if let ObjectRef::Id(object) = minted {
            self.push(Kind::Copy(Copied { object, of }));
        }
        minted
    }

    fn release(&self, object: ObjectRef, _: Only) {
        if let ObjectRef::Id(object) = object {
            self.push(Kind::Release(Release { object }));
        }
    }

    fn clock(&self, us: u64, _: Only) {
        self.push(Kind::Clock(Clock { us }));
    }

    fn delivered(&self, to: ObjectRef, callback: &mut dyn FnMut() -> Callback, _: Only) {
        if let ObjectRef::Id(to) = to {
            self.push(Kind::Delivered(Delivered {
                to,
                callback: callback(),
            }));
        }
    }

    fn refused(&self, _: Only) {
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

/// A live API whose elements are their names.
#[derive(Debug)]
struct Fake;

impl Objects for Fake {
    type Element = String;
    type Range = String;
    type Object = String;
    type Ia2 = String;
    type Process = String;
    type Request = String;
    type Walker = String;
    type Condition = String;
    type Pattern = String;
    type Ending = std::convert::Infallible;
    type Blob = Vec<u8>;
    type Miss = std::convert::Infallible;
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
        let mut copies = Copies::default();
        let mut refusals = Vec::new();
        for (n, kind) in (1..).zip(written.lines()) {
            let n = NonZeroU64::new(n).unwrap();
            if let Kind::Refused(Refused {}) = &kind {
                refusals.push(n);
            } else if let Kind::Typed(Typed(call)) = &kind {
                calls.push((n, call.by_origin(&copies)));
            } else if let Kind::Copy(copied) = &kind {
                copies.add(copied.object, copied.of);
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

    fn now(&mut self) -> u64 {
        0
    }

    fn hooked(&mut self, hook: ObjectId, sink: WinEventSink) {
        self.hooks.push((hook, sink));
    }

    fn handled(&mut self, handler: ObjectId, sink: ReplayedSink) {
        self.handlers.push((handler, sink));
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
            | Kind::Clock(_)
            | Kind::Typed(_)
            | Kind::Copy(_)
            | Kind::Delivered(_)
            | Kind::Refused(_) => None,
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
    assert_eq!(replayed.file_of(&7), Err(Missed));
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
            "release", "release", "release",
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
            "copy", "release", "release", // the clone, then both children
            "typed", "returned", // name_of(first)
            "typed", "returned", // element_of(2)
            "release", "release", // first, then the element
        ]
    );
    let content = |at: usize| lines[at].content().unwrap();
    assert_eq!(content(0), r#"["test element_of",1]"#);
    assert_eq!(content(1), r#"[1,{"Ok":"o1.1"}]"#);
    assert_eq!(content(12), r#"[12,{"Err":-1}]"#);
}

/// A handler's call names its group, its cache request and its plan's
/// route, and answers its id; each invocation its sink receives writes a
/// `delivered` line naming that id and its sender by a new id before it is
/// handed on, the sender held under that id; a refused handler answers its
/// code; a group's removal answers its code.
#[test]
fn a_recorded_handler_writes_its_registration_and_each_invocation() {
    UIA_SINKS.with(|sinks| sinks.borrow_mut().clear());
    let written = Written::new();
    let mut recorded = Recorded::new(Fake, written);
    let element = recorded.element_of(&1).unwrap().unwrap();
    let request = recorded.element_of(&1).unwrap().unwrap();
    let group = recorded.create_event_handler_group().unwrap().unwrap();
    let heard = std::sync::Arc::new(Mutex::new(Vec::new()));
    let into = std::sync::Arc::clone(&heard);
    let sink = UiaSink::new(move |callback: UiaCallback<super::Held<String>>| {
        let (callback, sender) = callback.with_sender(());
        into.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((callback, sender.id().unwrap()));
    });
    let handler = recorded
        .add_handler(&group, &names(), &request, FOLLOW, sink)
        .unwrap()
        .unwrap();
    let structure = Handled::Structure {
        scope: TreeScope::Element,
    };
    let refused = recorded.add_handler(&group, &structure, &request, FOLLOW, UiaSink::new(|_| {}));
    assert!(refused.unwrap().is_err());
    assert_eq!(
        recorded.add_event_handler_group(&element, &group),
        Ok(Ok(()))
    );
    let property = UiaCallback::Property {
        sender: "button".to_owned(),
        property: UiaPropertyId(30005),
        value: crate::raw::Raw::Bool(true),
    };
    UIA_SINKS.with(|sinks| sinks.borrow()[0].deliver(property));
    assert_eq!(
        recorded.remove_event_handler_group(&element, &group),
        Ok(Err(-2))
    );
    drop((handler, group, request, element));
    let heard = heard.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let sender = heard[0].1;
    assert_eq!(
        heard,
        [(
            UiaCallback::Property {
                sender: (),
                property: UiaPropertyId(30005),
                value: crate::raw::Raw::Bool(true),
            },
            sender,
        )]
    );
    let content: Vec<String> = written
        .lines()
        .iter()
        .map(|line| line.content().unwrap())
        .collect();
    assert_eq!(
        content,
        [
            r#"["test element_of",1]"#,
            r#"[1,{"Ok":"o1.1"}]"#,
            r#"["test element_of",1]"#,
            r#"[3,{"Ok":"o1.2"}]"#,
            r#"["registration uia_group"]"#,
            r#"[5,{"Ok":"o1.3"}]"#,
            r#"["registration uia_handler","o1.3",{"properties":{"properties":[30005],"scope":"element"}},"o1.2",{"follow":{"number":4,"window":12}}]"#,
            r#"[7,{"Ok":"o1.4"}]"#,
            r#"["registration uia_handler","o1.3",{"structure":{"scope":"element"}},"o1.2",{"follow":{"number":4,"window":12}}]"#,
            r#"[9,{"Err":-5}]"#,
            r#"["registration uia_add_group","o1.1","o1.3"]"#,
            r#"[11,{"Ok":null}]"#,
            r#"{"to":"o1.4","callback":{"uia":{"property":{"sender":"o1.6","property":30005,"value":{"bool":true}}}}}"#,
            r#"{"object":"o1.6"}"#,
            r#"["registration uia_remove_group","o1.1","o1.3"]"#,
            r#"[15,{"Err":-2}]"#,
            r#"{"object":"o1.4"}"#,
            r#"{"object":"o1.3"}"#,
            r#"{"object":"o1.2"}"#,
            r#"{"object":"o1.1"}"#,
        ]
    );
}

/// A list names its objects in order and renumbers each; a result names
/// those of whichever side it holds, and a failure's code names none. Each
/// is replayed as it is.
#[test]
fn a_list_or_a_result_names_and_renumbers_its_objects() {
    use super::{El, P, Shape};
    let mut list = vec![object(1), object(2), object(3)];
    assert_eq!(
        ids_of::<Vec<El>>(&mut list),
        [object(1), object(2), object(3)]
    );
    assert_eq!(list, [object(11), object(12), object(13)]);
    let mut found: Result<ObjectId, i32> = Ok(object(4));
    assert_eq!(ids_of::<Result<El, P<i32>>>(&mut found), [object(4)]);
    assert_eq!(found, Ok(object(14)));
    let mut failed: Result<ObjectId, i32> = Err(-5);
    assert_eq!(ids_of::<Result<El, P<i32>>>(&mut failed), []);
    assert_eq!(failed, Err(-5));
    let mut no_blob = |_| None;
    assert_eq!(
        <Vec<El>>::resolved::<()>(list.clone(), &mut no_blob),
        Some(list)
    );
    assert_eq!(
        <Result<El, P<i32>>>::resolved::<()>(found, &mut no_blob),
        Some(Ok(object(14)))
    );
    assert_eq!(
        <Result<El, P<i32>>>::resolved::<()>(failed, &mut no_blob),
        Some(Err(-5))
    );
}

/// Each registration of a group or a focus handler is written with its
/// objects' ids and read back as it was, names those objects in order,
/// renumbers each, and reads its answer's objects: the id a focus
/// handler's registration made, none for one refused, and none for an
/// addition or removal, whose answer makes no object.
#[test]
fn a_registrations_objects_are_its_arguments_and_its_answers() {
    use super::Registration;
    use crate::json::Json;
    let add = Registration::UiaAddGroup {
        element: object(1),
        group: object(2),
    };
    let remove = Registration::UiaRemoveGroup {
        element: object(3),
        group: object(4),
    };
    let focus = Registration::UiaFocus { request: object(5) };
    let unfocus = Registration::UiaRemoveFocus { handler: object(6) };
    let hook = Registration::WinEvent {
        event: 0x8005,
        process: super::HookScope::AllProcesses,
    };
    let registrations = [add, remove, focus, unfocus, hook];
    let calls = registrations.clone().map(super::Call::Registration);
    let texts = calls
        .iter()
        .map(|call| serde_json::to_string(call).unwrap());
    let thread = |n: u32| format!(r#""o1.{n}""#);
    let expected = [
        format!(
            r#"["registration uia_add_group",{},{}]"#,
            thread(1),
            thread(2)
        ),
        format!(
            r#"["registration uia_remove_group",{},{}]"#,
            thread(3),
            thread(4)
        ),
        format!(r#"["registration uia_focus",{}]"#, thread(5)),
        format!(r#"["registration uia_remove_focus",{}]"#, thread(6)),
        r#"["registration win_event",32773,"all_processes"]"#.to_owned(),
    ];
    assert_eq!(texts.collect::<Vec<_>>(), expected);
    for (call, text) in calls.iter().zip(&expected) {
        assert_eq!(&serde_json::from_str::<super::Call>(text).unwrap(), call);
    }
    let [add, remove, focus, unfocus, hook] = registrations;
    assert_eq!(add.objects(), [object(1), object(2)]);
    assert_eq!(remove.objects(), [object(3), object(4)]);
    assert_eq!(focus.objects(), [object(5)]);
    assert_eq!(unfocus.objects(), [object(6)]);
    assert_eq!(hook.objects(), []);
    let mut renumbered = [add, remove, focus.clone(), unfocus, hook.clone()];
    for registration in &mut renumbered {
        registration.objects_mut(&mut |id| *id = object(id.n.get() + 10));
    }
    assert_eq!(
        renumbered.each_ref().map(Registration::objects),
        [
            vec![object(11), object(12)],
            vec![object(13), object(14)],
            vec![object(15)],
            vec![object(16)],
            vec![],
        ]
    );
    let answer = |text: &str| Json::parse(text.as_bytes()).unwrap();
    let made = answer(&format!(r#"{{"Ok":{}}}"#, thread(7)));
    assert_eq!(focus.answered(&made).unwrap(), [object(7)]);
    assert_eq!(focus.answered(&answer(r#"{"Err":-5}"#)).unwrap(), []);
    let [add, .., unfocus, _] = renumbered;
    assert_eq!(add.answered(&answer(r#"{"Ok":null}"#)).unwrap(), []);
    assert_eq!(unfocus.answered(&answer(r#"{"Err":-5}"#)).unwrap(), []);
    assert_eq!(hook.answered(&answer(&thread(8))).unwrap(), [object(8)]);
    assert_eq!(hook.answered(&answer("null")).unwrap(), []);
    // An answer of another registration's kind is refused.
    assert_eq!(
        add.answered(&made).unwrap_err().to_string(),
        r#"invalid type: string "o1.7", expected unit at line 1 column 12"#
    );
}
