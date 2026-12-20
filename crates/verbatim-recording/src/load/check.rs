//! What a log's lines must be in, line by line: their threads, their calls'
//! answers, their takes, and the objects they name.

use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU32, NonZeroU64};

use verbatim_windows_calls::api::Call;

use super::blobs::{BlobSource, Blobs, cut_at};
use super::parts::Parts;
use super::{Cuts, Ending, LoadError, Log, Numbered, Overwritten, Span};
use crate::ids::{LogId, ObjectId, ThreadNo};
use crate::line::{Exit, Header, Kind, Line, Origin, Returned, Sent, Take, Typed};
use crate::raw::Raw;

/// What one thread has said so far, for the checks.
#[derive(Default)]
struct ThreadSeen {
    /// Its calls not yet answered, by line number.
    open: BTreeSet<NonZeroU64>,
}

/// The threads a log has numbered so far, for the checks.
#[derive(Default)]
struct Threads {
    /// Each thread seen, by its `thread` line or, after a gap, by a line
    /// of a thread whose `thread` line was lost.
    seen: BTreeMap<ThreadNo, ThreadSeen>,
    /// The greatest number seen.
    highest: Option<ThreadNo>,
}

impl Threads {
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
    /// with no `thread` line is one whose `thread` line was lost.
    fn writer(&mut self, thread: ThreadNo, gapped: bool) -> Result<&mut ThreadSeen, String> {
        if !self.seen.contains_key(&thread) {
            if !gapped {
                return Err(format!("thread {} writes before its thread line", thread.0));
            }
            self.highest = self.highest.max(Some(thread));
        }
        Ok(self.seen.entry(thread).or_default())
    }
}

/// Skips a dump's `overwritten` numbers where they begin, at `next`, and
/// counts them lost; none when they run past the last number.
fn skip(
    overwritten: &mut Option<Overwritten>,
    next: &mut NonZeroU64,
    lost: &mut Vec<(NonZeroU64, NonZeroU64)>,
) -> Option<()> {
    if let Some(skipped) = overwritten.take_if(|skipped| skipped.first == *next) {
        *next = next.checked_add(skipped.count.get())?;
        lost.push((skipped.first, *next));
    }
    Some(())
}

