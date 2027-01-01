//! A copier's looks against its ring's writer: a write that returns only at
//! the end, a writer run before each of a look's loads and a look after each
//! of a writer's stores; then the files loaded with what a killed process, a
//! full disk, a lost line and an idle process leave of them.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::{self, Read, Seek};
use std::num::NonZeroU64;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use verbatim_test_temp::TempFolder;

use super::{
    Copying, Ended, PIECE, Rest, copy, copy_pieces, frames_file, look, rest_file, save_ended,
    save_rest, stored,
};
use crate::load::{
    FramesLog, Log, LogReader, LogsFolder, Numbered, Piece, load_frames, load_recorded, process_of,
    start_points,
};
use crate::memory::Memory;
use crate::recorder::route::Route;
use crate::recorder::testing::TestLines as _;
use crate::recorder::{Carrier, Checkpoints, Parts as _, Role, carrier};
use crate::ring::tests::tearing::{Tearing, begun, write};
use crate::ring::tests::{CORE, section};
use crate::ring::{BETWEEN_STORES, RingReader, ring};

type Section = Arc<[AtomicU64]>;

/// A recorder over a ring of `words` words, which keeps beside it the log it
/// wrote, and the ring's section.
fn recorded(words: usize) -> (Memory, Section) {
    let section = section(words);
    let (sink, store) = ring(Arc::clone(&section), 64).unwrap();
    let memory = Memory::teeing(CORE, Box::new(sink), Box::new(store)).unwrap();
    (memory, section)
}

/// The reader of `section`'s ring.
fn reader(section: &Section) -> RingReader<Section> {
    RingReader::of(Arc::clone(section)).unwrap()
}

/// The bytes a file holds, kept past its copier's end.
#[derive(Clone, Default)]
struct Kept(Arc<Mutex<Vec<u8>>>);

impl Kept {
    fn bytes(&self) -> Vec<u8> {
        self.0.lock().unwrap().clone()
    }
}

impl io::Write for Kept {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The frames file of `section`'s ring from its newest frame on, each of
/// `writes` run after one look; after the last one's look the process drops
/// its copying.
fn copied(section: &Section, writes: Vec<Box<dyn FnOnce() + '_>>) -> Vec<u8> {
    let copying = Arc::new(Copying::from_newest(reader(section)));
    let mut owner = Some(Arc::clone(&copying));
    let mut writes = writes.into_iter();
    let file = Kept::default();
    let wait = || match writes.next() {
        Some(write) => write(),
        None => owner = None,
    };
    assert_eq!(copy(copying, || Ok(file.clone()), wait), None);
    file.bytes()
}

/// The place in the ring of the first of its bytes that `file` holds, and those
/// bytes.
fn ring_of(file: &[u8]) -> (u64, &[u8]) {
    let held = stored(io::Cursor::new(file)).unwrap().unwrap().unwrap();
    let from = usize::try_from(held.from).unwrap();
    assert_eq!(usize::try_from(held.held).unwrap(), file.len() - from);
    (held.at, &file[from..])
}

/// A file that counts the bytes read of it.
struct Counted<F>(F, usize);

impl<F: Read> Read for Counted<F> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.0.read(buffer)?;
        self.1 += read;
        Ok(read)
    }
}

impl<F: Seek> Seek for Counted<F> {
    fn seek(&mut self, to: io::SeekFrom) -> io::Result<u64> {
        self.0.seek(to)
    }
}

/// `file` and `rest` loaded: the log's lines, and why it is short.
fn loaded(file: &[u8], rest: Option<&[u8]>) -> (Vec<Numbered>, Option<String>) {
    let (log, short) = dumped(file, rest);
    (log.lines, short)
}

/// `file` and `rest` loaded: the log, and why it is short.
fn dumped(file: &[u8], rest: Option<&[u8]>) -> (Log, Option<String>) {
    match load_frames(CORE, file, rest.map(|rest| (Rest::Ended, rest))).unwrap() {
        FramesLog::Loaded { log, short } => (*log, short),
        other @ (FramesLog::Empty | FramesLog::Lost(_) | FramesLog::NotRecorded) => {
            panic!("{other:?}")
        }
    }
}

/// A file each of whose writes from the third returns only once released.
struct Stuck {
    file: Kept,
    writes: usize,
    entered: Sender<()>,
    release: Receiver<()>,
}

