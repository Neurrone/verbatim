//! One process's recorded world, as the replay answers its calls from it:
//! the turn each of its threads
//! is in, which call and clock lines each turn has used, and the sinks of
//! the hooks and handlers the replay set, by their recorded ids.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;
use std::rc::Rc;

use verbatim_recording::ids::ThreadNo;
use verbatim_recording::line::{Json, Kind, Sent, Typed, Unwritten};
use verbatim_windows_calls::api::{Call, ReplayedSink, WinEventSink};
use verbatim_windows_calls::object::ObjectId;

use crate::judge::Judge;
use crate::recording::Process;
use crate::starts::ThreadStart;

/// Where a thread is in its recorded lines: the turn it is replaying.
#[derive(Clone, Copy, Debug)]
struct Turn {
    /// The thread.
    thread: ThreadNo,
    /// The place in its lines of the last line it used.
    at: usize,
    /// The place in its lines of its next turn's first line, or its end.
    limit: usize,
    /// The time of the line that begins it, which is its first step's; none
    /// when the log holds no such line.
    began: Option<u64>,
    /// The last reading of the clock it gave.
    clock: Option<u64>,
}

/// One process's world.
#[derive(Debug)]
pub struct World {
    process: Rc<Process>,
    turn: Option<Turn>,
    /// The call lines answered, and the hand-offs matched, by place.
    used: BTreeSet<usize>,
    /// The sinks of the hooks the replay set, by each hook's recorded id.
    hooks: BTreeMap<ObjectId, Rc<WinEventSink>>,
    /// The sinks of the UI Automation handlers the replay added, by each
    /// handler's recorded id.
    handlers: BTreeMap<ObjectId, Rc<ReplayedSink>>,
    judge: Rc<RefCell<Judge>>,
    /// Whether the code running now may go past a panic the recording
    /// holds as contained, whose live thread stopped there.
    past_panic: PastPanic,
    /// The `delivered` lines of the callbacks delivered inside the call
    /// answered last, until they are delivered at its return.
    inside: Vec<usize>,
    /// The event numbers given to the callbacks delivered, each its
    /// `delivered` line's.
    numbered: BTreeSet<NonZeroU64>,
    /// The place of the process's start point: the replay makes nothing
    /// recorded before it, which its restored state holds.
    start: usize,
    /// The start of each thread of a reader's that does not start at the
    /// process's start point: its root's, its workers' and its registration
    /// thread's.
    starts: BTreeMap<ThreadNo, ThreadStart>,
}

/// Whether the code the replay runs now may go past a panic the live thread
/// had, which the recording holds as contained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PastPanic {
    /// It may not: every call and clock read the turn lacks is listed.
    No,
    /// It may: the live thread, in its turn that its line at `from` on
    /// `thread` begins, stopped at its `panic` line at `panic`. A call or a
    /// clock read the turn lacks is listed until the replay has reached
    /// that point, every call and clock line before it used, those of the
    /// callbacks delivered inside its calls among them, and not after,
    /// since the replay's code goes on where the live thread stopped
    /// (Claude, 2026-12-20).
    At {
        /// The thread.
        thread: ThreadNo,
        /// The place of the line that begins the turn.
        from: usize,
        /// The place of its `panic` line.
        panic: usize,
    },
}

impl World {
    /// The world of `process`, whose misses and departures `judge` lists.
    #[must_use]
    pub fn new(process: Rc<Process>, judge: Rc<RefCell<Judge>>) -> Self {
        Self {
            process,
            turn: None,
            used: BTreeSet::new(),
            hooks: BTreeMap::new(),
            handlers: BTreeMap::new(),
            judge,
            past_panic: PastPanic::No,
            inside: Vec::new(),
            numbered: BTreeSet::new(),
            start: 0,
            starts: BTreeMap::new(),
        }
    }

    /// The process.
    #[must_use]
    pub fn process(&self) -> &Process {
        &self.process
    }

    /// Enters the turn of `thread` that its line at `place` begins.
    pub fn enter(&mut self, thread: ThreadNo, place: usize) {
        let Some(lines) = self
            .process
            .threads
            .get(&thread)
            .map(|thread| &thread.lines)
        else {
            self.lost(format_args!(
                "thread {thread:?} has no lines to enter at {place}"
            ));
            return;
        };
        let Some(at) = lines.iter().position(|each| *each == place) else {
            self.lost(format_args!(
                "thread {thread:?} has no line at {place} to enter"
            ));
            return;
        };
        let limit = self.limit(thread, lines, at);
        let began = self.line(lines, at).map(|line| line.t);
        self.turn = Some(Turn {
            thread,
            at,
            limit,
            began,
            clock: None,
        });
    }

