//! Core's first lines, over a recorder installed as this test binary's own
//! (`docs/design/recording.md`, sections 3.5 and 3.10): the folder and
//! the settings file, read before the recorder started, written as `call`
//! lines once it has; its own process and the ignored processes' variable
//! recorded where they are read; and the reducer's start sent before any
//! other thread writes a line, and taken by Core's thread.

// Test code may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use std::num::NonZeroU32;

use verbatim_core_shell::first;
use verbatim_core_shell::shell::Reducing;
use verbatim_model::Pid;
use verbatim_model::peer::ProcessRun;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Kind, Origin};
use verbatim_recording::memory::Memory;
use verbatim_recording::raw::{Bytes, Raw};
use verbatim_recording::recorder;
use verbatim_test_temp::TempFolder;
use verbatim_win32::process::ProcessRead;

#[test]
fn cores_first_lines_are_its_reads_then_the_reducers_start() {
    let memory = Memory::install(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .expect("the test's recorder");
    let folder = TempFolder::new("core-first-lines");
    let bytes = b"[reader]\n".to_vec();
    std::fs::write(folder.path().join("settings.toml"), &bytes).expect("the settings file");
    // As Core's main: the reads before the recorder starts, then, once it
    // has, the reads after it, and the reducer's start.
    let (settings, unread, read) = first::read_settings(folder.path());
    assert!(unread.is_none(), "{unread:?}");
    first::record_before(folder.path(), &read);
    let ProcessRead::Running { created, .. } = first::own_process(std::process::id()) else {
        panic!("this process reads as running");
    };
    let _ignored = first::ignored().expect("no ignored processes");
    let own = ProcessRun {
        pid: Pid(std::process::id()),
        created,
    };
    let sent = Reducing::send(settings.reader, own, None);
    std::thread::spawn(move || {
        let _reducing = recorder::get().take(sent);
    })
    .join()
    .expect("Core's thread");

    let log = memory.log().expect("the loader takes the log");
    let lines: Vec<_> = log
        .lines
        .iter()
        .filter(|numbered| !matches!(numbered.line.kind, Kind::Process(_) | Kind::Thread(_)))
        .collect();
    let called = |place: usize| {
        let Kind::Call(call) = &lines[place].line.kind else {
            panic!("line {place} is no call: {:?}", lines[place].line.kind);
        };
        call.kind.clone()
    };
    let answered = |place: usize| {
        let Kind::Answer(answer) = &lines[place].line.kind else {
            panic!("line {place} is no answer: {:?}", lines[place].line.kind);
        };
        answer.result.clone()
    };
    assert_eq!(called(0), "own folder");
    assert_eq!(called(2), "settings file");
    assert_eq!(answered(3), Raw::Bytes(Bytes(bytes)));
    assert_eq!(called(4), "process");
    assert!(
        matches!(answered(5), Raw::List(ref parts) if parts.first() == Some(&Raw::Uint(created))),
        "{:?}",
        answered(5)
    );
    assert_eq!(called(6), "environment variable");
    assert_eq!(answered(7), Raw::Null);
    let main = lines[0].line.th;
    let Kind::Send(_) = &lines[8].line.kind else {
        panic!("the reducer's start is sent next: {:?}", lines[8].line.kind);
    };
    // Every line to here is the main thread's; Core's thread's first line
    // after it is the start's take.
    assert!(lines[..9].iter().all(|line| line.line.th == main));
    let after: Vec<_> = lines[9..]
        .iter()
        .filter(|line| line.line.th != main)
        .collect();
    assert!(
        matches!(
            after.first().map(|line| &line.line.kind),
            Some(Kind::Take(_))
        ),
        "{after:?}"
    );
    assert!(matches!(main, Origin::Thread(_)));
}