impl io::Write for Stuck {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.writes += 1;
        if self.writes == 3 {
            self.entered.send(()).unwrap();
            self.release.recv().unwrap();
        }
        self.file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The folder of logs `logs`, read by the test.
fn on_disk(logs: &Path) -> LogsFolder<'_> {
    LogsFolder::new(logs, |path| std::fs::File::open(path))
}

/// Writers go on for three laps of the ring while the copier's third write, its
/// second look's, does not return. The process's own look finds the overrun
/// meanwhile, the copier at its next look with no line written after, and the
/// file holds exactly what came before; the rest its parent saves then is
/// past a hole, so it holds nothing but the ring's end, and the log ends at the
/// same line.
#[test]
fn a_write_that_does_not_return_delays_no_writer_and_ends_the_log_at_the_overrun() {
    let (memory, section) = recorded(640);
    let copying = Arc::new(Copying::from_newest(reader(&section)));
    let file = Kept::default();
    let (entered, enters) = channel();
    let (release, released) = channel();
    let (waits, waiting) = channel();
    let (go, goes) = channel::<()>();
    let stuck = Stuck {
        file: file.clone(),
        writes: 0,
        entered,
        release: released,
    };
    memory.recorder.clock(1);
    let copier = {
        let copying = Arc::clone(&copying);
        std::thread::spawn(move || {
            let wait = || {
                waits.send(()).unwrap();
                goes.recv().unwrap();
            };
            copy(copying, || Ok(stuck), wait)
        })
    };
    waiting.recv().unwrap();
    memory.recorder.clock(2);
    go.send(()).unwrap();
    enters.recv().unwrap();
    let before = memory.log().unwrap().lines;
    assert_eq!(copying.ended(), None);
    let lap = copying.ring.newest() + 3 * 640 * 8;
    while copying.ring.newest() < lap {
        memory.recorder.clock(3);
    }
    assert!(matches!(copying.ended(), Some(Ended::Overrun { .. })));
    release.send(()).unwrap();
    waiting.recv().unwrap();
    go.send(()).unwrap();
    drop(go);
    let ended = copier.join().unwrap();
    assert!(matches!(ended, Some(Ended::Overrun { .. })), "{ended:?}");
    assert_eq!(copying.ended(), ended);
    let bytes = file.bytes();
    let (log, short) = loaded(&bytes, None);
    assert_eq!(log, before);
    assert!(short.is_some());
    let folder = TempFolder::new("copying-hole");
    std::fs::write(folder.join(frames_file(CORE)), &bytes).unwrap();
    save_rest(&copying.ring, &folder, CORE, Rest::Ended).unwrap();
    let rest = std::fs::read(folder.join(rest_file(CORE, Rest::Ended))).unwrap();
    let (log, short) = loaded(&bytes, Some(&rest));
    assert_eq!(log, before);
    assert!(short.is_some());
    assert_eq!(ring_of(&rest), (copying.ring.newest(), &[][..]));
}

