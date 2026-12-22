//! The one way from replayed code to a recorded line
//! (`docs/design/complete-recordings.md`, "The types"). A [`Cursor`] stands in
//! one thread's log and gives its next line, as the kind its caller asks for.
//! It has no peek, no index and no way to another thread's lines.
//!
//! - A next line of another kind, or with other content where the content must
//!   match, is a miss, listed once. The thread's replay is then over: whatever
//!   it asks for later is quietly missed, and none of its later turns is run.
//! - Where the thread's log ends, or its live turn panicked, what is asked for
//!   is a note.
//! - Three lines are written only where something happened: `refused`,
//!   `unwritten` and a panic. Asked for one of these, the cursor stays where
//!   another line is next, which what the replay does without it then asks for.

use std::cell::RefCell;
use std::io;
use std::num::NonZeroU64;
use std::rc::Rc;

use verbatim_recording::ids::{PipePlace, ThreadNo};
use verbatim_recording::line::{Json, Kind, Line, Over, Sent, Typed, Unwritten};
use verbatim_windows_calls::api::route::Route;
use verbatim_windows_calls::api::{Asked, Call, Refusal, Registration};
use verbatim_windows_calls::object::ObjectId;

use crate::caught::{self, Caught};
use crate::judge::{Judge, Lack};
use crate::recording::{Process, ReaderThread, Role, begins_turn};
use crate::starts::ThreadStart;

/// The line a thread's catch writes of a panic that wrote no line of its own,
/// since it was inside the recorder's lock.
#[derive(Clone, Debug)]
pub enum CatchLine {
    /// The hand-off of this item.
    Item(serde_json::Value),
    /// The end of its loop.
    Over(Over),
}

/// What a call's recorded one did next.
pub(super) enum Within {
    /// It ran the callback whose `delivered` line has this number.
    Calls(NonZeroU64),
    /// It returned this.
    Returned(Json),
}

/// Where the replay of one thread is in its log.
#[derive(Debug)]
pub(super) struct Cursor {
    process: Rc<Process>,
    judge: Rc<RefCell<Judge>>,
    role: Role,
    /// The places of its lines.
    lines: Vec<usize>,
    /// The index of its next line.
    at: usize,
    /// The number of the line that opened its span.
    opener: Option<u64>,
    /// How its thread's catch would tell of a panic of the work under way.
    catch: Option<CatchLine>,
    /// Whether the replay is past the panic that ended its live turn, until the
    /// thread's catch.
    unwinding: bool,
    /// Whether its replay is over: at a miss, or at its log's end.
    stopped: bool,
}

impl Cursor {
    /// The cursor of `thread`, at its first line that `start` has the replay
    /// run; none for a thread `process` has not.
    pub(super) fn new(
        (process, judge): (&Rc<Process>, &Rc<RefCell<Judge>>),
        thread: ThreadNo,
        start: ThreadStart,
    ) -> Option<Self> {
        let of = process.threads.get(&thread)?;
        let begins = |place: &usize| start.runs(*place) && process.begins_span(*place);
        let first = of.lines.iter().position(begins);
        Some(Self {
            process: Rc::clone(process),
            judge: Rc::clone(judge),
            role: of.role,
            at: first.unwrap_or(of.lines.len()),
            lines: of.lines.clone(),
            opener: None,
            catch: None,
            unwinding: false,
            // Nothing of its is run, or asked.
            stopped: first.is_none(),
        })
    }

    /// Whether its thread's replay is over.
    pub(super) const fn stopped(&self) -> bool {
        self.stopped
    }

    /// Ends its thread's replay at `what`, listed as a miss, if it goes on.
    pub(super) fn stop(&mut self, what: impl std::fmt::Display) {
        if !self.stopped {
            self.judge.borrow_mut().wrong(&self.process.id, what);
            self.stopped = true;
        }
    }

    /// Ends its thread's replay with nothing listed.
    pub(super) const fn leave(&mut self) {
        self.stopped = true;
    }

