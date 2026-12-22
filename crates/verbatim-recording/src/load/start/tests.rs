//! Where a replay may start, and a root part held to its log, over logs
//! the recorder wrote, each broken on purpose as a dump's window or a
//! fault would break it.

use crate::recorder::route::Route;
use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};

use verbatim_model::Pid;
use verbatim_test_temp::TempFolder;
use verbatim_windows_calls::api::{FilesApi, ProcessApi, Recorded};

use super::{Unusable, start_points, usable};
use crate::blob::Hash;
use crate::files::Disk;
use crate::ids::LogId;
use crate::line::{Checkpoint, Json, Kind, Line, Part, PartName, Take};
use crate::load::check::check;
use crate::load::{Cut, Cuts, Ending, LoadError, Log, header_of};
use crate::memory::Memory;
use crate::recorder::testing::TestLines as _;
use crate::recorder::{Checkpoints, Recorder, Window};
use crate::utf16::Utf16;

/// The log every test writes.
const CORE: LogId = LogId::Core {
    pid: NonZeroU32::MIN,
    generation: NonZeroU32::MIN,
};

/// A Core log in memory whose sink's window is small, so that root parts
/// come due after a few lines.
fn windowed() -> Memory {
    Memory::windowed(CORE, Window::Bytes(NonZeroU64::new(400).unwrap())).unwrap()
}

/// Writes clock lines until a checkpoint is due, then the root part; its
/// number.
fn root_part(recorder: &Recorder) -> NonZeroU64 {
    named_root_part(recorder, Vec::new())
}

/// Writes clock lines until a checkpoint is due, then a root part naming
/// `parts`; its number.
fn named_root_part(recorder: &Recorder, parts: Vec<PartName>) -> NonZeroU64 {
    loop {
        match recorder.checkpoint_due() {
            Checkpoints::Counting(_) => recorder.clock(7),
            Checkpoints::Due(due) => {
                let state = Json::of(&serde_json::json!({"core": 1})).unwrap();
                return due.write(state, parts).unwrap();
            }
            Checkpoints::Never => panic!("no checkpoint will be due"),
        }
    }
}

/// Reads `name`, holding `bytes`, in `folder` through a recorded `Disk`:
/// a `returned` line naming the bytes' blob.
fn read(memory: &Memory, folder: &TempFolder, name: &str, bytes: &[u8]) {
    let path = folder.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    let mut disk = Recorded::new(Disk, memory.recorder);
    let Ok(_) = disk.read(&Utf16::of_path(&path).unwrap());
}

/// The number of the first line of `log` that `is` picks.
fn number(log: &Log, is: impl Fn(&Kind) -> bool) -> NonZeroU64 {
    log.lines.iter().find(|line| is(&line.line.kind)).unwrap().n
}

/// A root part with every line after it held is usable; one whose later
/// line names a blob the log's blobs lack, or whose later take names a
/// line the log lacks, as a dump's window holds them, is not, and a line
/// that is no root part is none.
#[test]
fn a_root_part_is_usable_only_with_every_line_after_it_held() {
    let folder = TempFolder::new("start-usable");
    let memory = windowed();
    let recorder = memory.recorder;
    let handed = recorder.send(Route::CoreInbox, "an item");
    let part = root_part(recorder);
    read(&memory, &folder, "a.wav", b"abc");
    let _ = recorder.take(handed);
    let log = memory.log().unwrap();
    assert_eq!(usable(&log, part), Ok(()));
    assert_eq!(start_points(&log), [part]);

    let send = number(&log, |kind| matches!(kind, Kind::Send(_)));
    assert_eq!(usable(&log, send), Err(Unusable::NoRootPart));

    let returned = number(&log, |kind| matches!(kind, Kind::Returned(_)));
    let mut overwritten = log.clone();
    overwritten.blobs.clear();
    assert_eq!(usable(&overwritten, part), Err(Unusable::Unheld(returned)));
    assert_eq!(start_points(&overwritten), []);

    let take = number(&log, |kind| matches!(kind, Kind::Take(Take::Line(_))));
    let mut lost = log.clone();
    lost.lines.retain(|line| line.n != send);
    assert_eq!(
        usable(&lost, part),
        Err(Unusable::UnheldContent { take, stamp: send })
    );
}

