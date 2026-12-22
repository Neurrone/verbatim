//! The blob store: a file's bytes
//! stored once by hash, and the loader's rule for a line naming a blob not
//! held whole.

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::Path;

use verbatim_test_temp::TempFolder;

use crate::blob::{BlobRef, Hash};
use crate::files::Disk;
use crate::ids::LogId;
use crate::load::{Lacks, LoadError, load_log, load_sealed_log};
use crate::memory::{Memory, MemoryStore};
use crate::recorder::hash_of;
use crate::recorder::testing::TestLines as _;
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

/// A line naming a blob that the store lacks, or whose bytes do not hash to
/// its name, is kept in a ring's log, which then holds no such blob, and
/// refused in a sealed one, but for one before the first root part of a log that
/// begins in mid-run.
#[test]
fn a_line_naming_a_blob_not_held_whole_is_kept_or_refused() {
    let folder = TempFolder::new("blob-rule");
    let memory = Memory::start(core(3)).unwrap();
    let _read = read(&memory, folder.path(), "a.wav", b"abc");
    let hash = hash_of(b"abc");
    let bytes = memory.bytes();
    let id = core(3);
    let sealed = |bytes: &[u8], lacks, store: &BTreeMap<Hash, Vec<u8>>| {
        let log = load_log(id, bytes, store).unwrap();
        let log = crate::finalize::Recorded { log, short: None };
        let log = crate::finalize::finalize(log, crate::line::Exit::Unknown, u64::MAX).log;
        let lines = log.lines.into_iter().map(|line| line.line).collect();
        load_sealed_log(id, log.header, lacks, lines, store)
    };
    let whole = memory.store().blobs();
    assert_eq!(sealed(&bytes, None, &whole).unwrap().blobs.len(), 1);
    for store in [BTreeMap::new(), [(hash, b"abd".to_vec())].into()] {
        let log = load_log(id, &bytes, &store).unwrap();
        assert_eq!((log.lines.len(), log.blobs.len()), (4, 0));
        assert!(
            matches!(sealed(&bytes, None, &store), Err(LoadError::Rule { why, .. }) if why.contains("does not hold whole"))
        );
    }
    let lacks = Some(Lacks {
        first: NonZeroU64::new(3).unwrap(),
        count: 0,
    });
    let nothing = BTreeMap::new();
    assert!(sealed(&bytes, lacks, &nothing).is_ok());
    memory.recorder.root_part(Vec::new()).unwrap();
    assert!(sealed(&memory.bytes(), lacks, &nothing).is_ok());
    let _read = read(&memory, folder.path(), "b.wav", b"abc");
    assert!(sealed(&memory.bytes(), lacks, &nothing).is_err());
}
