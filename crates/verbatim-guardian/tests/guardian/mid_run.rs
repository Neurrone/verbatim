//! Recordings that begin in mid-run (`books/dev/src/explanation/design/copying-the-ring.md`,
//! "Starting"), made from one real run recorded from its start: each of its
//! logs is written again, line by line, to a ring of its own, whose copying
//! begins at a line in the middle, as a start there leaves its file. One start
//! falls inside each kind of a reader's open spans, and none is made twice.
//! The root parts are those the run wrote as its rings filled; the ones a start
//! makes due are `asked.rs`'s, whose recordings a request begins.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

use verbatim_control::client::Client;
use verbatim_recording::blob::Hash;
use verbatim_recording::copying::{Copying, LOGS, copy, frames_file};
use verbatim_recording::finalize::{Recorded, finalize};
use verbatim_recording::ids::{Dir, LogId, PipePlace, ThreadNo};
use verbatim_recording::line::{Exit, Kind, Origin, Sent, header_text};
use verbatim_recording::load::{
    Ending, Folder, FramesLog, Log, load_frames, load_sealed_log, start_points, startless,
};
use verbatim_recording::pairs::check_pairs;
use verbatim_recording::recorder::{NumberedLine, Offered, Role as Told, Sink as _, Store as _};
use verbatim_recording::ring::{RingReader, SLOT_BYTES, SLOTS, ring};
use verbatim_recording_db::{DATABASE, load};
use verbatim_scenario_replay::parts::{Part, split};
use verbatim_scenario_replay::recording::{Process, ReaderThread, Role};
use verbatim_scenario_replay::report::{Verdict, verdict};
use verbatim_scenario_replay::whole::{Checked, Of, check};
use verbatim_scenario_replay::{Options, ReadersFrom, replay_with};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_OVERLAPPED,
};
use windows::core::w;

use super::dumps::ask;
use super::recorded::{loaded, recorded};
use super::{GUARDIAN, Names, bound};

/// The section's size, whose ring, 512 KiB of it, holds all that Core writes as it
/// starts, about half of that, and falls due a checkpoint for each half.
pub const COPIED_RING: &str = "1048576";

/// How many times Core is asked whether it is idle: enough that each process
/// writes a root part.
const ASKS: usize = 550;

/// How many times before its copier is waited for: the lines of two such batches,
/// about 160 KiB each, fit its ring, so that no load makes the ring overrun it.
const BATCH: usize = 110;

/// The lines a process's log begins with, which every ring keeps.
const FIRST: usize = 2;

/// A log of the run, to write again.
struct Source<'a> {
    log: &'a Log,
    /// Its lines' texts, less those that finalizing added.
    texts: Vec<String>,
    /// The blobs each of those names.
    names: Vec<Vec<Hash>>,
    /// What is open on its threads just before each: which of a reader's threads
    /// are inside a call or a callback.
    open: Vec<BTreeSet<&'static str>>,
    /// The place of its last root part a replay may start at.
    root: Option<usize>,
}

impl<'a> Source<'a> {
    fn of(log: &'a Log) -> Self {
        let wrote = |th| matches!(th, Origin::Thread(_));
        let lines = log.lines.iter().take_while(|line| wrote(line.line.th));
        let texts = lines.map(|line| line.line.text().expect("its text"));
        let texts: Vec<String> = texts.collect();
        let blobs = log.blobs.keys().map(|hash| (*hash, hash.to_string()));
        let blobs: Vec<(Hash, String)> = blobs.collect();
        let names = texts.iter().map(|text| {
            let named = blobs.iter().filter(|(_, name)| text.contains(name));
            named.map(|(hash, _)| *hash).collect()
        });
        Self {
            log,
            names: names.collect(),
            texts,
            open: open(log),
            root: start_points(log).last().map(|last| place_of(log, *last)),
        }
    }

