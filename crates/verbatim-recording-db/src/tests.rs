//! Sealing a folder written by the recorder's own writer into its
//! database, and reading it back into the logs it was sealed from.

mod order;

use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};
use verbatim_recording::recorder::route::Route;
use verbatim_recording::recorder::testing::TestLines as _;

use rusqlite::Connection;
use verbatim_recording::copying::{LOGS, frames_file};
use verbatim_recording::files::Disk;
use verbatim_recording::finalize::finalize;
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole};
use verbatim_recording::line::{Exit, Json, Kind, Pass, Sent};
use verbatim_recording::load::{Folder, Lacks, LoadError, Numbered, Piece};
use verbatim_recording::markers::{Did, MARKERS, Marker, MarkerFault, MarkersError};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::{Carrier, Observed, SpeechLines as _};
use verbatim_recording::utf16::Utf16;
use verbatim_recording::video::{VideoEnd, VideoLine, line_text};
use verbatim_test_temp::TempFolder;
use verbatim_windows_calls::api::{FilesApi, Recorded};

use crate::write::{LINES, args_of};
use crate::{
    DATABASE, DATABASE_PART, FolderState, LoadDbError, SealFolderError, SealedFolder, Unsealed,
    files, load, print_files, video_of,
};

/// Seals `folder`, whose logs are `logs`, unless it is, and deletes what its database holds: the
/// database's path.
fn seal_folder(folder: &Path, logs: &Folder) -> Result<PathBuf, SealFolderError> {
    let io = |(path, error)| SealFolderError::Io { path, error };
    let state = FolderState::of(folder).map_err(|error| io((folder.to_owned(), error)))?;
    let sealed = match state {
        FolderState::Unsealed(folder) => seal(folder, logs, usize::MAX)?,
        FolderState::Sealed(folder) => folder,
    };
    match sealed.delete_sealed().into_iter().next() {
        None => Ok(sealed.database()),
        Some(left) => Err(io(left)),
    }
}

/// Seals `folder`, given the pieces of `logs`, holding at most `most` of the values
/// it wrote.
fn seal(folder: Unsealed, logs: &Folder, most: usize) -> Result<SealedFolder, SealFolderError> {
    let mut sealing = folder.begin_holding(most)?;
    for log in &logs.logs {
        for (hash, bytes) in &log.blobs {
            sealing.piece(&Piece::Blob(*hash, bytes.to_vec()))?;
        }
        for line in &log.lines {
            sealing.piece(&Piece::Line(line.clone()))?;
        }
        sealing.log(log.id, &log.header, log.lacks)?;
    }
    let sealed = folder.seal(sealing)?;
    names_rows_it_has(&sealed.database());
    Ok(sealed)
}

/// Holds the database at `path` to name only rows it has: its writer has `SQLite`
/// look none up.
fn names_rows_it_has(path: &Path) {
    let db = Connection::open(path).unwrap();
    let mut check = db.prepare("PRAGMA foreign_key_check").unwrap();
    let missing = check.exists([]).unwrap();
    assert!(!missing, "a row names a row that is not there");
}

/// `folder`, which is not sealed.
fn unsealed(folder: &Path) -> Unsealed {
    let FolderState::Unsealed(folder) = FolderState::of(folder).unwrap() else {
        panic!("it is sealed");
    };
    folder
}

fn core(pid: u32) -> LogId {
    LogId::Core {
        pid: NonZeroU32::new(pid).unwrap(),
        generation: NonZeroU32::MIN,
    }
}