/// A writer run before each load a copier makes, by a frame, a lap and more, in
/// pieces that end inside frames: the file holds the ring's bytes as they were
/// written, up to where it ends.
#[test]
#[expect(
    clippy::arc_with_non_send_sync,
    reason = "the copier's looks run on this thread"
)]
fn a_look_torn_at_any_load_writes_only_what_the_ring_held() {
    // The same lines in a ring that holds them all.
    let (mut sink, whole) = begun(4096, 48);
    for n in 3..20 {
        write(&mut sink, n, Role::Other);
    }
    let whole = RingReader::of(whole).unwrap();
    let whole = whole.read(0, u64::MAX).bytes;
    let (mut went_on, mut overran, mut inside) = (0, 0, 0);
    for (before, during) in [(0, 1), (0, 4), (2, 1), (2, 2), (2, 7)] {
        // Until the copier makes fewer loads than that.
        for at in 0.. {
            let (sink, section) = begun(96, 48);
            let (sink, next, torn) = (RefCell::new(sink), Cell::new(3), Cell::new(false));
            let append = |lines: u64| {
                for _ in 0..lines {
                    write(&mut sink.borrow_mut(), next.get(), Role::Other);
                    next.set(next.get() + 1);
                }
            };
            let writer = || {
                append(during);
                torn.set(true);
            };
            let tearing = Box::new(Tearing::new(&section, at, Box::new(writer)));
            let copying = RingReader::of(tearing).map(Copying::from_newest);
            let copying = Arc::new(copying.unwrap());
            append(before);
            let plain = RingReader::of(Arc::clone(&section)).unwrap();
            let newest = plain.newest();
            let mut owner = Some(Arc::clone(&copying));
            let mut looks = 0;
            let wait = || {
                looks += 1;
                if looks == 2 {
                    owner = None;
                }
            };
            let file = Kept::default();
            let ended = copy_pieces(copying, || Ok(file.clone()), wait, 40);
            let file = file.bytes();
            let (at_place, ring_bytes) = ring_of(&file);
            let from = usize::try_from(at_place).unwrap();
            let end = from + ring_bytes.len();
            let what = format!("{before} and {during} torn at load {at}");
            assert_eq!(ring_bytes, &whole[from..end], "{what}");
            match ended {
                None => {
                    assert!(end >= usize::try_from(newest).unwrap(), "{what}");
                    went_on += 1;
                }
                Some(Ended::Overrun { .. }) => {
                    overran += 1;
                    inside += usize::from(ends_inside_a_frame(ring_bytes));
                }
                Some(Ended::File(why)) => panic!("{what}: {why}"),
            }
            if !torn.get() {
                break;
            }
        }
    }
    assert!(
        went_on > 0 && overran > 0 && inside > 0,
        "{went_on} {overran} {inside}"
    );
}

/// Whether `held`, the ring's bytes from its first frame, ends inside a frame.
fn ends_inside_a_frame(held: &[u8]) -> bool {
    let length = u64::try_from(held.len()).unwrap();
    let mut frames = crate::ring::Frames::new(held, length, None);
    frames.by_ref().for_each(|frame| drop(frame.unwrap()));
    frames.broken.is_some()
}

/// A whole look after each store of each line a recorder writes, over many laps of the ring, with
/// frames across its end and one that all but fills it: the log is whole.
#[test]
fn a_look_after_each_store_of_a_writer_copies_every_line() {
    let (memory, section) = recorded(640);
    let copying = Arc::new(Copying::from_newest(reader(&section)));
    let file = Rc::new(RefCell::new(copied(&section, Vec::new())));
    let (held, into) = (Arc::downgrade(&copying), Rc::clone(&file));
    BETWEEN_STORES.set(Some(Box::new(move || {
        let looked = look(&held, &mut *into.borrow_mut(), PIECE);
        assert!(looked.is_ok(), "the copier is a frame behind at most");
    })));
    for us in 0..4096 {
        memory.recorder.clock(us);
    }
    let capacity = copying.ring.newest() - copying.ring.overwritten();
    let filler = "x".repeat(usize::try_from(capacity).unwrap() - 250);
    let _ = memory.recorder.send(Route::CoreInbox, filler);
    memory.recorder.quits();
    BETWEEN_STORES.set(None);
    let (log, short) = loaded(&file.borrow(), None);
    assert_eq!(short, None);
    assert_eq!(log, memory.log().unwrap().lines);
}

