//! A crash of Core's in a recorded run (`docs/design/crash-dumps.md`, "6.
//! The dump and the trace as one"): its minidump lies beside the recording,
//! which lists it, and the recording replays.

use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_recording::load::Folder;
use verbatim_recording_db::{DATABASE, files, load};
use verbatim_scenario_replay::replay;
use verbatim_scenario_replay::report::{Verdict, verdict};

use super::{BOUND, Guardian, InjectedFault, Names, inject, pid_of, quit};

/// Core crashes in a recorded run and is restarted, and Verbatim quits: the
/// recording process seals the folder with the crash's minidump beside the
/// database, whole and listed there, and none in the dumps folder; and the
/// recording replays with no miss, the Core that crashed and the next each
/// with its readers.
#[test]
fn a_crash_in_a_recorded_run_lies_beside_its_recording_which_lists_it() {
    let names = Names::new("recorded-crash");
    let copies = names.dumps.with_extension("copies");
    std::fs::create_dir_all(&copies).expect("a folder for the recording");
    let folder = copies.join("recording");
    let path = folder.to_str().expect("a path of text");
    let arguments = ["--record", "detailed", "--record-folder", path];
    let mut guardian = Guardian::start(&names, &arguments, None);
    let recorder = guardian.expect("the recording process started");
    let recorder = ProcessHandle::open(pid_of(&recorder), Access::Watch).expect("it opens");
    let core = guardian.core_started();
    guardian.expect_once("Core is ready");
    inject(&names, InjectedFault::Crash);
    let ended = guardian.expect("Core exited abnormally");
    assert!(ended.contains("Crashed(3221225477)"), "{ended}");
    guardian.core_started();
    // Core's own line, in no fixed order with the guardian's of its start.
    guardian.expect_once(" core-2 info processes [-] Core is ready");
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    // It seals the folder once the guardian has ended.
    assert!(recorder.wait_exit(BOUND).expect("the wait"), "it stays");

    let database = folder.join(DATABASE);
    let files = files(&database).unwrap_or_else(|error| {
        let account = std::fs::read_to_string(folder.join("recorder.jsonl"));
        panic!("{error}; its account: {account:?}")
    });
    eprintln!("{files}");
    let dump = format!("crash-core-{core}-1-crash.dmp");
    let listed: Vec<&str> = files.listed.iter().map(|(file, _)| &*file.name).collect();
    assert_eq!(listed, [dump.as_str()]);
    assert_eq!(files.wrong(), Vec::<String>::new());
    let bytes = std::fs::read(folder.join(&dump)).expect("the dump");
    assert!(bytes.starts_with(b"MDMP"), "it is no minidump");
    assert_eq!(names.dumps(), Vec::<String>::new());

    // The replay runs one Core, so each generation is replayed by itself.
    let whole = load(&database).expect("it loads");
    for generation in 1..=2 {
        let logs = whole.logs.iter().filter(|log| {
            let of = log.id.generation();
            of.is_none_or(|of| of.get() == generation)
        });
        let logs = logs.cloned().collect();
        let replayed = replay(Folder { logs }).expect("it replays");
        let same = matches!(verdict(&replayed), Verdict::Same);
        assert_eq!(
            (replayed.judge.misses, same),
            (Vec::<String>::new(), true),
            "generation {generation}: {:?}",
            replayed.judge.departures
        );
    }
}