/// The number of a line of `kind` in `id`'s log, the next after a dump's
/// `overwritten` numbers and the lines its own `gap` counts, which go in
/// `lost`; `next` moves past it.
fn number_of(
    id: LogId,
    kind: &Kind,
    (overwritten, next, lost): (
        &mut Option<Overwritten>,
        &mut NonZeroU64,
        &mut Vec<(NonZeroU64, NonZeroU64)>,
    ),
) -> Result<NonZeroU64, LoadError> {
    let past = |at: NonZeroU64| LoadError::Rule {
        log: id,
        n: at,
        why: "the line is numbered past the last number".to_owned(),
    };
    skip(overwritten, next, lost).ok_or_else(|| past(*next))?;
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

/// Numbers `lines` as `id`'s process numbered them, and holds them to the
/// format's rules; a dump's window's overwritten numbers ([`Span`]) are
/// skipped where they begin, and counted lost as a `gap`'s are. With it
/// come the numbers of the lines that name a blob the store does not hold
/// whole, which only [`Cuts::Listed`] keeps.
pub(super) fn check(
    id: LogId,
    header: Header,
    lines: Vec<Line>,
    torn: Option<NonZeroU64>,
    store: &dyn BlobSource,
    cuts: Cuts,
    span: Span,
) -> Result<(Log, Vec<NonZeroU64>), LoadError> {
    let mut overwritten = span.overwritten();
    let mut numbered = Vec::with_capacity(lines.len());
    let mut threads = Threads::default();
    let mut handed: BTreeSet<NonZeroU64> = BTreeSet::new();
    let mut lost: Vec<(NonZeroU64, NonZeroU64)> = Vec::new();
    let mut given: BTreeSet<ObjectId> = BTreeSet::new();
    let mut early = BTreeMap::new();
    let mut typed: BTreeMap<NonZeroU64, Call> = BTreeMap::new();
    let mut ended: Option<Exit> = None;
    let mut stopped = false;
    let mut next = NonZeroU64::MIN;
    let mut blobs = Blobs {
        store,
        good: BTreeMap::new(),
    };
    let mut unstored = None;
    let (mut unheld, mut parts) = (Vec::new(), Parts::default());
    let mut lines = lines.into_iter().zip(2_usize..);
    while let Some((line, place)) = lines.next() {
        let n = number_of(id, &line.kind, (&mut overwritten, &mut next, &mut lost))?;
        let rule = |why: String| LoadError::Rule { log: id, n, why };
        let lost_there = |at: NonZeroU64| lost.iter().any(|&(from, to)| from <= at && at < to);
        if line.p != id {
            return Err(rule(format!("a line of {} in {id}'s log", line.p)));
        }
        if ended.is_some() {
            return Err(rule("a line after the log's end".to_owned()));
        }
        if let Some(hash) = blobs.first_bad(&line.kind, &typed, &rule)? {
            if cuts == Cuts::Listed {
                unheld.push(n);
            } else {
                unstored = Some(cut_at(hash, cuts, (n, place), &mut lines).map_err(rule)?);
                break;
            }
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
        match &line.kind {
            Kind::Thread(start) => {
                threads.number(thread, gapped).map_err(rule)?;
                parts.thread(thread, start);
            }
            Kind::Gap(_) | Kind::Stopped(_) => {
                // Lines lost before this gap, not counting its own.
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
                give_objects(&answer.result, &mut given);
            }
            Kind::Typed(Typed(call)) => {
                refuse_unknown_ids(&call.objects(), &given, gapped).map_err(rule)?;
                threads.writer(thread, gapped).map_err(rule)?.open.insert(n);
                typed.insert(n, call.clone());
            }
            Kind::Returned(returned) => {
                let open = &mut threads.writer(thread, gapped).map_err(rule)?.open;
                let answered = typed_answer(returned, &mut typed, open, lost_there(returned.call));
                given.extend(answered.map_err(rule)?);
            }
            Kind::Copy(_) | Kind::Delivered(_) | Kind::Release(_) => {
                threads.writer(thread, gapped).map_err(rule)?;
                object_line(&line.kind, n, &mut given, &mut early, gapped).map_err(rule)?;
            }

            Kind::Send(Sent::Hand(_)) | Kind::Receive(_) => {
                threads.writer(thread, gapped).map_err(rule)?;
                handed.insert(n);
            }
            Kind::Take(Take::Line(stamp)) => {
                threads.writer(thread, gapped).map_err(rule)?;
                if !handed.contains(stamp) && !lost_there(*stamp) {
                    return Err(rule(format!(
                        "a take of line {stamp}, which is no send or receive line"
                    )));
                }
            }
            Kind::Send(Sent::Pipe(_))
            | Kind::Take(Take::Key { .. } | Take::Pass { .. } | Take::Off { .. })
            | Kind::Clock(_)
            | Kind::Due(_)
            | Kind::Refused(_)
            | Kind::Unwritten(_)
            | Kind::Panic(_)
            | Kind::Key(_)
            | Kind::Speech(_)
            | Kind::Synth(_)
            | Kind::Device(_)
            | Kind::Pass(_) => {
                threads.writer(thread, gapped).map_err(rule)?;
            }
            Kind::Checkpoint(checkpoint) => {
                threads.writer(thread, gapped).map_err(rule)?;
                let highest = threads.highest;
                parts
                    .part((n, thread), checkpoint, &given, highest)
                    .map_err(rule)?;
            }
            Kind::Generation(_) => {
                if id != LogId::Guardian {
                    return Err(rule(
                        "a generation line, which only the guardian writes".to_owned(),
                    ));
                }
                threads.writer(thread, gapped).map_err(rule)?;
            }
            // The guardian writes the exits it learns; Core's shell reads
            // its readers' through its recorded process calls instead.
            Kind::Exit(_) => {
                if id != LogId::Guardian {
                    return Err(rule(
                        "an exit line, which only the guardian writes".to_owned(),
                    ));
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
    refuse_early(id, (early, span), &given)?;
    (parts.finish(&given)).map_err(|(n, why)| LoadError::Rule { log: id, n, why })?;
    let ending = match (ended, unstored) {
        (Some(exit), _) => Ending::Finalized { exit },
        (None, Some(unstored)) => unstored,
        (None, None) => Ending::Unfinalized { torn },
    };
    let log = Log {
        id,
        header,
        lines: numbered,
        ending,
        blobs: blobs.good,
    };
    Ok((log, unheld))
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
        | Kind::Due(_)
        | Kind::Refused(_)
        | Kind::Unwritten(_)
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
fn refuse_unknown(args: &[Raw], given: &BTreeSet<ObjectId>, gapped: bool) -> Result<(), String> {
    let mut used = Vec::new();
    for arg in args {
        let mut each = BTreeSet::new();
        give_objects(arg, &mut each);
        used.extend(each);
    }
    refuse_unknown_ids(&used, given, gapped)
}

/// A `release` line, refused when it releases an id no line gave; a `copy`
/// line, refused when it copies an id no line gave, and giving its own; or
/// a `delivered` line at `n`, giving the objects its callback
/// mints, such as a UI Automation sender, whose registration's id, when no
/// line gave it yet, is kept in `early` for the log's end to check.
fn object_line(
    kind: &Kind,
    n: NonZeroU64,
    given: &mut BTreeSet<ObjectId>,
    early: &mut BTreeMap<ObjectId, NonZeroU64>,
    gapped: bool,
) -> Result<(), String> {
    if let Kind::Copy(copied) = kind {
        refuse_unknown_ids(&[copied.of], given, gapped)?;
        given.insert(copied.object);
        Ok(())
    } else if let Kind::Delivered(delivered) = kind {
        if !gapped && !given.contains(&delivered.to) {
            early.entry(delivered.to).or_insert(n);
        }
        given.extend(delivered.callback.objects());
        Ok(())
    } else if let Kind::Release(release) = kind {
        if gapped || given.contains(&release.object) {
            Ok(())
        } else {
            let object = release.object;
            Err(format!(
                "a release of {object}, which no answer or callback gave"
            ))
        }
    } else {
        // The loader passes only those three kinds.
        Err(format!("a {} line is no object's line", kind.name()))
    }
}

/// Refuses a delivery of `early`, each written before an answer gave its
/// registration's id, whose id no line of the log gave: a handler's id is
/// minted before its call, so Windows may invoke it before the call
/// returns. A dump's window, whose `span` stops where the copy did, keeps
/// every one.
fn refuse_early(
    log: LogId,
    (early, span): (BTreeMap<ObjectId, NonZeroU64>, Span),
    given: &BTreeSet<ObjectId>,
) -> Result<(), LoadError> {
    if span != Span::Whole {
        return Ok(());
    }
    match early.into_iter().find(|(to, _)| !given.contains(to)) {
        Some((to, n)) => Err(LoadError::Rule {
            log,
            n,
            why: format!("a delivery to {to}, which no answer or callback gave"),
        }),
        None => Ok(()),
    }
}

/// Refuses an object of `used` that no earlier answer, callback or copy
/// gave, unless lines were lost before.
fn refuse_unknown_ids(
    used: &[ObjectId],
    given: &BTreeSet<ObjectId>,
    gapped: bool,
) -> Result<(), String> {
    if gapped {
        return Ok(());
    }
    used.iter()
        .find(|object| !given.contains(object))
        .map_or(Ok(()), |object| {
            Err(format!(
                "a call on {object}, which no answer or callback gave"
            ))
        })
}

/// Adds every object `raw` names to `given`.
fn give_objects(raw: &Raw, given: &mut BTreeSet<ObjectId>) {
    match raw {
        Raw::Object(object) => {
            given.insert(*object);
        }
        Raw::Variant(answer) => give_objects(&answer.v, given),
        Raw::Operand(operand) => give_objects(&operand.v, given),
        Raw::List(items) => {
            for item in items {
                give_objects(item, given);
            }
        }
        Raw::Int(_)
        | Raw::Uint(_)
        | Raw::Float(_)
        | Raw::Bool(_)
        | Raw::Str(_)
        | Raw::Hresult(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized => {}
    }
}