/// A process ended with lines not copied, whose last write's length ran ahead
/// of its data: the rest its parent saves makes the log whole, though the
/// copier goes on after it and lines are lost then. Without it, or with one cut
/// short, the log ends where the data does, at whichever word of a
/// frame that is, and at a hole of one whole frame. A process ended before its
/// start was written was not recorded.
#[test]
fn a_rest_covers_what_its_file_lacks_and_no_length_is_believed() {
    let (memory, section) = recorded(1 << 19);
    let folder = TempFolder::new("copying-rest");
    let ring = reader(&section);
    let saved = |file: &[u8]| {
        std::fs::write(folder.join(frames_file(CORE)), file).unwrap();
        save_rest(&ring, &folder, CORE, Rest::Ended)?;
        std::fs::read(folder.join(rest_file(CORE, Rest::Ended)))
    };
    let filler = "x".repeat(100_000);
    let lines = |count: usize| {
        for _ in 0..count {
            let _ = memory.recorder.send(Route::CoreInbox, &filler);
        }
        memory.log().unwrap().lines
    };
    assert!(
        save_rest(&ring, &folder, CORE, Rest::Ended).is_err(),
        "no frames file"
    );
    let copying = Arc::new(Copying::from_newest(reader(&section)));
    let mut file = copied(&section, Vec::new());
    for unwritten in [&file[..32], &[&file[..32], &[0; 4096][..]].concat()] {
        let loaded = load_frames(CORE, unwritten, None).unwrap();
        assert_eq!(loaded, FramesLog::NotRecorded);
    }
    assert!(saved(&file[..32]).is_err());
    let copied = lines(15);
    assert!(look(&Arc::downgrade(&copying), &mut file, PIECE).is_ok());
    let killed = lines(1);
    let rest = saved(&file).unwrap();
    assert_eq!(loaded(&file, Some(&rest)), (killed.clone(), None));
    let start = file.len() - ring_of(&file).1.len();
    let mut counted = Counted(io::Cursor::new(&file), 0);
    assert!(stored(&mut counted).unwrap().unwrap().is_some());
    assert_eq!(counted.1, start, "the start alone is read");
    assert!(process_of(on_disk(&folder), CORE).unwrap().is_some());
    let (log, short) = loaded(&file, None);
    // One whose bytes Windows had not written as it crashed is none.
    for cut in [&rest[..16], &[0; 64]] {
        assert_eq!(loaded(&file, Some(cut)), (log.clone(), short.clone()));
    }
    assert_eq!(log, copied);
    assert!(short.is_some());

    let data = file.len() - PIECE;
    let mut ahead = file.clone();
    ahead[data..].fill(0);
    let rest = saved(&ahead).unwrap();
    assert_eq!(loaded(&ahead, Some(&rest)), (killed.clone(), None));
    let (log, short) = loaded(&ahead, None);
    assert!(log.len() < copied.len() && copied.starts_with(&log));
    assert!(short.is_some());

    let last = file.len();
    let later = lines(1);
    assert!(look(&Arc::downgrade(&copying), &mut file, PIECE).is_ok());
    assert_eq!(loaded(&file, Some(&rest)), (later.clone(), None));
    for written in 0..6 {
        let mut ahead = file.clone();
        ahead[last + written * 8..].fill(0);
        let (log, short) = loaded(&ahead, None);
        assert!(log == copied, "data to word {written} of a frame");
        assert!(short.is_some(), "data to word {written} of a frame");
    }

    let hole = file.len();
    for _ in 0..2 {
        lines(1);
        assert!(look(&Arc::downgrade(&copying), &mut file, PIECE).is_ok());
    }
    let after = hole + (file.len() - hole) / 2;
    let (log, short) = loaded(&[&file[..hole], &file[after..]].concat(), None);
    assert_eq!(log, later, "a hole of one whole frame");
    assert!(short.unwrap().contains("is next"));

    let rest = saved(&file).unwrap();
    let whole = memory.log().unwrap().lines;
    memory.recorder.lost(NonZeroU64::MIN);
    memory.recorder.clock(1);
    assert!(look(&Arc::downgrade(&copying), &mut file, PIECE).is_ok());
    assert_eq!(loaded(&file, Some(&rest)), (whole.clone(), None));
    let (log, short) = loaded(&file, None);
    assert_eq!(log, whole);
    assert!(short.unwrap().contains("were lost"));
}

/// A Core that died before its copier had made its file, or written its start, has its
/// whole log in the recording. A ring that went round is not saved as a log: what it
/// holds first may be the middle of a frame.
#[test]
fn a_core_that_died_before_its_copier_began_has_its_whole_log() {
    let (memory, section) = recorded(4096);
    let folder = TempFolder::new("copying-early");
    let path = folder.join(frames_file(CORE));
    for us in 0..8 {
        memory.recorder.clock(us);
    }
    let start = copied(&section, Vec::new());
    for unbegun in [None, Some(&start[..0]), Some(&start[..32])] {
        if let Some(unbegun) = unbegun {
            std::fs::write(&path, unbegun).unwrap();
        }
        save_ended(&reader(&section), &folder, CORE).unwrap();
        let (FramesLog::Loaded { log, short }, end) = load_recorded(&folder, CORE).unwrap() else {
            panic!("its start is in");
        };
        assert_eq!((short, end, log.lacks), (None, Some(Rest::Ended), None));
        assert_eq!(log.lines, memory.log().unwrap().lines);
    }
    std::fs::remove_file(&path).unwrap();
    for us in 0..4096 {
        memory.recorder.clock(us);
    }
    assert!(save_ended(&reader(&section), &folder, CORE).is_err());
    assert!(!path.exists(), "no file that is no log");
}