/// The log's header and lines as the recorder wrote them.
fn written(memory: &Memory) -> (crate::line::Header, Vec<Line>) {
    let bytes = memory.bytes();
    let mut lines = bytes
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty());
    let header = header_of(lines.next().unwrap()).unwrap();
    let lines = lines
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect();
    (header, lines)
}

/// A dump's window keeps a line naming a blob its store lacks, where a
/// log read from its segments ends before it.
#[test]
fn a_window_keeps_a_line_naming_a_blob_not_held() {
    let folder = TempFolder::new("start-kept");
    let memory = Memory::start(CORE).unwrap();
    read(&memory, &folder, "a.wav", b"abc");
    memory.recorder.clock(7);
    let (header, lines) = written(&memory);
    let store: BTreeMap<Hash, Vec<u8>> = BTreeMap::new();
    let count = lines.len();
    let kept = check(
        CORE,
        header.clone(),
        lines.clone(),
        None,
        &store,
        Cuts::Kept,
        None,
    )
    .unwrap();
    assert_eq!(kept.lines.len(), count, "every line kept");
    assert!(kept.blobs.is_empty());
    let cut = check(
        CORE,
        header,
        lines,
        None,
        &store,
        Cuts::Ends(Cut::Unfinalized),
        None,
    )
    .unwrap();
    assert!(
        matches!(cut.ending, Ending::Unstored { .. }),
        "{:?}",
        cut.ending
    );
    assert!(cut.lines.len() < count);
}

/// `memory`'s log loaded with its root part changed by `change`: the
/// loader's refusal, which must name `why`.
fn refused(memory: &Memory, change: impl Fn(&mut Checkpoint), why: &str) {
    let (header, mut lines) = written(memory);
    assert!(memory.load_text(&text(&header, &lines)).is_ok(), "{why}");
    for line in &mut lines {
        if let Kind::Checkpoint(checkpoint) = &mut line.kind {
            change(checkpoint);
        }
    }
    let Err(LoadError::Rule { why: said, .. }) = memory.load_text(&text(&header, &lines)) else {
        panic!("{why}: refused");
    };
    assert!(said.contains(why), "{said}");
}

/// `header` and `lines` as the recorder writes them.
fn text(header: &crate::line::Header, lines: &[Line]) -> String {
    let mut text = crate::line::header_text(header).unwrap();
    for line in lines {
        text.push_str(&line.text().unwrap());
    }
    text
}

/// The root part's thread table.
fn threads(checkpoint: &mut Checkpoint) -> &mut Vec<crate::line::ThreadStart> {
    let Part::Root { threads, .. } = &mut checkpoint.part else {
        panic!("a root part");
    };
    threads
}

/// A root part whose thread table differs from a `thread` line the log
/// holds is refused.
#[test]
fn a_thread_table_unlike_the_logs_thread_line_is_refused() {
    let memory = windowed();
    root_part(memory.recorder);
    refused(
        &memory,
        |checkpoint| threads(checkpoint)[0].name = Some("another".to_owned()),
        "differs from thread 1's line",
    );
}

/// A root part whose thread table numbers fewer threads than the log
/// does, a thread whose `thread` line a gap lost writing before it, is
/// refused.
#[test]
fn a_thread_table_numbering_fewer_threads_than_the_log_is_refused() {
    let memory = windowed();
    let recorder = memory.recorder;
    recorder.lost(NonZeroU64::MIN, "a test's ring");
    std::thread::scope(|scope| {
        scope.spawn(|| recorder.clock(1));
    });
    root_part(recorder);
    let (header, mut lines) = written(&memory);
    // The second thread's `thread` line, as its gap lost it, and its
    // entry in the table.
    let second = lines
        .iter()
        .position(|line| matches!(line.kind, Kind::Thread(_)) && line.th != lines[1].th)
        .unwrap();
    lines.remove(second);
    for line in &mut lines {
        if let Kind::Checkpoint(checkpoint) = &mut line.kind {
            assert_eq!(threads(checkpoint).len(), 2);
            threads(checkpoint).pop();
        }
    }
    let Err(LoadError::Rule { why, .. }) = memory.load_text(&text(&header, &lines)) else {
        panic!("refused");
    };
    assert!(
        why.contains("holds 1 threads, though the log numbered 2"),
        "{why}"
    );
}

