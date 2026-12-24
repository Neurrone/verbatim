//! The recorder as a recorded API's writer: the lines it writes for a
//! [`ProcessApi`] recorded through [`Recorded`], and the loader reading each
//! answer as its call's type.

use crate::recorder::route::Route;
use std::num::NonZeroU32;
use verbatim_model::Pid;

use crate::ids::LogId;
use crate::memory::Memory;
use crate::recorder::testing::TestLines as _;
use crate::recorder::{Carrier, GuardianLines as _};
use crate::utf16::Utf16;
use verbatim_windows_calls::api::{
    Misses, MsaaCallback, ProcessApi, ProcessObjects, Recorded, UiaObjects, WinEventApi,
    WinEventSink,
};

/// A live process API whose processes are their names.
#[derive(Debug)]
pub(crate) struct Fake;

impl Misses for Fake {
    type Miss = std::convert::Infallible;
}

impl verbatim_windows_calls::api::Live for Fake {}

impl UiaObjects for Fake {
    type Element = String;
    type Range = String;
    type Request = String;
    type Walker = String;
    type Condition = String;
    type Pattern = String;
}

impl ProcessObjects for Fake {
    type Process = String;
}

impl ProcessApi for Fake {
    fn open(&mut self, pid: &Pid) -> Result<Result<String, i32>, Self::Miss> {
        Ok(match pid.get() {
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

    fn has_exited(&mut self, _: &String) -> Result<Result<bool, i32>, Self::Miss> {
        Ok(Ok(false))
    }

    fn integrity(&mut self, _: &String) -> Result<Option<u32>, Self::Miss> {
        Ok(Some(0x2000))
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
    let process = recorded.open(&Pid::of::<1>()).unwrap().unwrap();
    let copy = process.clone();
    assert_eq!(recorded.created(&copy).unwrap(), Ok(7));
    drop(copy);
    drop(process);
    assert_eq!(recorded.open(&Pid::of::<2>()).unwrap().unwrap_err(), -1);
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
    assert_eq!(written[0].1, r#"["process open",1]"#);
    assert_eq!(written[1].1, r#"[3,{"Ok":"o1.1"}]"#);
    assert_eq!(written[8].1, r#"[10,{"Err":-1}]"#);
}

/// What the log holds of a process one thread opens, which another clones,
/// asks and hands back, and the first asks through that clone and drops
/// after its own.
fn cloned_on_another_thread() -> Memory {
    let memory = memory();
    let recorder = memory.recorder;
    let mut api = Recorded::new(Fake, recorder);
    let process = api.open(&Pid::of::<1>()).unwrap().unwrap();
    let sent = std::thread::scope(|scope| {
        let cloning = scope.spawn(|| {
            let clone = process.clone();
            let mut api = Recorded::new(Fake, recorder);
            api.created(&clone).unwrap().unwrap();
            recorder.send(Route::CoreInbox, clone)
        });
        cloning.join().unwrap()
    });
    let clone = recorder.take(sent);
    assert_eq!(clone.id(), process.id());
    api.image(&clone).unwrap().unwrap();
    drop(process);
    drop(clone);
    memory
}

/// A clone made, asked and handed on by another thread is named by its
/// object's id in every line, and its `copy` and `release` lines name its
/// own number, of the thread that cloned; the same sequence writes the same
/// numbers on every run.
#[test]
fn a_clone_made_on_another_thread_is_named_by_its_object() {
    let named = |memory: &Memory| {
        let mut lines = memory.written().unwrap();
        lines.retain(|(kind, _)| ["typed", "copy", "send", "release"].contains(kind));
        lines
    };
    let memory = cloned_on_another_thread();
    let lines = named(&memory);
    let lines: Vec<(&str, &str)> = lines.iter().map(|(k, c)| (*k, c.as_str())).collect();
    assert_eq!(
        lines,
        [
            ("typed", r#"["process open",1]"#),
            ("copy", r#"{"reference":"r2.1","object":"o1.1"}"#),
            ("typed", r#"["process created","o1.1"]"#),
            ("send", r#"{"hand":{"route":"core_inbox","item":"o1.1"}}"#),
            ("typed", r#"["process image","o1.1"]"#),
            ("release", r#"{"reference":"r1.1","object":"o1.1"}"#),
            ("release", r#"{"reference":"r2.1","object":"o1.1"}"#),
        ]
    );
    memory.log().unwrap();
    assert_eq!(named(&cloned_on_another_thread()), named(&memory));
}

/// The loader refuses a release of a reference no line gave, one naming
/// another object than its reference's, and a copy numbered as another
/// reference.
#[test]
fn the_loader_holds_each_reference_to_its_object() {
    let memory = cloned_on_another_thread();
    let good = String::from_utf8(memory.bytes()).unwrap();
    memory.load_text(&good).unwrap();
    let copy = r#"{"reference":"r2.1","object":"o1.1"}"#;
    // The first is the clone's copy, the last its release.
    let first = |to: &str| good.replacen(copy, to, 1);
    let last = |to: &str| {
        let (before, after) = good.rsplit_once(copy).unwrap();
        format!("{before}{to}{after}")
    };
    for (text, why) in [
        (
            last(r#"{"reference":"r2.9","object":"o1.1"}"#),
            "a release of o1.1 by its reference r2.9, which no line gave",
        ),
        (
            last(r#"{"reference":"r2.1","object":"o2.1"}"#),
            "a release of o2.1 by its reference r2.1, which no line gave",
        ),
        (
            first(r#"{"reference":"r1.1","object":"o1.1"}"#),
            "a copy numbered r1.1, as another reference is",
        ),
        (
            first(r#"{"reference":"r2.1","object":"o1.9"}"#),
            "o1.9, which no answer or callback gave",
        ),
    ] {
        let error = format!("{:?}", memory.load_text(&text).unwrap_err());
        assert!(error.contains(why), "{error}");
    }
}

/// The loader refuses an answer giving an object under a number a clone of
/// another object already took.
#[test]
fn the_loader_refuses_an_object_given_under_a_clones_number() {
    let memory = memory();
    let mut api = Recorded::new(Fake, memory.recorder);
    let process = api.open(&Pid::of::<1>()).unwrap().unwrap();
    let clone = process.clone();
    let other = api.open(&Pid::of::<1>()).unwrap().unwrap();
    drop((process, clone, other));
    let good = String::from_utf8(memory.bytes()).unwrap();
    memory.load_text(&good).unwrap();
    let given = r#"{"Ok":"o1.3"}"#;
    assert_eq!(good.matches(given).count(), 1, "{good}");
    let taken = good.replace(given, r#"{"Ok":"o1.2"}"#);
    let error = format!("{:?}", memory.load_text(&taken).unwrap_err());
    assert!(
        error.contains("o1.2 is given under the number r1.2, a clone's of o1.1"),
        "{error}"
    );
}

/// An exit code read after one of the process's references is released is
/// found: another still holds it.
#[test]
fn an_exit_code_read_after_a_clones_release_is_found() {
    let memory = memory();
    let mut api = Recorded::new(Fake, memory.recorder);
    let process = api.open(&Pid::of::<1>()).unwrap().unwrap();
    api.created(&process).unwrap().unwrap();
    drop(process.clone());
    api.exit_code(&process).unwrap().unwrap();
    drop(process);
    let log = memory.log().unwrap();
    assert_eq!(
        *crate::finalize::Told::of(std::iter::once(&log)).exit_codes(),
        std::collections::BTreeMap::from([((NonZeroU32::MIN, 7), 259)])
    );
}

/// A recorded answer its call's type does not read is refused by the
/// loader, and a call on an object no line gave.
#[test]
fn the_loader_reads_each_answer_as_its_calls_type() {
    let memory = memory();
    let mut recorded = Recorded::new(Fake, memory.recorder);
    recorded.open(&Pid::of::<1>()).unwrap().unwrap();
    let text = |memory: &Memory| String::from_utf8(memory.bytes()).unwrap();
    let good = text(&memory);
    assert!(memory.log().is_ok());
    let wrong = good.replace(r#"[3,{"Ok":"o1.1"}]"#, r#"[3,{"Ok":5}]"#);
    assert_ne!(wrong, good);
    let error = format!("{:?}", memory.load_text(&wrong).unwrap_err());
    assert!(error.contains("answer type does not read"), "{error}");
    let unknown = good.replace(r#"["process open",1]"#, r#"["process image","o1.9"]"#);
    assert_ne!(unknown, good);
    let error = format!("{:?}", memory.load_text(&unknown).unwrap_err());
    assert!(error.contains("no answer or callback gave"), "{error}");
}

/// A reader's exit code is found in Core's log from the calls that read
/// it, keyed by the id its `open` named and the creation time read on the
/// process it opened; a code with no creation time read keys nothing, and
/// the guardian's `exit` line keys its own.
#[test]
fn exit_codes_are_read_from_cores_calls_and_the_guardians_lines() {
    let core = memory();
    let mut recorded = Recorded::new(Fake, core.recorder);
    let process = recorded.open(&Pid::of::<1>()).unwrap().unwrap();
    recorded.created(&process).unwrap().unwrap();
    assert_eq!(recorded.exit_code(&process).unwrap(), Ok(259));
    drop(process);
    // Opened again and its code read with no creation time: no key.
    let process = recorded.open(&Pid::of::<1>()).unwrap().unwrap();
    recorded.exit_code(&process).unwrap().unwrap();
    drop(process);
    let guardian = Memory::start(LogId::Guardian).unwrap();
    Carrier::of(guardian.recorder).exit(|| crate::line::ExitLine {
        pid: NonZeroU32::new(9).unwrap(),
        created: crate::line::Got::Read(3),
        code: crate::line::Got::Read(1),
    });
    let logs = [core.log().unwrap(), guardian.log().unwrap()];
    assert_eq!(
        *crate::finalize::Told::of(logs.iter()).exit_codes(),
        [
            ((NonZeroU32::new(1).unwrap(), 7), 259),
            ((NonZeroU32::new(9).unwrap(), 3), 1)
        ]
        .into_iter()
        .collect()
    );
}

thread_local! {
    /// The sink [`Fake`]'s last hook was given.
    static SINK: std::cell::RefCell<Option<WinEventSink>> = const { std::cell::RefCell::new(None) };
}

impl WinEventApi for Fake {
    type Hook = u32;

    fn set_win_event_hook(
        &mut self,
        event: u32,
        _: verbatim_windows_calls::api::HookScope,
        sink: WinEventSink,
    ) -> Result<Option<u32>, Self::Miss> {
        SINK.with(|slot| *slot.borrow_mut() = Some(sink));
        Ok(Some(event))
    }
}

/// A hook's delivery is a `delivered` line naming the hook's id and the
/// event's number, the sink's first, which the loader takes after the registration's call gave it, and refuses
/// naming an id no line gave.
#[test]
fn the_loader_takes_a_delivery_only_to_a_registration_made() {
    let memory = memory();
    let mut recorded = Recorded::new(Fake, memory.recorder);
    let hook = recorded
        .set_win_event_hook(
            0x8005,
            verbatim_windows_calls::api::HookScope::AllProcesses,
            WinEventSink::new(std::sync::Arc::default(), |_, _| Ok(())),
        )
        .unwrap()
        .unwrap();
    let event = MsaaCallback::WinEvent {
        event: 0x8005,
        window: 1,
        object: -4,
        child: 0,
        thread: 2,
        time: 3,
    };
    SINK.with(|slot| slot.borrow().as_ref().unwrap().deliver(event));
    drop(hook);
    let written = memory.written().unwrap();
    let kinds: Vec<&str> = written.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(kinds, ["typed", "returned", "delivered", "release"]);
    assert_eq!(
        written[2].1,
        r#"{"to":"o1.1","callback":{"msaa":{"win_event":{"event":32773,"window":1,"object":-4,"child":0,"thread":2,"time":3}}},"inside":null,"trace":1}"#
    );
    let text = |memory: &Memory| String::from_utf8(memory.bytes()).unwrap();
    let good = text(&memory);
    assert!(memory.log().is_ok());
    let unknown = good.replace(r#"{"to":"o1.1""#, r#"{"to":"o1.9""#);
    assert_ne!(unknown, good);
    let error = format!("{:?}", memory.load_text(&unknown).unwrap_err());
    assert!(error.contains("no registration's call gave"), "{error}");
}

/// A UI Automation handler's `delivered` line gives its sender, minted for
/// the invocation, so that a later line on it, such as its release, loads;
/// one on an object no line gave is refused still.
#[test]
fn a_delivered_line_gives_its_callbacks_sender() {
    let memory = memory();
    let mut recorded = Recorded::new(Fake, memory.recorder);
    let hook = recorded
        .set_win_event_hook(
            0x8005,
            verbatim_windows_calls::api::HookScope::AllProcesses,
            WinEventSink::new(std::sync::Arc::default(), |_, _| Ok(())),
        )
        .unwrap()
        .unwrap();
    let event = MsaaCallback::WinEvent {
        event: 0x8005,
        window: 1,
        object: -4,
        child: 0,
        thread: 2,
        time: 3,
    };
    SINK.with(|slot| slot.borrow().as_ref().unwrap().deliver(event));
    drop(hook);
    let good = String::from_utf8(memory.bytes()).unwrap();
    // The delivery made a UI Automation focus with sender `o1.5`, and the
    // release the sender's.
    let delivered = good
        .replace(
            r#"{"msaa":{"win_event":{"event":32773,"window":1,"object":-4,"child":0,"thread":2,"time":3}}}"#,
            r#"{"uia":{"focus":{"sender":"o1.5"}}}"#,
        )
        .replace(
            r#"{"reference":"r1.1","object":"o1.1"}"#,
            r#"{"reference":"r1.5","object":"o1.5"}"#,
        );
    assert_eq!(delivered.matches("o1.5").count(), 2, "{delivered}");
    let loaded = memory.load_text(&delivered);
    assert!(loaded.is_ok(), "{loaded:?}");
    let unknown = delivered.replace(r#""object":"o1.5""#, r#""object":"o1.6""#);
    let error = format!("{:?}", memory.load_text(&unknown).unwrap_err());
    assert!(error.contains("which no line gave"), "{error}");
}

/// A registration's call holds the id of what it registers, since Windows may
/// call it back before the call returns: the loader takes a delivery written
/// before the registration's answer, or with none, and refuses one whose id no
/// line before it gave.
#[test]
fn the_loader_takes_a_delivery_before_its_registrations_answer() {
    let memory = memory();
    let mut recorded = Recorded::new(Fake, memory.recorder);
    let hook = recorded
        .set_win_event_hook(
            0x8005,
            verbatim_windows_calls::api::HookScope::AllProcesses,
            WinEventSink::new(std::sync::Arc::default(), |_, _| Ok(())),
        )
        .unwrap()
        .unwrap();
    let event = MsaaCallback::WinEvent {
        event: 0x8005,
        window: 1,
        object: -4,
        child: 0,
        thread: 2,
        time: 3,
    };
    SINK.with(|slot| slot.borrow().as_ref().unwrap().deliver(event));
    drop(hook);
    let good = String::from_utf8(memory.bytes()).unwrap();
    let mut lines: Vec<&str> = good.lines().collect();
    let returned = lines
        .iter()
        .position(|line| line.contains(r#""a":"#))
        .unwrap();
    let delivered = lines
        .iter()
        .position(|line| line.contains(r#""cb":"#))
        .unwrap();
    assert_eq!(delivered, returned + 1);
    lines.swap(returned, delivered);
    let early = lines.join("\n") + "\n";
    // Line 3, the registration's call, is what it came inside.
    let early = early.replace(r#""inside":null"#, r#""inside":3"#);
    let loaded = memory.load_text(&early);
    assert!(loaded.is_ok(), "{loaded:?}");
    let unknown = early.replace(r#"{"to":"o1.1""#, r#"{"to":"o1.9""#);
    assert_ne!(unknown, early);
    let error = format!("{:?}", memory.load_text(&unknown).unwrap_err());
    assert!(error.contains("a delivery to o1.9"), "{error}");
    // A log may end before the answer.
    let ends: Vec<&str> = early.split_inclusive('\n').take(returned + 1).collect();
    let stopped = memory.load_text(&ends.concat());
    assert!(stopped.is_ok(), "{stopped:?}");
}