/// A log ends at a stop's rest, though its copier went on, its process ended and
/// its parent saved that end's rest too.
#[test]
fn a_log_ends_at_the_rest_of_a_stop_whatever_was_written_after() {
    let (memory, section) = recorded(4096);
    let folder = TempFolder::new("copying-stop");
    let ring = reader(&section);
    let copying = Arc::new(Copying::from_newest(reader(&section)));
    let mut file = copied(&section, Vec::new());
    std::fs::write(folder.join(frames_file(CORE)), &file).unwrap();
    memory.recorder.clock(1);
    save_rest(&ring, &folder, CORE, Rest::Stopped).unwrap();
    let stopped = memory.log().unwrap().lines;
    memory.recorder.clock(2);
    assert!(look(&Arc::downgrade(&copying), &mut file, PIECE).is_ok());
    std::fs::write(folder.join(frames_file(CORE)), &file).unwrap();
    save_rest(&ring, &folder, CORE, Rest::Ended).unwrap();
    let loaded = load_recorded(&folder, CORE).unwrap();
    let (FramesLog::Loaded { log, short }, Some(Rest::Stopped)) = loaded else {
        panic!("{loaded:?}");
    };
    assert_eq!((log.lines, short), (stopped, None));
}

/// A log's copier that writes on past its stop, with a look at its file, at any load
/// the stop makes of the ring: the log ends at the stop, what the look read being from
/// before it.
#[test]
fn a_look_as_a_stop_is_saved_reads_nothing_past_it() {
    let (mut read, mut left) = (0, 0);
    for at in 0.. {
        let (memory, section) = recorded(4096);
        let folder = TempFolder::new("copying-look");
        let copying = Arc::new(Copying::from_newest(reader(&section)));
        let path = folder.join(frames_file(CORE));
        std::fs::write(&path, copied(&section, Vec::new())).unwrap();
        let state = RefCell::new((LogReader::new(CORE), Vec::new()));
        let looked = |us| {
            memory.recorder.clock(us);
            let mut file = std::fs::File::options().append(true).open(&path).unwrap();
            assert!(look(&Arc::downgrade(&copying), &mut file, PIECE).is_ok());
            let (log, pieces) = &mut *state.borrow_mut();
            let before = pieces.len();
            log.look(on_disk(&folder), u64::MAX, |piece| pieces.push(piece));
            pieces.len() > before
        };
        assert!(looked(1));
        let torn = Cell::new(false);
        let writer = || {
            torn.set(true);
            if looked(2) {
                read += 1;
            } else {
                left += 1;
            }
        };
        let tearing = Box::new(Tearing::new(&section, at, Box::new(writer)));
        let ring = RingReader::of(tearing).unwrap();
        save_rest(&ring, &folder, CORE, Rest::Stopped).unwrap();
        drop(ring);
        assert!(!looked(3), "a stop saved leaves the log for its end");
        let torn = torn.get();
        let (log, mut pieces) = state.into_inner();
        let ended = log.finish(on_disk(&folder), |piece| pieces.push(piece));
        let mut once = Vec::new();
        let at_once = LogReader::new(CORE).finish(on_disk(&folder), |piece| once.push(piece));
        let ended = ended.unwrap_or_else(|why| panic!("torn at load {at}: {why}"));
        assert_eq!(
            (ended, pieces),
            (at_once.unwrap(), once),
            "torn at load {at}"
        );
        if !torn {
            break;
        }
    }
    assert!(read > 0 && left > 0, "{read} {left}");
}

