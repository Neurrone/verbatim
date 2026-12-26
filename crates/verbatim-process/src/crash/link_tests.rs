//! A crash link handed over: its argument taken back handle for handle, the
//! arguments refused, and what a launched reader inherits.

use std::ffi::OsString;
use std::mem::ManuallyDrop;
use std::num::{NonZeroU32, NonZeroU64};
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};

use verbatim_model::ReaderGeneration;
use verbatim_recording::ids::ReaderRole;
use verbatim_win32::section::{Section, Typed};
use windows::Wdk::Foundation::{NtQueryObject, ObjectBasicInformation};
use windows::Win32::Foundation::{
    CompareObjectHandles, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE,
};
use windows::Win32::System::Threading::{GetCurrentProcess, PROCESS_SYNCHRONIZE};
use windows::Win32::System::WindowsProgramming::PUBLIC_OBJECT_BASIC_INFORMATION;

use super::super::record::{CrashPage, CrashReason};
use super::super::take;
use super::{CRASH, CrashLink};
use crate::arguments::rewrite::{Inherited, ListenerLine, OutpostLine};
use crate::arguments::{OutpostOptions, Pipes};
use crate::inherited::{LinkMiss, set_inheritable, take_listed};
use crate::launch::{ChildEnds, Kept, ReaderGiven, launch_kept};
use crate::log::ProcessName;
use crate::overlapped::{End, Flow, pipe};
use crate::recording::args::Recording;
use crate::signal::Signal;
use crate::{ChildSpec, raw};

const GENERATION: ReaderGeneration = ReaderGeneration {
    core: NonZeroU32::MIN,
    peer: NonZeroU64::MIN,
};

/// How a line is made with a link's argument, and parsed.
type Reader<'a> = (
    &'a dyn Fn(&str) -> OsString,
    &'a dyn Fn(Vec<OsString>) -> Result<Inherited, crate::arguments::rewrite::LineRefused>,
);

