//! The blob store (`books/dev/src/explanation/design/recording.md`, "The format"): a file's bytes
//! stored once by hash, the loader's rule for a store file, finalizing's
//! cut before a line naming a blob not held whole, and sealing.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::Path;

use verbatim_test_temp::TempFolder;

use crate::blob::{BlobRef, Hash};
use crate::files::Disk;
use crate::finalize::{Finalized, finalize};
use crate::ids::LogId;
use crate::line::{Exit, Kind};
use crate::load::{BLOBS, Ending, LoadError, SegmentName, load_folder, load_log, load_sealed_log};
use crate::memory::{Memory, MemoryStore};
use crate::recorder::hash_of;
use crate::start::FileRead;
use crate::utf16::Utf16;
use verbatim_windows_calls::api::{FilesApi, Recorded};

fn core(pid: u32) -> LogId {
    LogId::Core {
        pid: NonZeroU32::new(pid).unwrap(),
        generation: NonZeroU32::MIN,
    }
}

/// Reads `name`, holding `bytes`, through a recorded `Disk` into `memory`,
/// and gives what the read answered.
fn read(memory: &Memory, folder: &Path, name: &str, bytes: &[u8]) -> FileRead<crate::blob::Kept> {
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    let mut disk = Recorded::new(Disk, memory.recorder);
    let Ok(read) = disk.read(&Utf16::of_path(&path).unwrap());
    read
}

