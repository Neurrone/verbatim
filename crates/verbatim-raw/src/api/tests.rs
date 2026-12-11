//! An API declared by `api!`, recorded through [`Recorded`] into a writer
//! that keeps its lines, and answered again through [`Replayed`] from them.
//! The recorder's own lines and their loader are tested in the recording
//! crate.

use std::collections::BTreeSet;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::{Mutex, PoisonError};

use super::{
    Call, Callback, Copies, El, Missed, MsaaCallback, ObjectRef, Objects, Only, P, Recorded,
    Replayed, Source, WinEventApi, WinEventSink, Writes,
};
use crate::ids::{ObjectId, ThreadNo};
use crate::line::{Clock, Copied, Delivered, Json, Kind, Release, Returned, Typed};

api! {
    /// An API of windows that each hold one element, for these tests.
    pub trait TestApi, calls TestCall, in Test {
        /// The element of a window.
        ElementOf => fn element_of(window: P<isize>) -> Result<El, P<i32>>;
        /// An element's name.
        NameOf => fn name_of(element: El) -> Result<P<String>, P<i32>>;
        /// An element's children.
        Children => fn children(element: El) -> Vec<El>;
    }
}

/// A writer that keeps its lines, numbered from 1, and mints the ids of
/// thread 1.
#[derive(Debug, Default)]
struct Written {
    lines: Mutex<Vec<Kind>>,
    minted: Mutex<u32>,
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
}

/// A live API whose elements are their names.
#[derive(Debug)]
struct Fake;

impl Objects for Fake {
    type Element = String;
    type Range = String;
    type Object = String;
    type Process = String;
    type Request = String;
    type Walker = String;
    type Condition = String;
    type Pattern = String;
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

    fn children(&mut self, element: &String) -> Result<Vec<String>, Self::Miss> {
        Ok(vec![format!("{element}.0"), format!("{element}.1")])
    }
}

/// The calls a recorded session makes: the names of a window's element
/// and of its first child, through a clone, then a failed read.
fn session<A: TestApi>(api: &mut A) -> Result<(String, String, i32), A::Miss> {
    let element = api.element_of(&1)?.unwrap();
    let name = api.name_of(&element)?.unwrap();
    let children = api.children(&element)?;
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
    answers: Vec<(NonZeroU64, Json)>,
    used: BTreeSet<NonZeroU64>,
    misses: Vec<String>,
    /// The sinks of the hooks replayed, by the hook's id.
    hooks: Vec<(ObjectId, WinEventSink)>,
}

impl Lines {
    fn of(written: &Written) -> Self {
        let mut calls = Vec::new();
        let mut answers = Vec::new();
        let mut copies = Copies::default();
        for (n, kind) in (1..).zip(written.lines()) {
            let n = NonZeroU64::new(n).unwrap();
            if let Kind::Typed(Typed(call)) = &kind {
                calls.push((n, call.by_origin(&copies)));
            } else if let Kind::Copy(copied) = &kind {
                copies.add(copied.object, copied.of);
            } else if let Kind::Returned(Returned { call: of, answer }) = &kind {
                answers.push((*of, answer.clone()));
            }
        }
        Self {
            calls,
            answers,
            used: BTreeSet::new(),
            misses: Vec::new(),
            hooks: Vec::new(),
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
    assert_eq!(content(0), r#"{"test":{"element_of":{"window":1}}}"#);
    assert_eq!(content(1), r#"{"call":1,"answer":{"Ok":"o1.1"}}"#);
    assert_eq!(content(12), r#"{"call":12,"answer":{"Err":-1}}"#);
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
    assert_eq!(replayed.element_of(&7), Err(Missed));
    assert_eq!(replayed.source().misses.len(), 1);
}

thread_local! {
    /// The sinks [`Fake`]'s hooks were given, in order.
    static SINKS: std::cell::RefCell<Vec<WinEventSink>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl WinEventApi for Fake {
    type Hook = u32;

    fn set_win_event_hook(
        &mut self,
        event: u32,
        process: u32,
        sink: WinEventSink,
    ) -> Result<Option<u32>, Self::Miss> {
        if process == 7 {
            return Ok(None);
        }
        SINKS.with(|sinks| sinks.borrow_mut().push(sink));
        Ok(Some(event))
    }
}

/// A `WinEvent` for the hook tests.
const EVENT: MsaaCallback = MsaaCallback::WinEvent {
    event: 0x8005,
    window: 12,
    object: -4,
    child: 0,
    thread: 3,
    time: 99,
};

/// A hook's registration writes its call and its answer, the hook's id,
/// and each callback its sink receives a `delivered` line naming that id
/// before the callback is handed on; a refused one answers none; the
/// hook's drop writes its release.
#[test]
fn a_recorded_hook_writes_its_registration_and_each_delivery() {
    SINKS.with(|sinks| sinks.borrow_mut().clear());
    let written = Written::new();
    let mut recorded = Recorded::new(Fake, written);
    let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let into = std::rc::Rc::clone(&heard);
    let sink = WinEventSink::new(move |callback| into.borrow_mut().push(callback));
    let hook = recorded
        .set_win_event_hook(0x8005, 0, sink)
        .unwrap()
        .unwrap();
    let failed = recorded.set_win_event_hook(0x8005, 7, WinEventSink::new(|_| {}));
    assert!(failed.unwrap().is_none());
    SINKS.with(|sinks| sinks.borrow()[0].deliver(EVENT));
    assert_eq!(*heard.borrow(), [EVENT]);
    drop(hook);
    let lines = written.lines();
    let content: Vec<String> = lines.iter().map(|line| line.content().unwrap()).collect();
    assert_eq!(
        content,
        [
            r#"{"registration":{"win_event":{"event":32773,"process":0}}}"#,
            r#"{"call":1,"answer":"o1.1"}"#,
            r#"{"registration":{"win_event":{"event":32773,"process":7}}}"#,
            r#"{"call":3,"answer":null}"#,
            r#"{"to":"o1.1","callback":{"msaa":{"win_event":{"event":32773,"window":12,"object":-4,"child":0,"thread":3,"time":99}}}}"#,
            r#"{"object":"o1.1"}"#,
        ]
    );
}

/// The replay answers a hook's registration as recorded and keeps its sink
/// under the recorded hook's id; one the recording lacks is a miss.
#[test]
fn a_replayed_hook_keeps_its_sink_by_the_recorded_id() {
    SINKS.with(|sinks| sinks.borrow_mut().clear());
    let written = Written::new();
    let mut recorded = Recorded::new(Fake, written);
    let hook = recorded
        .set_win_event_hook(0x8005, 0, WinEventSink::new(|_| {}))
        .unwrap()
        .unwrap();
    let id = hook.id().unwrap();
    let mut replayed = Replayed::new(Lines::of(written));
    let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let into = std::rc::Rc::clone(&heard);
    let sink = WinEventSink::new(move |callback| into.borrow_mut().push(callback));
    assert_eq!(replayed.set_win_event_hook(0x8005, 0, sink), Ok(Some(id)));
    let hooks = &replayed.source().hooks;
    assert_eq!(hooks.len(), 1);
    assert_eq!(hooks[0].0, id);
    hooks[0].1.deliver(EVENT);
    assert_eq!(*heard.borrow(), [EVENT]);
    let missed = replayed.set_win_event_hook(0x8006, 0, WinEventSink::new(|_| {}));
    assert_eq!(missed, Err(Missed));
    assert_eq!(replayed.source().hooks.len(), 1);
}
