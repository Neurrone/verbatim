//! The blob store (`docs/design/recording.md`, section 6.6): a file's bytes
//! stored once by hash, the loader's rule for a store file, finalizing's
//! cut before a line naming a blob not held whole, and sealing.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::Path;

use verbatim_test_temp::TempFolder;

use verbatim_recording::blob::{BlobRef, Hash, Kept};
use verbatim_recording::finalize::{Finalized, finalize};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Exit, Kind};
use verbatim_recording::load::{
    BLOBS, Ending, LoadError, SegmentName, load_folder, load_log, load_sealed,
};
use verbatim_recording::memory::{Memory, MemoryStore};
use verbatim_recording::recorder::{InputLines, hash_of};
use verbatim_recording::seal::seal_folder;
use verbatim_recording::start::FileRead;
use verbatim_recording::utf16::Utf16;

use crate::api::{FilesApi, InputWriter, Lines, Recorded};
use crate::disk::Disk;

/// A memory recorder, with the writer its input lines' capability makes.
fn writer_of(started: Result<(Memory, InputLines), String>) -> (Memory, &'static InputWriter) {
    let (memory, lines) = started.unwrap();
    (memory, Box::leak(Box::new(InputWriter::new(lines))))
}

fn core(pid: u32) -> LogId {
    LogId::Core {
        pid: NonZeroU32::new(pid).unwrap(),
        generation: NonZeroU32::MIN,
    }
}

/// Reads `name`, holding `bytes`, through a recorded `Disk` into `writer`'s
/// recorder,
/// and gives what the read answered.
fn read(writer: &'static InputWriter, folder: &Path, name: &str, bytes: &[u8]) -> FileRead<Kept> {
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    let mut disk = Recorded::new(Disk, writer);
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
    let (memory, writer) = writer_of(Memory::start(core(1)));
    let FileRead::Blob(first) = read(writer, folder.path(), "a.wav", b"abc") else {
        panic!("a blob");
    };
    let FileRead::Blob(second) = read(writer, folder.path(), "b.wav", b"abc") else {
        panic!("a blob");
    };
    let hash = hash_of(b"abc");
    assert_eq!(first.stored(), BlobRef::Stored(hash));
    assert_eq!(second.stored(), BlobRef::Stored(hash));
    assert_eq!(first.bytes(), b"abc");
    assert_eq!(memory.store().blobs().len(), 1);
    let answers: Vec<String> = memory
        .written(&Lines)
        .unwrap()
        .into_iter()
        .filter(|(kind, _)| *kind == "returned")
        .map(|(_, text)| text)
        .collect();
    assert_eq!(
        answers,
        [
            format!(r#"{{"call":3,"answer":{{"blob":"{hash}"}}}}"#),
            format!(r#"{{"call":5,"answer":{{"blob":"{hash}"}}}}"#)
        ]
    );
    let log = memory.log(&Lines).unwrap();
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
    let (memory, writer) = writer_of(Memory::start_storing_into(core(2), MemoryStore::failing()));
    let FileRead::Blob(kept) = read(writer, folder.path(), "a.wav", b"abc") else {
        panic!("a blob");
    };
    assert_eq!(kept.bytes(), b"abc");
    assert_eq!(kept.stored(), BlobRef::Off);
    let kinds: Vec<&str> = memory
        .written(&Lines)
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
    let (memory, writer) = writer_of(Memory::start(core(3)));
    let _read = read(writer, folder.path(), "a.wav", b"abc");
    let hash = hash_of(b"abc");
    let bytes = memory.bytes();
    let whole: BTreeMap<Hash, Vec<u8>> = memory.store().blobs();
    let missing: BTreeMap<Hash, Vec<u8>> = BTreeMap::new();
    let torn: BTreeMap<Hash, Vec<u8>> = [(hash, b"abd".to_vec())].into();
    let id = core(3);
    let loaded = load_log(id, &[(NonZeroU32::MIN, &bytes)], &whole, &Lines).unwrap();
    assert_eq!(loaded.ending, Ending::Unfinalized { torn: None });
    for store in [&missing, &torn] {
        let log = load_log(id, &[(NonZeroU32::MIN, &bytes)], store, &Lines).unwrap();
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
        let sealed = load_sealed(&bytes, store, &Lines).unwrap_err();
        assert!(
            matches!(&sealed, LoadError::Rule { why, .. } if why.contains("does not hold whole")),
            "{sealed}"
        );
    }
    let mut ended = bytes.clone();
    ended.extend_from_slice(
        format!(r#"{{"p":"{id}","th":"finalizer","t":99,"end":{{"exit":"unknown"}}}}"#).as_bytes(),
    );
    ended.push(b'\n');
    load_log(id, &[(NonZeroU32::MIN, &ended)], &whole, &Lines).unwrap();
    let refused = load_log(id, &[(NonZeroU32::MIN, &ended)], &missing, &Lines).unwrap_err();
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
    let (memory, writer) = writer_of(Memory::start(id));
    let _read = read(writer, files.path(), "a.wav", b"abc");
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
        load_folder(folder.path(), &Lines),
        Err(LoadError::Stray(path)) if path.extension().is_some_and(|extension| extension == "part")
    ));
    std::fs::remove_file(&theirs).unwrap();

    assert_eq!(
        finalize(folder.path(), id, Exit::Unknown, 9, &Lines).unwrap(),
        Finalized::Unstored(hash)
    );
    assert!(!ours.exists());
    let log = &load_folder(folder.path(), &Lines).unwrap().logs[0];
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
    assert_eq!(*cut, verbatim_recording::line::Cut::Unstored(hash));
    assert_eq!(
        finalize(folder.path(), id, Exit::Unknown, 10, &Lines).unwrap(),
        Finalized::Before
    );
}

/// Sealing keeps the blobs the logs name beside `recording.jsonl`, which
/// loads with them, and deletes a store file no line names.
#[test]
fn sealing_keeps_the_named_blobs_and_deletes_the_rest() {
    let folder = TempFolder::new("blob-seal");
    let files = TempFolder::new("blob-seal-files");
    let id = core(6);
    let (memory, writer) = writer_of(Memory::start(id));
    let _read = read(writer, files.path(), "a.wav", b"abc");
    let hash = hash_of(b"abc");
    let unnamed = hash_of(b"left by a process that died before its line");
    let mut store = memory.store().blobs();
    store.insert(
        unnamed,
        b"left by a process that died before its line".to_vec(),
    );
    write_folder(folder.path(), &memory, id, &store);
    assert_eq!(
        finalize(folder.path(), id, Exit::Code(0), 9, &Lines).unwrap(),
        Finalized::Whole
    );
    let sealed = seal_folder(folder.path(), &Lines).unwrap();
    let blobs = folder.path().join(BLOBS);
    assert!(blobs.join(hash.to_string()).exists());
    assert!(!blobs.join(unnamed.to_string()).exists());
    let loaded = load_sealed(&std::fs::read(sealed).unwrap(), &blobs, &Lines).unwrap();
    let bytes = loaded.logs[0].blobs.get(&hash).unwrap();
    assert_eq!(&bytes[..], b"abc");
}
