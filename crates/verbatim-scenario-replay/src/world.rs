//! One process's recorded world, as the replay answers its calls from it:
//! the turn each of its threads
//! is in, which call and clock lines each turn has used, and the sinks of
//! the hooks and handlers the replay set, by their recorded ids.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use verbatim_recording::blob::Hash;
use verbatim_recording::ids::ThreadNo;
use verbatim_recording::line::{Json, Kind, Sent, Unwritten};
use verbatim_windows_calls::api::{Call as Typed, Copies, ReplayedSink, Source, WinEventSink};
use verbatim_windows_calls::object::ObjectId;

use crate::judge::Judge;
use crate::recording::{Process, begins_turn};

/// Where a thread is in its recorded lines: the turn it is replaying.
#[derive(Clone, Copy, Debug)]
struct Turn {
    /// The thread.
    thread: ThreadNo,
    /// The place in its lines of the last line it used.
    at: usize,
    /// The place in its lines of its next turn's first line, or its end.
    limit: usize,
    /// The turn's time, given to a clock read it has no `clock` line for.
    time: u64,
}

/// One process's world.
#[derive(Debug)]
pub struct World {
    process: Rc<Process>,
    turn: Option<Turn>,
    /// The call lines answered, and the hand-offs matched, by place.
    used: BTreeSet<usize>,
    /// Each typed call, with its objects named by the reference each was
    /// first received as, by place in log order.
    typed: Vec<(usize, Typed)>,
    /// The sinks of the hooks the replay set, by each hook's recorded id.
    hooks: BTreeMap<ObjectId, Rc<WinEventSink>>,
    /// The sinks of the UI Automation handlers the replay added, by each
    /// handler's recorded id.
    handlers: BTreeMap<ObjectId, Rc<ReplayedSink>>,
    judge: Rc<RefCell<Judge>>,
    /// The thread whose turns run on from where its last one stopped: Core's,
    /// which reads its clock for its timer's check before the `take` of a
    /// message it was woken with (`serve` in `verbatim-core-shell`), so its
    /// lines are used in order across the turns' bounds.
    on_from_last: Option<ThreadNo>,
    /// Whether the code running now is past a panic the recording holds
    /// as contained, whose live thread stopped there: a call or a clock
    /// read the turn has no line for is then not listed.
    past_panic: PastPanic,
}

/// Whether the code the replay runs now is past a panic the live thread
/// had, which the recording holds as contained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PastPanic {
    /// It is not: every call and clock read the turn lacks is listed.
    No,
    /// It may be: the live thread stopped at its panic, so the replay's
    /// code may go on past where the recording does, and what it reads
    /// there the turn does not hold.
    Maybe,
}

impl World {
    /// The world of `process`, whose misses and departures `judge` lists.
    #[must_use]
    pub fn new(process: Rc<Process>, judge: Rc<RefCell<Judge>>) -> Self {
        let mut typed = Vec::new();
        let mut copies = Copies::default();
        for (place, line) in process.lines.iter().enumerate() {
            if let Kind::Copy(copied) = &line.kind {
                copies.add(copied.object, copied.of);
            }
            if let Kind::Typed(verbatim_recording::line::Typed(call)) = &line.kind {
                typed.push((place, call.by_origin(&copies)));
            }
        }
        Self {
            process,
            turn: None,
            used: BTreeSet::new(),
            typed,
            hooks: BTreeMap::new(),
            handlers: BTreeMap::new(),
            judge,
            on_from_last: None,
            past_panic: PastPanic::No,
        }
    }

    /// The process.
    #[must_use]
    pub fn process(&self) -> &Process {
        &self.process
    }