    /// Opens the span its line at `place` begins, and says whether it did: the
    /// one before it is closed, so a line left in that one is a miss.
    pub(super) fn open(&mut self, place: usize) -> bool {
        self.unwinding = false;
        self.catch = None;
        if self.stopped {
            return false;
        }
        let at = self.lines.binary_search(&place).ok();
        // Its thread's first line may be entered twice, for what the thread
        // does before its first input.
        let again = |at: usize| {
            let between = self.lines.get(at..self.at).unwrap_or_default();
            between
                .iter()
                .all(|place| self.kind(*place).is_some_and(passed))
        };
        let Some(at) = at.filter(|at| *at >= self.at || again(*at)) else {
            self.stop(format_args!("no line at place {place} to go on to"));
            return false;
        };
        while self.at < at {
            if self.closed() {
                continue;
            }
            let left = self.lines.get(self.at).copied().unwrap_or(place);
            self.left(left);
            return false;
        }
        self.at = self.at.max(at.saturating_add(1));
        self.opener = self.process.numbers.get(place).copied();
        true
    }

    /// Passes over the next line where it is one that no replayed code makes,
    /// or that closes the span: a part, its callback's `ended`, or its panic.
    fn closed(&mut self) -> bool {
        let kind = self.lines.get(self.at).and_then(|place| self.kind(*place));
        let closes = kind.is_some_and(|kind| {
            let ends = matches!(kind, Kind::Ended(ended)
                if Some(ended.delivered.get()) == self.opener);
            ends || matches!(kind, Kind::Panic(_)) || passed(kind)
        });
        self.at = self.at.saturating_add(usize::from(closes));
        closes
    }

    /// Lists the line at `place`, which the replay never made.
    fn left(&mut self, place: usize) {
        let named = self.process.describe(place);
        self.stop(format_args!(
            "a recorded line the replay never used: {named}"
        ));
    }

    /// Lists the hand-off at `place`, which its receiver took and this thread's
    /// replay did not make, unless its replay is over, where what it did not make
    /// follows from a miss listed already.
    pub(super) fn unmade(&mut self, place: usize) {
        if self.lines.get(self.at).is_some_and(|next| *next <= place) {
            self.left(place);
        }
    }

    /// Ends the thread's replay once every turn has run: nothing may be left but
    /// the end of a loop that no step of the replay's ends, a worker's, the
    /// registration thread's or the event thread's, whose channel closes. A thread
    /// that no replay runs owes only its acts.
    pub(super) fn finish(&mut self) {
        if self.stopped {
            return;
        }
        // A worker's own span, before its first input, holds only that Windows
        // refused it, which only a live thread learns and its root takes.
        let starts = matches!(self.role, Role::Reader(ReaderThread::Worker(_)));
        if starts && self.opener.is_none() {
            let begins = |place: &usize| self.kind(*place).is_some_and(begins_turn);
            let first = self.lines.iter().position(begins);
            self.at = self.at.max(first.unwrap_or(self.lines.len()));
        }
        let closes_itself = !matches!(self.role, Role::Core | Role::Reader(ReaderThread::Root));
        while let Some(place) = self.lines.get(self.at).copied() {
            let owed = self.role != Role::World
                || matches!(self.kind(place), Some(Kind::Typed(Typed(call))) if call.acts());
            if !owed {
                self.at = self.at.saturating_add(1);
                continue;
            }
            if self.closed() {
                continue;
            }
            if closes_itself && matches!(self.kind(place), Some(Kind::Over(_))) {
                self.at = self.at.saturating_add(1);
                continue;
            }
            return self.left(place);
        }
    }

    /// Goes past the callback whose live delivery panicked, by its `panic` line at
    /// `panic`: its event was dropped, and what it did before is not run again.
    pub(super) fn drop_callback(&mut self, panic: usize) {
        if !self.stopped
            && let Ok(at) = self.lines.binary_search(&panic)
        {
            self.at = self.at.max(at.saturating_add(1));
        }
    }

    fn kind(&self, place: usize) -> Option<&Kind> {
        self.process.lines.get(place).map(|line| &line.kind)
    }

    /// Its next line, those that no replayed code makes passed over but for a
    /// part, which is written only between two spans.
    fn ahead(&mut self) -> Option<(usize, Line)> {
        loop {
            let place = self.lines.get(self.at).copied()?;
            let line = self.process.lines.get(place)?;
            if !passed(&line.kind) || matches!(line.kind, Kind::Checkpoint(_)) {
                return Some((place, line.clone()));
            }
            self.at = self.at.saturating_add(1);
        }
    }

