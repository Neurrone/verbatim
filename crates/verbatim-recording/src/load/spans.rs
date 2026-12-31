//! Each thread's lines held to its spans (`books/dev/src/explanation/design/replay.md`,
//! "Spans"): an opener begins each and one line closes it, callbacks lie
//! inside their calls, and nothing but its thread's end follows an `over`.
//! A log may end inside a span, or a release: a release is no part of one, and its
//! end is held only to have begun on its thread. A span begun before the lines the log holds,
//! at a thread's first held line or after lines lost, is taken as it is
//! up to its thread's next opener, since what began it is not held.

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use crate::ids::ThreadNo;
use crate::line::{Delivered, Kind, Line, Over, Released, Sent, Typed};

/// Something a thread is inside, the innermost last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Frame {
    /// The typed call of this line, not yet answered.
    Call(NonZeroU64),
    /// The callback of this `delivered` line, inside a call or run by a loop
    /// of Verbatim's: the next callback, or the call's answer, closes it.
    Closed(NonZeroU64),
    /// The callback of this `delivered` line, inside no call, on a thread of
    /// Windows': only its `ended` line closes it, or a panic.
    Windows(NonZeroU64),
}

impl Frame {
    /// Its line.
    const fn at(self) -> NonZeroU64 {
        match self {
            Self::Call(at) | Self::Closed(at) | Self::Windows(at) => at,
        }
    }
}

/// One thread's spans so far.
#[derive(Default)]
struct Thread {
    /// Whether its span began before a line the log holds.
    before: bool,
    inside: Vec<Frame>,
    /// The `release` lines of the releases it is in, the innermost last: releasing
    /// a registration drops its sink, which may hold objects itself.
    releasing: Vec<NonZeroU64>,
    over: Option<Over>,
}

impl Thread {
    /// Leaves the callbacks that what comes next closes.
    fn settle(&mut self) {
        while matches!(self.inside.last(), Some(Frame::Closed(_))) {
            self.inside.pop();
        }
    }

    /// Refuses to go on inside something, as `what` would, unless its span
    /// began before a line the log holds.
    fn outside(&mut self, what: &str) -> Result<(), String> {
        self.settle();
        let open = self.inside.last().copied();
        if self.before {
            self.inside.clear();
            return Ok(());
        }
        match open {
            None => Ok(()),
            Some(Frame::Call(call)) => Err(format!(
                "{what} on a thread whose call at line {call} has no answer"
            )),
            Some(Frame::Windows(at) | Frame::Closed(at)) => Err(format!(
                "{what} on a thread whose callback at line {at} has no `ended` line"
            )),
        }
    }

    /// Begins a span.
    fn open(&mut self) -> Result<(), String> {
        self.outside("an input")?;
        self.before = false;
        Ok(())
    }

    /// Whether the thread is inside `frame`, which is then its innermost. Past
    /// lines lost it may be where another is: `frame`'s line was `lost`, or what
    /// closed those inside it was. What began before `frame` stays open.
    fn is_inside(&mut self, frame: Frame, lost: Lost) -> bool {
        self.settle();
        if self.inside.last() == Some(&frame) {
            return true;
        }
        let may = self.before && (is_lost(lost, frame.at()) || self.inside.contains(&frame));
        if may {
            self.inside.retain(|open| open.at() < frame.at());
            self.inside.push(frame);
        }
        may
    }

    /// Takes the callback of line `n`, whose turn, where it opens one, has begun.
    fn delivered(
        &mut self,
        n: NonZeroU64,
        delivered: &Delivered,
        lost: Lost,
    ) -> Result<(), String> {
        let Some(call) = delivered.inside else {
            self.inside.push(if delivered.is_ended() {
                Frame::Windows(n)
            } else {
                Frame::Closed(n)
            });
            return Ok(());
        };
        self.inside_call(call, "a callback inside", lost)?;
        self.inside.push(Frame::Closed(n));
        Ok(())
    }

    /// Holds that the thread is inside the call at `call`, as `what` says.
    fn inside_call(&mut self, call: NonZeroU64, what: &str, lost: Lost) -> Result<(), String> {
        if self.is_inside(Frame::Call(call), lost) {
            Ok(())
        } else {
            Err(format!(
                "{what} line {call}, which is not the call its thread is in"
            ))
        }
    }

    /// Takes the end of a release, which closes those inside it that unwound.
    fn released(&mut self, release: NonZeroU64, lost: Lost) -> Result<(), String> {
        if let Some(at) = self.releasing.iter().rposition(|open| *open == release) {
            self.releasing.truncate(at);
        } else if !is_lost(lost, release) {
            return Err(format!(
                "the end of the release at line {release}, which its thread is not in"
            ));
        }
        Ok(())
    }