/// Each reader's line names its link, and the link taken from the line's
/// parse is the parent's, each handle in its own place.
#[test]
fn a_links_argument_on_each_readers_line_is_taken_back_handle_for_handle() {
    let pipes = Pipes {
        pipe_in: 412,
        pipe_out: 416,
    };
    let listener = |crash: &str| {
        let line = ListenerLine {
            generation: GENERATION,
            windows_crash_dumps: false,
            ignored: Vec::new(),
        };
        line.command_line(pipes, Some(crash), &Recording::Off)
    };
    let outpost = |crash: &str| {
        let line = OutpostLine {
            generation: GENERATION,
            windows_crash_dumps: false,
            options: OutpostOptions::default(),
        };
        line.command_line(pipes, Some(crash), &Recording::Off)
    };
    let parse_listener =
        |args: Vec<OsString>| ListenerLine::parse(args).map(|(inherited, _)| inherited);
    let parse_outpost =
        |args: Vec<OsString>| OutpostLine::parse(args).map(|(inherited, _)| inherited);
    let readers: [Reader<'_>; 2] = [(&listener, &parse_listener), (&outpost, &parse_outpost)];
    for (line, parse) in readers {
        // Its handles are the taken link's to close, as a child's copies are.
        let link = ManuallyDrop::new(CrashLink::new().expect("a link"));
        set_inheritable(&link.inherited().map(raw), true).expect("inheritable");
        let args = line(&link.argument())
            .to_string_lossy()
            .split_whitespace()
            .map(OsString::from)
            .collect();
        let inherited = parse(args).expect("the line parses");
        let value = inherited.crash.expect("its link").into_value();
        // SAFETY: the link's handles, which it never closes, taken once.
        let taken = unsafe { take_listed::<4>(CRASH, Some(&value)) };
        let [section, asked, answered, parent] = taken.expect("the link is taken");
        let page = Typed::<CrashPage>::map(&Section::of(section)).expect("the page");
        page.write(7, CrashReason::Panicked);
        let record = link.page().read().expect("the record");
        assert_eq!(record.reason, CrashReason::Panicked);
        let (asked, answered) = (Signal::owned(asked), Signal::owned(answered));
        asked.set().expect("asked");
        assert!(link.asked().is_set() && !link.taken().is_set());
        answered.set().expect("answered");
        assert!(link.taken().is_set());
        assert!(same_object(&parent, &own_process()));
    }
}

/// A value that is not four distinct handles this process inherited is
/// refused, and says which it is.
#[test]
fn a_malformed_link_or_one_not_open_is_refused() {
    let malformed = ["", "1,2,3", "1,2,3,4,5", "8,12,16,x", "8,8,12,16"];
    for value in malformed {
        // SAFETY: refused before a handle is owned.
        let taken = unsafe { take(Some(value)) };
        assert!(
            matches!(taken, Err(LinkMiss::Malformed(CRASH, _))),
            "{value:?}: {taken:?}"
        );
    }
    // SAFETY: as above.
    let taken = unsafe { take(Some("999992,999996,1000000,1000004")) };
    assert!(
        matches!(taken, Err(LinkMiss::NotOpen(999_992))),
        "{taken:?}"
    );
}

/// This process, by a handle of its own.
fn own_process() -> OwnedHandle {
    // SAFETY: no arguments; gives this process's pseudo-handle.
    let own = unsafe { GetCurrentProcess() };
    copy_from(own, own).expect("this process")
}

/// A copy, with the same rights, of what `value` names in `process`, if
/// anything.
fn copy_from(process: HANDLE, value: HANDLE) -> Option<OwnedHandle> {
    let mut copy = HANDLE::default();
    // SAFETY: no arguments; gives this process's pseudo-handle.
    let own = unsafe { GetCurrentProcess() };
    // SAFETY: an open process's handle with every right, a value read in that
    // process alone, and a local it writes.
    unsafe {
        DuplicateHandle(
            process,
            value,
            own,
            &raw mut copy,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
        )
    }
    .ok()?;
    // SAFETY: the handle just made, owned by nothing else.
    Some(unsafe { OwnedHandle::from_raw_handle(copy.0) })
}

/// Whether two handles name one object.
fn same_object(one: &OwnedHandle, other: &OwnedHandle) -> bool {
    // SAFETY: two open handles, only compared.
    unsafe { CompareObjectHandles(raw(one), raw(other)) }.as_bool()
}

/// The rights `handle` was given.
fn rights(handle: &OwnedHandle) -> u32 {
    let mut read = PUBLIC_OBJECT_BASIC_INFORMATION::default();
    let size = u32::try_from(size_of_val(&read)).expect("a small size");
    // SAFETY: an open handle and a local of the size given.
    let status = unsafe {
        NtQueryObject(
            Some(raw(handle)),
            ObjectBasicInformation,
            Some((&raw mut read).cast()),
            size,
            None,
        )
    };
    assert!(status.is_ok(), "{status:?}");
    read.GrantedAccess
}

/// A process launched as a reader is, given `crash` as its link.
fn launched(crash: CrashLink) -> Kept {
    let (_commands, theirs_in) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let (_messages, theirs_out) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
    let system = std::env::var_os("SystemRoot").expect("SystemRoot");
    let exe = std::path::Path::new(&system)
        .join("System32")
        .join("PING.EXE");
    let arguments = |_: usize, _: usize| OsString::from("-n 120 127.0.0.1");
    let spec = ChildSpec {
        exe: &exe,
        arguments: &arguments,
        log_name: &ProcessName::listener(),
    };
    let ends = ChildEnds {
        commands: theirs_in,
        messages: theirs_out,
    };
    let given = ReaderGiven {
        role: ReaderRole::Listener,
        generation: GENERATION,
        section: None,
        crash: Some(crash),
        refused: std::sync::Arc::new(|_, _| {}),
    };
    launch_kept(&spec, ends, given).expect("launched")
}

/// A reader inherits its own link's handles and not another's, though those
/// can be inherited too, and its handle to its parent allows waiting and
/// nothing else.
#[test]
fn a_reader_inherits_its_own_link_alone_and_can_only_wait_on_its_parent() {
    let (own, others) = (
        CrashLink::new().expect("a link"),
        CrashLink::new().expect("a link"),
    );
    set_inheritable(&others.inherited().map(raw), true).expect("inheritable");
    let values = own.inherited().map(raw);
    let copies = own
        .inherited()
        .map(|handle| handle.try_clone().expect("a copy"));
    let child = launched(own);
    let process = HANDLE(child.process.as_raw_handle());
    for (value, copy) in values.into_iter().zip(&copies) {
        // An inherited handle has the value its parent's has.
        let inherited = copy_from(process, value).expect("it inherits its link");
        assert!(same_object(&inherited, copy));
    }
    for other in others.inherited() {
        let named = copy_from(process, raw(other));
        assert!(
            !named.is_some_and(|named| same_object(&named, other)),
            "it inherits another's link"
        );
    }
    let [.., parent] = values;
    let parent = copy_from(process, parent).expect("its parent");
    assert!(same_object(&parent, &own_process()));
    assert_eq!(rights(&parent), PROCESS_SYNCHRONIZE.0);
    child.terminate(1).expect("it ends");
}