    /// Enters the turn of `thread` that its line at `place` begins, or,
    /// with a run of lines that begin turns there, the last of them, since
    /// a thread takes all it was woken with before it steps any.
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
        let Some(mut at) = lines.iter().position(|each| *each == place) else {
            self.lost(format_args!(
                "thread {thread:?} has no line at {place} to enter"
            ));
            return;
        };
        let batched = |world: &Self, at: usize| {
            world
                .line(lines, at)
                .is_some_and(|line| matches!(line.kind, Kind::Take(_) | Kind::Key(_)))
        };
        while batched(self, at) && batched(self, at.saturating_add(1)) {
            at = at.saturating_add(1);
        }
        let limit = self.limit(lines, at);
        let time = self.line(lines, at).map_or(0, |line| line.t);
        let at = match self.turn {
            Some(last) if self.on_from_last == Some(thread) && last.thread == thread => {
                last.at.min(at)
            }
            Some(_) | None => at,
        };
        self.turn = Some(Turn {
            thread,
            at,
            limit,
            time,
        });
    }

    /// Ends the current turn at a place the replay cannot enter, listed as
    /// a miss, so that no later call takes an answer from a turn gone
    /// stale.
    fn lost(&mut self, what: impl std::fmt::Display) {
        self.turn = None;
        self.judge.borrow_mut().miss(&self.process.id, what);
    }

    /// Whether `thread`'s current turn has gone past its line at `place`.
    #[must_use]
    pub fn consumed(&self, thread: ThreadNo, place: usize) -> bool {
        let Some(turn) = self.turn.filter(|turn| turn.thread == thread) else {
            return false;
        };
        let at = self
            .process
            .threads
            .get(&thread)
            .and_then(|thread| thread.lines.iter().position(|each| *each == place));
        at.is_some_and(|at| at <= turn.at)
    }

    /// Whether the line before `place` on the current turn's thread is a
    /// clock read not yet used.
    #[must_use]
    pub fn clock_before(&self, place: usize) -> bool {
        let Some(turn) = self.turn else {
            return false;
        };
        let Some(lines) = self
            .process
            .threads
            .get(&turn.thread)
            .map(|thread| &thread.lines)
        else {
            return false;
        };
        let Some(at) = lines.iter().position(|each| *each == place) else {
            return false;
        };
        let Some(before) = at.checked_sub(1) else {
            return false;
        };
        before > turn.at
            && self
                .line(lines, before)
                .is_some_and(|line| matches!(line.kind, Kind::Clock(_)))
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
        let limit = self.limit(lines, 0);
        let time = self.line(lines, 0).map_or(0, |line| line.t);
        self.turn = Some(Turn {
            thread,
            at: 0,
            limit,
            time,
        });
    }

    /// The sink of the hook the recording names `hook`, as the replay set
    /// it.
    #[must_use]
    pub fn hook_sink(&self, hook: ObjectId) -> Option<Rc<WinEventSink>> {
        self.hooks.get(&hook).cloned()
    }

    /// Makes `thread`'s turns run on from where its last one stopped.
    pub fn on_from_last(&mut self, thread: ThreadNo) {
        self.on_from_last = Some(thread);
    }

    /// Goes on with `thread`'s current turn, as a wake of Core's own timer
    /// does, between two turns of its recorded inputs.
    pub fn resume(&mut self, thread: ThreadNo, time: u64) {
        if let Some(turn) = self.turn
            && turn.thread == thread
        {
            self.turn = Some(Turn { time, ..turn });
            return;
        }
        let Some(lines) = self
            .process
            .threads
            .get(&thread)
            .map(|thread| &thread.lines)
        else {
            return;
        };
        let limit = self.limit(lines, 0);
        self.turn = Some(Turn {
            thread,
            at: 0,
            limit,
            time,
        });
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
    fn limit(&self, lines: &[usize], at: usize) -> usize {
        let after = at.saturating_add(1);
        let core = self.on_from_last.is_some();
        lines
            .iter()
            .enumerate()
            .skip(after)
            .find(|(_, place)| {
                self.process.lines.get(**place).is_some_and(|line| {
                    if core {
                        matches!(line.kind, Kind::Take(_))
                    } else {
                        begins_turn(&line.kind)
                    }
                })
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
    /// that, to its first not yet matched, listed as a departure. Says the
    /// line's place.
    pub fn match_send(&mut self, thread: ThreadNo, content: &serde_json::Value) -> Option<usize> {
        let lines = self
            .process
            .threads
            .get(&thread)
            .map(|thread| thread.lines.clone())?;
        let sends: Vec<(usize, serde_json::Value)> = lines
            .iter()
            .filter(|place| !self.used.contains(place))
            .filter_map(|place| {
                let text = crate::recording::hand_of(&self.process.lines.get(*place)?.kind)?;
                Some((*place, serde_json::from_str(text).ok()?))
            })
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
            !self.used.contains(&place)
                && self
                    .process
                    .lines
                    .get(place)
                    .and_then(|line| crate::recording::hand_of(&line.kind))
                    .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
                    .is_some_and(|sent| sent == *content)
        })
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

    /// Runs `body` as code that may be past a panic the recording holds as
    /// contained, `past`: what it reads that its turn lacks is not listed.
    pub fn running<T>(world: &RefCell<Self>, past: PastPanic, body: impl FnOnce() -> T) -> T {
        world.borrow_mut().past_panic = past;
        // The replay's catch returns on both paths, so this runs after it.
        let ran = body();
        world.borrow_mut().past_panic = PastPanic::No;
        ran
    }

    /// The places of the lines of `thread`'s turn that its line at `place`
    /// begins, to the next line that begins one.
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
        let begins = |place: &usize| {
            self.process
                .lines
                .get(*place)
                .is_some_and(|line| begins_turn(&line.kind))
        };
        let rest = lines.iter().skip(at.saturating_add(1));
        std::iter::once(place)
            .chain(rest.take_while(|place| !begins(place)).copied())
            .collect()
    }

    /// The recorded `panic` line of `thread`'s turn that its line at
    /// `place` begins, when its thread panicked there: the panic hook
    /// writes one for every panic but one inside the recorder's locked
    /// section.
    #[must_use]
    pub fn panic_in_turn(
        &self,
        thread: ThreadNo,
        place: usize,
    ) -> Option<verbatim_recording::line::Panic> {
        self.turn_of(thread, place).into_iter().find_map(|place| {
            match self.process.lines.get(place).map(|line| &line.kind) {
                Some(Kind::Panic(panic)) => Some(panic.clone()),
                Some(_) | None => None,
            }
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

    /// Lists as a miss each recorded deed ([`Typed::deed`]) the replay never
    /// made, by its line's number and its call: a deed done at another
    /// turn, or not at all, changed what the recording's later inputs
    /// reacted to. Asked once the
    /// replay has run every turn.
    pub fn unmade_deeds(&self) {
        for (place, call) in &self.typed {
            if call.deed() && !self.used.contains(place) {
                // Every place has its line's number (`Process::of`).
                let line = match self.process.numbers.get(*place) {
                    Some(number) => format!("line {number}"),
                    None => format!("place {place}"),
                };
                self.miss(format_args!(
                    "a recorded deed the replay never made, {line}: {} {call:?}",
                    call.kind()
                ));
            }
        }
    }

    /// Lists as a miss each recorded write that failed as it was made
    /// (`Unwritten::Sending`) whose write the replay never made at its
    /// turn, so never failed: the live reader stopped there, and a replay
    /// that does not has left the recording. Asked once the replay has run every turn.
    pub fn unreached_failures(&self) {
        for (place, line) in self.process.lines.iter().enumerate() {
            if let Kind::Unwritten(Unwritten::Sending { at, error }) = &line.kind
                && !self.used.contains(&place)
            {
                let line = match self.process.numbers.get(place) {
                    Some(number) => format!("line {number}"),
                    None => format!("place {place}"),
                };
                self.miss(format_args!(
                    "a recorded failed write the replay never made, {line}: place {} on its pipe, {}",
                    at.place, error.kind
                ));
            }
        }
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

    /// A clock read made now: the turn's next `clock` line.
    pub fn now(&mut self) -> u64 {
        let ahead = self.ahead();
        let clock = ahead.into_iter().find_map(|(at, place)| {
            if let Some(Kind::Clock(clock)) = self.process.lines.get(place).map(|line| &line.kind) {
                Some((at, clock.us))
            } else {
                None
            }
        });
        if let Some((at, us)) = clock {
            self.reach(at);
            return us;
        }
        let time = self.turn.map_or(0, |turn| turn.time);
        if self.past_panic == PastPanic::No {
            self.judge.borrow_mut().departure(
                &self.process.id,
                format_args!("a clock read its turn has no clock line for, at {time}"),
            );
        }
        time
    }

    /// The recorded answer to the typed `call` made now: the turn's next
    /// unused recorded call equal to it; failing that, none, listed as a
    /// miss, since a call is never answered across a world input's arrival.
    pub fn typed(&mut self, call: &Typed) -> Option<Json> {
        let found = self.ahead().into_iter().find(|(_, place)| {
            !self.used.contains(place)
                && self
                    .typed
                    .binary_search_by_key(place, |(each, _)| *each)
                    .ok()
                    .and_then(|at| self.typed.get(at))
                    .is_some_and(|(_, recorded)| recorded == call)
        });
        let Some((at, place)) = found else {
            if self.past_panic == PastPanic::No {
                self.judge
                    .borrow_mut()
                    .miss(&self.process.id, format_args!("{call:?}: none in its turn"));
            }
            return None;
        };
        self.reach(at);
        self.used.insert(place);
        let answer = self.process.answer_of(place);
        if let Some(Kind::Returned(returned)) = answer
            .and_then(|answer| self.process.lines.get(answer))
            .map(|line| &line.kind)
        {
            return Some(returned.answer.clone());
        }
        if self.past_panic == PastPanic::No {
            self.judge.borrow_mut().miss(
                &self.process.id,
                format_args!("{call:?}: its recorded call never returned"),
            );
        }
        None
    }
}

/// A process's world as the source of its typed calls' answers, which
/// every platform of the process shares.
#[derive(Clone, Debug)]
pub struct Turns(pub Rc<RefCell<World>>);

impl Source for Turns {
    fn answer(&mut self, call: &Typed) -> Option<Json> {
        self.0.borrow_mut().typed(call)
    }

    fn unparsed(&mut self, call: &Typed, error: &serde_json::Error) {
        self.0.borrow().miss(format_args!(
            "{call:?}: its recorded answer does not read: {error}"
        ));
    }

    fn now(&mut self) -> u64 {
        self.0.borrow_mut().now()
    }

    fn hooked(&mut self, hook: ObjectId, sink: WinEventSink) {
        self.0.borrow_mut().hooks.insert(hook, Rc::new(sink));
    }

    fn handled(&mut self, handler: ObjectId, sink: ReplayedSink) {
        self.0.borrow_mut().handlers.insert(handler, Rc::new(sink));
    }
    fn refused(&mut self) -> bool {
        self.0.borrow_mut().refused()
    }

    fn unwritten(&mut self) -> Option<std::io::Error> {
        self.0.borrow_mut().unwritten()
    }

    fn blob(&mut self, call: &Typed, hash: Hash) -> Option<Arc<[u8]>> {
        let world = self.0.borrow();
        let found = world.process.blobs.get(&hash).map(Arc::clone);
        if found.is_none() {
            world.miss(format_args!(
                "{call:?}: its answer's blob {hash} is not in the recording"
            ));
        }
        found
    }
}

#[cfg(test)]
mod tests;