    const fn kind(&self, place: usize) -> &Kind {
        &self.log.lines.as_slice()[place].line.kind
    }

    /// The line at `place`, as its recorder offers it.
    fn offered(&self, place: usize) -> Offered<'_> {
        Offered::Line(NumberedLine {
            n: self.log.lines[place].n,
            role: Told::Other,
            text: self.texts[place].as_bytes(),
        })
    }

    /// The bytes of its frames file, its copying begun just before the line at
    /// `begins`, or at its process's start for none, and ended after `ends`
    /// lines.
    fn copied(&self, begins: Option<usize>, ends: usize) -> Vec<u8> {
        // Room for every frame, whose own words take less than a text's quote each.
        let texts = self.texts.iter().map(|text| text.len() + 64);
        let blobs = self.log.blobs.values().map(|bytes| bytes.len() * 2);
        let bytes =
            SLOT_BYTES * SLOTS + (1 << 14) + 2 * (texts.sum::<usize>() + blobs.sum::<usize>());
        let words: Arc<[AtomicU64]> = (0..bytes / 8).map(|_| AtomicU64::new(0)).collect();
        let (mut sink, store) = ring(Arc::clone(&words), SLOT_BYTES).expect("a ring");
        let newest = || Copying::from_newest(RingReader::of(Arc::clone(&words)).expect("a ring"));
        let put = |place: usize| {
            for hash in &self.names[place] {
                store
                    .put(*hash, &self.log.blobs[hash])
                    .expect("it holds the blob");
            }
        };
        (0..FIRST).for_each(put);
        let header = header_text(&self.log.header).expect("its text");
        let mut copying = None;
        // The start region: the header, then the first lines.
        sink.append(Offered::Header(header.as_bytes()));
        for place in 0..FIRST {
            sink.append(self.offered(place));
        }
        sink.begun();
        if begins.is_none() {
            copying = Some(newest());
        }
        for place in FIRST..ends {
            if begins == Some(place) {
                copying = Some(newest());
            }
            put(place);
            sink.append(self.offered(place));
        }
        let copying = Arc::new(copying.unwrap_or_else(newest));
        let mut held = Some(Arc::clone(&copying));
        let mut bytes = Vec::new();
        assert_eq!(copy(copying, || Ok(&mut bytes), || drop(held.take())), None);
        bytes
    }
}

/// The place of `log`'s line `n`.
fn place_of(log: &Log, n: NonZeroU64) -> usize {
    log.lines.partition_point(|line| line.n < n)
}

/// [`Source::open`] of `log`. A callback that writes no end is open up to the last
/// line before its thread's next opener.
fn open(log: &Log) -> Vec<BTreeSet<&'static str>> {
    let process = Process::of(log.clone());
    let mut spans = vec![BTreeSet::new(); log.lines.len()];
    let mut opened: BTreeMap<ThreadNo, Vec<usize>> = BTreeMap::new();
    for (place, line) in log.lines.iter().enumerate() {
        let Origin::Thread(thread) = line.line.th else {
            continue;
        };
        let of = match process.threads[&thread].role {
            Role::Reader(ReaderThread::Root) => "root",
            Role::Reader(ReaderThread::Worker(_)) => "worker",
            Role::Reader(ReaderThread::Registration) => "registration",
            Role::Reader(ReaderThread::Callbacks) => "callback",
            Role::Core | Role::World => "other",
        };
        let opened = opened.entry(thread).or_default();
        if process.begins_turn_at(place) {
            opened.clear();
        }
        // Each line inside what is open closes or goes on with it.
        if let Some(from) = opened.first() {
            spans[from + 1..=place].iter_mut().for_each(|open| {
                open.insert(of);
            });
        }
        match &line.line.kind {
            Kind::Typed(_) | Kind::Delivered(_) => opened.push(place),
            Kind::Returned(_) | Kind::Ended(_) => drop(opened.pop()),
            _ => {}
        }
    }
    spans
}