    /// Ends the current turn at a place the replay cannot enter, listed as
    /// a miss, so that no later call takes an answer from a turn gone
    /// stale.
    fn lost(&mut self, what: impl std::fmt::Display) {
        self.turn = None;
        self.judge.borrow_mut().miss(&self.process.id, what);
    }

    /// Begins a turn of `thread` at its first line, for the calls it made
    /// as it started, before any input.
    pub fn from_start(&mut self, thread: ThreadNo) {
        let Some(lines) = self
            .process
            .threads
            .get(&thread)
            .map(|thread| &thread.lines)
        else {
            return;
        };
        let limit = self.limit(thread, lines, 0);
        let began = self.line(lines, 0).map(|line| line.t);
        self.turn = Some(Turn {
            thread,
            at: 0,
            limit,
            began,
            clock: None,
        });
    }

    /// The sink of the hook the recording names `hook`, as the replay set
    /// it.
    #[must_use]
    pub fn hook_sink(&self, hook: ObjectId) -> Option<Rc<WinEventSink>> {
        self.hooks.get(&hook).cloned()
    }

    /// Starts the process at its start point, the line at `place`.
    pub fn start_at(&mut self, place: usize) {
        self.start = place;
    }

    /// Starts each thread `starts` names as it says, the others at the
    /// process's start point, the line at `place`.
    pub fn start_threads(&mut self, place: usize, starts: BTreeMap<ThreadNo, ThreadStart>) {
        self.start = place;
        self.starts = starts;
    }

    /// Whether the turn that holds the line at `place` is one the replay
    /// does not run, since it began before its thread's start point, or its
    /// thread is never re-run: what it handed on is delivered from its
    /// recorded content, and nothing it did is awaited. A turn whose first
    /// line a dump's window lost began before the window, so before any
    /// start point in it.
    #[must_use]
    pub fn turn_before_start(&self, place: usize) -> bool {
        let thread = self.process.thread_of(place);
        let own = thread.and_then(|thread| self.starts.get(&thread)).copied();
        let start = own.unwrap_or(ThreadStart::At(self.start));
        self.turn_began(place)
            .is_none_or(|began| !start.runs(began))
    }

    /// The place of the line that begins the turn holding the line at
    /// `place`: its thread's last at or before it that begins one, or the
    /// thread's own first line, its `thread` line; none when the log lost it,
    /// as a dump's window does. A line on no thread is its own. A part ends
    /// its thread's turn before it, since it is written between two turns:
    /// what the thread writes after it, before its next input, as a shell's
    /// wait may, is of no turn before a start point there, so it is checked
    /// as a replayed turn's lines are (Claude, 2026-12-21).
    fn turn_began(&self, place: usize) -> Option<usize> {
        let thread = self.process.thread_of(place);
        let Some(thread) = thread.and_then(|thread| self.process.threads.get(&thread)) else {
            return Some(place);
        };
        let held = thread.lines.partition_point(|each| *each <= place);
        let mut before = thread.lines.iter().take(held).rev().copied();
        before.find(|each| {
            self.process.begins_turn_at(*each)
                || matches!(
                    self.process.lines.get(*each).map(|line| &line.kind),
                    Some(Kind::Thread(_) | Kind::Checkpoint(_))
                )
        })
    }