/// Process 1 opened through a recorded API: an id its thread gives.
fn open(recorder: &'static Recorder) -> verbatim_windows_calls::api::Held<String> {
    let mut api = Recorded::new(crate::api_tests::Fake, recorder);
    api.open(&Pid::of::<1>()).unwrap().unwrap()
}

/// A root part saying its thread minted fewer ids than its thread gave
/// before it is refused.
#[test]
fn an_id_given_before_the_part_past_its_minted_is_refused() {
    let memory = windowed();
    let _opened = open(memory.recorder);
    root_part(memory.recorder);
    refused(
        &memory,
        |checkpoint| checkpoint.minted -= 1,
        "was given before the part, which says its thread minted 0",
    );
}

/// A root part saying its thread minted an id its thread gives after it
/// is refused.
#[test]
fn an_id_given_after_the_part_at_or_below_its_minted_is_refused() {
    let memory = windowed();
    let _before = open(memory.recorder);
    root_part(memory.recorder);
    let _after = open(memory.recorder);
    refused(
        &memory,
        |checkpoint| checkpoint.minted += 1,
        "an id given after the part is at or below its minted 2",
    );
}

/// Writes the part `name` on a thread of its own, as a worker or the
/// registration thread does, after that thread gave one id, for the root part
/// `root`; its number.
fn named_part(recorder: &'static Recorder, name: PartName, root: NonZeroU64) -> NonZeroU64 {
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let _opened = open(recorder);
                let state = Json::of(&serde_json::json!({"part": 1})).unwrap();
                recorder.part(name, root, state).unwrap()
            })
            .join()
            .unwrap()
    })
}

const WORKER: PartName = PartName::Worker { worker: 3 };

/// A reader's root part is usable only once each part it names is written
/// after it and before the next root part: with none, with one of two, or
/// with its part after the next root part, its checkpoint is not whole,
/// and the next root part, naming none, is.
#[test]
fn a_root_part_is_usable_only_with_each_part_it_names_after_it() {
    let memory = windowed();
    let recorder = memory.recorder;
    let parts = vec![WORKER, PartName::Registrations];
    let first = named_root_part(recorder, parts.clone());
    let log = memory.log().unwrap();
    assert_eq!(usable(&log, first), Err(Unusable::PartMissing(WORKER)));
    named_part(recorder, WORKER, first);
    let log = memory.log().unwrap();
    assert_eq!(
        usable(&log, first),
        Err(Unusable::PartMissing(PartName::Registrations))
    );
    let second = named_root_part(recorder, Vec::new());
    named_part(recorder, PartName::Registrations, first);
    let log = memory.log().unwrap();
    assert_eq!(
        usable(&log, first),
        Err(Unusable::PartMissing(PartName::Registrations))
    );
    assert_eq!(start_points(&log), [second]);
    let third = named_root_part(recorder, parts);
    named_part(recorder, PartName::Registrations, third);
    named_part(recorder, WORKER, first);
    let log = memory.log().unwrap();
    assert_eq!(
        usable(&log, third),
        Err(Unusable::PartMissing(WORKER)),
        "the part an earlier root part named"
    );
    named_part(recorder, WORKER, third);
    let log = memory.log().unwrap();
    assert_eq!(start_points(&log), [second, third]);
}

/// A worker's part is held to its own thread's ids as a root part is: one
/// saying its thread minted fewer than it gave before it is refused, and
/// it holds no thread table to check.
#[test]
fn a_workers_part_past_its_minted_is_refused() {
    let memory = windowed();
    let root = named_root_part(memory.recorder, vec![WORKER]);
    named_part(memory.recorder, WORKER, root);
    let (header, mut lines) = written(&memory);
    assert!(memory.load_text(&text(&header, &lines)).is_ok());
    for line in &mut lines {
        if let Kind::Checkpoint(
            checkpoint @ Checkpoint {
                part: Part::Worker { .. },
                ..
            },
        ) = &mut line.kind
        {
            assert_eq!(checkpoint.minted, 1);
            checkpoint.minted -= 1;
        }
    }
    let Err(LoadError::Rule { why, .. }) = memory.load_text(&text(&header, &lines)) else {
        panic!("refused");
    };
    assert!(
        why.contains("was given before the part, which says its thread minted 0"),
        "{why}"
    );
}