/// The run's logs, to begin again in mid-run.
struct Run<'a> {
    core: Source<'a>,
    others: Vec<Source<'a>>,
    /// Core's place of each message it sent.
    sent: BTreeMap<PipePlace, usize>,
}

/// A recording of the run begun in mid-run: where Core begins, and one reader
/// that begins later than it could.
#[derive(Clone, Copy, Debug)]
struct Begins {
    core: usize,
    reader: Option<(LogId, usize)>,
    /// When every process ends, on the run's clock, nobody left to save a rest.
    ends: Option<u64>,
}

impl<'a> Run<'a> {
    fn of(whole: &'a Folder) -> Self {
        let (core, others) = whole.logs.iter().partition::<Vec<_>, _>(|log| is_core(log));
        let [core] = core.as_slice() else {
            panic!("one Core");
        };
        let sent = core.lines.iter().enumerate();
        let sent = sent.filter_map(|(place, line)| match &line.line.kind {
            Kind::Send(Sent::Pipe(at)) if at.pipe.dir == Dir::ToChild => Some((*at, place)),
            _ => None,
        });
        Self {
            sent: sent.collect(),
            core: Source::of(core),
            others: others.into_iter().map(Source::of).collect(),
        }
    }

    /// Core's place of the message of its that `reader` read at `place`.
    fn told(&self, reader: &Source<'_>, place: usize) -> Option<usize> {
        match reader.kind(place) {
            Kind::Receive(receive) => self.sent.get(&receive.at).copied(),
            _ => None,
        }
    }

