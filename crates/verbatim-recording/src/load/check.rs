//! What a log's lines must be in, line by line: their threads, their calls'
//! answers, their takes, and the objects they name.

use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU32, NonZeroU64};

use verbatim_windows_calls::api::Call;

use super::blobs::Blobs;
use super::given::Given;
use super::parts::Parts;
use super::queues::Queues;
use super::spans::{Spans, is_lost};
use super::{Cuts, Ending, Lacks, LoadError, Log, Numbered};
use crate::blob::Hash;
use crate::ids::{LogId, ObjectId, ThreadNo};
use crate::line::{Exit, Header, Kind, Line, Origin, Part, Release, Returned, Take, Typed};
use crate::raw::Raw;

/// What one thread has said so far, for the checks.
#[derive(Default)]
struct ThreadSeen {
    /// Its calls not yet answered, by line number.
    open: BTreeSet<NonZeroU64>,
    /// Its last reading of the clock.
    clock: Option<u64>,
}

/// The threads a log has numbered so far, for the checks.
#[derive(Default)]
struct Threads {
    /// Each thread seen, by its `thread` line or, after a gap, by a line
    /// of a thread whose `thread` line was lost.
    seen: BTreeMap<ThreadNo, ThreadSeen>,
    /// The greatest number seen.
    highest: Option<ThreadNo>,
    /// How many threads the last root part names, which are all there were; none
    /// before one, or once lines were lost after it.
    named: Option<u32>,
}

impl Threads {
    /// Takes `thread`'s reading of the clock, `us`, which never goes back.
    fn reads(&mut self, thread: ThreadNo, gapped: bool, us: u64) -> Result<(), String> {
        match self.writer(thread, gapped)?.clock.replace(us) {
            Some(last) if us < last => Err(format!(
                "the clock goes back on its thread, from {last} to {us}"
            )),
            _ => Ok(()),
        }
    }

    /// Whether `thread` may write a `gap` or `stopped` line: one numbered;
    /// the one numbered next, whose `thread` line follows or was kept from
    /// being written; or, after an earlier gap, any, since `thread` lines
    /// were lost in it.
    fn may_end_or_gap(&self, thread: ThreadNo, gapped: bool) -> bool {
        let next = match self.highest {
            None => Some(NonZeroU32::MIN),
            Some(top) => top.0.checked_add(1),
        };
        gapped || self.seen.contains_key(&thread) || next == Some(thread.0)
    }

    /// Takes `thread`'s `thread` line: the next number, or after a gap any
    /// greater one, since the lines numbering those between were lost.
    fn number(&mut self, thread: ThreadNo, gapped: bool) -> Result<(), String> {
        if self.seen.contains_key(&thread) {
            return Err(format!("thread {} is numbered twice", thread.0));
        }
        let expected = match self.highest {
            None => Some(NonZeroU32::MIN),
            Some(top) => top.0.checked_add(1),
        };
        let fits = match expected {
            Some(expected) if gapped => thread.0 >= expected,
            Some(expected) => thread.0 == expected,
            None => false,
        };
        if !fits {
            return Err(match expected {
                Some(expected) => format!(
                    "thread {} is numbered where thread {expected} is next",
                    thread.0
                ),
                None => format!("thread {} is numbered past the last number", thread.0),
            });
        }
        self.seen.insert(thread, ThreadSeen::default());
        self.highest = Some(thread);
        Ok(())
    }

    /// The record of `thread`, which wrote a line; after a gap, a thread
    /// with no `thread` line is one whose `thread` line was lost, unless a root
    /// part since the gap does not name it.
    fn writer(&mut self, thread: ThreadNo, gapped: bool) -> Result<&mut ThreadSeen, String> {
        if !self.seen.contains_key(&thread) {
            if !gapped || self.named.is_some_and(|named| thread.0.get() > named) {
                return Err(format!("thread {} writes before its thread line", thread.0));
            }
            self.highest = self.highest.max(Some(thread));
        }
        Ok(self.seen.entry(thread).or_default())
    }
}

