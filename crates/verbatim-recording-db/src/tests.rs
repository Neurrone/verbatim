//! Sealing a folder written by the recorder's own writer into its
//! database, and reading it back into the logs it was sealed from.

use std::num::NonZeroU32;
use std::path::Path;

use rusqlite::Connection;
use verbatim_protocol::api::{FilesApi, Recorded};
use verbatim_recording::files::Disk;
use verbatim_recording::finalize::finalize;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::Exit;
use verbatim_recording::load::{BLOBS, SegmentName, load_folder};
use verbatim_recording::memory::Memory;
use verbatim_recording::utf16::Utf16;
use verbatim_recording::video::{VideoEnd, VideoLine, line_text};
use verbatim_test_temp::TempFolder;

use crate::write::args_of;
use crate::{DATABASE, DATABASE_PART, LoadDbError, SealFolderError, load, seal_folder, video_of};

fn core(pid: u32) -> LogId {
    LogId::Core {
        pid: NonZeroU32::new(pid).unwrap(),
        generation: NonZeroU32::MIN,
    }
}

/// A finalized folder of one Core log, written by the recorder: two reads
/// of files that hold the same bytes, a clock read and a hand-off, with
/// the store the reads filled.
fn recorded_folder(folder: &Path, pid: u32) -> LogId {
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
    let stamped = memory.recorder.send(7_u8);
    memory.recorder.take(stamped);
    let segment = SegmentName {
        log: id,
        segment: NonZeroU32::MIN,
    };
    std::fs::write(folder.join(segment.file_name()), memory.bytes()).unwrap();
    std::fs::create_dir_all(folder.join(BLOBS)).unwrap();
    for (hash, bytes) in memory.store().blobs() {
        std::fs::write(folder.join(BLOBS).join(hash.to_string()), bytes).unwrap();
    }
    finalize(folder, id, Exit::Code(0), 1_765_300_000_000_009).unwrap();
    id
}

/// A sealed folder reads back into the very logs it was sealed from, with
/// its blobs; the logs, the video's lines and the store are deleted; a
/// repeated value is stored once.
#[test]
fn a_sealed_folder_reads_back_as_its_logs() {
    let folder = TempFolder::new("recording-db-sealed");
    recorded_folder(folder.path(), 1);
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
    let before = load_folder(folder.path()).unwrap();
    let from_file = video_of(folder.path()).unwrap().unwrap();
    // A part file a crashed seal left is deleted, not mistaken.
    std::fs::write(folder.path().join(DATABASE_PART), b"torn").unwrap();

    let path = seal_folder(folder.path()).unwrap();
    assert_eq!(path, folder.path().join(DATABASE));
    let mut left: Vec<String> = std::fs::read_dir(folder.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, [DATABASE]);

    let after = load(&path).unwrap();
    assert_eq!(after.logs.len(), 1);
    assert_eq!(after.logs[0].lines, before.logs[0].lines);
    assert_eq!(after.logs[0].blobs, before.logs[0].blobs);
    assert_eq!(after.logs[0].ending, before.logs[0].ending);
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

    // Sealed again, it is kept, and a segment a run left is deleted.
    std::fs::write(folder.path().join("core-1-1-1.jsonl"), b"left").unwrap();
    assert_eq!(seal_folder(folder.path()).unwrap(), path);
    assert!(!folder.path().join("core-1-1-1.jsonl").exists());
}

/// A folder with an unfinalized log, or with markers the database has no
/// table for, is not sealed, and keeps its files.
#[test]
fn a_folder_that_cannot_be_sealed_keeps_its_files() {
    let folder = TempFolder::new("recording-db-unsealed");
    recorded_folder(folder.path(), 2);
    std::fs::write(folder.path().join("markers.jsonl"), b"").unwrap();
    assert!(matches!(
        seal_folder(folder.path()),
        Err(SealFolderError::Markers)
    ));
    std::fs::remove_file(folder.path().join("markers.jsonl")).unwrap();
    let id = core(3);
    let open = Memory::start(id).unwrap();
    let segment = SegmentName {
        log: id,
        segment: NonZeroU32::MIN,
    };
    std::fs::write(folder.path().join(segment.file_name()), open.bytes()).unwrap();
    assert!(matches!(
        seal_folder(folder.path()),
        Err(SealFolderError::Unfinalized(logs)) if logs == [id]
    ));
    assert!(!folder.path().join(DATABASE).exists());
    assert!(folder.path().join("core-2-1-1.jsonl").exists());
    assert!(folder.path().join(BLOBS).exists());
}

/// Each row the reader parses is checked: a line renumbered, a call whose
/// arguments are no array and a blob whose bytes are not its hash's each
/// fail the load, naming where.
#[test]
fn a_broken_row_fails_the_load() {
    let folder = TempFolder::new("recording-db-broken");
    recorded_folder(folder.path(), 4);
    let path = seal_folder(folder.path()).unwrap();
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

/// Each line takes its place in the merged order; an order that names a
/// line no log has, or leaves one out, is a defect the seal refuses.
#[test]
fn an_order_that_misplaces_a_line_is_refused() {
    use crate::write::places_of;
    assert_eq!(
        places_of(&[2, 1], &[(0, 0), (1, 0), (0, 1)]).unwrap(),
        [vec![0, 2], vec![1]]
    );
    assert!(matches!(
        places_of(&[2, 1], &[(0, 0), (1, 0), (0, 2)]),
        Err(SealFolderError::Order)
    ));
    assert!(matches!(
        places_of(&[2, 1], &[(0, 0), (1, 0)]),
        Err(SealFolderError::Order)
    ));
}