    /// The files of the recording begun at `begins`. Core begins first. A reader
    /// begins once it has read a message Core wrote after that, as it reads Core's
    /// that it is to record, and none that has read none; one launched since, at its
    /// start; the guardian, which begins before Core, at the first line it wrote
    /// since.
    fn files(&self, begins: Begins) -> Vec<(LogId, Vec<u8>)> {
        let since = self.core.log.lines[begins.core].line.t;
        let held = |source: &Source<'_>| {
            let lines = &source.log.lines[..source.texts.len()];
            let ended = |t: u64| begins.ends.is_some_and(|ends| t >= ends);
            lines.iter().take_while(|line| !ended(line.line.t)).count()
        };
        let mut files = vec![(
            self.core.log.id,
            self.core.copied(Some(begins.core), held(&self.core)),
        )];
        for source in &self.others {
            let (id, lines, ends) = (source.log.id, &source.log.lines, held(source));
            if ends < FIRST {
                continue;
            }
            let at = match begins.reader {
                Some((reader, at)) if reader == id => Some(at),
                _ if id == LogId::Guardian => {
                    Some(lines.iter().take_while(|line| line.line.t < since).count())
                }
                _ => {
                    let told = |place| Some((place, self.told(source, place)?));
                    let mut told = (FIRST..ends).filter_map(told).peekable();
                    // Launched since: Core writes a child's first message as it
                    // launches it.
                    let launched = told.peek().is_none_or(|(_, sent)| *sent >= begins.core);
                    let Some((at, _)) = told.find(|(_, sent)| *sent >= begins.core) else {
                        continue;
                    };
                    (!launched).then_some(at + 1)
                }
            };
            files.push((id, source.copied(at, ends)));
        }
        files
    }

    /// The recording begun at `begins`, loaded and finalized, each log
    /// saying how many lines it lacks.
    fn recording(&self, begins: Begins) -> Folder {
        let mut folder = Folder { logs: Vec::new() };
        for (id, file) in self.files(begins) {
            let loaded = load_frames(id, &file, None).unwrap_or_else(|why| panic!("{why}"));
            let (log, short) = match loaded {
                FramesLog::Loaded { log, short } => (*log, short),
                FramesLog::Empty | FramesLog::Lost(_) => continue,
                FramesLog::NotRecorded => panic!("{id}'s start is in"),
            };
            let source = self.source(id);
            // The first line after its process's first two, and what is before it.
            if let (Some(lacks), Some(line)) = (log.lacks, log.lines.get(FIRST)) {
                assert_eq!(lacks.first.get(), 3, "{id}");
                assert_eq!(lacks.count, line.n.get() - 3, "{id}");
            }
            let exit = match (begins.ends, source.log.ending) {
                (None, Ending::Finalized { exit }) => exit,
                _ => Exit::Unknown,
            };
            assert_eq!(short.is_some(), begins.ends.is_some(), "{id}: {short:?}");
            let log = finalize(Recorded { log, short }, exit, u64::MAX >> 1).log;
            let lines = log.lines.iter().map(|line| line.line.clone()).collect();
            let blobs = log.blobs.iter();
            let blobs = blobs.map(|(hash, bytes)| (*hash, bytes.to_vec())).collect();
            let sealed = load_sealed_log(id, log.header.clone(), log.lacks, lines, &blobs);
            assert_eq!(sealed.unwrap_or_else(|why| panic!("{why}")), log);
            folder.logs.push(log);
        }
        folder.logs.sort_by_key(|log| log.id);
        check_pairs(&folder).unwrap_or_else(|why| panic!("{begins:?}: {why}"));
        folder
    }

    fn source(&self, id: LogId) -> &Source<'a> {
        let mut others = self.others.iter();
        others
            .find(|source| source.log.id == id)
            .unwrap_or(&self.core)
    }

    /// The last place Core can begin at for it and each reader that holds a root part
    /// to hold one after its start, and one such reader, begun just past its last.
    fn last(&self) -> (usize, (LogId, usize)) {
        let rooted = self.readers().filter_map(|reader| {
            let root = reader.root?;
            let told = (FIRST..root).rev().find_map(|at| self.told(reader, at))?;
            Some((told, (reader.log.id, root + 1)))
        });
        let (told, past) = rooted.min().expect("a reader's root part");
        (told.min(self.core.root.expect("Core's root part")), past)
    }

    /// One start for each set of a reader's spans that a start can be inside: the
    /// last one from which every process replays, else the last. Core begins just
    /// before it wrote the last message that the reader had read.
    fn inside_each(&self) -> BTreeMap<BTreeSet<&'static str>, Begins> {
        let last = self.last().0;
        let mut each = BTreeMap::new();
        for reader in self.readers() {
            let mut told = None;
            for at in FIRST..reader.texts.len() {
                if let Some(core) = told {
                    let replays = core <= last && reader.root.is_none_or(|root| at < root);
                    let begins = Begins {
                        core,
                        reader: Some((reader.log.id, at)),
                        ends: None,
                    };
                    let best = each
                        .entry(reader.open[at].clone())
                        .or_insert((false, begins));
                    if (replays, core) >= (best.0, best.1.core) {
                        *best = (replays, begins);
                    }
                }
                told = self.told(reader, at).or(told);
            }
        }
        let each = each.into_iter();
        each.map(|(open, (_, begins))| (open, begins)).collect()
    }

    fn readers(&self) -> impl Iterator<Item = &Source<'a>> {
        self.others.iter().filter(|source| is_reader(source.log))
    }
}

const fn is_core(log: &Log) -> bool {
    matches!(log.id, LogId::Core { .. })
}

const fn is_reader(log: &Log) -> bool {
    matches!(log.id, LogId::Reader { .. })
}

/// What the replay of a recording's one Core did.
fn checked(folder: Folder) -> Checked {
    let checked = check(folder, Of::Opened).expect("one Core");
    let [one] = <[Checked; 1]>::try_from(checked).expect("one Core");
    one
}

