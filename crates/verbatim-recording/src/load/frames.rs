//! A process's copied ring read as a log ([`crate::copying`]): its frames
//! file with the rest its parent saved laid over it, read forward by each
//! frame's length, and whether the log is whole. A file's length proves
//! nothing: the log ends at the first frame that is malformed or does not
//! follow the last by the ring's own number, so at a hole, at zeros, or where
//! the bytes end inside a frame, and before a `gap` line or a text that is no
//! line.

use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::io::{self, BufReader, Seek, SeekFrom};
use std::mem;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::dump::{Gaps, Held, Reading, start_lines};
use super::{LoadError, Log, Piece, Read};
use crate::copying::{RESTS, Rest, Stored, frames_file, rest_file, stop_begun, stored};
use crate::ids::LogId;
use crate::line::{Kind, StopWhy};
use crate::ring::{Frame, Frames, run};

/// What came of a process's frames file, its log given as an `L`.
#[derive(Clone, Debug, PartialEq)]
pub enum FramesLog<L = Box<Log>> {
    /// Its log.
    Loaded {
        /// The log.
        log: L,
        /// None where it is whole: its frames run unbroken to the `stopped`
        /// line of a quit, or to the end its rest gives. Otherwise why it ends
        /// early, in words.
        short: Option<String>,
    },
    /// Copying began in mid-run, and the ring had nothing from there on, as its rest
    /// says: how many lines were written before is not known.
    Empty,
    /// Copying began in mid-run, and the files hold no whole frame of what the ring had
    /// from there on, or not whether it had any: why, in words.
    Lost(String),
    /// The process was ended before its start was written.
    NotRecorded,
}

/// Stretches of files read as one stream, one after another: each a file, the
/// place to read on from and how many bytes are left.
struct Laid<F>(VecDeque<(F, u64, u64)>);

impl<F: io::Read + Seek> io::Read for Laid<F> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.retain(|(.., left)| *left > 0);
        let Some((file, at, left)) = self.0.front_mut() else {
            return Ok(0);
        };
        let most = usize::try_from(*left).unwrap_or(usize::MAX);
        let most = most.min(buffer.len());
        // The file may be another stretch's too.
        file.seek(SeekFrom::Start(*at))?;
        let read = file.read(buffer.get_mut(..most).unwrap_or_default())?;
        let took = u64::try_from(read).unwrap_or(u64::MAX);
        *at = at.saturating_add(took);
        *left = left.saturating_sub(took);
        Ok(read)
    }
}

/// The ring's bytes `file` holds, with `rest`'s laid over them at their own
/// place; as they are where the rest begins past their end, and none where it
/// begins before them. A stop's ends them.
fn laid<F: Clone>(file: Stored<F>, rest: Option<(Rest, Stored<F>)>) -> Option<Laid<F>> {
    let whole = (file.file.clone(), file.from, file.held);
    let Some((end, rest)) = rest else {
        return Some(Laid([whole].into()));
    };
    let before = rest.at.checked_sub(file.at)?;
    if before > file.held {
        return Some(Laid([whole].into()));
    }
    let past = before.saturating_add(rest.held);
    // Its copier may have gone on after the rest was read.
    let after = match end {
        Rest::Ended => file.held.saturating_sub(past),
        Rest::Stopped => 0,
    };
    let stretches = [
        (file.file.clone(), file.from, before),
        (rest.file, rest.from, rest.held),
        (file.file, file.from.saturating_add(past), after),
    ];
    Some(Laid(stretches.into()))
}

/// How much of a file is read at once.
const BUFFER: usize = 1 << 16;

/// How far a log is read: what it is so far, with what of the ring was read.
struct Reached {
    reading: Reading,
    /// How many bytes of the ring's frames its files hold were read.
    bytes: u64,
    /// The ring's number of the next frame, where that is known.
    next: Option<u64>,
}

impl Reached {
    /// Reads `frame`, or gives why the log ends before it.
    fn frame(
        &mut self,
        frame: Frame,
        take: &mut impl FnMut(Piece),
    ) -> Result<Option<String>, LoadError> {
        let (words, next) = (frame.words, frame.seq.checked_add(1));
        let ended = self.reading.frame(frame, Gaps::EndTheLog, take)?;
        if ended.is_none() {
            let words = u64::try_from(words).unwrap_or(u64::MAX);
            self.bytes = self.bytes.saturating_add(words.saturating_mul(8));
            self.next = next;
        }
        Ok(ended)
    }
}

