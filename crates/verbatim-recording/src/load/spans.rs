//! Each thread's lines held to its spans (`docs/design/complete-recordings.md`,
//! "Spans"): an opener begins each and one line closes it, callbacks lie
//! inside their calls, and nothing but its thread's end follows an `over`.
//! A log may end inside a span. A span begun before the lines the log holds,
//! at a thread's first held line or after lines lost, is taken as it is
//! up to its thread's next opener, since what began it is not held.

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use verbatim_windows_calls::api::Callback;

use crate::ids::ThreadNo;
use crate::line::{Delivered, Kind, Line, Over, Refusal, Sent, StopWhy, Take, Unwritten};
use crate::threads;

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

/// Where a thread's span is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Turn {
    /// Its opener is the thread's last line, but for what may come anywhere.
    Opened(Opener),
    /// Past that, or before the thread's first.
    #[default]
    Going,
}

/// What a span began with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opener {
    /// The thread's own timer, whose due is stepped as it.
    Timer,
    /// A callback.
    Callback,
    /// Any other input, opened at this time.
    Input(u64),
}

/// What a thread did last of what a quit is held to.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Ran {
    /// Neither of these.
    #[default]
    Nothing,
    /// It opened an input.
    Opened,
    /// It panicked since its last opener.
    Panicked,
}

/// One thread's spans so far.
#[derive(Default)]
struct Thread {
    /// Whether its name is one of a loop that writes an `over` before its
    /// reader quits.
    ends: bool,
    /// Whether its span began before a line the log holds.
    before: bool,
    ran: Ran,
    inside: Vec<Frame>,
    turn: Turn,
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

    /// Begins a span with `opener`.
    fn open(&mut self, opener: Opener) -> Result<(), String> {
        self.outside("an input")?;
        self.before = false;
        self.ran = Ran::Opened;
        self.turn = Turn::Opened(opener);
        Ok(())
    }

    /// Takes the callback of line `n`.
    fn delivered(&mut self, n: NonZeroU64, delivered: &Delivered) -> Result<(), String> {
        let Some(call) = delivered.inside else {
            self.open(Opener::Callback)?;
            self.inside.push(match delivered.callback {
                Callback::Msaa(_) => Frame::Closed(n),
                Callback::Uia(_) => Frame::Windows(n),
            });
            return Ok(());
        };
        self.inside_call(call, "a callback inside")?;
        self.inside.push(Frame::Closed(n));
        self.turn = Turn::Opened(Opener::Callback);
        Ok(())
    }

    /// Holds that the thread is inside the call at `call`, as `what` says.
    fn inside_call(&mut self, call: NonZeroU64, what: &str) -> Result<(), String> {
        self.settle();
        if self.inside.last() == Some(&Frame::Call(call)) {
            return Ok(());
        }
        if !self.before {
            return Err(format!(
                "{what} line {call}, which is not the call its thread is in"
            ));
        }
        self.inside = vec![Frame::Call(call)];
        Ok(())
    }