/// A file cut at each of its bytes, looked at there and again a byte before its end, then
/// read to its end with its rest: the same pieces and the same log as one read at once,
/// whichever part was read before the rest begins, and also where the file's length runs
/// ahead of its data.
#[test]
fn a_log_read_in_pieces_is_the_one_read_at_once() {
    for before in [0, 4] {
        let (memory, section) = recorded(4096);
        for us in 0..before {
            memory.recorder.clock(us);
        }
        let writes = || {
            memory.recorder.clock(7);
            let _ = memory.recorder.send(Route::CoreInbox, "an item");
            memory.recorder.clock(8);
        };
        let file = if before == 0 {
            writes();
            // From the ring's first frame, as a launch's.
            let first = Copying {
                position: crate::ring::Position::new(0),
                ring: reader(&section),
                ended: std::sync::OnceLock::new(),
            };
            let mut first = Some(Arc::new(first));
            let kept = Kept::default();
            let copying = first.clone().unwrap();
            assert_eq!(
                copy(copying, || Ok(kept.clone()), || drop(first.take())),
                None
            );
            kept.bytes()
        } else {
            copied(&section, vec![Box::new(writes)])
        };
        let folder = TempFolder::new("copying-pieces");
        std::fs::write(folder.join(frames_file(CORE)), &file).unwrap();
        memory.recorder.clock(9);
        save_rest(&reader(&section), &folder, CORE, Rest::Ended).unwrap();
        let rest = std::fs::read(folder.join(rest_file(CORE, Rest::Ended))).unwrap();
        let read = |cuts: &[usize], ahead: bool| {
            let mut log = LogReader::new(CORE);
            let mut pieces: Vec<Piece> = Vec::new();
            for &cut in cuts {
                let mut held = file[..cut].to_vec();
                if ahead {
                    held.resize(file.len(), 0);
                }
                let mut looks = || {
                    let held = io::Cursor::new(&held[..]);
                    log.read_on(held, || Ok(false), 1, &mut |piece| pieces.push(piece))
                };
                while looks() == Some(true) {}
            }
            let looked = pieces.len();
            let rest = Some((Rest::Ended, io::Cursor::new(&rest[..])));
            let file = io::Cursor::new(&file[..]);
            let ended = log.read(Path::new(""), file, rest, |piece| pieces.push(piece));
            ((ended.unwrap(), pieces), looked)
        };
        let (once, _) = read(&[], false);
        let (FramesLog::Loaded { short: None, .. }, _) = &once.0 else {
            panic!("{:?}", once.0);
        };
        for (cut, ahead) in (0..=file.len()).flat_map(|cut| [(cut, false), (cut, true)]) {
            let (after, looked) = read(&[cut, cut.max(file.len() - 1)], ahead);
            assert!(looked > 0, "the looks read nothing");
            assert!(after == once, "cut at {cut} of {}, {ahead}", file.len());
        }
    }
}

/// A recording begun in mid-run counts the lines between the start region and
/// its first frame as overwritten, a `gap` line's too, and holds nothing where
/// its process wrote none after; one whose recorder failed is short though its
/// `stopped` line is there.
#[test]
fn a_log_begun_in_mid_run_says_what_it_lacks_and_one_whose_recorder_failed_is_short() {
    let (memory, section) = recorded(4096);
    for us in 0..5 {
        memory.recorder.clock(us);
    }
    let before = memory.log().unwrap().lines;
    let recorder = memory.recorder;
    let folder = TempFolder::new("copying-idle");
    let idle = copied(&section, Vec::new());
    std::fs::write(folder.join(frames_file(CORE)), &idle).unwrap();
    save_rest(&reader(&section), &folder, CORE, Rest::Ended).unwrap();
    let rest = std::fs::read(folder.join(rest_file(CORE, Rest::Ended))).unwrap();
    let idle = load_frames(CORE, &idle, Some((Rest::Ended, &rest))).unwrap();
    assert_eq!(idle, FramesLog::Empty, "of 7 lines it holds 2");

    let lacks = |file: &[u8]| {
        let (log, short) = dumped(file, None);
        let lacks = log.lacks.map(|lacks| (lacks.first.get(), lacks.count));
        (log.lines, lacks, short.unwrap())
    };
    let file = copied(&section, vec![Box::new(|| recorder.clock(5))]);
    let (log, overwritten, _) = lacks(&file);
    assert_eq!(overwritten, Some((3, 5)));
    let written = memory.log().unwrap().lines;
    assert_eq!(log, [&before[..2], &written[7..]].concat());

    let lost = || {
        recorder.lost(NonZeroU64::MIN);
        recorder.clock(6);
    };
    let (log, overwritten, short) = lacks(&copied(&section, vec![Box::new(lost)]));
    assert_eq!(overwritten, Some((3, 6)));
    assert_eq!(log, before[..2]);
    assert!(short.contains("were lost"), "{short}");
    // JSON has no key that is no text.
    let unwritable = BTreeMap::from([((1, 2), 3)]);
    let fails = || drop(recorder.send(Route::CoreInbox, unwritable));
    let (_, short) = loaded(&copied(&section, vec![Box::new(fails)]), None);
    assert!(short.unwrap().starts_with("its recorder failed"));
}