/// The frames of `ring` from where `reached` is, or its first; none where the ring's
/// bytes end before there.
fn frames_from<F: io::Read + Seek>(
    mut ring: Laid<F>,
    reached: Option<&Reached>,
    from_start: bool,
) -> Option<Frames<BufReader<Laid<F>>>> {
    let mut past = reached.map_or(0, |reached| reached.bytes);
    for (_, at, left) in &mut ring.0 {
        let skipped = past.min(*left);
        *at = at.saturating_add(skipped);
        *left = left.saturating_sub(skipped);
        past = past.saturating_sub(skipped);
    }
    let length = (ring.0.iter()).fold(0_u64, |sum, (.., left)| sum.saturating_add(*left));
    let next = reached.map_or(from_start.then_some(0), |reached| reached.next);
    let ring = BufReader::with_capacity(BUFFER, ring);
    (past == 0).then(|| Frames::new(ring, length, next))
}

/// The folder of a recording's logs, and how its caller reads the disk: this crate
/// opens no file of it, so that a process whose reads are recorded opens none here.
#[derive(Clone, Copy, Debug)]
pub struct LogsFolder<'a> {
    folder: &'a Path,
    open: fn(&Path) -> io::Result<File>,
}

impl<'a> LogsFolder<'a> {
    /// `folder`, each file of it opened by `open`.
    #[must_use]
    pub const fn new(folder: &'a Path, open: fn(&Path) -> io::Result<File>) -> Self {
        Self { folder, open }
    }

    /// The file `name` and its path; none where there is none.
    fn file(self, name: String) -> (PathBuf, Result<Option<Arc<File>>, io::Error>) {
        let path = self.folder.join(name);
        let file = match (self.open)(&path) {
            Ok(file) => Ok(Some(Arc::new(file))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        };
        (path, file)
    }

    /// As [`LogsFolder::file`], its failure naming the file.
    fn opened(self, name: String) -> Result<Option<(PathBuf, Arc<File>)>, LoadError> {
        match self.file(name) {
            (path, Ok(file)) => Ok(file.map(|file| (path, file))),
            (path, Err(error)) => Err(LoadError::Io { path, error }),
        }
    }

    /// Whether the file `name` is there.
    fn holds(self, name: String) -> io::Result<bool> {
        self.file(name).1.map(|file| file.is_some())
    }
}

/// A recording's log read forward from its files in the folder of its logs: on, as
/// they grow ([`LogReader::look`]), and to its end ([`LogReader::finish`]). What a look
/// read is in the log however it ends, and is read once.
pub struct LogReader {
    id: LogId,
    /// None where no look has found a frame of the ring's.
    reached: Option<Reached>,
}

impl LogReader {
    /// `id`'s log, none of it read.
    #[must_use]
    pub const fn new(id: LogId) -> Self {
        Self { id, reached: None }
    }

    /// Whether a look has read any of it.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub const fn begun(&self) -> bool {
        self.reached.is_some()
    }

    /// Reads the whole frames on that the frames file in `logs` holds, about `most`
    /// bytes of them, and gives `take` each blob and line: whether there is more to
    /// read now. A log whose stop has begun is left for its end, and so is a frame
    /// that is none yet or does not belong: only the end judges.
    pub fn look(&mut self, logs: LogsFolder<'_>, most: u64, mut take: impl FnMut(Piece)) -> bool {
        let Ok(Some((_, file))) = logs.opened(frames_file(self.id)) else {
            return false;
        };
        let id = self.id;
        let looked = self.read_on(
            file,
            || stop_begun(id, |name| logs.holds(name)),
            most,
            &mut take,
        );
        looked.unwrap_or(false)
    }