    fn line<'a>(
        &'a self,
        lines: &[usize],
        at: usize,
    ) -> Option<&'a verbatim_recording::line::Line> {
        self.process.lines.get(*lines.get(at)?)
    }

    /// The place of the first line after `at` that begins a turn. On
    /// Core's thread only a `take` does: the hook's `key` records are
    /// written as Core takes them, and at its exit after its last step.
    fn limit(&self, thread: ThreadNo, lines: &[usize], at: usize) -> usize {
        let after = at.saturating_add(1);
        let role = self.process.threads.get(&thread).map(|thread| thread.role);
        let core = role == Some(crate::recording::Role::Core);
        lines
            .iter()
            .enumerate()
            .skip(after)
            .find(|(_, place)| {
                if core {
                    self.process
                        .lines
                        .get(**place)
                        .is_some_and(|line| matches!(line.kind, Kind::Take(_)))
                } else {
                    self.process.begins_turn_at(**place)
                }
            })
            .map_or(lines.len(), |(at, _)| at)
    }

    /// The thread's lines in the current turn after the last one used,
    /// each with its place in the thread's lines.
    fn ahead(&self) -> Vec<(usize, usize)> {
        let Some(turn) = self.turn else {
            return Vec::new();
        };
        let Some(thread) = self.process.threads.get(&turn.thread) else {
            return Vec::new();
        };
        let after = turn.at.saturating_add(1);
        thread
            .lines
            .iter()
            .copied()
            .enumerate()
            .take(turn.limit)
            .skip(after)
            .collect()
    }

    /// Moves the current turn on to its line at `at`.
    fn reach(&mut self, at: usize) {
        if let Some(turn) = &mut self.turn {
            turn.at = at;
        }
    }

    /// Matches a hand-off `content` that `thread` gave to the first of its
    /// recorded `send` lines with the same content not yet matched; failing
    /// that, to its first not yet matched, listed as a departure. A `send`
    /// of a turn the replay does not run is matched to none. Says the line's
    /// place.
    pub fn match_send(&mut self, thread: ThreadNo, content: &serde_json::Value) -> Option<usize> {
        let lines = self
            .process
            .threads
            .get(&thread)
            .map(|thread| thread.lines.clone())?;
        let sends: Vec<(usize, serde_json::Value)> = lines
            .iter()
            .filter(|place| !self.used.contains(place) && !self.turn_before_start(**place))
            .filter_map(|place| Some((*place, self.sent(*place)?)))
            .collect();
        if let Some((place, _)) = sends.iter().find(|(_, sent)| sent == content) {
            self.used.insert(*place);
            return Some(*place);
        }
        let (place, recorded) = sends.into_iter().next()?;
        self.used.insert(place);
        self.judge.borrow_mut().departure(
            &self.process.id,
            format_args!(
                "a hand-off differs from its recorded one: replayed {content}, recorded {recorded}"
            ),
        );
        Some(place)
    }

    /// Whether `thread`'s turn that its line at `place` begins holds a
    /// recorded `send` not yet matched whose content is `content`: the
    /// evidence that the live thread caught a panic there and handed its
    /// root the item its catch makes.
    #[must_use]
    pub fn holds_send_in_turn(
        &self,
        (thread, place): (ThreadNo, usize),
        content: &serde_json::Value,
    ) -> bool {
        self.turn_of(thread, place).into_iter().any(|place| {
            !self.used.contains(&place) && self.sent(place).is_some_and(|sent| sent == *content)
        })
    }

    /// The content of the hand-off the `send` line at `place` gave;
    /// none for another line.
    pub(crate) fn sent(&self, place: usize) -> Option<serde_json::Value> {
        let text = crate::recording::hand_of(&self.process.lines.get(place)?.kind)?;
        serde_json::from_str(text).ok()
    }

    /// How many writes to Core `thread`'s turn that its line at `place`
    /// begins holds not yet made: the writes its live thread made.
    #[must_use]
    pub fn writes_in_turn(&self, (thread, place): (ThreadNo, usize)) -> usize {
        self.turn_of(thread, place)
            .into_iter()
            .filter(|place| {
                !self.used.contains(place)
                    && matches!(
                        self.process.lines.get(*place).map(|line| &line.kind),
                        Some(Kind::Send(Sent::Pipe(_)))
                    )
            })
            .count()
    }

    /// Runs `body` as code that may go past a panic the recording holds as
    /// contained, `past`: what it reads that its turn lacks once it has
    /// reached the live panic is not listed.
    pub fn running<T>(world: &RefCell<Self>, past: PastPanic, body: impl FnOnce() -> T) -> T {
        world.borrow_mut().past_panic = past;
        // The replay's catch returns on both paths, so this runs after it.
        let ran = body();
        world.borrow_mut().past_panic = PastPanic::No;
        ran
    }

    /// The places of the lines of `thread`'s turn that its line at `place`
    /// begins, to the next line that begins one, without the lines of the
    /// callbacks delivered inside its calls, which are theirs.
    fn turn_of(&self, thread: ThreadNo, place: usize) -> Vec<usize> {
        let Some(lines) = self
            .process
            .threads
            .get(&thread)
            .map(|thread| &thread.lines)
        else {
            return Vec::new();
        };
        let Some(at) = lines.iter().position(|each| *each == place) else {
            return Vec::new();
        };
        let own = self
            .process
            .own_lines(lines, at, |place| self.process.begins_turn_at(place));
        std::iter::once(place).chain(own).collect()
    }

    /// The recorded `panic` line of `thread`'s turn that its line at
    /// `place` begins, with its place, when its thread panicked there: the
    /// panic hook writes one for every panic but one inside the recorder's
    /// locked section.
    #[must_use]
    pub fn panic_in_turn(
        &self,
        thread: ThreadNo,
        place: usize,
    ) -> Option<(usize, verbatim_recording::line::Panic)> {
        self.turn_of(thread, place).into_iter().find_map(|place| {
            match self.process.lines.get(place).map(|line| &line.kind) {
                Some(Kind::Panic(panic)) => Some((place, panic.clone())),
                Some(_) | None => None,
            }
        })
    }

    /// Whether the code running now is past its thread's last line in a log
    /// cut at a dump's common window: the turn is the thread's last, and the
    /// replay has used every call and clock line it holds. What the live
    /// thread did next is not in the recording, so nothing the replay's does
    /// is held against it.
    #[must_use]
    pub fn past_cut(&self) -> bool {
        let last = self.turn.is_some_and(|turn| {
            let thread = self.process.threads.get(&turn.thread);
            thread.is_some_and(|thread| turn.limit >= thread.lines.len())
        });
        self.process.cut
            && last
            && !self.ahead().into_iter().any(|(_, place)| {
                let kind = self.process.lines.get(place).map(|line| &line.kind);
                !self.used.contains(&place) && matches!(kind, Some(Kind::Typed(_) | Kind::Clock(_)))
            })
    }

    /// Whether what the code running now reads that its turn lacks goes
    /// unlisted: only once it is past the log's cut ([`Self::past_cut`]) or
    /// has reached the live panic ([`PastPanic`]).
    fn unlisted(&self) -> bool {
        if self.past_cut() {
            return true;
        }
        match self.past_panic {
            PastPanic::No => false,
            PastPanic::At {
                thread,
                from,
                panic,
            } => self.reached(thread, (from, panic)),
        }
    }

    /// Whether the replay has used every call and clock line of `thread`'s
    /// lines from its line at `from` to the one at `panic`, the lines of a
    /// callback delivered inside a call that the recording holds panicking
    /// aside, since the replay drops it.
    fn reached(&self, thread: ThreadNo, (from, panic): (usize, usize)) -> bool {
        let Some(lines) = self
            .process
            .threads
            .get(&thread)
            .map(|thread| &thread.lines)
        else {
            return false;
        };
        let mut dropped_until: Option<usize> = None;
        for place in lines.iter().copied().skip_while(|place| *place != from) {
            if place >= panic {
                return true;
            }
            if dropped_until.is_some_and(|end| place < end) {
                continue;
            }
            dropped_until = self
                .process
                .callback_end(place)
                .filter(|end| self.panics_between(lines, (place, *end)));
            let kind = self.process.lines.get(place).map(|line| &line.kind);
            if matches!(kind, Some(Kind::Typed(_) | Kind::Clock(_))) && !self.used.contains(&place)
            {
                return false;
            }
        }
        false
    }

    /// Whether `lines`, a thread's, hold a `panic` line from the place
    /// `from` to before `end`.
    fn panics_between(&self, lines: &[usize], (from, end): (usize, usize)) -> bool {
        lines
            .iter()
            .copied()
            .filter(|place| (from..end).contains(place))
            .any(|place| {
                matches!(
                    self.process.lines.get(place).map(|line| &line.kind),
                    Some(Kind::Panic(_))
                )
            })
    }

    /// The sink of the handler the replay added under recorded id
    /// `handler`.
    #[must_use]
    pub fn handler_sink(&self, handler: ObjectId) -> Option<Rc<ReplayedSink>> {
        self.handlers.get(&handler).cloned()
    }
    /// Lists a miss of this process.
    pub fn miss(&self, what: impl std::fmt::Display) {
        self.judge.borrow_mut().miss(&self.process.id, what);
    }

    /// Lists a departure of this process.
    pub fn departure(&self, what: impl std::fmt::Display) {
        self.judge.borrow_mut().departure(&self.process.id, what);
    }
}

