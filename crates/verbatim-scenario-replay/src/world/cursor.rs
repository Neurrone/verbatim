//! The one way from replayed code to a recorded line
//! (`books/dev/src/explanation/design/replay.md`, "The cursor"). A [`Cursor`] stands in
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

use verbatim_core_shell_logic::speech::is_shells;
use verbatim_recording::ids::{PipePlace, ThreadNo};
use verbatim_recording::line::{Json, Kind, Over, Recorded, Sent, Typed, Unwritten};
use verbatim_windows_calls::api::route::Route;
use verbatim_windows_calls::api::{Asked, Call, Refusal, Registration};
use verbatim_windows_calls::object::ObjectId;

use crate::caught::{self, Caught};
use crate::judge::{Judge, Lack};
use crate::recording::{Process, ReaderThread, Role};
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

    /// Whether what is asked for is still held against its lines: not once its
    /// thread's replay is over, nor past the live panic, until the thread's catch.
    pub(super) const fn goes_on(&self) -> bool {
        !self.stopped && !self.unwinding
    }

    /// Whether its thread's replay is over before its last line.
    pub(super) fn cut_short(&mut self) -> bool {
        self.stopped && self.ahead().is_some()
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
        let Some(at) = at.filter(|at| *at >= self.at) else {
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
        self.at = at.saturating_add(1);
        true
    }

    /// Goes on past its thread's last turn, and past any part written after it.
    pub(super) fn go_on(&mut self) {
        while let Some(place) = self.ahead()
            && matches!(self.kind(place), Some(Kind::Checkpoint(_)))
        {
            self.at = self.at.saturating_add(1);
        }
    }

    /// Passes over the next line where it is one that no replayed code makes,
    /// or that closes the span: a part, its callback's `ended`, or its panic.
    fn closed(&mut self) -> bool {
        let kind = self.lines.get(self.at).and_then(|place| self.kind(*place));
        let closes = kind.is_some_and(|kind| {
            matches!(kind, Kind::Ended(_) | Kind::Panic(_)) || self.passed(kind)
        });
        self.at = self.at.saturating_add(usize::from(closes));
        closes
    }

    /// Whether the cursor passes over a line of this kind, which no replayed code
    /// makes: the one `match` over every kind that says so. Speech's own thread's
    /// `speech` lines are made, but for its shell's ([`is_shells`]).
    fn passed(&self, kind: &Kind) -> bool {
        match kind {
            // An object's, which the recorder writes of itself, and a key's record,
            // which is held against its own decision.
            Kind::Copy(_)
            | Kind::Release(_)
            | Kind::Released(_)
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
            // Audio's, and the guardian's, whose judging no replay runs: its lines
            // are for debugging.
            | Kind::Device(_)
            | Kind::Pass(_)
            | Kind::Generation(_)
            | Kind::Guardian(_)
            | Kind::Exit(_) => true,
            // Another thread's than speech's own are its shell's: a host's process, a sound played.
            Kind::Speech(line) => self.role != Role::Speech || is_shells(&line.what),
            Kind::Send(Sent::Hand { route, .. }) => route.outside(),
            Kind::Typed(Typed(call)) => call.is_outside(),
            Kind::Returned(returned) => {
                let call = self.process.place(returned.call.get());
                matches!(call.and_then(|call| self.kind(call)), Some(Kind::Typed(Typed(call))) if call.is_outside())
            }
            Kind::Take(_)
            | Kind::Receive(_)
            | Kind::Halt(_)
            | Kind::Delivered(_)
            | Kind::Unwritten(_)
            | Kind::Send(Sent::Pipe(_))
            | Kind::Clock(_)
            | Kind::Due(_)
            | Kind::Refused(_)
            | Kind::Panic(_)
            | Kind::Ended(_)
            | Kind::Over(_) => false,
        }
    }

    /// Lists the line at `place`, which the replay never made.
    fn left(&mut self, place: usize) {
        let named = self.process.describe(place);
        self.stop(format_args!(
            "a recorded line the replay never used: {named}"
        ));
    }

    /// Lists the hand-off or message at `place`, which its receiver takes and was
    /// not given. One this thread's replay has not made is a line it never used,
    /// unless its replay is over, where that follows from a miss listed already. One
    /// it has made was lost on the way, whether or not its replay went on.
    pub(super) fn not_given(&mut self, place: usize) {
        if self.lines.get(self.at).is_some_and(|next| *next <= place) {
            self.left(place);
        } else {
            let named = self.process.describe(place);
            let what =
                format_args!("the replay made this and its receiver was not given it: {named}");
            self.judge.borrow_mut().wrong(&self.process.id, what);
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

    /// The place of its next line, those that no replayed code makes passed over but for a
    /// part, which is written only between two spans.
    fn ahead(&mut self) -> Option<usize> {
        loop {
            let place = self.lines.get(self.at).copied()?;
            let line = self.process.lines.get(place)?;
            if !self.passed(&line.kind) || matches!(line.kind, Kind::Checkpoint(_)) {
                return Some(place);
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
        if !self.goes_on() {
            return None;
        }
        let process = Rc::clone(&self.process);
        let ahead = self.ahead();
        let ahead = ahead.and_then(|place| Some((place, &process.lines.get(place)?.kind)));
        let Some((place, kind)) = ahead else {
            self.judge.borrow_mut().ends(&self.process.id, lack());
            self.stopped = true;
            return None;
        };
        if self.panicked(kind) {
            self.judge.borrow_mut().ends(&self.process.id, lack());
            self.unwinding = true;
            return None;
        }
        let number = self.process.numbers.get(place);
        let number = number.and_then(|number| NonZeroU64::new(*number));
        let found = number.and_then(|number| is(number, kind));
        if found.is_none() {
            let next = self.process.describe(place);
            self.stop(format_args!("{}, where the recording holds {next}", lack()));
        }
        found
    }

    /// The next line, where `is` gives something of it: one written only where
    /// something happened.
    fn optional<T>(&mut self, is: impl FnOnce(&Kind) -> Option<T>) -> Option<T> {
        if !self.goes_on() {
            return None;
        }
        let place = self.ahead()?;
        let found = is(self.kind(place)?)?;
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
        let process = Rc::clone(&self.process);
        if !self.stopped
            && let Some(line) = self.ahead().and_then(|place| process.lines.get(place))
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

    /// Why something was not done, where `is` says that it is the reason asked
    /// for; another is left, for what is asked next to miss.
    pub(super) fn refusal(&mut self, is: impl FnOnce(Refusal) -> bool) -> Option<Refusal> {
        self.optional(|kind| {
            if let Kind::Refused(refused) = kind {
                Some(refused.why).filter(|why| is(*why))
            } else {
                None
            }
        })
    }

    /// The hand-off on `route` that `lack` names: its line's number, and what
    /// `read` gives of its content's text.
    pub(super) fn hand<T>(
        &mut self,
        route: Route,
        lack: impl FnOnce() -> Lack,
        read: impl FnOnce(&str) -> T,
    ) -> Option<(NonZeroU64, T)> {
        self.next(lack, |number, kind| {
            let Kind::Send(Sent::Hand { route: on, item }) = kind else {
                return None;
            };
            (*on == route).then(|| (number, read(item.text())))
        })
    }

    /// The `speech` line that says what `made` does happened: what `read` gives of
    /// its content's text.
    pub(super) fn speech<T>(&mut self, made: &Recorded, read: impl FnOnce(&str) -> T) -> Option<T> {
        self.next(
            || Lack::Speech(made.what.clone(), made.item.text().to_owned()),
            |_, kind| {
                if let Kind::Speech(line) = kind
                    && line.what == made.what
                {
                    Some(read(line.item.text()))
                } else {
                    None
                }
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

    /// The end of its thread's loop, `whose`, as `over` says.
    pub(super) fn over(&mut self, whose: &'static str, over: &Over) -> Option<()> {
        self.next(
            || Lack::Over(whose, over.clone()),
            |_, kind| matches!(kind, Kind::Over(ended) if ended == over).then_some(()),
        )
    }
}

/// The content of a hand-off's line.
fn content(kind: &Kind) -> Option<serde_json::Value> {
    serde_json::from_str(crate::recording::hand_of(kind)?).ok()
}

#[cfg(test)]
mod tests;