/// Skips the numbers of the lines a log `lacks` where they begin, at `next`,
/// and counts them lost; none when they run past the last number.
fn skip(
    lacks: &mut Option<Lacks>,
    next: &mut NonZeroU64,
    lost: &mut Vec<(NonZeroU64, NonZeroU64)>,
) -> Option<()> {
    if let Some(skipped) = lacks.take_if(|skipped| skipped.first == *next) {
        *next = next.checked_add(skipped.count)?;
        lost.push((skipped.first, *next));
    }
    Some(())
}

/// The number of a line of `kind` in `id`'s log, the next after those
/// of the lines it `lacks` and the lines its own `gap` counts, which go in
/// `lost`; `next` moves past it.
fn number_of(
    id: LogId,
    kind: &Kind,
    (lacks, next, lost): (
        &mut Option<Lacks>,
        &mut NonZeroU64,
        &mut Vec<(NonZeroU64, NonZeroU64)>,
    ),
) -> Result<NonZeroU64, LoadError> {
    let past = |at: NonZeroU64| LoadError::Rule {
        log: id,
        n: at,
        why: "the line is numbered past the last number".to_owned(),
    };
    skip(lacks, next, lost).ok_or_else(|| past(*next))?;
    if let Kind::Gap(gap) = kind {
        let first = *next;
        *next = next
            .checked_add(gap.lost.get())
            .ok_or_else(|| past(first))?;
        lost.push((first, *next));
    }
    let n = *next;
    *next = next.checked_add(1).ok_or_else(|| past(n))?;
    Ok(n)
}

/// The numbers that `id`'s process gave the lines of `kinds`, in order, where its log
/// `lacks` what it does.
///
/// # Errors
///
/// They run past the last number.
pub fn numbers<'a>(
    id: LogId,
    mut lacks: Option<Lacks>,
    kinds: impl Iterator<Item = &'a Kind>,
) -> Result<Vec<NonZeroU64>, LoadError> {
    let (mut next, mut lost) = (NonZeroU64::MIN, Vec::new());
    kinds
        .map(|kind| number_of(id, kind, (&mut lacks, &mut next, &mut lost)))
        .collect()
}

