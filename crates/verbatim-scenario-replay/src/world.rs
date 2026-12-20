//! One process's recorded world, as the replay answers its calls from it:
//! the turn each of its threads
//! is in, which call and clock lines each turn has used, and the sinks of
//! the hooks and handlers the replay set, by their recorded ids.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;
use std::rc::Rc;
use std::sync::Arc;

use verbatim_recording::blob::Hash;
use verbatim_recording::ids::ThreadNo;
use verbatim_recording::line::{Json, Kind, Sent, Unwritten};
use verbatim_windows_calls::api::{Call as Typed, Copies, ReplayedSink, Source, WinEventSink};
use verbatim_windows_calls::object::ObjectId;

use crate::judge::Judge;
use verbatim_windows_calls::api::Callback;

use crate::recording::Process;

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
    /// The log's `copy` lines, by which a hand-off's objects are named by
    /// the reference each was first received as too.
    copies: Copies,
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
            copies,
            hooks: BTreeMap::new(),
            handlers: BTreeMap::new(),
            judge,
            on_from_last: None,
            past_panic: PastPanic::No,
            inside: Vec::new(),
            numbered: BTreeSet::new(),
            start: 0,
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

    /// Starts the process at its start point, the line at `place`.
    pub fn start_at(&mut self, place: usize) {
        self.start = place;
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
            .filter_map(|place| Some((*place, self.sent(*place)?)))
            .collect();
        let content = &self.by_origin(content.clone());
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
        let content = self.by_origin(content.clone());
        self.turn_of(thread, place).into_iter().any(|place| {
            !self.used.contains(&place) && self.sent(place).is_some_and(|sent| sent == content)
        })
    }

    /// The content of the hand-off the `send` line at `place` gave, its
    /// objects named by origin ([`Self::by_origin`]); none for another line.
    pub(crate) fn sent(&self, place: usize) -> Option<serde_json::Value> {
        let text = crate::recording::hand_of(&self.process.lines.get(place)?.kind)?;
        Some(self.by_origin(serde_json::from_str(text).ok()?))
    }

    /// A hand-off's content `content` with each object named by the
    /// reference it was first received as, as typed calls are compared: a
    /// live thread that cloned a reference handed on the clone's id, which
    /// the replay's references, ids that clone as themselves, never mint.
    /// Any text equal to a cloned reference's id is read as that id.
    fn by_origin(&self, mut content: serde_json::Value) -> serde_json::Value {
        fn walk(value: &mut serde_json::Value, copies: &Copies) {
            match value {
                serde_json::Value::String(text) => {
                    if let Ok(id) =
                        serde_json::from_value::<ObjectId>(serde_json::Value::String(text.clone()))
                    {
                        let origin = copies.origin(id);
                        if origin != id {
                            *text = origin.to_string();
                        }
                    }
                }
                serde_json::Value::Array(values) => {
                    for value in values {
                        walk(value, copies);
                    }
                }
                serde_json::Value::Object(values) => {
                    for value in values.values_mut() {
                        walk(value, copies);
                    }
                }
                serde_json::Value::Null
                | serde_json::Value::Bool(_)
                | serde_json::Value::Number(_) => {}
            }
        }
        walk(&mut content, &self.copies);
        content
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

    /// Whether what the code running now reads that its turn lacks goes
    /// unlisted: only once it has reached the live panic ([`PastPanic`]).
    fn unlisted(&self) -> bool {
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

    /// Lists as a miss each recorded deed ([`Typed::deed`]) the replay never
    /// made, by its line's number and its call: a deed done at another
    /// turn, or not at all, changed what the recording's later inputs
    /// reacted to. Asked once the
    /// replay has run every turn.
    pub fn unmade_deeds(&self) {
        for (place, call) in &self.typed {
            if call.deed() && *place >= self.start && !self.used.contains(place) {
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
                && place >= self.start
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
                Some((at, place, clock.us))
            } else {
                None
            }
        });
        if let Some((at, place, us)) = clock {
            self.reach(at);
            self.used.insert(place);
            return us;
        }
        let time = self.turn.map_or(0, |turn| turn.time);
        if !self.unlisted() {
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

/// A process's world as the source of its typed calls' answers, which
/// every platform of the process shares.
#[derive(Clone, Debug)]
pub struct Turns(pub Rc<RefCell<World>>);

impl Turns {
    /// Delivers the callbacks delivered inside the call answered last, as
    /// Windows ran them on its thread before it returned: each in its
    /// order, its turn's place moved to its `delivered` line and, once it
    /// ran, past its lines, so that the call's thread goes on at the call's
    /// answer, each with the event number its line holds. A callback
    /// whose lines hold a `panic` line is dropped undelivered, as the live
    /// one was. What each heard waits in its sink's builder for its
    /// thread's turn to hand it over.
    ///
    /// Each delivery runs under the replay's catch: a panic in it, whose
    /// lines hold none, is listed as a miss before it unwinds on, so that
    /// the catch of a job or a registration item around the call, which
    /// the recording holds panicking, cannot take it for its own
    /// (Claude, 2026-12-20).
    fn called_back(&self) {
        let inside = std::mem::take(&mut self.0.borrow_mut().inside);
        for delivered in inside {
            let sink = self.0.borrow_mut().entered_callback(delivered);
            let ran = crate::caught::catching(|| match sink {
                Some(Inside::Uia(sink, callback, number)) => sink.deliver(callback, number),
                Some(Inside::Hook(sink, callback, number)) => sink.numbered(callback, number),
                Some(Inside::Dropped) | None => {}
            });
            if let Err(caught) = ran {
                self.0.borrow().miss(format_args!(
                    "a callback inside a call, at place {delivered}, panicked where the recording holds none: {caught:?}"
                ));
                caught.resume();
            }
            self.0.borrow_mut().left_callback(delivered);
        }
    }
}

/// What a callback delivered inside a call is delivered into.
enum Inside {
    /// A UI Automation handler's sink, with the event's number.
    Uia(
        Rc<ReplayedSink>,
        verbatim_windows_calls::api::UiaCallback<ObjectId>,
        NonZeroU64,
    ),
    /// A hook's sink, with the event's number.
    Hook(
        Rc<WinEventSink>,
        verbatim_windows_calls::api::MsaaCallback,
        NonZeroU64,
    ),
    /// None: the live one panicked, and its event was dropped.
    Dropped,
}

impl World {
    /// Moves the current turn to the callback delivered inside a call at
    /// its `delivered` line at `delivered`, and says what it is delivered
    /// into; none, listed, for a callback of a sink the replay never kept.
    fn entered_callback(&mut self, delivered: usize) -> Option<Inside> {
        let Some(Kind::Delivered(line)) = self.process.lines.get(delivered).map(|line| &line.kind)
        else {
            self.miss(format_args!("no callback at place {delivered}"));
            return None;
        };
        let line = line.clone();
        let lines = self
            .turn
            .and_then(|turn| self.process.threads.get(&turn.thread))
            .map_or_else(Vec::new, |thread| thread.lines.clone());
        let Some(at) = lines.iter().position(|each| *each == delivered) else {
            self.miss(format_args!(
                "a callback at place {delivered} inside a call of another thread's"
            ));
            return None;
        };
        self.reach(at);
        let number = self.number_of(delivered)?;
        let end = self.process.callback_end(delivered).unwrap_or(usize::MAX);
        let panicked = self
            .process
            .own_lines(&lines, at, |place| place >= end)
            .into_iter()
            .any(|place| {
                matches!(
                    self.process.lines.get(place).map(|line| &line.kind),
                    Some(Kind::Panic(_))
                )
            });
        if panicked {
            return Some(Inside::Dropped);
        }
        let sink = match line.callback {
            Callback::Uia(callback) => self
                .handlers
                .get(&line.to)
                .map(|sink| Inside::Uia(Rc::clone(sink), callback, number)),
            Callback::Msaa(callback) => self
                .hooks
                .get(&line.to)
                .map(|sink| Inside::Hook(Rc::clone(sink), callback, number)),
        };
        if sink.is_none() {
            self.miss(format_args!(
                "a callback inside a call, of {}, which the replay never registered",
                line.to
            ));
        }
        sink
    }

    /// The event number of the callback whose `delivered` line is at
    /// `delivered`, which the replay gives it, as the live callback took
    /// it before its line was written; a number given before is a
    /// departure, an event delivered twice, and a line that is no
    /// `delivered` one a miss, none.
    pub fn number_of(&mut self, delivered: usize) -> Option<NonZeroU64> {
        let Some(Kind::Delivered(line)) = self.process.lines.get(delivered).map(|line| &line.kind)
        else {
            self.miss(format_args!("no callback at place {delivered} to number"));
            return None;
        };
        let number = line.trace;
        if !self.numbered.insert(number) {
            self.departure(format_args!(
                "event {number} was delivered twice, the second at place {delivered}"
            ));
        }
        Some(number)
    }

    /// Lists as a miss each recorded callback the replay never delivered,
    /// by its line's number and its event's: a skipped event. Asked once
    /// the replay has run every turn.
    pub fn undelivered(&self) {
        for (place, line) in self.process.lines.iter().enumerate() {
            if let Kind::Delivered(delivered) = &line.kind
                && place >= self.start
                && !self.numbered.contains(&delivered.trace)
            {
                let line = match self.process.numbers.get(place) {
                    Some(number) => format!("line {number}"),
                    None => format!("place {place}"),
                };
                self.miss(format_args!(
                    "a recorded callback the replay never delivered, {line}: event {}",
                    delivered.trace
                ));
            }
        }
    }

    /// Moves the current turn past the lines of the callback delivered
    /// inside a call at its `delivered` line at `delivered`, to the line
    /// before the next callback inside the call, or before the call's
    /// answer.
    fn left_callback(&mut self, delivered: usize) {
        let Some(end) = self.process.callback_end(delivered) else {
            return;
        };
        let last = self
            .turn
            .and_then(|turn| self.process.threads.get(&turn.thread))
            .and_then(|thread| thread.lines.iter().rposition(|place| *place < end));
        if let Some(last) = last {
            self.reach(last);
        }
    }
}

impl Source for Turns {
    /// Answers `call`, and delivers the callbacks delivered inside it at
    /// once, or, for a registration that takes a sink and made it, once the
    /// sink is kept (`handled`, `hooked`), since Windows held the sink
    /// before it ran them.
    fn answer(&mut self, call: &Typed) -> Option<Json> {
        let answer = self.0.borrow_mut().typed(call);
        let takes_sink = match (call, &answer) {
            (Typed::Registration(registration), Some(answer)) => {
                registration.takes_sink()
                    && registration
                        .answered(answer)
                        .is_ok_and(|made| !made.is_empty())
            }
            _ => false,
        };
        if !takes_sink {
            self.called_back();
        }
        answer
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
        self.called_back();
    }

    fn handled(&mut self, handler: ObjectId, sink: ReplayedSink) {
        self.0.borrow_mut().handlers.insert(handler, Rc::new(sink));
        self.called_back();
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
pub(crate) mod tests;