    /// [`LogReader::look`] at `file`, `stops` telling whether its stop has begun; none
    /// where something ends it.
    pub(crate) fn read_on<F: io::Read + Seek + Clone>(
        &mut self,
        file: F,
        stops: impl FnOnce() -> io::Result<bool>,
        most: u64,
        take: &mut impl FnMut(Piece),
    ) -> Option<bool> {
        // The file's length, then whether a stop has begun: its copier may write past
        // the stop's end from there on.
        let mut file = stored(file).ok()?.ok()??;
        if !matches!(stops(), Ok(false)) {
            return None;
        }
        let from_start = file.at == 0;
        let start = mem::take(&mut file.start);
        let mut frames = frames_from(laid(file, None)?, self.reached.as_ref(), from_start)?;
        let mut first = Some(frames.next()?.ok()?);
        let reached = match &mut self.reached {
            Some(reached) => reached,
            none @ None => {
                let (start, None) = run(&start) else {
                    return None;
                };
                let reading = Reading::begin(self.id, &start, from_start, take).ok()?;
                none.insert(Reached {
                    reading,
                    bytes: 0,
                    next: None,
                })
            }
        };
        let until = reached.bytes.saturating_add(most);
        while reached.bytes < until {
            let frame = match first.take() {
                Some(frame) => frame,
                None => frames.next()?.ok()?,
            };
            if reached.frame(frame, take).ok()?.is_some() {
                return None;
            }
        }
        Some(true)
    }

    /// Reads the log to its end, laying its rest over what its frames file holds,
    /// and gives what it is with the end whose rest it was read to: a stop's, or else
    /// its process's. Each blob and line is given to `take` as it is read, held to no
    /// rule but that the process is its own. One with no frames file was not recorded.
    ///
    /// # Errors
    ///
    /// A file cannot be read or is another's, the rest begins before the frames file
    /// does or ends before what was read, or a line is another process's.
    pub fn finish(
        self,
        logs: LogsFolder<'_>,
        take: impl FnMut(Piece),
    ) -> Result<(FramesLog<Read>, Option<Rest>), LoadError> {
        let Some((path, file)) = logs.opened(frames_file(self.id))? else {
            return Ok((FramesLog::NotRecorded, None));
        };
        let mut rest = None;
        // A process that ran on past a stop may have ended before it was sealed.
        for end in [Rest::Stopped, Rest::Ended] {
            if rest.is_none() {
                rest = (logs.opened(rest_file(self.id, end))?).map(|(_, file)| (end, file));
            }
        }
        self.read(&path, file, rest, take)
    }

    /// Reads the log to its end from its frames file, `file`, and its rest, where its
    /// parent saved one, at the end it gives.
    pub(crate) fn read<F: io::Read + Seek + Clone>(
        self,
        path: &Path,
        file: F,
        rest: Option<(Rest, F)>,
        mut take: impl FnMut(Piece),
    ) -> Result<(FramesLog<Read>, Option<Rest>), LoadError> {
        let Self { id, reached } = self;
        let image = |why: String| LoadError::Image { log: id, why };
        let io = |error| LoadError::Io {
            path: path.to_owned(),
            error,
        };
        let Some(file) = stored(file).map_err(io)?.map_err(image)? else {
            return Ok((FramesLog::NotRecorded, None));
        };
        let (start, None) = run(&file.start) else {
            return Ok((FramesLog::NotRecorded, None));
        };
        let rest = match rest {
            // One whose bytes did not reach the disk before Windows crashed is none.
            Some((end, rest)) => (stored(rest).map_err(io)?.ok().flatten()).map(|rest| (end, rest)),
            None => None,
        };
        let end = rest.as_ref().map(|(end, _)| *end);
        let written = (rest.as_ref()).map(|(_, rest)| rest.at.saturating_add(rest.held));
        let (at, from_start) = (file.at, file.at == 0);
        let ring = laid(file, rest)
            .ok_or_else(|| image("its rest begins before its file does".to_owned()))?;
        let mut frames = frames_from(ring, reached.as_ref(), from_start)
            .ok_or_else(|| image("it was read past its end".to_owned()))?;
        let mut next = frames.next().transpose().map_err(io)?;
        // Why the log, read to `at`, ends before its rest says that the ring did.
        let short = |at: u64, why: Option<String>| {
            written.is_none_or(|written| at < written).then(|| {
                let why = why.unwrap_or_else(|| "nothing holds what its ring had after".to_owned());
                format!("it ends at {at}: {why}")
            })
        };
        let mut reached = match reached {
            Some(reached) => reached,
            None if !from_start && next.is_none() => {
                let lost = short(at, frames.broken);
                return Ok((lost.map_or(FramesLog::Empty, FramesLog::Lost), end));
            }
            None => Reached {
                reading: Reading::begin(id, &start, from_start, &mut take)?,
                bytes: 0,
                next: None,
            },
        };
        let mut ended = None;
        while let Some(frame) = next {
            ended = reached.frame(frame, &mut take)?;
            if ended.is_some() {
                break;
            }
            next = frames.next().transpose().map_err(io)?;
        }
        let at = at.saturating_add(reached.bytes);
        let log = reached.reading.end()?;
        let short = match &log.stopped {
            Some(StopWhy::Quit) => None,
            Some(StopWhy::Failed(why)) => Some(format!("its recorder failed: {why}")),
            None => short(at, ended.or(frames.broken)),
        };
        Ok((FramesLog::Loaded { log, short }, end))
    }
}