/// Numbers `lines` as `id`'s process numbered them, and holds them to the
/// format's rules; the numbers of the lines it `lacks` are skipped where they
/// begin, and counted lost as a `gap`'s are.
pub(super) fn check(
    id: LogId,
    header: Header,
    lacks: Option<Lacks>,
    lines: Vec<Line>,
    (store, cuts): (&BTreeMap<Hash, Vec<u8>>, Cuts),
) -> Result<Log, LoadError> {
    let mut numbered = Vec::with_capacity(lines.len());
    let mut threads = Threads::default();
    let mut queues = Queues::default();
    let mut lost: Vec<(NonZeroU64, NonZeroU64)> = Vec::new();
    let mut given = Given::default();
    let mut typed: BTreeMap<NonZeroU64, Call> = BTreeMap::new();
    let mut ended: Option<Exit> = None;
    let mut stopped = false;
    let mut next = NonZeroU64::MIN;
    let mut skipped = lacks;
    let mut blobs = Blobs {
        store,
        good: BTreeMap::new(),
    };
    let mut parts = Parts::default();
    let mut spans = Spans::default();
    for line in lines {
        let n = number_of(id, &line.kind, (&mut skipped, &mut next, &mut lost))?;
        let rule = |why: String| LoadError::Rule { log: id, n, why };
        let lost_there = |at: NonZeroU64| is_lost(&lost, at);
        if line.p != id {
            return Err(rule(foreign(id, line.p)));
        }
        if ended.is_some() {
            return Err(rule("a line after the log's end".to_owned()));
        }
        // A line kept: `usable` finds it from the log's blobs.
        let kept = cuts == Cuts::Kept || lacks.is_some() && !parts.any_root();
        if let (Some(hash), false) = (blobs.first_bad(&line.kind, &typed, &rule)?, kept) {
            return Err(rule(format!(
                "the line names the blob {hash}, which its store does not hold whole"
            )));
        }
        let thread = match line.th {
            Origin::Thread(thread) => thread,
            Origin::Finalizer => {
                if let Some(exit) = finalizer_line(&line.kind).map_err(rule)? {
                    ended = Some(exit);
                }
                numbered.push(Numbered { n, line });
                continue;
            }
        };
        if stopped {
            return Err(rule("a line after recording stopped".to_owned()));
        }
        if is_process_line(&line.kind, n, thread).map_err(rule)? {
            numbered.push(Numbered { n, line });
            continue;
        }
        // Lines lost before this one, its own gap's included.
        let gapped = !lost.is_empty();
        (spans.line(thread, (n, &line), &lost)).map_err(rule)?;
        queues.line((n, thread), &line.kind, lost.len());
        match &line.kind {
            Kind::Thread(start) => {
                threads.number(thread, gapped).map_err(rule)?;
                parts.thread(thread, start);
            }
            Kind::Gap(_) | Kind::Stopped(_) => {
                // Lines lost before this gap, not counting its own.
                threads.named = None;
                let earlier = lost.len() > usize::from(matches!(line.kind, Kind::Gap(_)));
                if !threads.may_end_or_gap(thread, earlier) {
                    return Err(rule(format!(
                        "thread {} writes a {} line, though it is neither numbered nor next",
                        thread.0,
                        line.kind.name()
                    )));
                }
                stopped = matches!(line.kind, Kind::Stopped(_));
            }
            Kind::Call(call) => {
                let seen = threads.writer(thread, gapped).map_err(rule)?;
                refuse_unknown(&call.args, &given, gapped).map_err(rule)?;
                seen.open.insert(n);
            }
            Kind::Answer(answer) => {
                let seen = threads.writer(thread, gapped).map_err(rule)?;
                if !seen.open.remove(&answer.call) && !lost_there(answer.call) {
                    return Err(rule(format!(
                        "an answer to line {}, which is no call of this thread awaiting one",
                        answer.call
                    )));
                }
                given.receive(objects_in(&answer.result)).map_err(rule)?;
            }
            Kind::Typed(Typed(call)) => {
                refuse_unknown_ids(&call.objects(), &given, gapped).map_err(rule)?;
                given.receive(call.gives()).map_err(rule)?;
                threads.writer(thread, gapped).map_err(rule)?.open.insert(n);
                typed.insert(n, call.clone());
            }
            Kind::Returned(returned) => {
                let open = &mut threads.writer(thread, gapped).map_err(rule)?.open;
                let answered = typed_answer(returned, &mut typed, open, lost_there(returned.call));
                given.receive(answered.map_err(rule)?).map_err(rule)?;
            }
            Kind::Copy(_) | Kind::Delivered(_) | Kind::Release(_) => {
                threads.writer(thread, gapped).map_err(rule)?;
                object_line(&line.kind, &mut given, gapped).map_err(rule)?;
            }
            Kind::Take(Take::Line(stamp)) => {
                threads.writer(thread, gapped).map_err(rule)?;
                if !queues.take(*stamp).map_err(rule)? && !lost_there(*stamp) {
                    return Err(rule(format!(
                        "a take of line {stamp}, which is no send or receive line"
                    )));
                }
            }
            Kind::Send(_)
            | Kind::Receive(_)
            | Kind::Take(
                Take::Key { .. } | Take::Pass { .. } | Take::Off { .. } | Take::Timer { .. },
            )
            | Kind::Refused(_)
            | Kind::Unwritten(_)
            | Kind::Halt(_)
            | Kind::Due(_)
            | Kind::Ended(_)
            | Kind::Over(_)
            | Kind::Panic(_)
            | Kind::Key(_)
            | Kind::Speech(_)
            | Kind::Synth(_)
            | Kind::Device(_)
            | Kind::Pass(_) => {
                threads.writer(thread, gapped).map_err(rule)?;
            }
            Kind::Clock(clock) => threads.reads(thread, gapped, clock.us).map_err(rule)?,
            Kind::Checkpoint(checkpoint) => {
                threads.writer(thread, gapped).map_err(rule)?;
                let known = |root: &NonZeroU64| parts.roots(*root) || lost_there(*root);
                if checkpoint.part.root().is_some_and(|root| !known(&root)) {
                    return Err(rule("a part of a line that is no root part".to_owned()));
                }
                if let Part::Root { threads: named, .. } = &checkpoint.part {
                    threads.named = u32::try_from(named.len()).ok();
                }
                let highest = threads.highest;
                parts
                    .part((n, thread), checkpoint, &given, highest)
                    .map_err(rule)?;
            }
            // The guardian writes the exits it learns; Core's shell reads
            // its readers' through its recorded process calls instead.
            Kind::Generation(_) | Kind::Exit(_) => {
                if id != LogId::Guardian {
                    return Err(rule(only_the_guardian(&line.kind)));
                }
                threads.writer(thread, gapped).map_err(rule)?;
            }
            Kind::Process(_) | Kind::Cut(_) | Kind::End(_) => {
                return Err(rule(format!(
                    "a thread wrote a {} line, which only the finalizing writes",
                    line.kind.name()
                )));
            }
        }
        numbered.push(Numbered { n, line });
    }
    (parts.finish(&given)).map_err(|(n, why)| LoadError::Rule { log: id, n, why })?;
    let ending = ended.map_or(Ending::Unfinalized, |exit| Ending::Finalized { exit });
    Ok(Log {
        id,
        header,
        lacks,
        lines: numbered,
        ending,
        blobs: blobs.good,
    })
}