    /// The one operation: the next line, with its number, where `is` gives something of it. A line
    /// that `is` leaves is what the replay then lacks, `lack`.
    fn next<T>(
        &mut self,
        lack: impl FnOnce() -> Lack,
        is: impl FnOnce(NonZeroU64, &Kind) -> Option<T>,
    ) -> Option<T> {
        let found = self.look(lack, is)?;
        self.at = self.at.saturating_add(1);
        Some(found)
    }

    /// [`Cursor::next`], not yet moving on from the line.
    fn look<T>(
        &mut self,
        lack: impl FnOnce() -> Lack,
        is: impl FnOnce(NonZeroU64, &Kind) -> Option<T>,
    ) -> Option<T> {
        if self.stopped || self.unwinding {
            return None;
        }
        let Some((place, line)) = self.ahead() else {
            self.judge.borrow_mut().ends(&self.process.id, lack());
            self.stopped = true;
            return None;
        };
        if self.panicked(&line.kind) {
            self.judge.borrow_mut().ends(&self.process.id, lack());
            self.unwinding = true;
            return None;
        }
        let number = self.process.numbers.get(place);
        let number = number.and_then(|number| NonZeroU64::new(*number));
        let found = number.and_then(|number| is(number, &line.kind));
        if found.is_none() {
            let next = self.process.describe(place);
            self.stop(format_args!("{}, where the recording holds {next}", lack()));
        }
        found
    }

    /// The next line, where `is` gives something of it: one written only where
    /// something happened.
    fn optional<T>(&mut self, is: impl FnOnce(&Kind) -> Option<T>) -> Option<T> {
        if self.stopped || self.unwinding {
            return None;
        }
        let found = is(&self.ahead()?.1.kind)?;
        self.at = self.at.saturating_add(1);
        Some(found)
    }

    /// Whether a next line of this kind says that the live turn panicked.
    fn panicked(&self, kind: &Kind) -> bool {
        match (&self.catch, kind) {
            (_, Kind::Panic(_)) => true,
            (Some(CatchLine::Over(over)), Kind::Over(recorded)) => recorded == over,
            (Some(CatchLine::Item(item)), kind) => content(kind).as_ref() == Some(item),
            _ => false,
        }
    }

    /// The work under way is what a catch of its thread's contains, which tells
    /// of a panic that wrote no line by `catch`.
    pub(super) fn contain(&mut self, catch: CatchLine) {
        self.catch = Some(catch);
    }

    /// The contained work is over, by `caught`, a panic of the replay's own, if it
    /// had one: whether it unwound. It did where the live one panicked there, by
    /// the recording's word alone, and the replay's panic is held against the
    /// recorded one. A panic only the replay had is a miss.
    pub(super) fn unwound(&mut self, caught: Option<&Caught>) -> bool {
        self.unwinding = false;
        if !self.stopped
            && let Some((_, line)) = self.ahead()
            && self.panicked(&line.kind)
        {
            self.catch = None;
            if let Kind::Panic(recorded) = &line.kind {
                self.at = self.at.saturating_add(1);
                if let Some(differs) = caught.and_then(|caught| caught::differs(caught, recorded)) {
                    self.judge.borrow_mut().differs(&self.process.id, differs);
                }
            }
            return true;
        }
        self.catch = None;
        if let Some(caught) = caught {
            let _: Option<()> = self.next(|| caught.lack(), |_, _| None);
        }
        caught.is_some()
    }

    /// A call equal to `call`: its line's number.
    pub(super) fn call(&mut self, call: &Call) -> Option<NonZeroU64> {
        let lack = || Lack::Call(call.clone());
        self.next(lack, |number, kind| {
            matches!(kind, Kind::Typed(Typed(recorded)) if recorded == call).then_some(number)
        })
    }

    /// The id its next line, a call that registers what is `asked`, gives it,
    /// which [`Cursor::call`] is then asked for.
    pub(super) fn registering(&mut self, asked: &Asked) -> Option<ObjectId> {
        let lack = || Lack::Registration(asked.clone());
        self.look(lack, |_, kind| {
            if let Kind::Typed(Typed(Call::Registration(Registration::Sink { asked: of, id }))) =
                kind
                && of == asked
            {
                Some(*id)
            } else {
                None
            }
        })
    }

    /// What the call `asked`, at the line numbered `call`, did next.
    pub(super) fn within(&mut self, call: NonZeroU64, asked: &Call) -> Option<Within> {
        let lack = || Lack::Answer(asked.clone());
        self.next(lack, |number, kind| {
            if let Kind::Returned(returned) = kind
                && returned.call == call
            {
                Some(Within::Returned(returned.answer.clone()))
            } else if let Kind::Delivered(delivered) = kind
                && delivered.inside == Some(call)
            {
                Some(Within::Calls(number))
            } else {
                None
            }
        })
    }