/// A folder of one Core log, which it gives finalized: two reads
/// of files that hold the same bytes, a clock read, an audio pass, whose
/// inputs a row holds apart from the rest of its content, and a hand-off.
fn recorded_folder(folder: &Path, pid: u32) -> Folder {
    let id = core(pid);
    let memory = Memory::start(id).unwrap();
    let files = TempFolder::new("recording-db-files");
    for name in ["a.wav", "b.wav"] {
        let path = files.path().join(name);
        std::fs::write(&path, b"the same bytes").unwrap();
        let mut disk = Recorded::new(Disk, memory.recorder);
        let Ok(_) = disk.read(&Utf16::of_path(&path).unwrap());
    }
    memory.recorder.clock(1_765_300_000_000_000);
    Carrier::of(memory.recorder).observe(|| {
        Ok(Observed::Pass(Pass {
            n: 3,
            at: 1_765_300_000_000_001,
            padding: 480,
            frames: 960,
            hash: 0xABCD,
            underrun: false,
            inputs: Json::of(&serde_json::json!([{"say": 1}])).unwrap(),
        }))
    });
    let stamped = memory.recorder.send(Route::CoreInbox, 7_u8);
    memory.recorder.take(stamped);
    memory.recorder.quits();
    std::fs::create_dir(folder.join(LOGS)).unwrap();
    std::fs::write(folder.join(LOGS).join(frames_file(id)), b"its ring").unwrap();
    let whole = verbatim_recording::finalize::Recorded {
        log: memory.log().unwrap(),
        short: None,
    };
    let verbatim_recording::finalize::Recorded { log, .. } =
        finalize(whole, Exit::Code(0), 1_765_300_000_000_009);
    Folder { logs: vec![log] }
}

/// A sealed folder reads back into the very logs it was sealed from, with
/// its blobs; the logs and the video's lines are deleted; a
/// repeated value is stored once.
#[test]
fn a_sealed_folder_reads_back_as_its_logs() {
    let folder = TempFolder::new("recording-db-sealed");
    let logs = recorded_folder(folder.path(), 1);
    let video = [
        VideoLine::VideoStart {
            at: 5,
            rate: 24,
            width: 8,
            height: 6,
        },
        VideoLine::VideoEnd {
            frames: 3,
            how: VideoEnd::Closed,
        },
    ];
    let text: String = video.iter().map(|line| line_text(line).unwrap()).collect();
    std::fs::write(folder.path().join("video.jsonl"), text).unwrap();
    let from_file = video_of(folder.path()).unwrap().unwrap();
    // A part file a crashed seal left is deleted, not mistaken.
    std::fs::write(folder.path().join(DATABASE_PART), b"torn").unwrap();

    let path = seal_folder(folder.path(), &logs).unwrap();
    assert_eq!(path, folder.path().join(DATABASE));
    let mut left: Vec<String> = std::fs::read_dir(folder.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, [DATABASE]);

    let after = load(&path).unwrap();
    assert_eq!(after.logs.len(), 1);
    assert_eq!(after.logs[0].lines, logs.logs[0].lines);
    assert_eq!(after.logs[0].blobs, logs.logs[0].blobs);
    assert_eq!(after.logs[0].ending, logs.logs[0].ending);
    assert_eq!(video_of(folder.path()).unwrap(), Some(from_file));

    let db = Connection::open(&path).unwrap();
    let count = |table: &str| -> i64 {
        db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .unwrap()
    };
    // Two reads, two shapes since their paths differ, one answer since
    // both name the one blob, which is stored once.
    assert_eq!(
        (
            count("call"),
            count("shape"),
            count("answer"),
            count("blob")
        ),
        (2, 2, 1, 1)
    );
    assert_eq!(count("lines"), count("line"));

    // Sealed again, it is kept, and logs left behind are deleted.
    std::fs::create_dir(folder.path().join(LOGS)).unwrap();
    assert_eq!(seal_folder(folder.path(), &logs).unwrap(), path);
    assert!(!folder.path().join(LOGS).exists());
}

/// Every line of a log is written, however many are left for the last statement:
/// some, all it takes or none.
#[test]
fn every_line_is_written_however_many_the_last_statement_has() {
    let mut left = std::collections::BTreeSet::new();
    for more in LINES..2 * LINES {
        let id = core(1);
        let memory = Memory::start(id).unwrap();
        for at in 0..u64::try_from(more).unwrap() {
            memory.recorder.clock(1_765_300_000_000_000 + at);
        }
        memory.recorder.quits();
        let whole = verbatim_recording::finalize::Recorded {
            log: memory.log().unwrap(),
            short: None,
        };
        let finalized = finalize(whole, Exit::Code(0), 1_765_300_000_000_999);
        let log = finalized.log;
        left.insert(log.lines.len() % LINES);
        let logs = Folder { logs: vec![log] };
        let folder = TempFolder::new("recording-db-lines");
        let path = seal_folder(folder.path(), &logs).unwrap();
        assert_eq!(load(&path).unwrap().logs[0].lines, logs.logs[0].lines);
    }
    assert_eq!(left.len(), LINES);
}

