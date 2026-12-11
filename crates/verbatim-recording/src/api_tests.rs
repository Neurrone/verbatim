//! The recorder as a recorded API's writer: the lines it writes for a
//! [`ProcessApi`] recorded through [`Recorded`], and the loader reading each
//! answer as its call's type.

use std::num::NonZeroU32;

use crate::api::{Objects, ProcessApi, Recorded};
use crate::ids::LogId;
use crate::memory::Memory;
use crate::utf16::Utf16;

/// A live process API whose processes are their names.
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

impl ProcessApi for Fake {
    fn open(&mut self, pid: &u32) -> Result<Result<String, i32>, Self::Miss> {
        Ok(match pid {
            1 => Ok("notepad".to_owned()),
            _ => Err(-1),
        })
    }

    fn exit_code(&mut self, _: &String) -> Result<Result<u32, i32>, Self::Miss> {
        Ok(Ok(259))
    }

    fn created(&mut self, _: &String) -> Result<Result<u64, i32>, Self::Miss> {
        Ok(Ok(7))
    }

    fn image(&mut self, process: &String) -> Result<Result<Utf16, i32>, Self::Miss> {
        Ok(Ok(Utf16::from(process.as_str())))
    }
}

fn memory() -> Memory {
    Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap()
}

/// The recorder writes each call's `typed` line before it and its
/// `returned` line after, a clone's `copy` and each reference's `release`.
#[test]
fn the_recorder_writes_a_recorded_apis_lines() {
    let memory = memory();
    let mut recorded = Recorded::new(Fake, memory.recorder);
    let process = recorded.open(&1).unwrap().unwrap();
    let copy = process.clone();
    assert_eq!(recorded.created(&copy).unwrap(), Ok(7));
    drop(copy);
    drop(process);
    assert_eq!(recorded.open(&2).unwrap().unwrap_err(), -1);
    let written = memory.written().unwrap();
    let kinds: Vec<&str> = written.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(
        kinds,
        [
            "typed", "returned", // open(1)
            "copy",     // the clone
            "typed", "returned", // created
            "release", "release", // the clone, then the process
            "typed", "returned", // open(2)
        ]
    );
    assert_eq!(written[0].1, r#"{"process":{"open":{"pid":1}}}"#);
    assert_eq!(written[1].1, r#"{"call":3,"answer":{"Ok":"o1.1"}}"#);
    assert_eq!(written[8].1, r#"{"call":10,"answer":{"Err":-1}}"#);
}

/// A recorded answer its call's type does not read is refused by the
/// loader, and a call on an object no line gave.
#[test]
fn the_loader_reads_each_answer_as_its_calls_type() {
    let memory = memory();
    let mut recorded = Recorded::new(Fake, memory.recorder);
    recorded.open(&1).unwrap().unwrap();
    let text = |memory: &Memory| String::from_utf8(memory.bytes()).unwrap();
    let good = text(&memory);
    assert!(memory.log().is_ok());
    let wrong = good.replace(r#""answer":{"Ok":"o1.1"}"#, r#""answer":{"Ok":5}"#);
    assert_ne!(wrong, good);
    let error = format!("{:?}", memory.load_text(&wrong).unwrap_err());
    assert!(error.contains("answer type does not read"), "{error}");
    let unknown = good.replace(r#"{"open":{"pid":1}}"#, r#"{"image":{"process":"o1.9"}}"#);
    assert_ne!(unknown, good);
    let error = format!("{:?}", memory.load_text(&unknown).unwrap_err());
    assert!(error.contains("no answer or callback gave"), "{error}");
}