    /// A read of the clock.
    pub(super) fn clock(&mut self) -> Option<u64> {
        self.next(
            || Lack::Clock,
            |_, kind| {
                if let Kind::Clock(clock) = kind {
                    Some(clock.us)
                } else {
                    None
                }
            },
        )
    }

    /// The step of a due, `due`, that had come: the value its line holds.
    pub(super) fn due(&mut self, due: u64) -> Option<u64> {
        self.next(
            || Lack::Due(due),
            |_, kind| {
                if let Kind::Due(due) = kind {
                    Some(due.at)
                } else {
                    None
                }
            },
        )
    }

    /// Why the gate refuses, or an event was dropped, where one is.
    pub(super) fn refusal(&mut self) -> Option<Refusal> {
        self.optional(|kind| {
            if let Kind::Refused(refused) = kind {
                Some(refused.why)
            } else {
                None
            }
        })
    }

    /// The hand-off `item` on `route`: its line's number and content.
    pub(super) fn hand(
        &mut self,
        route: Route,
        lack: Lack,
    ) -> Option<(NonZeroU64, serde_json::Value)> {
        self.next(
            || lack,
            |number, kind| {
                let on_it = matches!(kind, Kind::Send(Sent::Hand { route: on, .. })
                    if *on == route);
                content(kind)
                    .filter(|_| on_it)
                    .map(|content| (number, content))
            },
        )
    }

    /// The write of the message at `at` on its pipe.
    pub(super) fn message(&mut self, at: PipePlace) -> Option<()> {
        self.next(
            || Lack::Message(at),
            |_, kind| matches!(kind, Kind::Send(Sent::Pipe(sent)) if *sent == at).then_some(()),
        )
    }

    /// The failure of the write just made, where it failed as it was made.
    pub(super) fn unwritten(&mut self) -> Option<io::Error> {
        self.optional(|kind| {
            if let Kind::Unwritten(Unwritten::Sending { error, .. }) = kind {
                Some(error.error())
            } else {
                None
            }
        })
    }

    /// The end of its thread's loop, one that `is` says is the replay's.
    pub(super) fn over(&mut self, lack: Lack, is: impl FnOnce(&Over) -> bool) -> Option<()> {
        self.next(
            || lack,
            |_, kind| matches!(kind, Kind::Over(over) if is(over)).then_some(()),
        )
    }
}

/// The content of a hand-off's line.
fn content(kind: &Kind) -> Option<serde_json::Value> {
    serde_json::from_str(crate::recording::hand_of(kind)?).ok()
}

/// Whether the cursor passes over a line of this kind, which no replayed code
/// makes: the one `match` over every kind that says so.
const fn passed(kind: &Kind) -> bool {
    match kind {
        // An object's, which the recorder writes of itself, and a key's record,
        // which is held against its own decision.
        Kind::Copy(_)
        | Kind::Release(_)
        | Kind::Key(_)
        // A thread's start, and a part of its state between two spans.
        | Kind::Process(_)
        | Kind::Thread(_)
        | Kind::Checkpoint(_)
        // The recorder's own.
        | Kind::Gap(_)
        | Kind::Stopped(_)
        | Kind::Cut(_)
        | Kind::End(_)
        // Speech's, audio's and the guardian's.
        | Kind::Speech(_)
        | Kind::Synth(_)
        | Kind::Device(_)
        | Kind::Pass(_)
        | Kind::Generation(_)
        | Kind::Exit(_) => true,
        Kind::Send(Sent::Hand { route, .. }) => route.outside(),
        Kind::Take(_)
        | Kind::Receive(_)
        | Kind::Halt(_)
        | Kind::Delivered(_)
        | Kind::Unwritten(_)
        | Kind::Send(Sent::Pipe(_))
        | Kind::Typed(_)
        | Kind::Returned(_)
        | Kind::Call(_)
        | Kind::Answer(_)
        | Kind::Clock(_)
        | Kind::Due(_)
        | Kind::Refused(_)
        | Kind::Panic(_)
        | Kind::Ended(_)
        | Kind::Over(_) => false,
    }
}

#[cfg(test)]
mod tests;