/// Holds that `folder` replays once from its Core's first start point, and each
/// reader's, with no miss and no departure.
fn replays(begins: Begins, mut folder: Folder) {
    folder.logs.retain(|log| !is_reader(log) || !startless(log));
    let split = split(folder).expect("one Core");
    let [part] = <[Part; 1]>::try_from(split.parts).expect("one Core");
    let core = part.core();
    let options = Options {
        core_from: core.lacks.and_then(|_| start_points(core).first().copied()),
        readers_from: ReadersFrom::Oldest,
        ..Options::default()
    };
    let replayed = replay_with(part, options).unwrap_or_else(|why| panic!("{begins:?}: {why}"));
    if let Verdict::Differs(why) = verdict(&replayed) {
        panic!("{begins:?}: {why}");
    }
    assert_eq!(
        replayed.judge.departures,
        Vec::<String>::new(),
        "{begins:?}"
    );
}

/// Holds that `folder` passes every check from its Core's first start point, each
/// reader with none listed, and gives those.
pub fn passes(begins: &impl std::fmt::Debug, folder: Folder) -> BTreeSet<LogId> {
    let core = folder.logs.iter().find(|log| is_core(log));
    let core = core.expect("Core's log");
    let base = core.lacks.and_then(|_| start_points(core).first().copied());
    let unrun = folder.logs.iter().filter(|log| is_reader(log));
    let unrun = unrun.filter(|log| startless(log)).map(|log| log.id);
    let unrun: BTreeSet<LogId> = unrun.collect();
    let checked = checked(folder);
    assert_eq!(checked.base, base, "{begins:?}");
    let not_run = checked.not_run.iter().map(|each| each.reader);
    assert_eq!(not_run.collect::<BTreeSet<_>>(), unrun, "{begins:?}");
    let listed = checked
        .outcome
        .unwrap_or_else(|why| panic!("{begins:?}: {why}"));
    assert_eq!(listed.departures, Vec::<String>::new(), "{begins:?}");
    unrun
}

/// Holds that `folder` says its Core has no start point.
fn holds_no_start(folder: Folder) {
    let why = checked(folder).outcome.expect_err("it has no start point");
    assert!(why.contains("no whole checkpoint"), "{why}");
}

/// `with` of each of `all`, on every processor.
fn each<T: Sync, U: Send>(all: &[T], with: impl Fn(&T) -> U + Sync) -> Vec<U> {
    let next = AtomicUsize::new(0);
    let one = || {
        let mut made = Vec::new();
        while let Some(each) = all.get(next.fetch_add(1, Ordering::Relaxed)) {
            made.push(with(each));
        }
        made
    };
    std::thread::scope(|scope| {
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let each: Vec<_> = (0..threads).map(|_| scope.spawn(one)).collect();
        let each = each.into_iter();
        each.flat_map(|each| each.join().expect("a start"))
            .collect()
    })
}

/// How much of Core's ring its copier wrote to its file in `logs`.
fn core_copied(logs: &Path) -> u64 {
    let files = std::fs::read_dir(logs).expect("the logs' folder");
    let mut files = files.map(|file| file.expect("a file").path());
    let is_core = |path: &PathBuf| {
        let name = path.file_name().and_then(|name| name.to_str());
        name.is_some_and(|name| name.starts_with("core-") && name.ends_with(".frames"))
    };
    let file = files.find(is_core).expect("Core's file");
    let file = std::fs::File::open(file).expect("it opens");
    file.metadata().expect("its length").len()
}

/// Finalizes `files` as the recording process does, and gives the recording it
/// seals.
fn sealed(folder: &Path, files: Vec<(LogId, Vec<u8>)>) -> Folder {
    std::fs::create_dir_all(folder.join(LOGS)).expect("the logs' folder");
    for (id, file) in files {
        std::fs::write(folder.join(LOGS).join(frames_file(id)), file).expect("its file");
    }
    let recorder = Path::new(GUARDIAN).with_file_name("verbatim-recorder.exe");
    let ended = Command::new(recorder)
        .arg("--finalize")
        .arg(folder)
        .output();
    let ended = ended.expect("it runs");
    assert!(ended.status.success(), "{ended:?}");
    load(&folder.join(DATABASE)).expect("the recording loads")
}

