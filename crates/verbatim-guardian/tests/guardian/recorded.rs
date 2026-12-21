//! A crash in a recorded run: Core's, whose minidump lies beside the
//! recording, which lists it (`docs/design/crash-dumps.md`, "6. The dump and
//! the trace as one"), and a reader's. Each recording replays as a whole
//! (`docs/design/replay-by-types.md`, "A recording of a crash").

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::path::PathBuf;

use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_recording::ids::{Dir, LogId};
use verbatim_recording::line::{Kind, Sent, Take, Unwritten};
use verbatim_recording::load::Folder;
use verbatim_recording_db::{DATABASE, files, load};
use verbatim_scenario_replay::parts::{Part, split};
use verbatim_scenario_replay::recording::{Process, Role, hand_of};
use verbatim_scenario_replay::whole::{Checked, check};

use super::{BOUND, Guardian, InjectedFault, Names, inject, pid_of, quit};

/// The folder of a run recorded as Verbatim runs, its harness given `fault`,
/// from Core's start through `during` to Verbatim's quit, and sealed.
fn recorded(names: &Names, fault: Option<&str>, during: impl FnOnce(&mut Guardian)) -> PathBuf {
    let copies = names.copies();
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

/// The departures the replay of `part` lists, read from its logs alone:
///
/// - Each item its Core took after the one that made it quit, a reader's
///   exit or speech's progress, since its reducer had ended.
/// - Each message a reader wrote that its Core never read, on a pipe the
///   Core did not close: a Core that quits closes the pipe of each child it
///   took launched, and no Core of these tests that crashes closes one
///   before. A write that failed as it was made wrote none.
///
/// The step "How each last turn ended, and every line used" of the design's
/// (`docs/design/replay-by-types.md`) lists neither, and removes this list.
fn departures(part: &Part) -> Vec<String> {
    let logs: Vec<Process> = part.logs().cloned().map(Process::of).collect();
    let core = logs.iter().find(|log| log.id == part.core().id);
    let core = core.expect("Core's log");
    let thread = core.threads.values().find(|each| each.role == Role::Core);
    let mut found = Vec::new();
    let (mut quit, mut launched) = (false, BTreeSet::new());
    for place in &thread.expect("Core's thread").lines {
        let Kind::Take(take) = &core.lines[*place].kind else {
            continue;
        };
        if quit {
            found.push(format!(
                "departure {}: Core's thread woke at line {} after Core's run ended",
                core.id, core.numbers[*place]
            ));
            continue;
        }
        let Take::Line(sent) = take else {
            continue;
        };
        let sent = core.place(sent.get()).expect("the item's line");
        let Some(item) = hand_of(&core.lines[sent].kind) else {
            continue;
        };
        let item: serde_json::Value = serde_json::from_str(item).expect("an item's JSON");
        launched.extend(item["Launched"][0].as_u64());
        quit = item == "Quit" || !item["Stop"].is_null() || item["Control"] == "Quit";
    }
    let read: BTreeSet<_> = core
        .lines
        .iter()
        .filter_map(|line| match &line.kind {
            Kind::Receive(receive) => Some(receive.at),
            _ => None,
        })
        .collect();
    for reader in &logs {
        let LogId::Reader { peer, .. } = reader.id else {
            continue;
        };
        if quit && launched.contains(&peer.get()) {
            continue;
        }
        let failed: BTreeSet<_> = reader
            .lines
            .iter()
            .filter_map(|line| match &line.kind {
                Kind::Unwritten(Unwritten::Sending { at, .. }) => Some(*at),
                _ => None,
            })
            .collect();
        for line in &reader.lines {
            if let Kind::Send(Sent::Pipe(at)) = &line.kind
                && at.pipe.dir == Dir::ToCore
                && !read.contains(at)
                && !failed.contains(at)
            {
                found.push(format!(
                    "departure {}: a message at place {} that Core never read",
                    reader.id, at.place
                ));
            }
        }
    }
    found.sort();
    found
}

/// Every generation `whole` holds passes every check, and they are
/// `generations`, in order, each with exactly the departures its logs say
/// it has ([`departures`]); the replay writes no dump.
fn replays(names: &Names, whole: Folder, generations: &[u32]) {
    let dumps = names.dumps();
    let parts = split(whole.clone()).expect("it splits by its Cores").parts;
    let expected: Vec<Vec<String>> = parts.iter().map(departures).collect();
    let checked = check(whole).expect("it splits by its Cores");
    let found: Vec<u32> = checked.iter().map(|part| part.generation.get()).collect();
    assert_eq!(found, generations);
    for (part, expected) in checked.into_iter().zip(expected) {
        let Checked {
            generation,
            readers,
            outcome,
        } = part;
        assert!(readers > 0, "Core {generation} had readers");
        let mut listed = outcome.unwrap_or_else(|failed| panic!("Core {generation}: {failed}"));
        listed.sort();
        eprintln!("Core {generation}: {} departures expected", expected.len());
        assert_eq!(listed, expected, "Core {generation}");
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
    replays(&names, whole, &[1, 2]);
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
    let older = [
        "trace-20200101T000000.000Z-1-0-crashed",
        "trace-20200102T000000.000Z-1-0-crashed",
    ];
    for older in older {
        std::fs::create_dir_all(names.dumps.join(older)).expect("an older dump");
    }
    let folder = recorded(&names, Some("listener:crash"), |guardian| {
        guardian.core_started();
        for _ in 0..2 {
            guardian.expect("decision=Ended(Listener");
            guardian.expect("Crashed(3221225477))");
        }
    });
    let files = files(&folder.join(DATABASE)).expect("the recording lists its files");
    let dumps: Vec<&str> = files.listed.iter().map(|(file, _)| &*file.name).collect();
    assert!(dumps.len() >= 2, "{dumps:?}");
    for dump in dumps {
        assert!(
            dump.starts_with("crash-listener-") && dump.ends_with("-crashed.dmp"),
            "{dump}"
        );
        let bytes = std::fs::read(folder.join(dump)).expect("the dump");
        assert!(bytes.starts_with(b"MDMP"), "{dump} is no minidump");
    }
    assert_eq!(files.wrong(), Vec::<String>::new());
    let mut kept = names.dumps();
    kept.sort();
    assert_eq!(kept, older);
    replays(&names, loaded(&folder), &[1]);
}