impl World {
    /// Whether the gate refuses now: true exactly where the turn holds a
    /// `refused` line before its next typed call, which it then uses.
    pub fn refused(&mut self) -> bool {
        let next = self.ahead().into_iter().find(|(_, place)| {
            !self.used.contains(place)
                && self
                    .process
                    .lines
                    .get(*place)
                    .is_some_and(|line| matches!(line.kind, Kind::Refused(_) | Kind::Typed(_)))
        });
        let Some((at, place)) = next else {
            return false;
        };
        if !matches!(
            self.process.lines.get(place).map(|line| &line.kind),
            Some(Kind::Refused(_))
        ) {
            return false;
        }
        self.used.insert(place);
        self.reach(at);
        true
    }

    /// How a write to Core made now ended: it takes the turn's next unused
    /// pipe `send` line; when the thread's line after it is the `unwritten`
    /// line of that write failing as it was made, the turn moves on to it and
    /// its error is given. A write the turn holds no `send` for is a
    /// message Core never received, which the replay judges at Core's end.
    pub fn unwritten(&mut self) -> Option<std::io::Error> {
        let ahead = self.ahead();
        let kind = |place: usize| self.process.lines.get(place).map(|line| &line.kind);
        let (at, place) = ahead.iter().copied().find(|(_, place)| {
            !self.used.contains(place) && matches!(kind(*place), Some(Kind::Send(Sent::Pipe(_))))
        })?;
        let after = ahead
            .iter()
            .copied()
            .find(|(each, _)| *each == at.saturating_add(1));
        let failed = after.and_then(|(next, failed)| match kind(failed) {
            Some(Kind::Unwritten(Unwritten::Sending { error, .. })) => {
                Some((next, failed, error.error()))
            }
            Some(_) | None => None,
        });
        self.used.insert(place);
        let (next, failed, error) = failed?;
        self.used.insert(failed);
        self.reach(next);
        Some(error)
    }

