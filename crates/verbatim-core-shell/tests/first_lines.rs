//! Core's start and first lines, over a recorder handed to what writes
//! them: its reads at its start are one
//! `Start`, which its `process` line holds, so its first line after its
//! threads' is the reducer's start, sent by the main thread and taken by
//! Core's thread.

// Test code may panic, index, cast and compute freely.
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    clippy::wildcard_enum_match_arm
)]

use std::num::NonZeroU32;
use verbatim_recording::recorder::route::Route;
use verbatim_recording::recorder::testing::TestLines as _;

use verbatim_core_shell::first;
use verbatim_core_shell_logic::start::Reducing;
use verbatim_process::run::{ProcessRead, read_process, this_process};
use verbatim_protocol::peer::ProcessRun;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Kind, Origin};
use verbatim_recording::memory::Memory;
use verbatim_recording::start::FileRead;
use verbatim_recording::utf16::Utf16;
use verbatim_test_temp::TempFolder;

#[test]
fn cores_first_lines_are_its_reads_then_the_reducers_start() {
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .expect("the test's recorder");
    let folder = TempFolder::new("core-first-lines");
    let bytes = b"[reader]\n".to_vec();
    std::fs::write(folder.path().join("settings.toml"), &bytes).expect("the settings file");
    // As Core's main: every read at its start, then the reducer's start.
    let arguments = vec![std::ffi::OsString::from("--extensions-off")];
    let read = first::read_start(&arguments, folder.path());
    assert_eq!(read.settings, FileRead::Blob(bytes));
    assert_eq!(read.arguments, [Utf16::from("--extensions-off")]);
    let names: Vec<_> = read
        .variables
        .iter()
        .map(|variable| variable.name.as_str())
        .collect();
    assert_eq!(names, first::VARIABLES);
    let (settings, unread) = first::settings(&read, folder.path());
    assert!(unread.is_none(), "{unread:?}");
    let pids = verbatim_core_shell_logic::start::ignored_pids(&read).expect("no ignored processes");
    let _ignored = verbatim_core_shell::windows::hold_ignored(&pids, memory.recorder);
    let ProcessRead::Running { created, .. } = read_process(this_process()) else {
        panic!("this process reads as running");
    };
    let own = ProcessRun {
        pid: this_process(),
        created,
    };
    let recorder = memory.recorder;
    let sent = recorder.send(
        Route::CoreStart,
        Reducing {
            settings: settings.reader,
            speech: verbatim_model::synth::SpeechSettings::default(),
            own,
            own_integrity: verbatim_core_rewrite::Integrity::Level(0x2000),
            windows: Some(26100),
            announcement: None,
            recording: None,
        },
    );
    std::thread::spawn(move || {
        let _reducing = recorder.take(sent);
    })
    .join()
    .expect("Core's thread");

    let log = memory.log().expect("the loader takes the log");
    let lines: Vec<_> = log
        .lines
        .iter()
        .filter(|numbered| !matches!(numbered.line.kind, Kind::Process(_) | Kind::Thread(_)))
        .collect();
    let main = lines[0].line.th;
    let Kind::Send(_) = &lines[0].line.kind else {
        panic!(
            "the reducer's start is sent first: {:?}",
            lines[0].line.kind
        );
    };
    // Core's thread's first line after it is the start's take.
    let after: Vec<_> = lines[1..]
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