/// The whole log that `read` reads, its lines held to the format's rules.
fn whole<E>(
    id: LogId,
    read: impl FnOnce(&mut dyn FnMut(Piece)) -> Result<(FramesLog<Read>, E), LoadError>,
) -> Result<(FramesLog, E), LoadError> {
    let mut held = Held::default();
    let (log, end) = read(&mut |piece| held.take(piece))?;
    let log = match log {
        FramesLog::Loaded { log, short } => FramesLog::Loaded {
            log: Box::new(held.log(id, log)?),
            short,
        },
        FramesLog::Empty => FramesLog::Empty,
        FramesLog::Lost(why) => FramesLog::Lost(why),
        FramesLog::NotRecorded => FramesLog::NotRecorded,
    };
    Ok((log, end))
}

/// Loads `id`'s log from its frames file's bytes, `file`, and those of its
/// rest, where its parent saved one, at the end it gives.
///
/// # Errors
///
/// A file is another's, the rest begins before the file does,
/// or the log's lines break one of the format's rules, as for
/// [`load_dump`](super::load_dump).
pub fn load_frames(
    id: LogId,
    file: &[u8],
    rest: Option<(Rest, &[u8])>,
) -> Result<FramesLog, LoadError> {
    let rest = rest.map(|(end, rest)| (end, io::Cursor::new(rest)));
    let file = io::Cursor::new(file);
    let read =
        |take: &mut dyn FnMut(Piece)| LogReader::new(id).read(Path::new(""), file, rest, take);
    Ok(whole(id, read)?.0)
}

/// Loads `id`'s whole log from its files in the folder `logs`, as
/// [`LogReader::finish`] reads it.
///
/// # Errors
///
/// As [`LogReader::finish`], or a line breaks one of the format's rules.
#[cfg(any(test, feature = "test-support"))]
pub fn load_recorded(logs: &Path, id: LogId) -> Result<(FramesLog, Option<Rest>), LoadError> {
    whole(id, |take| {
        LogReader::new(id).finish(LogsFolder::new(logs, |path| File::open(path)), take)
    })
}

/// The logs whose frames files are among `paths`, what the folder of a recording's logs
/// holds, in the order of their ids.
///
/// # Errors
///
/// One is another file.
pub fn frames_logs(paths: Vec<PathBuf>) -> Result<Vec<LogId>, LoadError> {
    let mut found = Vec::new();
    for path in paths {
        let name = path.file_name().and_then(|name| name.to_str());
        let (id, kind) = name
            .and_then(|name| name.split_once('.'))
            .and_then(|(id, kind)| Some((id.parse::<LogId>().ok()?, kind)))
            .ok_or_else(|| LoadError::Stray(path.clone()))?;
        // A rest whose parent ended as it wrote it, a part, proves nothing.
        let rest = kind.strip_suffix(".part").unwrap_or(kind);
        if kind == "frames" {
            found.push(id);
        } else if !RESTS.contains(&rest) {
            return Err(LoadError::Stray(path));
        }
    }
    found.sort();
    Ok(found)
}

/// The process that writes `id`'s log in `logs`, its id and creation time;
/// none before its start was written.
///
/// # Errors
///
/// The start of its frames file, which is all that is read, cannot be, or is
/// not a log's.
pub fn process_of(logs: LogsFolder<'_>, id: LogId) -> Result<Option<(NonZeroU32, u64)>, LoadError> {
    let Some((path, file)) = logs.opened(frames_file(id))? else {
        return Ok(None);
    };
    let start = stored(file).map_err(|error| LoadError::Io { path, error })?;
    let start = start.map_err(|why| LoadError::Image { log: id, why })?;
    let Some((start, None)) = start.map(|file| run(&file.start)) else {
        return Ok(None);
    };
    let (_, lines) = start_lines(id, &start, &mut BTreeMap::new())?;
    Ok(lines.first().and_then(|line| {
        let Kind::Process(process) = &line.line.kind else {
            return None;
        };
        Some((process.pid, process.created))
    }))
}