    /// A clock read made now: the turn's next `clock` line; none, listed as
    /// a miss, for a read it holds none for, or one that goes back before the
    /// last the turn gave, which the run's clock never does: a damaged
    /// recording's.
    pub fn now(&mut self) -> Option<u64> {
        let ahead = self.ahead();
        let clock = ahead.into_iter().find_map(|(at, place)| {
            if let Some(Kind::Clock(clock)) = self.process.lines.get(place).map(|line| &line.kind) {
                Some((at, place, clock.us))
            } else {
                None
            }
        });
        let Some((at, place, us)) = clock else {
            if !self.unlisted() {
                self.miss("a clock read its turn has no clock line for");
            }
            return None;
        };
        self.reach(at);
        self.used.insert(place);
        let turn = self.turn.as_mut()?;
        if let Some(last) = turn.clock.replace(us).filter(|last| us < *last) {
            self.miss(format_args!(
                "the recording's clock goes back in a turn, from {last} to {us}, at place {place}"
            ));
            return None;
        }
        Some(us)
    }

    /// The time of the line that begins the current turn; none, listed as a
    /// miss, with no turn entered.
    #[must_use]
    pub fn began(&self) -> Option<u64> {
        let began = self.turn.and_then(|turn| turn.began);
        if began.is_none() {
            self.miss("an input taken in no turn");
        }
        began
    }

    /// Whether the current turn's recorded `call` never returned, by which
    /// it is used: the process ended inside it.
    pub fn never_returned(&mut self, call: &Call) -> bool {
        let found = self.ahead().into_iter().find(|(_, place)| {
            matches!(
                self.process.lines.get(*place).map(|line| &line.kind),
                Some(Kind::Typed(Typed(recorded))) if recorded == call
            ) && self.process.answer_of(*place).is_none()
        });
        if let Some((at, place)) = found {
            self.reach(at);
            self.used.insert(place);
        }
        found.is_some()
    }

    /// The recorded answer to the typed `call` made now: the turn's next
    /// unused recorded call equal to it; failing that, none, listed as a
    /// miss, since a call is never answered across a world input's arrival.
    pub fn typed(&mut self, call: &Call) -> Option<Json> {
        let found = self.ahead().into_iter().find(|(_, place)| {
            !self.used.contains(place)
                && self.process.lines.get(*place).is_some_and(
                    |line| matches!(&line.kind, Kind::Typed(Typed(recorded)) if recorded == call),
                )
        });
        let Some((at, place)) = found else {
            if !self.unlisted() {
                self.judge
                    .borrow_mut()
                    .miss(&self.process.id, format_args!("{call:?}: none in its turn"));
            }
            return None;
        };
        self.reach(at);
        self.used.insert(place);
        self.inside = self.process.delivered_inside(place).to_vec();
        let answer = self.process.answer_of(place);
        if let Some(Kind::Returned(returned)) = answer
            .and_then(|answer| self.process.lines.get(answer))
            .map(|line| &line.kind)
        {
            return Some(returned.answer.clone());
        }
        if !self.unlisted() {
            self.judge.borrow_mut().miss(
                &self.process.id,
                format_args!("{call:?}: its recorded call never returned"),
            );
        }
        None
    }
}

mod ends;
mod turns;
pub use turns::Turns;

#[cfg(test)]
pub(crate) mod tests;