/// A marker of step `n`, made at `counter`.
fn marker(n: u32, counter: i64) -> Marker {
    Marker {
        counter,
        run: "mwp1l".to_owned(),
        did: Did::Step {
            name: format!("step {n}"),
            act: format!("press f{n}"),
        },
    }
}

/// Writes `markers` as the runner does.
fn mark(folder: &Path, markers: &[Marker]) {
    let text: String = markers.iter().map(|m| m.text().unwrap()).collect();
    std::fs::write(folder.join(MARKERS), text).unwrap();
}

/// The lines of the recording at `path`, as printed.
fn printed(path: &Path) -> Vec<serde_json::Value> {
    let mut out = Vec::new();
    crate::read::print_lines(path, &mut out).unwrap();
    String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// The runner's markers are sealed on the run's clock, by the counter's
/// frequency and offset in the header, and printed among the lines by
/// time; their file is deleted, the logs load as they do without them, and
/// a recording with no such file has none.
#[test]
fn the_runners_markers_are_sealed_and_printed_at_their_times() {
    let folder = TempFolder::new("recording-db-markers");
    let mut logs = recorded_folder(folder.path(), 12);
    // A counter of a million a second, on a clock 3 microseconds ahead.
    let header = &mut logs.logs[0].header;
    header.frequency = NonZeroU64::new(1_000_000).unwrap();
    header.offset = 3;
    let last = 1_765_300_000_000_100;
    let markers = [marker(1, 0), marker(2, 2), marker(3, last)];
    mark(folder.path(), &markers);

    let path = seal_folder(folder.path(), &logs).unwrap();
    assert!(!folder.path().join(MARKERS).exists());
    assert_eq!(load(&path).unwrap().logs[0].lines, logs.logs[0].lines);
    let db = Connection::open(&path).unwrap();
    let rows: Vec<(i64, i64, String)> = db
        .prepare("SELECT place, t, json FROM marker ORDER BY place")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let json = |marker: &Marker| marker.text().unwrap().trim_end().to_owned();
    assert_eq!(
        rows,
        [
            (1, 3, json(&markers[0])),
            (2, 5, json(&markers[1])),
            (3, last + 3, json(&markers[2])),
        ]
    );

    let printed = printed(&path);
    let shown: Vec<serde_json::Value> = printed
        .iter()
        .filter(|line| line["kind"] == "marker")
        .map(|line| line["content"].clone())
        .collect();
    assert_eq!(
        shown,
        markers
            .iter()
            .map(|marker| serde_json::to_value(marker).unwrap())
            .collect::<Vec<_>>()
    );
    // Each marker comes before the first line that is no earlier than it.
    let at = |index: usize| printed[index]["t"].as_i64().unwrap();
    let place = |n: usize| {
        printed
            .iter()
            .position(|line| line["content"]["did"]["step"]["name"] == format!("step {n}"))
            .unwrap()
    };
    for n in [1, 2] {
        let place = place(n);
        assert!(at(place - 1) < at(place), "{printed:?}");
        assert!(at(place + 1) >= at(place), "{printed:?}");
    }
    assert_eq!(place(3), printed.len() - 1);

    let unmarked = TempFolder::new("recording-db-unmarked");
    let logs = recorded_folder(unmarked.path(), 13);
    let path = seal_folder(unmarked.path(), &logs).unwrap();
    assert!(
        self::printed(&path)
            .iter()
            .all(|line| line["kind"] != "marker")
    );
}

/// A folder with no log, an unfinalized one, one whose header is not the first's, a
/// line that cannot be written, or a marker that does not parse
/// or has no place on the run's clock, is not sealed, and keeps its files with no
/// database beside them.
#[test]
fn a_folder_that_cannot_be_sealed_keeps_its_files() {
    let folder = TempFolder::new("recording-db-unsealed");
    let mut logs = recorded_folder(folder.path(), 2);
    mark(folder.path(), &[marker(1, 4), marker(2, -7)]);
    assert!(matches!(
        seal_folder(folder.path(), &logs),
        Err(SealFolderError::Markers(MarkersError {
            place: 2,
            fault: MarkerFault::Unplaced(-7)
        }))
    ));
    std::fs::write(folder.path().join(MARKERS), b"{\"counter\":4}\n").unwrap();
    assert!(matches!(
        seal_folder(folder.path(), &logs),
        Err(SealFolderError::Markers(MarkersError {
            place: 1,
            fault: MarkerFault::Unread(_)
        }))
    ));
    assert!(folder.path().join(MARKERS).exists());
    std::fs::remove_file(folder.path().join(MARKERS)).unwrap();
    let end = logs.logs[0].lines.pop().unwrap();
    assert!(matches!(
        seal_folder(folder.path(), &logs),
        Err(SealFolderError::Unfinalized(open)) if open == [core(2)]
    ));
    logs.logs[0].lines.push(end);
    let mut other = logs.logs[0].clone();
    other.header.commit = "def".to_owned();
    logs.logs.push(other);
    assert!(matches!(
        seal_folder(folder.path(), &logs),
        Err(SealFolderError::Headers(log)) if log == core(2)
    ));
    // A write that fails when lines are in already.
    logs.logs.pop();
    logs.logs[0].lines.last_mut().unwrap().line.t = u64::MAX;
    assert!(matches!(
        seal_folder(folder.path(), &logs),
        Err(SealFolderError::Range { .. })
    ));
    logs.logs.clear();
    assert!(matches!(
        seal_folder(folder.path(), &logs),
        Err(SealFolderError::Empty)
    ));
    assert!(!folder.path().join(DATABASE).exists());
    assert!(!folder.path().join(DATABASE_PART).exists());
    assert!(folder.path().join(LOGS).join("core-2-1.frames").exists());
}

/// Each row the reader parses is checked: a line renumbered, a call whose
/// arguments are no array and a blob whose bytes are not its hash's each
/// fail the load, naming where.
#[test]
fn a_broken_row_fails_the_load() {
    let folder = TempFolder::new("recording-db-broken");
    let logs = recorded_folder(folder.path(), 4);
    let path = seal_folder(folder.path(), &logs).unwrap();
    let pristine = std::fs::read(&path).unwrap();
    let broken = |sql: &str| -> String {
        std::fs::write(&path, &pristine).unwrap();
        let db = Connection::open(&path).unwrap();
        assert!(db.execute(sql, []).unwrap() > 0, "{sql}");
        drop(db);
        load(&path).unwrap_err().to_string()
    };
    let renumbered = broken("UPDATE line SET n = n + 100 WHERE n = (SELECT MAX(n) FROM line)");
    assert!(renumbered.contains("line, row core-4-1"), "{renumbered}");
    let shape = broken("UPDATE shape SET args = '{}'");
    assert!(shape.contains("no array"), "{shape}");
    let blob = broken("UPDATE blob SET bytes = X'00'");
    assert!(blob.contains("does not hold whole"), "{blob}");
    let header = broken("INSERT INTO header (json) SELECT json FROM header");
    assert!(header.contains("2 rows, not one"), "{header}");
    std::fs::write(&path, &pristine).unwrap();
    assert!(load(&path).is_ok());
    assert!(matches!(
        load(&folder.path().join("missing.sqlite")),
        Err(LoadDbError::Database(_))
    ));
}

/// A log that begins in its process's mid-run is sealed with what it lacks and
/// reads back with it; without its row, or with one that is no count, the load
/// fails, since the lines' numbers alone may not say what is gone.
#[test]
fn a_log_begun_in_mid_run_keeps_what_it_lacks() {
    let folder = TempFolder::new("recording-db-lacks");
    let memory = Memory::start(core(9)).unwrap();
    memory.recorder.clock(1);
    memory.recorder.quits();
    let mut log = memory.log().unwrap();
    let first = NonZeroU64::new(3).unwrap();
    log.lacks = Some(Lacks { first, count: 5 });
    for line in log.lines.iter_mut().filter(|line| line.n >= first) {
        line.n = line.n.saturating_add(5);
    }
    let whole = verbatim_recording::finalize::Recorded { log, short: None };
    let log = finalize(whole, Exit::Code(0), 9).log;
    let logs = Folder { logs: vec![log] };
    let path = seal_folder(folder.path(), &logs).unwrap();
    assert_eq!(load(&path).unwrap(), logs);
    let db = Connection::open(&path).unwrap();
    for (sql, why) in [
        ("UPDATE lacks SET count = -1", "no line's number and count"),
        ("DELETE FROM lacks", "the loader numbers it 3"),
    ] {
        assert_eq!(db.execute(sql, []).unwrap(), 1, "{sql}");
        let refused = load(&path).unwrap_err().to_string();
        assert!(refused.contains(why), "{refused}");
    }
}

/// A call with no answer, as its process was killed in it, and an answer whose call
/// the log lacks, as its recording began between them, each read back.
#[test]
fn a_call_or_an_answer_alone_reads_back() {
    let folder = TempFolder::new("recording-db-alone");
    let mut log = recorded_folder(folder.path(), 16).logs.remove(0);
    let typed = |line: &Numbered| matches!(line.line.kind, Kind::Typed(_));
    let first = log.lines.iter().position(typed).unwrap();
    let lost = log.lines.remove(first).n;
    log.lacks = Some(Lacks {
        first: lost,
        count: 1,
    });
    let second = log.lines.iter().position(typed).unwrap();
    log.lines.truncate(second + 1);
    let short = Some("it was killed".to_owned());
    let whole = verbatim_recording::finalize::Recorded { log, short };
    let log = finalize(whole, Exit::Unknown, 1_765_300_000_000_009).log;
    let kinds: Vec<_> = log.lines.iter().map(|line| line.line.kind.name()).collect();
    assert_eq!(
        kinds,
        ["process", "thread", "returned", "typed", "cut", "end"]
    );
    let logs = Folder { logs: vec![log] };
    let path = seal_folder(folder.path(), &logs).unwrap();
    assert_eq!(load(&path).unwrap().logs[0].lines, logs.logs[0].lines);
    assert_eq!(printed(&path).len(), kinds.len());
}

/// A call's arguments are split from its content by its kind, and only
/// where the content begins with it.
#[test]
fn a_calls_arguments_follow_its_kind() {
    let args = |content: &str| args_of(content, "uia focused").unwrap();
    assert_eq!(args(r#"["uia focused"]"#).as_deref(), Some("[]"));
    assert_eq!(
        args(r#"["uia focused",1,"o1.2"]"#).as_deref(),
        Some(r#"[1,"o1.2"]"#)
    );
    assert_eq!(args(r#"["uia focusedx",1]"#), None);
    assert_eq!(args(r#"["uia name",1]"#), None);
}

/// A value that comes again after the seal let go of those it had written is
/// stored again, and reads back.
#[test]
fn a_value_stored_twice_reads_back() {
    let folder = TempFolder::new("recording-db-again");
    let logs = recorded_folder(folder.path(), 14);
    // Room for one short value at a time.
    let sealed = seal(unsealed(folder.path()), &logs, 100).unwrap();
    let db = Connection::open(sealed.database()).unwrap();
    let again = |table: &str, of: &str| -> i64 {
        let sql = format!("SELECT COUNT(*) - COUNT(DISTINCT {of}) FROM {table}");
        db.query_row(&sql, [], |row| row.get(0)).unwrap()
    };
    assert!(again("kind", "name") > 0);
    assert_eq!(again("answer", "json"), 1);
    assert_eq!(load(&sealed.database()).unwrap(), logs);
}

/// A recording whose processes' messages do not pair is sealed and printed whole,
/// and whoever loads it is told why it is refused.
#[test]
fn a_message_that_does_not_pair_is_refused_as_the_recording_is_loaded() {
    let folder = TempFolder::new("recording-db-pairs");
    let mut logs = recorded_folder(folder.path(), 15);
    let is_clock = |kind: &Kind| matches!(kind, Kind::Clock(_));
    let lines = &mut logs.logs[0].lines;
    let clock = lines.iter_mut().find(|line| is_clock(&line.line.kind));
    // A reader's message, which Core did not send.
    clock.unwrap().line.kind = Kind::Send(Sent::Pipe(PipePlace {
        pipe: PipeId {
            child: LogId::Reader {
                role: ReaderRole::Outpost,
                pid: NonZeroU32::new(7).unwrap(),
                generation: NonZeroU32::MIN,
                peer: NonZeroU64::MIN,
            },
            dir: Dir::ToCore,
        },
        place: NonZeroU32::MIN,
    }));
    let count = lines.len();
    let path = seal_folder(folder.path(), &logs).unwrap();
    assert!(!folder.path().join(LOGS).exists());
    assert_eq!(printed(&path).len(), count);
    let refused = load(&path).unwrap_err();
    assert!(matches!(refused, LoadDbError::Pairs(_)), "{refused:?}");
    let why = "a pipe's line written by neither of its ends";
    assert!(refused.to_string().contains(why), "{refused}");
}

/// A video whose last line a crash cut is sealed with the cut's length,
/// and reads back as the file did.
#[test]
fn a_torn_video_is_sealed_with_its_cut() {
    let folder = TempFolder::new("recording-db-torn");
    let logs = recorded_folder(folder.path(), 5);
    let start = VideoLine::VideoStart {
        at: 5,
        rate: 24,
        width: 8,
        height: 6,
    };
    let mut text = line_text(&start).unwrap();
    text.push_str("{\"video_fr");
    std::fs::write(folder.path().join("video.jsonl"), text).unwrap();
    let from_file = video_of(folder.path()).unwrap().unwrap();
    assert_eq!(from_file.torn.map(std::num::NonZeroU64::get), Some(10));
    seal_folder(folder.path(), &logs).unwrap();
    assert_eq!(video_of(folder.path()).unwrap(), Some(from_file));
}

/// The video's rows are checked as the logs' are: a second cut, a cut of
/// no length and a line that is no video line each fail the read, naming
/// the table and row; a database with no video has none.
#[test]
fn a_broken_video_row_fails_the_read() {
    let folder = TempFolder::new("recording-db-video");
    let logs = recorded_folder(folder.path(), 6);
    let path = seal_folder(folder.path(), &logs).unwrap();
    assert_eq!(video_of(folder.path()).unwrap(), None);
    let pristine = std::fs::read(&path).unwrap();
    let broken = |sql: &str| -> String {
        std::fs::write(&path, &pristine).unwrap();
        let db = Connection::open(&path).unwrap();
        db.execute_batch(sql).unwrap();
        drop(db);
        video_of(folder.path()).unwrap_err().to_string()
    };
    assert_eq!(
        broken("INSERT INTO video_cut (bytes) VALUES (3), (4)"),
        "video_cut, row all: 2 rows, not one"
    );
    assert_eq!(
        broken("INSERT INTO video_cut (bytes) VALUES (0)"),
        "video_cut, row 0: no length"
    );
    let line = broken("INSERT INTO video (place, json) VALUES (1, '{}')");
    assert!(line.starts_with("video, row 1: "), "{line}");
}

/// A blob row whose name is no hash, and a log whose name names no log,
/// fail the load, naming the row.
#[test]
fn a_misnamed_blob_or_log_fails_the_load() {
    let folder = TempFolder::new("recording-db-names");
    let logs = recorded_folder(folder.path(), 7);
    let path = seal_folder(folder.path(), &logs).unwrap();
    let pristine = std::fs::read(&path).unwrap();
    let broken = |sql: &str| -> String {
        std::fs::write(&path, &pristine).unwrap();
        let db = Connection::open(&path).unwrap();
        assert!(db.execute(sql, []).unwrap() > 0, "{sql}");
        drop(db);
        load(&path).unwrap_err().to_string()
    };
    assert_eq!(
        broken("UPDATE blob SET hash = 'not-a-hash'"),
        "blob, row not-a-hash: the name is no hash"
    );
    let log = broken("UPDATE log SET name = 'nobody-1'");
    assert!(log.starts_with("log, row nobody-1: "), "{log}");
}

/// The view of the lines is printed one JSON object a line, by time, a line for each of the view's rows, with every column named.
#[test]
fn the_lines_view_prints_a_json_object_a_line() {
    let folder = TempFolder::new("recording-db-print");
    let logs = recorded_folder(folder.path(), 8);
    let path = seal_folder(folder.path(), &logs).unwrap();
    let printed = printed(&path);
    let db = Connection::open(&path).unwrap();
    let rows: i64 = db
        .query_row("SELECT COUNT(*) FROM lines", [], |row| row.get(0))
        .unwrap();
    assert_eq!(i64::try_from(printed.len()).unwrap(), rows);
    let times = printed.iter().map(|line| line["t"].as_i64().unwrap());
    assert!(times.is_sorted(), "{printed:?}");
    let columns = [
        "process", "n", "thread", "t", "kind", "call", "content", "inputs", "answer", "answers",
    ];
    for line in &printed {
        let mut keys: Vec<&str> = line
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        let mut expected = columns.to_vec();
        expected.sort_unstable();
        assert_eq!(keys, expected);
    }
    let calls: Vec<&str> = printed
        .iter()
        .filter_map(|line| line["call"].as_str())
        .collect();
    assert_eq!(calls, ["files read", "files read"]);
}

/// The reasons a folder is not sealed read as the tool prints them.
#[test]
fn a_refused_seal_says_why() {
    assert_eq!(
        SealFolderError::Markers(MarkersError {
            place: 2,
            fault: MarkerFault::Cut
        })
        .to_string(),
        "markers.jsonl, line 2: it is cut, with no newline"
    );
    assert_eq!(
        SealFolderError::Unfinalized(vec![core(3), core(4)]).to_string(),
        "not finalized, so not sealed: core-3-1 core-4-1"
    );
    assert_eq!(
        SealFolderError::Headers(core(3)).to_string(),
        "core-3-1's header differs from the recording's"
    );
    let path = Path::new("C:\\run\\notes.txt");
    let refusals = [
        SealFolderError::Load(LoadError::Stray(path.to_owned())),
        SealFolderError::Empty,
        SealFolderError::Database(rusqlite::Error::QueryReturnedNoRows),
        SealFolderError::Shape {
            log: core(5),
            n: NonZeroU64::new(7).unwrap(),
        },
        SealFolderError::Range {
            what: "a line's time",
        },
        SealFolderError::Io {
            path: path.to_owned(),
            error: std::io::Error::other("denied"),
        },
    ];
    assert_eq!(
        refusals.map(|refusal| refusal.to_string()),
        [
            format!("{} is no part of a recording", path.display()),
            "the recording holds no log".to_owned(),
            "the database: Query returned no rows".to_owned(),
            "core-5-1, line 7: a call that does not begin with its kind".to_owned(),
            "a line's time does not fit SQLite's integers".to_owned(),
            format!("{}: denied", path.display()),
        ]
    );
}

/// A folder's extra files stay beside the database, which lists each with
/// what it is, whose, when it was made and its size, a dump's part as
/// unfinished; the list says so once a file is gone, has changed, or lies
/// there unlisted, and the recording loads without any of them.
#[test]
fn a_recordings_extra_files_are_listed_and_checked() {
    let folder = TempFolder::new("recording-db-files-listed");
    let logs = recorded_folder(folder.path(), 9);
    let made = std::time::UNIX_EPOCH + std::time::Duration::from_millis(1_765_300_012_345);
    for (name, bytes) in [
        ("crash-core-9-1-crash.dmp", 7),
        ("crash-listener-4-1-1-crash.dmp.part", 0),
        ("speech-core-9-1.wav", 5),
        ("video.mp4", 11),
    ] {
        let path = folder.path().join(name);
        std::fs::write(&path, vec![1; bytes]).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(made).unwrap();
    }
    let path = seal_folder(folder.path(), &logs).unwrap();
    let db = Connection::open(&path).unwrap();
    let start: i64 = db
        .query_row("SELECT MIN(t) FROM line", [], |row| row.get(0))
        .unwrap();
    drop(db);
    let after = (1_765_300_012_345_000_i64 - start) / 1_000;
    std::fs::write(folder.path().join("recorder.jsonl"), b"{}").unwrap();
    let printed = || {
        let mut out = Vec::new();
        print_files(&path, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    };
    let whole = format!(
        "This recording has 4 extra files, to share with it:\n\
         crash-core-9-1-crash.dmp: crash dump of core-9-1, reason crash, 7 bytes, made {after} ms after the recording's start\n\
         crash-listener-4-1-1-crash.dmp.part: unfinished crash dump of listener-4-1-1, reason crash, 0 bytes, made {after} ms after the recording's start\n\
         speech-core-9-1.wav: sound of core-9-1, 5 bytes, made {after} ms after the recording's start\n\
         video.mp4: video, 11 bytes, made {after} ms after the recording's start\n"
    );
    assert_eq!(printed(), whole);
    assert_eq!(files(&path).unwrap().wrong(), Vec::<String>::new());

    std::fs::remove_file(folder.path().join("video.mp4")).unwrap();
    std::fs::write(folder.path().join("speech-core-9-1.wav"), b"x").unwrap();
    std::fs::write(folder.path().join("crash-core-9-1-hang.dmp"), b"x").unwrap();
    std::fs::write(folder.path().join("notes.txt"), b"x").unwrap();
    // As whoever sealed it leaves it, ending as it deletes.
    std::fs::create_dir(folder.path().join(LOGS)).unwrap();
    std::fs::remove_file(folder.path().join("recorder.jsonl")).unwrap();
    std::fs::write(folder.path().join("recorder.jsonl.part"), b"").unwrap();
    let wrong = [
        "speech-core-9-1.wav: CHANGED: it has 1 bytes now",
        "video.mp4: MISSING: it is not beside the database",
        "crash-core-9-1-hang.dmp: NOT LISTED: it lies beside the database, which does not list it",
        "recorder.jsonl.part: NOT FINISHED: whoever sealed the folder still runs, or ended before it wrote its account",
    ];
    assert_eq!(files(&path).unwrap().wrong(), wrong);
    let text = printed();
    for line in [
        "start; MISSING: it is not beside the database\n",
        "\ncrash-core-9-1-hang.dmp: NOT LISTED: ",
        "\nlogs: LEFT OVER: the database holds what is in it, and it can be deleted\n",
        "\nrecorder.jsonl.part: NOT FINISHED: ",
        "\nAlso beside the database, and no part of a recording: notes.txt\n",
    ] {
        assert!(text.contains(line), "{line}: {text}");
    }

    // Shared alone, it loads, and says what is not with it.
    let alone = TempFolder::new("recording-db-alone");
    let copy = alone.path().join("shared.sqlite");
    std::fs::copy(&path, &copy).unwrap();
    assert_eq!(load(&copy).unwrap().logs[0].id, core(9));
    assert_eq!(files(&copy).unwrap().wrong().len(), 4);
}

/// A folder holding a name no recording has, a malformed dump's among them,
/// is not sealed.
#[test]
fn a_folder_with_an_unknown_file_is_not_sealed() {
    let folder = TempFolder::new("recording-db-unknown");
    let logs = recorded_folder(folder.path(), 10);
    for name in ["notes.txt", "crash-nobody-crash.dmp"] {
        let path = folder.path().join(name);
        std::fs::write(&path, b"x").unwrap();
        assert!(matches!(
            seal_folder(folder.path(), &logs),
            Err(SealFolderError::Load(LoadError::Stray(stray))) if stray == path
        ));
        std::fs::remove_file(&path).unwrap();
    }
    seal_folder(folder.path(), &logs).unwrap();
}

/// A row that says another kind or process than its file's name does fails
/// the read, naming it.
#[test]
fn a_listed_file_that_is_not_what_its_name_says_fails_the_read() {
    let folder = TempFolder::new("recording-db-misfiled");
    let logs = recorded_folder(folder.path(), 11);
    std::fs::write(folder.path().join("crash-core-11-1-crash.dmp"), b"x").unwrap();
    let path = seal_folder(folder.path(), &logs).unwrap();
    let pristine = std::fs::read(&path).unwrap();
    for sql in [
        "UPDATE file SET kind = 'video'",
        "UPDATE file SET process = NULL",
        "UPDATE file SET name = 'notes.txt'",
    ] {
        std::fs::write(&path, &pristine).unwrap();
        Connection::open(&path).unwrap().execute(sql, []).unwrap();
        let error = files(&path).unwrap_err().to_string();
        assert!(error.starts_with("file, row "), "{error}");
        load(&path).unwrap();
    }
}
