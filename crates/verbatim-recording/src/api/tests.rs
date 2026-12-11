//! An API declared by [`crate::api!`], recorded through [`Recorded`] and
//! answered again through [`Replayed`] from the lines it wrote.

use std::collections::BTreeSet;
use std::num::{NonZeroU32, NonZeroU64};

use super::{Call, Copies, El, Missed, Objects, P, Recorded, Replayed, Source};
use crate::ids::LogId;
use crate::line::{Json, Kind, Returned, Typed};
use crate::load::Log;
use crate::memory::Memory;

crate::api! {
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

fn memory() -> Memory {
    Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap()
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
}

impl Lines {
    fn of(log: &Log) -> Self {
        let mut calls = Vec::new();
        let mut answers = Vec::new();
        let mut copies = Copies::default();
        for numbered in &log.lines {
            if let Kind::Typed(Typed(call)) = &numbered.line.kind {
                calls.push((numbered.n, call.by_origin(&copies)));
            } else if let Kind::Copy(copied) = &numbered.line.kind {
                copies.add(copied.object, copied.of);
            } else if let Kind::Returned(Returned { call: of, answer }) = &numbered.line.kind {
                answers.push((*of, answer.clone()));
            }
        }
        Self {
            calls,
            answers,
            used: BTreeSet::new(),
            misses: Vec::new(),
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
}

/// Every call writes a `typed` line before it and a `returned` line after,
/// its objects as their ids; a clone writes a `copy` and each reference's
/// drop its own `release`; the loader reads it all back.
#[test]
fn a_recorded_api_writes_each_call_and_answer() {
    let memory = memory();
    let answered = session(&mut Recorded::new(Fake, memory.recorder)).unwrap();
    assert_eq!(answered, ("LIST".to_owned(), "LIST.0".to_owned(), -1));
    let written = memory.written().unwrap();
    let kinds: Vec<&str> = written.iter().map(|(kind, _)| *kind).collect();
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
    assert_eq!(written[0].1, r#"{"test":{"element_of":{"window":1}}}"#);
    assert_eq!(written[1].1, r#"{"call":3,"answer":{"Ok":"o1.1"}}"#);
    assert_eq!(written[12].1, r#"{"call":14,"answer":{"Err":-1}}"#);
}

/// The replay answers every call of the same session as it was recorded,
/// with no miss.
#[test]
fn a_replayed_api_answers_as_recorded() {
    let memory = memory();
    let recorded = session(&mut Recorded::new(Fake, memory.recorder)).unwrap();
    let mut replayed = Replayed::new(Lines::of(&memory.log().unwrap()));
    assert_eq!(session(&mut replayed), Ok(recorded));
    assert_eq!(replayed.source().misses, Vec::<String>::new());
}

/// A call the recording lacks is a miss, listed, and the caller stops.
#[test]
fn a_call_the_recording_lacks_is_a_miss() {
    let memory = memory();
    let mut recorded = Recorded::new(Fake, memory.recorder);
    recorded.element_of(&1).unwrap().unwrap();
    let mut replayed = Replayed::new(Lines::of(&memory.log().unwrap()));
    assert_eq!(replayed.element_of(&7), Err(Missed));
    assert_eq!(replayed.source().misses.len(), 1);
}

/// A recorded answer its call's type does not read is refused by the
/// loader, and a call on an object no line gave.
#[test]
fn the_loader_reads_each_answer_as_its_calls_type() {
    let memory = memory();
    let mut recorded = Recorded::new(Fake, memory.recorder);
    recorded.element_of(&1).unwrap().unwrap();
    let text = |memory: &Memory| String::from_utf8(memory.bytes()).unwrap();
    let good = text(&memory);
    assert!(memory.log().is_ok());
    let wrong = good.replace(r#""answer":{"Ok":"o1.1"}"#, r#""answer":{"Ok":5}"#);
    assert_ne!(wrong, good);
    let error = format!("{:?}", memory.load_text(&wrong).unwrap_err());
    assert!(error.contains("answer type does not read"), "{error}");
    let unknown = good.replace(
        r#"{"element_of":{"window":1}}"#,
        r#"{"name_of":{"element":"o1.9"}}"#,
    );
    assert_ne!(unknown, good);
    let error = format!("{:?}", memory.load_text(&unknown).unwrap_err());
    assert!(error.contains("no answer or callback gave"), "{error}");
}