/// A recording begun in mid-run whose ring went round before its copier's first look, or
/// whose rest was not saved, holds no line and is not called empty: what its process
/// wrote is lost.
#[test]
fn a_log_overrun_before_its_first_copy_is_lost() {
    let (memory, section) = recorded(4096);
    let folder = TempFolder::new("copying-lost");
    memory.recorder.clock(0);
    let file = copied(&section, Vec::new());
    std::fs::write(folder.join(frames_file(CORE)), &file).unwrap();
    for us in 0..4096 {
        memory.recorder.clock(us);
    }
    save_rest(&reader(&section), &folder, CORE, Rest::Stopped).unwrap();
    let rest = std::fs::read(folder.join(rest_file(CORE, Rest::Stopped))).unwrap();
    for rest in [None, Some((Rest::Stopped, rest.as_slice()))] {
        let lost = load_frames(CORE, &file, rest).unwrap();
        assert!(matches!(lost, FramesLog::Lost(_)), "{lost:?}");
    }
}

/// In a recording begun in mid-run, taking what the process posted itself before
/// makes a checkpoint due, and so does what a thread wrote before and posts only
/// after that checkpoint; what waited ahead of the process's own item makes none,
/// however much there was, nor what was written since. A replay starts at the
/// last of them alone, since only it comes after every take the file lacks the
/// content of.
#[test]
fn a_take_from_before_a_start_in_mid_run_makes_a_checkpoint_due() {
    let (memory, section) = recorded(1 << 14);
    let recorder = memory.recorder;
    let due = || match Carrier::<carrier::Part>::of(recorder).due() {
        Checkpoints::Due(due) => {
            due.later();
            true
        }
        Checkpoints::Counting(_) => false,
        Checkpoints::Never => panic!("a ring's log has checkpoints"),
    };
    let late = recorder.send(Route::CoreInbox, "caught");
    let ahead = recorder.send(Route::CoreInbox, "waits ahead");
    let begun = recorder.begin();
    let own = recorder.send(Route::CoreInbox, "its own");
    let mut parts = Vec::new();
    let run = || {
        begun.copied();
        let since = recorder.send(Route::CoreInbox, "since");
        assert!(!due(), "nothing is taken");
        for (taken, makes) in [(ahead, false), (own, true), (late, true), (since, false)] {
            recorder.take(taken);
            assert_eq!(due(), makes);
            if makes {
                parts.push(recorder.root_part(Vec::new()).unwrap());
            }
        }
        recorder.quits();
    };
    let (log, short) = dumped(&copied(&section, vec![Box::new(run)]), None);
    assert_eq!(short, None);
    assert_eq!(start_points(&log), parts[1..]);
}

/// A file that cannot be made, or written, ends the copying with why, which
/// the process reads.
#[test]
fn a_file_not_made_or_written_ends_the_copying() {
    let (memory, section) = recorded(4096);
    let copying = || Arc::new(Copying::from_newest(reader(&section)));
    let refused = copying();
    let make = || Err::<Vec<u8>, _>(io::Error::other("no folder"));
    let why = Some(Ended::File("no folder".to_owned()));
    assert_eq!(copy(Arc::clone(&refused), make, || {}), why);
    assert_eq!(refused.ended(), why);
    // Room for the start and part of a line.
    let start = copied(&section, Vec::new()).len();
    let room = vec![0; start + 20].into_boxed_slice();
    let full = copying();
    let make = move || Ok(io::Cursor::new(room));
    let ended = copy(Arc::clone(&full), make, || memory.recorder.clock(1));
    assert!(matches!(ended, Some(Ended::File(_))), "{ended:?}");
    assert_eq!(full.ended(), ended);
}