/// Why a line of the process `p` is refused in `id`'s log.
pub(super) fn foreign(id: LogId, p: LogId) -> String {
    format!("a line of {p} in {id}'s log")
}

/// Why `kind`, a kind that only the guardian writes, is refused.
fn only_the_guardian(kind: &Kind) -> String {
    format!("a {} line, which only the guardian writes", kind.name())
}

/// A line the finalizing wrote: `cut`, or `end` with its exit; any other
/// kind is refused, since only a process writes it.
fn finalizer_line(kind: &Kind) -> Result<Option<Exit>, String> {
    match kind {
        Kind::Cut(_) => Ok(None),
        Kind::End(end) => Ok(Some(end.exit)),
        Kind::Process(_)
        | Kind::Thread(_)
        | Kind::Call(_)
        | Kind::Answer(_)
        | Kind::Release(_)
        | Kind::Send(_)
        | Kind::Take(_)
        | Kind::Receive(_)
        | Kind::Clock(_)
        | Kind::Refused(_)
        | Kind::Unwritten(_)
        | Kind::Halt(_)
        | Kind::Due(_)
        | Kind::Ended(_)
        | Kind::Over(_)
        | Kind::Panic(_)
        | Kind::Gap(_)
        | Kind::Stopped(_)
        | Kind::Key(_)
        | Kind::Speech(_)
        | Kind::Synth(_)
        | Kind::Device(_)
        | Kind::Pass(_)
        | Kind::Generation(_)
        | Kind::Exit(_)
        | Kind::Typed(_)
        | Kind::Returned(_)
        | Kind::Copy(_)
        | Kind::Delivered(_)
        | Kind::Checkpoint(_) => Err(format!(
            "the finalizing wrote a {} line, which only a process writes",
            kind.name()
        )),
    }
}

/// Whether line `n` of `thread`, of `kind`, is the process's line: refused
/// when the process's line is not the log's first, written by its first
/// thread, or the first line is another.
fn is_process_line(kind: &Kind, n: NonZeroU64, thread: ThreadNo) -> Result<bool, String> {
    match (kind, n == NonZeroU64::MIN) {
        (Kind::Process(_), true) if thread.0 != NonZeroU32::MIN => {
            Err("the process's line is not its first thread's".to_owned())
        }
        (Kind::Process(_), true) => Ok(true),
        (Kind::Process(_), false) => Err("a second process line".to_owned()),
        (_, true) => Err("the log does not begin with its process line".to_owned()),
        (_, false) => Ok(false),
    }
}