    /// Whether a line of `kind` may follow its `over`.
    fn after(over: &Over, kind: &Kind) -> bool {
        match kind {
            // An answer is held to its call.
            Kind::Returned(_)
            | Kind::Release(_)
            | Kind::Released(_)
            | Kind::Copy(_)
            | Kind::Panic(_)
            | Kind::Gap(_)
            | Kind::Stopped(_) => true,
            Kind::Send(Sent::Hand { route, .. }) => route.outside() || over.goes_on(),
            Kind::Take(_) => matches!(over, Over::Exit),
            // Core tells of its farewell's sound as it leaves.
            Kind::Typed(Typed(call)) => call.is_outside() || over.goes_on(),
            Kind::Speech(_) => over.goes_on(),
            Kind::Process(_)
            | Kind::Thread(_)
            | Kind::Send(Sent::Pipe(_))
            | Kind::Receive(_)
            | Kind::Clock(_)
            | Kind::Cut(_)
            | Kind::End(_)
            | Kind::Key(_)
            | Kind::Device(_)
            | Kind::Pass(_)
            | Kind::Generation(_)
            | Kind::Guardian(_)
            | Kind::Exit(_)
            | Kind::Delivered(_)
            | Kind::Refused(_)
            | Kind::Unwritten(_)
            | Kind::Checkpoint(_)
            | Kind::Halt(_)
            | Kind::Due(_)
            | Kind::Ended(_)
            | Kind::Over(_) => false,
        }
    }

    /// Takes line `n`, `line`.
    fn line(&mut self, n: NonZeroU64, line: &Line, lost: Lost) -> Result<(), String> {
        let kind = &line.kind;
        if let Some(over) = &self.over
            && !Self::after(over, kind)
        {
            return Err(format!(
                "a {} line of a thread whose loop is over",
                kind.name()
            ));
        }
        if kind.opens_a_turn() {
            self.open()?;
        }
        match kind {
            Kind::Delivered(delivered) => self.delivered(n, delivered, lost)?,
            Kind::Typed(_) => {
                if let Some(Frame::Call(open)) = self.inside.last()
                    && !self.before
                {
                    return Err(format!(
                        "a call inside the call at line {open}, and in no callback of its"
                    ));
                }
                self.inside.push(Frame::Call(n));
            }
            Kind::Returned(returned) => {
                self.inside_call(returned.call, "an answer to", lost)?;
                self.inside.pop();
            }
            Kind::Ended(ended) => {
                if !self.is_inside(Frame::Windows(ended.delivered), lost) {
                    return Err(format!(
                        "the end of the callback at line {}, which its thread is not in",
                        ended.delivered
                    ));
                }
                self.inside.pop();
            }
            Kind::Over(over) => {
                self.outside("its loop's end")?;
                self.over = Some(over.clone());
            }
            Kind::Panic(panic) => {
                // It leaves the callback its input line is, whose catch goes on
                // in what that ran inside, or the turn, where it is that one's.
                let left = self.inside.iter().position(|frame| match frame {
                    Frame::Call(_) => false,
                    Frame::Closed(at) | Frame::Windows(at) => Some(*at) == panic.input,
                });
                // Past lines lost, that callback's may be among them: what began
                // before it stays open.
                let lost = panic.input.filter(|at| is_lost(lost, *at));
                let left = left.or_else(|| {
                    let before = |frame: &Frame| Some(frame.at()) < lost;
                    lost.map(|_| self.inside.partition_point(before))
                });
                self.inside.truncate(left.unwrap_or(0));
            }
            Kind::Release(_) => self.releasing.push(n),
            Kind::Released(Released(release)) => self.released(*release, lost)?,
            // Its thread's first line, so nothing of the thread's was lost.
            Kind::Thread(_) => self.before = false,
            Kind::Process(_)
            | Kind::Take(_)
            | Kind::Receive(_)
            | Kind::Halt(_)
            | Kind::Send(_)
            | Kind::Refused(_)
            | Kind::Due(_)
            | Kind::Clock(_)
            | Kind::Gap(_)
            | Kind::Stopped(_)
            | Kind::Cut(_)
            | Kind::End(_)
            | Kind::Key(_)
            | Kind::Speech(_)
            | Kind::Device(_)
            | Kind::Pass(_)
            | Kind::Generation(_)
            | Kind::Guardian(_)
            | Kind::Exit(_)
            | Kind::Copy(_)
            | Kind::Unwritten(_)
            | Kind::Checkpoint(_) => {}
        }
        Ok(())
    }
}

/// The numbers of the lines lost so far, each stretch's first and the one past its
/// last.
type Lost<'a> = &'a [(NonZeroU64, NonZeroU64)];

/// Whether line `at` is one of those `lost`.
pub(super) fn is_lost(lost: Lost, at: NonZeroU64) -> bool {
    lost.iter().any(|&(from, to)| from <= at && at < to)
}

/// Every thread's spans in a log.
#[derive(Default)]
pub(super) struct Spans {
    threads: BTreeMap<ThreadNo, Thread>,
    /// How many stretches of lines were lost so far.
    losses: usize,
}

impl Spans {
    /// Takes line `n` of `thread`, `line`, before which those `lost` were.
    ///
    /// # Errors
    ///
    /// The rule of the spans it breaks.
    pub(super) fn line(
        &mut self,
        thread: ThreadNo,
        (n, line): (NonZeroU64, &Line),
        lost: Lost,
    ) -> Result<(), String> {
        if lost.len() > self.losses {
            self.losses = lost.len();
            for seen in self.threads.values_mut() {
                seen.before = true;
            }
        }
        let own = self.threads.entry(thread).or_insert_with(|| Thread {
            before: !lost.is_empty(),
            ..Thread::default()
        });
        own.line(n, line, lost)
    }
}