    /// Whether a line of `kind` may follow its `over`.
    fn after(over: &Over, kind: &Kind) -> bool {
        match kind {
            Kind::Release(_) | Kind::Copy(_) | Kind::Panic(_) | Kind::Gap(_) | Kind::Stopped(_) => {
                true
            }
            Kind::Send(Sent::Hand { route, .. }) => route.outside() || over.goes_on(),
            Kind::Take(_) => matches!(over, Over::Exit(_)),
            // Core tells of its farewell's sound as it leaves.
            Kind::Typed(_) | Kind::Returned(_) | Kind::Speech(_) => over.goes_on(),
            Kind::Process(_)
            | Kind::Thread(_)
            | Kind::Call(_)
            | Kind::Answer(_)
            | Kind::Send(Sent::Pipe(_))
            | Kind::Receive(_)
            | Kind::Clock(_)
            | Kind::Cut(_)
            | Kind::End(_)
            | Kind::Key(_)
            | Kind::Synth(_)
            | Kind::Device(_)
            | Kind::Pass(_)
            | Kind::Generation(_)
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
    fn line(&mut self, n: NonZeroU64, line: &Line) -> Result<(), String> {
        let kind = &line.kind;
        if let Some(over) = &self.over
            && !Self::after(over, kind)
        {
            return Err(format!(
                "a {} line of a thread whose loop is over",
                kind.name()
            ));
        }
        let turn = std::mem::take(&mut self.turn);
        match kind {
            Kind::Thread(start) => {
                self.ends = start.name.as_deref().is_some_and(|name| {
                    name == threads::REGISTRATIONS
                        || name == threads::EVENTS
                        || threads::worker_number(name).is_some()
                });
            }
            Kind::Take(Take::Timer { due }) => {
                if *due > line.t {
                    return Err(format!("a timer taken before its due, {due}"));
                }
                self.open(Opener::Timer)?;
            }
            Kind::Take(_)
            | Kind::Receive(_)
            | Kind::Halt(_)
            | Kind::Unwritten(Unwritten::Completing { .. }) => self.open(Opener::Input(line.t))?,
            Kind::Delivered(delivered) => self.delivered(n, delivered)?,
            Kind::Due(due) => match turn {
                Turn::Opened(Opener::Input(at)) if due.at <= at => {}
                Turn::Going if self.before => {}
                Turn::Opened(_) | Turn::Going => {
                    return Err(format!(
                        "a due of {} that no input just opened had passed",
                        due.at
                    ));
                }
            },
            Kind::Refused(refused) => match (refused.why, turn) {
                (Refusal::Abandoned, _)
                | (Refusal::InUse | Refusal::NoApartment, Turn::Opened(Opener::Callback)) => {}
                (Refusal::InUse | Refusal::NoApartment, _) if self.before => {}
                (why @ (Refusal::InUse | Refusal::NoApartment), _) => {
                    return Err(format!("{why:?} refuses an event not just delivered"));
                }
            },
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
                self.inside_call(returned.call, "an answer to")?;
                self.inside.pop();
            }
            Kind::Ended(ended) => {
                self.settle();
                let innermost = self.inside.pop();
                if innermost != Some(Frame::Windows(ended.delivered)) && !self.before {
                    return Err(format!(
                        "the end of the callback at line {}, which its thread is not in",
                        ended.delivered
                    ));
                }
            }
            Kind::Over(over) => {
                self.outside("its loop's end")?;
                self.over = Some(over.clone());
            }
            Kind::Panic(_) => {
                // It leaves the innermost callback, whose catch goes on in
                // what that ran inside, or the turn.
                let callback = |frame: &Frame| !matches!(frame, Frame::Call(_));
                let kept = self.inside.iter().rposition(callback).unwrap_or(0);
                self.inside.truncate(kept);
                self.ran = Ran::Panicked;
            }
            Kind::Send(Sent::Hand { route, .. }) if route.outside() => self.turn = turn,
            Kind::Release(_) => self.turn = turn,
            Kind::Process(_)
            | Kind::Call(_)
            | Kind::Answer(_)
            | Kind::Send(_)
            | Kind::Clock(_)
            | Kind::Gap(_)
            | Kind::Stopped(_)
            | Kind::Cut(_)
            | Kind::End(_)
            | Kind::Key(_)
            | Kind::Speech(_)
            | Kind::Synth(_)
            | Kind::Device(_)
            | Kind::Pass(_)
            | Kind::Generation(_)
            | Kind::Exit(_)
            | Kind::Copy(_)
            | Kind::Unwritten(Unwritten::Sending { .. })
            | Kind::Checkpoint(_) => {}
        }
        Ok(())
    }
}

/// Every thread's spans in a log.
#[derive(Default)]
pub(super) struct Spans {
    threads: BTreeMap<ThreadNo, Thread>,
    /// How many stretches of lines were lost so far.
    losses: usize,
}

impl Spans {
    /// Takes line `n` of `thread`, `line`, before which `losses` stretches of
    /// lines were lost.
    ///
    /// # Errors
    ///
    /// The rule of the spans it breaks.
    pub(super) fn line(
        &mut self,
        thread: ThreadNo,
        (n, line): (NonZeroU64, &Line),
        losses: usize,
    ) -> Result<(), String> {
        if losses > self.losses {
            self.losses = losses;
            for seen in self.threads.values_mut() {
                seen.before = true;
                seen.turn = Turn::Going;
            }
        }
        let own = self.threads.entry(thread).or_insert_with(|| Thread {
            before: losses > 0,
            ..Thread::default()
        });
        own.line(n, line)?;
        if let Kind::Stopped(stopped) = &line.kind
            && stopped.why == StopWhy::Quit
        {
            self.quit(thread)?;
        }
        Ok(())
    }

    /// Holds a quit, whose `stopped` line `thread` wrote, to the ends of the
    /// loops: that thread's own, and, after a reader's clean end, each of its
    /// other threads', but one that panicked, whose reader keeps what it held.
    fn quit(&self, thread: ThreadNo) -> Result<(), String> {
        let Some(own) = self.threads.get(&thread) else {
            return Ok(());
        };
        if own.ran != Ran::Nothing && own.over.is_none() && !own.before {
            return Err("a quit by a thread whose loop has no `over` line".to_owned());
        }
        if !matches!(own.over, Some(Over::Reader { .. })) {
            return Ok(());
        }
        let left = self.threads.iter().find(|(_, other)| {
            other.ends && other.over.is_none() && !other.before && other.ran != Ran::Panicked
        });
        left.map_or(Ok(()), |(other, _)| {
            Err(format!(
                "a reader's quit before thread {}'s loop was over",
                other.0
            ))
        })
    }
}