/// The objects a typed call's answer `returned` gives, its call taken
/// from `typed`, the typed calls awaiting an answer, so that the answer is
/// read as its call's answer type: refused when it answers no call of its
/// thread awaiting one, unless that call's line was `lost`, or when it is
/// not of its call's answer type.
fn typed_answer(
    returned: &Returned,
    typed: &mut BTreeMap<NonZeroU64, Call>,
    open: &mut BTreeSet<NonZeroU64>,
    lost: bool,
) -> Result<Vec<ObjectId>, String> {
    let call = typed.remove(&returned.call);
    if !open.remove(&returned.call) && !lost {
        return Err(format!(
            "an answer to line {}, which is no call of this thread awaiting one",
            returned.call
        ));
    }
    let Some(call) = call else {
        return Ok(Vec::new());
    };
    call.answered(&returned.answer)
        .map_err(|error| unread_answer(returned.call, &error))
}

/// Why an answer to the call at line `call` is refused: its call's answer
/// type does not read it, as `error` says.
pub(super) fn unread_answer(call: NonZeroU64, error: &serde_json::Error) -> String {
    format!("an answer to line {call} that its call's answer type does not read: {error}")
}

/// Refuses an object in `args` that no earlier answer or callback gave,
/// unless lines were lost before.
fn refuse_unknown(args: &[Raw], given: &Given, gapped: bool) -> Result<(), String> {
    let used: Vec<ObjectId> = args.iter().flat_map(objects_in).collect();
    refuse_unknown_ids(&used, given, gapped)
}

/// A `release` line, refused when it releases a reference no line gave to
/// its object; a `copy` line, refused when it copies an object no line gave
/// or is numbered as another reference, and giving its own; or
/// a `delivered` line, refused when no line gave its registration's id, which
/// the registration's call holds, and giving the objects its callback mints,
/// such as a UI Automation sender.
fn object_line(kind: &Kind, given: &mut Given, gapped: bool) -> Result<(), String> {
    if let Kind::Copy(copied) = kind {
        refuse_unknown_ids(&[copied.object], given, gapped)?;
        if given.copy(*copied) {
            Ok(())
        } else {
            let reference = copied.reference;
            Err(format!(
                "a copy numbered {reference}, as another reference is"
            ))
        }
    } else if let Kind::Delivered(delivered) = kind {
        if !gapped && !given.holds(delivered.to) {
            return Err(format!(
                "a delivery to {}, which no registration's call gave",
                delivered.to
            ));
        }
        given.receive(delivered.callback.objects())
    } else if let Kind::Release(release) = kind {
        if gapped || given.gave(*release) {
            Ok(())
        } else {
            let Release { reference, object } = release;
            Err(format!(
                "a release of {object} by its reference {reference}, which no line gave"
            ))
        }
    } else {
        // The loader passes only those three kinds.
        Err(format!("a {} line is no object's line", kind.name()))
    }
}

/// Refuses an object of `used` that no earlier answer or callback gave, unless lines were lost before.
fn refuse_unknown_ids(used: &[ObjectId], given: &Given, gapped: bool) -> Result<(), String> {
    if gapped {
        return Ok(());
    }
    used.iter()
        .find(|object| !given.holds(**object))
        .map_or(Ok(()), |object| {
            Err(format!(
                "a call on {object}, which no answer or callback gave"
            ))
        })
}

/// Every object `raw` names.
fn objects_in(raw: &Raw) -> Vec<ObjectId> {
    match raw {
        Raw::Object(object) => vec![*object],
        Raw::Variant(answer) => objects_in(&answer.v),
        Raw::Operand(operand) => objects_in(&operand.v),
        Raw::List(items) => items.iter().flat_map(objects_in).collect(),
        Raw::Int(_)
        | Raw::Uint(_)
        | Raw::Float(_)
        | Raw::Bool(_)
        | Raw::Str(_)
        | Raw::Hresult(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized => Vec::new(),
    }
}