/// A real run recorded from its start, then again from starts in it: each recording
/// loads, seals, says what it lacks, and replays from its Core's first start point;
/// one with none, and one whose processes ended soon after its start, say so. Each
/// form of line one holds is noticed once it is gone.
/// Makes a hidden window and destroys it, which calls the listener back. The run has
/// no other callback but for Core's own windows, which go as it ends, when the
/// listener may have stopped hearing.
fn a_window_goes() {
    // SAFETY: a system class, and no title, parent, menu or module; this thread
    // destroys the window.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            None,
            WS_OVERLAPPED,
            0,
            0,
            1,
            1,
            None,
            None,
            None,
            None,
        )
    };
    // SAFETY: the window this thread just made.
    unsafe { DestroyWindow(window.expect("a window")) }.expect("it goes");
}

#[test]
fn a_recording_begun_in_mid_run_replays_from_its_first_checkpoint() {
    on_own_desktop!();
    let mut names = Names::new("mid-run");
    names.ring = COPIED_RING;
    let folder = recorded(&names, None, |guardian| {
        guardian.core_started();
        guardian.expect_once("Core is ready");
        let client = Client::connect_pipe_named(&names.control);
        let mut client = client.expect("Core's control pipe");
        let logs = names.copies().join("recording").join(LOGS);
        let until = Instant::now() + bound();
        for batch in 0..ASKS / BATCH {
            let copied = core_copied(&logs);
            // Each reader hears events by now, as Core has asked it since it began.
            if batch == 1 {
                a_window_goes();
            }
            ask(&mut client, BATCH, until);
            // It has looked since the batch began, so what it has not copied is
            // two batches at most.
            while core_copied(&logs) == copied {
                assert!(Instant::now() < until, "Core's copier does not go on");
                std::thread::yield_now();
            }
        }
    });
    let whole = loaded(&folder);
    let run = Run::of(&whole);
    let core = |core, reader| Begins {
        core,
        reader,
        ends: None,
    };
    let (last, past) = run.last();

    // Inside each kind of a reader's spans.
    let inside = run.inside_each();
    let open: BTreeSet<&str> = inside.keys().flatten().copied().collect();
    assert_eq!(
        open,
        BTreeSet::from(["callback", "registration", "root", "worker"])
    );
    let core_s = run.core.root.expect("Core's root part");
    each(&inside.into_values().collect::<Vec<_>>(), |begins| {
        let folder = run.recording(*begins);
        if begins.core > core_s {
            holds_no_start(folder);
        } else {
            replays(*begins, folder);
        }
    });

    // As late as every process may begin and still replay, and with one reader begun
    // too late to.
    let mut started = run.recording(core(last, None));
    started
        .logs
        .retain(|log| !is_reader(log) || !startless(log));
    replays(core(last, None), started);
    let late = core(last, Some(past));
    assert!(!passes(&late, run.recording(late)).is_empty());

    // Every process ends soon after the start: with a root part of Core's by then and
    // readers launched since, and with none.
    let crashed = |core: usize, after: usize| Begins {
        core,
        reader: None,
        ends: Some(run.core.log.lines[after].line.t),
    };
    let first = place_of(run.core.log, start_points(run.core.log)[0]);
    let (some, none) = (crashed(FIRST, first + 40), crashed(core_s + 1, core_s + 60));
    let folder_of = |name| folder.join(name);
    let ended = sealed(&folder_of("some"), run.files(some));
    let launched_since = |log: &Log| is_reader(log) && log.lacks.is_none();
    assert!(ended.logs.iter().any(launched_since));
    replays(some, ended);
    holds_no_start(sealed(&folder_of("none"), run.files(none)));
}
