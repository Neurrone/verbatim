//! One process's recorded world, as the replay answers its calls from it:
//! the turn each of its threads
//! is in, which call and clock lines each turn has used, and the sinks of
//! the hooks and handlers the replay set, by their recorded ids.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;

use verbatim_recording::ids::{PipePlace, ThreadNo};
use verbatim_recording::line::{Json, Kind, Sent, Typed, Unwritten};
use verbatim_windows_calls::api::route::Route;
use verbatim_windows_calls::api::{Call, ReplayedSink, WinEventSink};
use verbatim_windows_calls::object::ObjectId;

use crate::delivery::table::Deliveries;
use crate::judge::{As, Judge, Lack, must_use};
use crate::proof::Proof;
use crate::recording::{Process, Role, Thread, TurnEnd};
use crate::starts::ThreadStart;

/// Where a thread is in its recorded lines: the turn it is replaying.
#[derive(Clone, Copy, Debug)]
struct Turn {
    /// The thread.
    thread: ThreadNo,
    /// The place in its lines of the line that begins it.
    from: usize,
    /// The place in its lines of the last line it used.
    at: usize,
    /// The place in its lines of its next turn's first line, or its end.
    limit: usize,
    /// The time of the line that begins it, which is its first step's; none
    /// when the log holds no such line.
    began: Option<u64>,
    /// The last reading of the clock it gave.
    clock: Option<u64>,
    /// How the live turn ended.
    end: TurnEnd,
    /// Whether the replay is past the turn's panic, at what its thread's
    /// catch or Core's end does ([`World::unwound`]).
    unwound: bool,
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
    /// The `delivered` lines of the callbacks delivered inside the call
    /// answered last, until they are delivered at its return.
    inside: Vec<usize>,
    /// The `delivered` lines of the callbacks delivered inside the current
    /// turn's calls that ran: what each heard is matched to its `send` only
    /// after the call it ran inside ([`World::match_heard`]).
    ran: Vec<usize>,
    /// The place of the `delivered` line of the callback running now inside
    /// the call answered last.
    calling: Option<usize>,
    /// The event numbers given to the callbacks delivered, each its
    /// `delivered` line's.
    numbered: BTreeSet<NonZeroU64>,
    /// What [`World::wrote`] is next to say.
    wrote: Vec<Option<NonZeroU32>>,
    /// The place of the process's start point: the replay makes nothing
    /// recorded before it, which its restored state holds.
    start: usize,
    /// The start of each thread of a reader's that does not start at the
    /// process's start point: its root's, its workers' and its registration
    /// thread's.
    starts: BTreeMap<ThreadNo, ThreadStart>,
    /// What becomes of every recorded hand-off of the part
    /// ([`Deliveries`]), set once it is made.
    deliveries: Rc<Deliveries>,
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
            inside: Vec::new(),
            ran: Vec::new(),
            calling: None,
            numbered: BTreeSet::new(),
            wrote: Vec::new(),
            start: 0,
            starts: BTreeMap::new(),
            deliveries: Rc::default(),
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
        self.begin(thread, at);
    }

    /// Begins the turn of `thread` that the line at index `at` of its lines
    /// begins.
    fn begin(&mut self, thread: ThreadNo, at: usize) {
        self.ran.clear();
        self.calling = None;
        let Some(of) = self.process.threads.get(&thread) else {
            return;
        };
        let limit = self.limit(thread, &of.lines, at);
        self.used.extend(of.lines.get(at));
        let began = self.line(&of.lines, at).map(|line| line.t);
        self.turn = Some(Turn {
            thread,
            from: at,
            at,
            limit,
            began,
            clock: None,
            end: self.process.turn_end(thread, (at, limit)),
            unwound: false,
        });
    }

    /// Enters the end of its registrations that the registration thread made
    /// after its last turn, at its first call there the replay has yet to use,
    /// and says whether it made any. It may have stopped anywhere in it unless
    /// its last call returned ([`Process::registrations_ended`]).
    pub fn enter_end(&mut self) -> bool {
        self.ran.clear();
        self.calling = None;
        let process = Rc::clone(&self.process);
        let Some((thread, of)) = process
            .named(verbatim_recording::threads::REGISTRATIONS)
            .and_then(|thread| Some((thread, process.threads.get(&thread)?)))
        else {
            return false;
        };
        let turns = |place: &usize| process.begins_turn_at(*place);
        let last = of.lines.iter().rposition(turns).unwrap_or(0);
        let calls = |place: &usize| {
            matches!(
                process.lines.get(*place).map(|line| &line.kind),
                Some(Kind::Typed(_))
            )
        };
        let rest = of.lines.iter().enumerate().skip(last.saturating_add(1));
        let mut rest = rest.filter(|(_, place)| {
            calls(place) && !self.used.contains(place) && !self.turn_before_start(**place)
        });
        let Some((first, _)) = rest.next() else {
            return false;
        };
        let at = first.saturating_sub(1);
        let ended = process.registrations_ended();
        let end = if ended.is_some_and(|last| process.answer_of(last).is_some()) {
            TurnEnd::Finished
        } else {
            TurnEnd::Open { in_call: None }
        };
        self.turn = Some(Turn {
            thread,
            from: at,
            at,
            limit: of.lines.len(),
            began: self.line(&of.lines, at).map(|line| line.t),
            clock: None,
            end,
            unwound: false,
        });
        true
    }

    /// Uses the line at `place`, whose content the replay took from the
    /// recording.
    pub fn uses(&mut self, place: usize) {
        self.used.insert(place);
    }

    /// How the current turn ended live.
    #[must_use]
    pub fn turn_end(&self) -> TurnEnd {
        self.turn.map_or(TurnEnd::Finished, |turn| turn.end)
    }

    /// The replay is past the panic the current turn holds, if it holds one: at
    /// what the thread's catch, or Core's end, does after it.
    pub fn unwound(&mut self) {
        if let Some(turn) = &mut self.turn {
            turn.unwound = matches!(turn.end, TurnEnd::Panicked { .. });
        }
    }

    /// Whether the replay must use the line at `place` ([`must_use`]).
    fn owed(&self, place: usize) -> bool {
        let line = self.process.lines.get(place);
        line.is_some_and(|line| must_use(&line.kind).is_some())
    }

    /// The places of the current turn's lines that `which` picks and the
    /// replay has yet to use.
    fn unused_now(&self, which: impl Fn(usize) -> bool) -> Vec<usize> {
        let thread = self.turn.and_then(|turn| {
            let thread = self.process.threads.get(&turn.thread)?;
            Some((turn, thread))
        });
        thread.map_or_else(Vec::new, |(turn, thread)| {
            self.unused_in(thread, (turn.from, turn.limit), turn.end, which)
        })
    }

    /// The first line of the current turn's that the replay has yet to use, by
    /// its name.
    #[must_use]
    pub fn unused(&self) -> Option<String> {
        self.unused_now(|place| self.owed(place))
            .first()
            .map(|place| self.named(*place))
    }

    /// The first line of the current turn's that proves that its live thread
    /// went on past what the replay does now ([`Process::proof`]), by its
    /// name: one that proves that the turn ended, used or not, or one the
    /// replay has yet to use, whether or not it uses it later. Some prove
    /// nothing of it:
    ///
    /// - A line of a callback about to be delivered inside the call under way,
    ///   which ran before that call returned.
    /// - What a callback that ran inside an earlier call handed on, which the
    ///   replay uses only at the turn's end, though the live one wrote it
    ///   inside that call.
    /// - Before the turn's panic, a line past it: the thread's catch and end
    ///   say nothing of how far the work that panicked went. Past it, a line
    ///   before it.
    fn went_on(&self) -> Option<String> {
        self.proofs().first().map(|place| self.named(*place))
    }

    /// The places of the lines [`World::went_on`] finds, in order.
    fn proofs(&self) -> Vec<usize> {
        let Some((turn, of)) = self
            .turn
            .and_then(|turn| Some((turn, self.process.threads.get(&turn.thread)?)))
        else {
            return Vec::new();
        };
        let lines = of.lines.get(turn.from..turn.limit).unwrap_or_default();
        let proves = |place: usize| self.process.proof(of.role, lines, place);
        let within = |callbacks: &[usize], place: usize| {
            callbacks.iter().any(|delivered| {
                let end = self.process.callback_end(*delivered);
                (*delivered..end.unwrap_or(usize::MAX)).contains(&place)
            })
        };
        let sent = |place: usize| {
            let line = self.process.lines.get(place);
            matches!(line.map(|line| &line.kind), Some(Kind::Send(_)))
        };
        let this_side = |place: usize| match turn.end {
            TurnEnd::Panicked { at } => (place > at) == turn.unwound,
            TurnEnd::Finished | TurnEnd::Open { .. } => true,
        };
        let unused = self.unused_now(|place| proves(place) == Proof::WentOn);
        let unused = unused.into_iter().filter(|place| {
            !(within(&self.inside, *place) || sent(*place) && within(&self.ran, *place))
        });
        // The first line begins the turn, or came before the registrations' end.
        let ended = lines.iter().skip(1).copied();
        let ended = ended.filter(|place| proves(*place) == Proof::Ended);
        let mut found: Vec<usize> = unused.chain(ended).collect();
        found.retain(|place| this_side(*place));
        found.sort_unstable();
        found
    }

    /// The places of the lines of `thread`'s turn from `from` to `limit` in
    /// them, which ended as `end`, that `which` picks and the replay has yet
    /// to use. Past the turn's panic, if it holds one, only what the
    /// replay runs again there: what it handed on, and on Core's thread the
    /// acts of Core's end, which sends its unsent keys. None of a callback
    /// delivered inside a call that panicked, since the replay drops it.
    fn unused_in(
        &self,
        thread: &Thread,
        (from, limit): (usize, usize),
        end: TurnEnd,
        which: impl Fn(usize) -> bool,
    ) -> Vec<usize> {
        let lines = &thread.lines;
        let end = match end {
            TurnEnd::Panicked { at } => at,
            TurnEnd::Finished | TurnEnd::Open { .. } => usize::MAX,
        };
        let again = |kind: &Kind| {
            matches!(kind, Kind::Send(_))
                || thread.role == Role::Core
                    && matches!(kind, Kind::Typed(Typed(call)) if call.acts())
        };
        let mut unused = Vec::new();
        let mut dropped_until = 0;
        for place in lines.get(from..limit).unwrap_or_default().iter().copied() {
            let Some(kind) = self.process.lines.get(place).map(|line| &line.kind) else {
                continue;
            };
            if place < dropped_until || place >= end && !again(kind) {
                continue;
            }
            let used = if let Kind::Delivered(delivered) = kind {
                self.numbered.contains(&delivered.trace)
            } else {
                self.used.contains(&place)
            };
            if which(place) && !used {
                unused.push(place);
            }
            let end = self.process.callback_end(place);
            dropped_until = end
                .filter(|end| self.panics_between(lines, (place, *end)))
                .unwrap_or(dropped_until);
        }
        unused
    }

    /// The line at `place`, by its number in its log and its kind.
    pub(crate) fn named(&self, place: usize) -> String {
        let number = self.process.numbers.get(place);
        let number = number.map_or_else(|| format!("place {place}"), |n| format!("line {n}"));
        let kind = self.process.lines.get(place).map(|line| &line.kind);
        format!("{number}, {kind:?}")
    }

    /// Ends the current turn at a place the replay cannot enter, listed as
    /// a miss, so that no later call takes an answer from a turn gone
    /// stale.
    fn lost(&mut self, what: impl std::fmt::Display) {
        self.turn = None;
        self.wrong(what);
    }

    /// Begins a turn of `thread` at its first line, for the calls it made
    /// as it started, before any input.
    pub fn from_start(&mut self, thread: ThreadNo) {
        self.begin(thread, 0);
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

    /// Lists each line that no replayed code used of each turn that was run
    /// again, as [`must_use`] judges it: an act, a write that failed, a take
    /// or a callback changed what the recording's later inputs reacted to, so
    /// each is a miss, and the rest departures, since a later build may
    /// rightly make fewer. A turn never run is listed once, by its first line.
    /// Asked once the replay has run every turn. What it leaves out:
    ///
    /// - A turn before its thread's start point, which the restored state
    ///   holds.
    /// - What a thread wrote past its panic, as its catch and its stack's
    ///   unwinding did, but for what it handed on and the acts of Core's end.
    /// - The lines of a callback that panicked inside a call, which the replay
    ///   drops.
    /// - What a thread that no replay runs did, but for its acts.
    pub fn every_line_used(&self) {
        for (number, thread) in &self.process.threads {
            let lines = &thread.lines;
            let mut at = 0;
            while at < lines.len() {
                let limit = self.limit(*number, lines, at);
                let run = thread.role != Role::World;
                let end = self.process.turn_end(*number, (at, limit));
                for place in self.unused_in(thread, (at, limit), end, |place| self.owed(place)) {
                    let Some(kind) = self.process.lines.get(place).map(|line| &line.kind) else {
                        continue;
                    };
                    let Some(as_) = must_use(kind) else {
                        continue;
                    };
                    let acts = matches!(kind, Kind::Typed(Typed(call)) if call.acts());
                    if self.turn_before_start(place) || !run && !acts {
                        continue;
                    }
                    let what = format!(
                        "a recorded line the replay never used: {}",
                        self.named(place)
                    );
                    match as_ {
                        As::Miss => self.wrong(what),
                        As::Departure => self.differs(what),
                    }
                    if lines.get(at) == Some(&place) {
                        break;
                    }
                }
                at = limit;
            }
        }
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
        let core = role == Some(Role::Core);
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

    /// Matches the hand-off `content` on `route`, made now, to the turn's
    /// first recorded `send` not yet matched, a callback's delivered inside
    /// its calls aside: a thread hands on in its own order, so a hand-off is
    /// matched by its place, and a route or content that differs is a
    /// departure of that hand-off. One the turn holds none for is lacking.
    /// Says the line's place.
    pub fn match_send(&mut self, route: Route, content: &serde_json::Value) -> Option<usize> {
        let matched = self.matched(route, content, None);
        if matched.is_none() {
            self.lacks(Lack::HandOff(content.clone()));
        }
        matched
    }

    /// Matches `content`, what the callback of event `number` heard, as
    /// [`World::match_send`] does. It is matched after the call the callback
    /// ran inside, though the live callback handed it on before that call
    /// returned: so what proves that the callback ended, used by now or not,
    /// proves that the live one handed on no more.
    pub fn match_heard(
        &mut self,
        number: NonZeroU64,
        route: Route,
        content: &serde_json::Value,
    ) -> Option<usize> {
        let kind = |place: usize| self.process.lines.get(place).map(|line| &line.kind);
        let is = |place: &usize| matches!(kind(*place), Some(Kind::Delivered(line)) if line.trace == number);
        let callback = self.ran.iter().copied().find(is);
        let matched = self.matched(route, content, callback);
        if matched.is_none() {
            let past = callback.and_then(|delivered| self.callback_ended(delivered));
            let past = past.or_else(|| self.went_on());
            self.judge_lack(past.as_deref(), Lack::HandOff(content.clone()));
        }
        matched
    }

    /// The first line of the current turn's that proves that the callback
    /// delivered at `delivered`, inside a call of it, ran to its end, by its
    /// name: what it handed on, the last thing it does, or any line past its
    /// own, such as the call's answer.
    fn callback_ended(&self, delivered: usize) -> Option<String> {
        let turn = self.turn?;
        let lines = &self.process.threads.get(&turn.thread)?.lines;
        let end = self.process.callback_end(delivered)?;
        let at = lines.iter().position(|place| *place == delivered)?;
        let own = self.process.own_lines(lines, at, |place| place >= end);
        let handed = own.into_iter().find(|place| self.sent(*place).is_some());
        let mut turn = lines.iter().take(turn.limit).copied();
        let ended = handed.or_else(|| turn.find(|place| *place >= end));
        ended.map(|place| self.named(place))
    }

    /// [`World::match_send`]'s matching, among the lines of the callback
    /// delivered inside a call at `inside`, where it names one: none where
    /// they hold no hand-off not yet matched.
    fn matched(
        &mut self,
        route: Route,
        content: &serde_json::Value,
        inside: Option<usize>,
    ) -> Option<usize> {
        let sends = self.hand_offs(inside);
        let (place, recorded) = sends.first()?;
        self.used.insert(*place);
        let on = match self.process.lines.get(*place).map(|line| &line.kind) {
            Some(Kind::Send(Sent::Hand { route, .. })) => Some(*route),
            _ => None,
        };
        if recorded != content || on != Some(route) {
            self.differs(format_args!(
                "a hand-off differs from its recorded one: replayed {content} on {route:?}, \
                 recorded {recorded} on {on:?}"
            ));
        }
        Some(*place)
    }

    /// Uses the turn's first `send` of a hand-off not yet matched whose
    /// content `is` says, and gives its content, if it holds one: for what
    /// the replay's Core hands on in a form the replay does not write whole,
    /// or to another thread than its own.
    pub fn claim_send(
        &mut self,
        is: impl Fn(&serde_json::Value) -> bool,
    ) -> Option<serde_json::Value> {
        let sends = self.hand_offs(None);
        let (place, sent) = sends.into_iter().find(|(_, sent)| is(sent))?;
        self.used.insert(place);
        Some(sent)
    }

    /// The hand-offs of the current turn not yet matched, each with the
    /// place of its `send`, in order: the turn's own, or those of the callback
    /// delivered inside one of its calls at `inside`.
    fn hand_offs(&self, inside: Option<usize>) -> Vec<(usize, serde_json::Value)> {
        let Some(turn) = self.turn else {
            return Vec::new();
        };
        let Some(lines) = self
            .process
            .threads
            .get(&turn.thread)
            .map(|thread| &thread.lines)
        else {
            return Vec::new();
        };
        let end = lines.get(turn.limit).copied().unwrap_or(usize::MAX);
        let callback =
            inside.and_then(|delivered| Some((delivered, self.process.callback_end(delivered)?)));
        let own: Vec<usize> = if let Some((delivered, end)) = callback {
            let at = lines
                .iter()
                .position(|place| *place == delivered)
                .unwrap_or(lines.len());
            self.process.own_lines(lines, at, |place| place >= end)
        } else {
            let first = lines.get(turn.from).copied();
            let own = self
                .process
                .own_lines(lines, turn.from, |place| place >= end);
            first.into_iter().chain(own).collect()
        };
        own.iter()
            .filter(|place| !self.used.contains(place))
            .filter_map(|place| Some((*place, self.sent(*place)?)))
            .collect()
    }

    /// Uses the turn's `send` of the message at `at`, made now by Core; one
    /// the turn holds none for is lacking.
    pub fn match_pipe_send(&mut self, at: PipePlace) {
        let ahead = self.ahead();
        let found = ahead.into_iter().find(|(_, place)| {
            matches!(self.process.lines.get(*place).map(|line| &line.kind),
                Some(Kind::Send(Sent::Pipe(sent))) if *sent == at)
        });
        match found {
            Some((_, place)) => {
                self.used.insert(place);
            }
            None => self.lacks(Lack::ToReader(at)),
        }
    }

    /// The place on its pipe, as the replayed shell counted it, of each
    /// message to Core the replay made since this was last asked, in order,
    /// each judged against its recorded `send` as it was made; none for one
    /// whose `send` the turn lacks, which no live reader wrote.
    pub fn wrote(&mut self) -> Vec<Option<NonZeroU32>> {
        std::mem::take(&mut self.wrote)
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

    /// Judges `lack`, which the replay made now and the recording lacks: a
    /// miss or a departure unless the live thread may have stopped before it
    /// ([`Judge::lacks`]). It is judged at once: a line the replay has yet to
    /// use now is proof, though it uses it later. In a callback inside a call,
    /// so is what proves that callback's end.
    pub fn lacks(&self, lack: Lack) {
        let calling = self.calling;
        let ended = calling.and_then(|delivered| self.callback_ended(delivered));
        let later = ended.or_else(|| self.went_on());
        self.judge_lack(later.as_deref(), lack);
    }

    /// Judges `lack` with `later`, the line that proves that the live thread
    /// went on without it.
    fn judge_lack(&self, later: Option<&str>, lack: Lack) {
        let end = (self.turn_end(), later);
        let mut judge = self.judge.borrow_mut();
        judge.lacks(&self.process.id, self.role(), end, lack);
    }

    /// What the current turn's thread is to the replay; with no turn, in which
    /// nothing is excused, a thread's it does not run.
    fn role(&self) -> Role {
        let thread = self.turn.map(|turn| turn.thread);
        let thread = thread.and_then(|thread| self.process.threads.get(&thread));
        thread.map_or(Role::World, |thread| thread.role)
    }

    /// The replayed reader's root ended its reader in the current turn, with
    /// exit code `code`, for a reason of its own, `why`, by its kind and the
    /// reason's text. The log tells a reader's end only by its exit code, which
    /// finalizing a recording writes: where the live main thread quit there with
    /// the same code, the two agree; where its log names no code, as a dump's,
    /// it may have ended so, or at its pipe's end, so the end is excused unless
    /// something but the quit proves that the turn went on; and otherwise the
    /// live one did not end so.
    pub fn reader_ended(&self, code: u32, (reader, why): (&'static str, String)) {
        let lack = Lack::ReaderEnd(reader, why);
        let quit = self
            .turn
            .is_some_and(|turn| self.process.quits_in(turn.thread, (turn.from, turn.limit)));
        match self.process.exit() {
            Some(exit) if quit && exit == code => {}
            None if quit => {
                let mut proofs = self.proofs().into_iter();
                let later = proofs.find(|place| !self.process.quits(*place));
                let later = later.map(|place| self.named(place));
                let open = (TurnEnd::Open { in_call: None }, later.as_deref());
                let mut judge = self.judge.borrow_mut();
                judge.lacks(&self.process.id, self.role(), open, lack);
            }
            Some(_) | None => self.lacks(lack),
        }
    }

    /// Lists what no recording holds ([`Judge::wrong`]).
    pub fn wrong(&self, what: impl std::fmt::Display) {
        self.judge.borrow_mut().wrong(&self.process.id, what);
    }

    /// Lists what the recording holds otherwise ([`Judge::differs`]).
    pub fn differs(&self, what: impl std::fmt::Display) {
        self.judge.borrow_mut().differs(&self.process.id, what);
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

    /// How a write to Core made now at the place `at`, as the replayed shell
    /// counted it, ended: it takes the turn's next unused pipe `send` line,
    /// and departs where that line's place is another, so that a replay that
    /// sent one message more or fewer before is found by the place, not
    /// trusted from the line; when the thread's line after it is the
    /// `unwritten` line of that write failing as it was made, the turn moves
    /// on to it and its error is given. A write the turn holds no `send` for
    /// is lacking.
    pub fn unwritten(&mut self, at: NonZeroU32) -> Option<std::io::Error> {
        let ahead = self.ahead();
        let kind = |place: usize| self.process.lines.get(place).map(|line| &line.kind);
        let found = ahead.iter().find_map(|(at, place)| {
            let Some(Kind::Send(Sent::Pipe(sent))) = kind(*place) else {
                return None;
            };
            (!self.used.contains(place)).then_some((*at, *place, sent.place))
        });
        let Some((line, place, sent)) = found else {
            self.lacks(Lack::ToCore);
            self.wrote.push(None);
            return None;
        };
        if sent != at {
            self.differs(format_args!(
                "a message to Core at place {at} was recorded at place {sent}"
            ));
        }
        let after = ahead
            .iter()
            .copied()
            .find(|(each, _)| *each == line.saturating_add(1));
        let failed = after.and_then(|(next, failed)| match kind(failed) {
            Some(Kind::Unwritten(Unwritten::Sending { error, .. })) => {
                Some((next, failed, error.error()))
            }
            Some(_) | None => None,
        });
        self.used.insert(place);
        let Some((next, failed, error)) = failed else {
            self.wrote.push(Some(at));
            return None;
        };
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
            self.lacks(Lack::Clock);
            return None;
        };
        self.reach(at);
        self.used.insert(place);
        let turn = self.turn.as_mut()?;
        if let Some(last) = turn.clock.replace(us).filter(|last| us < *last) {
            self.wrong(format_args!(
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
            self.wrong("an input taken in no turn");
        }
        began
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
            self.lacks(Lack::Call(call.clone()));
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
        self.lacks(Lack::Answer(call.clone()));
        None
    }
}

mod turns;
pub use turns::Turns;

mod delivered;
#[cfg(test)]
pub(crate) mod tests;