/// The hash a blob is stored under is SHA-256: the published digest of
/// "abc".
#[test]
fn the_hash_is_sha_256() {
    assert_eq!(
        hash_of(b"abc").to_string(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

/// A file's bytes are stored once, under their hash, however often they
/// are read; its `returned` line names the hash, not the bytes; and the
/// loaded log holds the bytes, read back from the store.
#[test]
fn a_files_bytes_are_stored_once_and_loaded_back() {
    let folder = TempFolder::new("blob-once");
    let memory = Memory::start(core(1)).unwrap();
    let FileRead::Blob(first) = read(&memory, folder.path(), "a.wav", b"abc") else {
        panic!("a blob");
    };
    let FileRead::Blob(second) = read(&memory, folder.path(), "b.wav", b"abc") else {
        panic!("a blob");
    };
    let hash = hash_of(b"abc");
    assert_eq!(first.stored(), BlobRef::Stored(hash));
    assert_eq!(second.stored(), BlobRef::Stored(hash));
    assert_eq!(first.bytes(), b"abc");
    assert_eq!(memory.store().blobs().len(), 1);
    let answers: Vec<String> = memory
        .written()
        .unwrap()
        .into_iter()
        .filter(|(kind, _)| *kind == "returned")
        .map(|(_, text)| text)
        .collect();
    assert_eq!(
        answers,
        [
            format!(r#"[3,{{"blob":"{hash}"}}]"#),
            format!(r#"[5,{{"blob":"{hash}"}}]"#)
        ]
    );
    let log = memory.log().unwrap();
    assert_eq!(
        log.blobs.get(&hash).map(|bytes| &bytes[..]),
        Some(&b"abc"[..])
    );
}

/// A store that fails stops recording with why, and the read's answer,
/// which would name what was not stored, is not written; the live read
/// keeps its bytes.
#[test]
fn a_failed_store_stops_recording_and_names_nothing() {
    let folder = TempFolder::new("blob-fails");
    let memory = Memory::start_storing_into(core(2), MemoryStore::failing()).unwrap();
    let FileRead::Blob(kept) = read(&memory, folder.path(), "a.wav", b"abc") else {
        panic!("a blob");
    };
    assert_eq!(kept.bytes(), b"abc");
    assert_eq!(kept.stored(), BlobRef::Off);
    let kinds: Vec<&str> = memory
        .written()
        .unwrap()
        .into_iter()
        .map(|(kind, _)| kind)
        .collect();
    assert_eq!(kinds, ["typed", "stopped"]);
    let text = String::from_utf8(memory.bytes()).unwrap();
    assert!(text.contains("a blob could not be stored"), "{text}");
}

/// The log of a process whose blob is missing from the store, or whose
/// store file's bytes do not hash to its name, ends before the line that
/// names it while unfinalized; a finalized or sealed one naming it is
/// refused.
#[test]
fn a_line_naming_a_blob_not_held_whole_ends_the_log_or_is_refused() {
    let folder = TempFolder::new("blob-rule");
    let memory = Memory::start(core(3)).unwrap();
    let _read = read(&memory, folder.path(), "a.wav", b"abc");
    let hash = hash_of(b"abc");
    let bytes = memory.bytes();
    let whole: BTreeMap<Hash, Vec<u8>> = memory.store().blobs();
    let missing: BTreeMap<Hash, Vec<u8>> = BTreeMap::new();
    let torn: BTreeMap<Hash, Vec<u8>> = [(hash, b"abd".to_vec())].into();
    let id = core(3);
    let loaded = load_log(id, &[(NonZeroU32::MIN, &bytes)], &whole).unwrap();
    assert_eq!(loaded.ending, Ending::Unfinalized { torn: None });
    for store in [&missing, &torn] {
        let log = load_log(id, &[(NonZeroU32::MIN, &bytes)], store).unwrap();
        // The process line, the thread line and the typed call are read;
        // the answer, line 4, is not.
        assert_eq!(log.lines.len(), 3);
        let Ending::Unstored {
            n,
            place,
            hash: named,
        } = log.ending
        else {
            panic!("{:?}", log.ending);
        };
        assert_eq!((n.get(), place, named), (4, 5, hash));
        assert!(log.blobs.is_empty());
        let lines = bytes
            .split(|&byte| byte == b'\n')
            .skip(1)
            .filter(|text| !text.is_empty())
            .map(|text| serde_json::from_slice(text).unwrap())
            .collect();
        let sealed = load_sealed_log(id, log.header.clone(), lines, store).unwrap_err();
        assert!(
            matches!(&sealed, LoadError::Rule { why, .. } if why.contains("does not hold whole")),
            "{sealed}"
        );
    }
    let mut ended = bytes.clone();
    ended.extend_from_slice(
        format!(r#"{{"p":"{id}","h":"finalizer","t":99,"en":{{"exit":"unknown"}}}}"#).as_bytes(),
    );
    ended.push(b'\n');
    load_log(id, &[(NonZeroU32::MIN, &ended)], &whole).unwrap();
    let refused = load_log(id, &[(NonZeroU32::MIN, &ended)], &missing).unwrap_err();
    assert!(
        matches!(&refused, LoadError::Rule { why, .. } if why.contains("does not hold whole")),
        "{refused}"
    );
}

/// Writes `memory`'s log as its one segment in `folder`, with `store`'s
/// blobs in the folder's blob store.
fn write_folder(folder: &Path, memory: &Memory, id: LogId, store: &BTreeMap<Hash, Vec<u8>>) {
    let name = SegmentName {
        log: id,
        segment: NonZeroU32::MIN,
    };
    let mut bytes = memory.bytes();
    bytes.extend_from_slice(&[0; 64]);
    std::fs::write(folder.join(name.file_name()), bytes).unwrap();
    std::fs::create_dir_all(folder.join(BLOBS)).unwrap();
    for (hash, bytes) in store {
        std::fs::write(folder.join(BLOBS).join(hash.to_string()), bytes).unwrap();
    }
}

/// Finalizing cuts a log before its first line naming a blob the store
/// lacks, writes a `cut` line naming it and the `end`, and deletes the
/// part files its process left, never another log's; run again, it leaves
/// the log as it is.
#[test]
fn finalizing_cuts_before_a_blob_not_held_and_deletes_its_part_files() {
    let folder = TempFolder::new("blob-finalize");
    let files = TempFolder::new("blob-finalize-files");
    let id = core(4);
    let memory = Memory::start(id).unwrap();
    let _read = read(&memory, files.path(), "a.wav", b"abc");
    let hash = hash_of(b"abc");
    write_folder(folder.path(), &memory, id, &BTreeMap::new());
    let ours = folder
        .path()
        .join(BLOBS)
        .join(format!("{hash}.{id}.7.part"));
    let theirs = folder
        .path()
        .join(BLOBS)
        .join(format!("{hash}.{}.7.part", core(5)));
    std::fs::write(&ours, b"ab").unwrap();
    std::fs::write(&theirs, b"ab").unwrap();
    assert!(matches!(
        load_folder(folder.path()),
        Err(LoadError::Stray(path)) if path.extension().is_some_and(|extension| extension == "part")
    ));
    std::fs::remove_file(&theirs).unwrap();

    assert_eq!(
        finalize(folder.path(), id, Exit::Unknown, 9).unwrap(),
        Finalized::Unstored(hash)
    );
    assert!(!ours.exists());
    let log = &load_folder(folder.path()).unwrap().logs[0];
    assert_eq!(
        log.ending,
        Ending::Finalized {
            exit: Exit::Unknown
        }
    );
    let kinds: Vec<&str> = log.lines.iter().map(|line| line.line.kind.name()).collect();
    assert_eq!(kinds, ["process", "thread", "typed", "cut", "end"]);
    let Kind::Cut(cut) = &log.lines[3].line.kind else {
        panic!("a cut line");
    };
    assert_eq!(*cut, crate::line::Cut::Unstored(hash));
    assert_eq!(
        finalize(folder.path(), id, Exit::Unknown, 10).unwrap(),
        Finalized::Before
    );
}

/// An unstored log in `folder`: `memory`'s, naming the blob of `abc`,
/// which the store lacks, in its first segment, and two later segments
/// that hold nothing yet; each segment's number with its path.
fn unstored_in(folder: &Path, files: &Path, id: LogId) -> Vec<(NonZeroU32, std::path::PathBuf)> {
    let memory = Memory::start(id).unwrap();
    let _read = read(&memory, files, "a.wav", b"abc");
    write_folder(folder, &memory, id, &BTreeMap::new());
    (1..=3)
        .map(|number| {
            let segment = NonZeroU32::new(number).unwrap();
            let path = folder.join(SegmentName { log: id, segment }.file_name());
            if number > 1 {
                std::fs::write(&path, [0; 64]).unwrap();
            }
            (segment, path)
        })
        .collect()
}

/// A crash at each step of finalizing's cut leaves a log that loads: with
/// one later segment deleted, with all, and cut with no end yet. Deleting
/// the later segments in another order would leave a gap in their numbers,
/// which never loads.
#[test]
fn a_crash_at_each_step_of_the_unstored_cut_leaves_a_log_that_loads() {
    let files = TempFolder::new("blob-cut-files");
    let id = core(6);
    let gapped = TempFolder::new("blob-cut-gap");
    let segments = unstored_in(gapped.path(), files.path(), id);
    std::fs::remove_file(&segments[1].1).unwrap();
    assert!(matches!(
        load_folder(gapped.path()),
        Err(LoadError::Segments(_))
    ));

    let folder = TempFolder::new("blob-cut");
    let segments = unstored_in(folder.path(), files.path(), id);
    let store = folder.path().join(BLOBS);
    let (index, keep, _) = crate::finalize::unstored(id, &segments, &store)
        .unwrap()
        .unwrap();
    assert_eq!(index, 0);
    let unstored = |folder: &Path| {
        matches!(
            load_folder(folder).unwrap().logs[0].ending,
            Ending::Unstored { .. }
        )
    };
    crate::finalize::delete_after(&segments[1..], 0).unwrap();
    assert!(unstored(folder.path()), "after the last segment's deletion");
    crate::finalize::delete_after(&segments[..2], 0).unwrap();
    assert!(
        unstored(folder.path()),
        "after every later segment's deletion"
    );
    crate::finalize::cut_at(&segments[0].1, u64::try_from(keep).unwrap()).unwrap();
    assert!(matches!(
        load_folder(folder.path()).unwrap().logs[0].ending,
        Ending::Unfinalized { .. }
    ));
}

/// A log that does not load is refused by finalizing with the loader's
/// error, never taken for one with nothing to cut and given an end.
#[test]
fn finalizing_a_log_that_does_not_load_fails() {
    let folder = TempFolder::new("blob-unloadable");
    let files = TempFolder::new("blob-unloadable-files");
    let id = core(7);
    let memory = Memory::start(id).unwrap();
    let _read = read(&memory, files.path(), "a.wav", b"abc");
    let mut bytes = memory.bytes();
    // Its lines again after them, the header among them.
    bytes.extend_from_slice(&memory.bytes());
    let name = SegmentName {
        log: id,
        segment: NonZeroU32::MIN,
    };
    std::fs::write(folder.path().join(name.file_name()), bytes).unwrap();
    assert!(matches!(
        finalize(folder.path(), id, Exit::Unknown, 9),
        Err(crate::finalize::FinalizeError::Load(_))
    ));
}
