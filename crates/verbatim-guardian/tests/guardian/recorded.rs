//! A crash in a recorded run: Core's, whose minidump lies beside the
//! recording, which lists it (`docs/design/crash-dumps.md`, "6. The dump and
//! the trace as one"), and a reader's. Each recording replays as a whole
//! (`docs/design/replay-by-types.md`, "A recording of a crash").

use std::num::NonZeroU32;
use std::path::PathBuf;

use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_recording::ids::LogId;
use verbatim_recording::load::Folder;
use verbatim_recording_db::{DATABASE, files, load};
use verbatim_scenario_replay::whole::{Checked, check};

use super::{BOUND, Guardian, InjectedFault, Names, inject, pid_of, quit};

/// The folder of a run recorded as Verbatim runs, its harness given `fault`,
/// from Core's start through `during` to Verbatim's quit, and sealed.
fn recorded(names: &Names, fault: Option<&str>, during: impl FnOnce(&mut Guardian)) -> PathBuf {
    let copies = names.dumps.with_extension("copies");
    std::fs::create_dir_all(&copies).expect("a folder for the recording");
    let folder = copies.join("recording");
    let path = folder.to_str().expect("a path of text");
    let arguments = ["--record", "detailed", "--record-folder", path];
    let mut guardian = Guardian::start(names, &arguments, fault);
    let recorder = guardian.expect("the recording process started");
    let recorder = ProcessHandle::open(pid_of(&recorder), Access::Watch).expect("it opens");
    during(&mut guardian);
    quit(names);
    assert_eq!(guardian.exited(), 0);
    // It seals the folder once the guardian has ended.
    assert!(recorder.wait_exit(BOUND).expect("the wait"), "it stays");
    folder
}

/// The recording sealed in `folder`, loaded.
fn loaded(folder: &std::path::Path) -> Folder {
    load(&folder.join(DATABASE)).unwrap_or_else(|error| {
        let account = std::fs::read_to_string(folder.join("recorder.jsonl"));
        panic!("{error}; its account: {account:?}")
    })
}

/// What a Core that crashed departs by: a message its readers wrote that it
/// had not read as it ended. The step "How each last turn ended" of the
/// design's removes it, and [`EXITING`] too.
const UNREAD: &str = "that Core never read";

/// What a Core that quit departs by: each item it took once its reducer had
/// ended, a reader's exit or speech's progress.
const EXITING: &str = "Core's thread woke after Core's run ended";

/// Every generation `whole` holds passes every check, and they are those of
/// `generations`, in order, each with the one departure its end may give;
/// the replay writes no dump.
fn replays(names: &Names, whole: Folder, generations: &[(u32, &str)]) {
    let dumps = names.dumps();
    let checked = check(whole).expect("it splits by its Cores");
    let found: Vec<u32> = checked.iter().map(|part| part.generation.get()).collect();
    let expected: Vec<u32> = generations.iter().map(|(number, _)| *number).collect();
    assert_eq!(found, expected);
    for (part, (_, ends)) in checked.into_iter().zip(generations) {
        let Checked {
            generation,
            readers,
            outcome,
        } = part;
        assert!(readers > 0, "Core {generation} had readers");
        let mut departures = outcome.unwrap_or_else(|failed| panic!("Core {generation}: {failed}"));
        departures.retain(|departure| !departure.contains(ends));
        assert_eq!(departures, Vec::<String>::new(), "Core {generation}");
    }
    assert_eq!(names.dumps(), dumps);
}

/// Core crashes in a recorded run and is restarted, and Verbatim quits: the
/// recording process seals the folder with the crash's minidump beside the
/// database, whole and listed there, and none in the dumps folder; and the
/// recording replays as a whole, the Core that crashed and the next each by
/// itself with its own readers, and each fails with the other's.
#[test]
fn a_recorded_run_whose_core_crashed_lists_its_dump_and_replays_as_a_whole() {
    let names = Names::new("recorded-crash");
    let mut core = 0;
    let folder = recorded(&names, None, |guardian| {
        core = guardian.core_started();
        guardian.expect_once("Core is ready");
        inject(&names, InjectedFault::Crash);
        let ended = guardian.expect("Core exited abnormally");
        assert!(ended.contains("Crashed(3221225477)"), "{ended}");
        guardian.core_started();
        // Core's own line, in no fixed order with the guardian's of its start.
        guardian.expect_once(" core-2 info processes [-] Core is ready");
    });

    let files = files(&folder.join(DATABASE)).expect("the recording lists its files");
    eprintln!("{files}");
    let dump = format!("crash-core-{core}-1-crash.dmp");
    let listed: Vec<&str> = files.listed.iter().map(|(file, _)| &*file.name).collect();
    assert_eq!(listed, [dump.as_str()]);
    assert_eq!(files.wrong(), Vec::<String>::new());
    let bytes = std::fs::read(folder.join(&dump)).expect("the dump");
    assert!(bytes.starts_with(b"MDMP"), "it is no minidump");
    assert_eq!(names.dumps(), Vec::<String>::new());

    let whole = loaded(&folder);
    let mut swapped = whole.clone();
    replays(&names, whole, &[(1, UNREAD), (2, EXITING)]);
    for log in &mut swapped.logs {
        if let LogId::Reader { generation, .. } = &mut log.id {
            *generation = NonZeroU32::new(3 - generation.get()).expect("the other Core's");
        }
    }
    for part in check(swapped).expect("it splits by its Cores") {
        let failed = part
            .outcome
            .expect_err("it replayed with another Core's readers");
        eprintln!(
            "Core {} with the other's readers: {}",
            part.generation,
            failed.lines().next().unwrap_or_default()
        );
    }
}

/// Every listener of a recorded run crashes at its first turn, and Core
/// replaces the first: the recording, with each crashed listener's pipe's end
/// and exit in it, replays as a whole.
#[test]
fn a_recorded_run_whose_listener_crashed_replays_as_a_whole() {
    let names = Names::new("recorded-reader-crash");
    let folder = recorded(&names, Some("listener:crash"), |guardian| {
        guardian.core_started();
        for _ in 0..2 {
            guardian.expect("decision=Ended(Listener");
            guardian.expect("Crashed(3221225477))");
        }
    });
    replays(&names, loaded(&folder), &[(1, EXITING)]);
}
