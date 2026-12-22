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
use verbatim_windows_calls::api::{Asked, Call, Registration, ReplayedSink, WinEventSink};
use verbatim_windows_calls::object::ObjectId;

use crate::judge::{As, Judge, Lack, Past, Position, must_use};
use crate::recording::{Process, Role, Thread};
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
    /// Whether it is its thread's last ([`Process::is_last`]).
    last: bool,
    /// The place of the panic the live thread ended it with, if it did.
    panicked: Option<usize>,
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
    /// The call answered last, by its place, where its recorded one never
    /// returned, until the callbacks delivered inside it ran.
    unreturned: Option<(usize, Call)>,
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
            unreturned: None,
            numbered: BTreeSet::new(),
            wrote: Vec::new(),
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
        self.begin(thread, at);
    }

    /// Begins the turn of `thread` that the line at index `at` of its lines
    /// begins.
    fn begin(&mut self, thread: ThreadNo, at: usize) {
        self.ran.clear();
        self.calling = None;
        self.unreturned = None;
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
            last: self.process.is_last(thread, (at, limit)),
            panicked: self.process.panicked(thread, (at, limit)),
            unwound: false,
        });
    }

    /// Enters the end of its registrations that the registration thread made
    /// after its last turn, at its first call there the replay has yet to use,
    /// and says whether it made any.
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
        self.turn = Some(Turn {
            thread,
            from: at,
            at,
            limit: of.lines.len(),
            began: self.line(&of.lines, at).map(|line| line.t),
            clock: None,
            last: true,
            panicked: None,
            unwound: false,
        });
        true
    }

    /// Uses the line at `place`, whose content the replay took from the
    /// recording.
    pub fn uses(&mut self, place: usize) {
        self.used.insert(place);
    }

    /// Whether the live thread may have stopped in the current turn: it is its
    /// last, or it panicked in it.
    #[must_use]
    pub fn may_stop(&self) -> bool {
        self.turn
            .is_some_and(|turn| turn.last || turn.panicked.is_some())
    }

    /// The place of the panic the live thread ended the current turn with, if
    /// it did ([`Process::panicked`]).
    #[must_use]
    pub fn panicked(&self) -> Option<usize> {
        self.turn.and_then(|turn| turn.panicked)
    }

    /// The replay is past the panic the current turn holds, if it holds one: at
    /// what the thread's catch, or Core's end, does after it.
    pub fn unwound(&mut self) {
        if let Some(turn) = &mut self.turn {
            turn.unwound = turn.panicked.is_some();
        }
    }

    /// Whether the replay must use the line at `place` ([`must_use`]).
    fn owed(&self, place: usize) -> bool {
        let line = self.process.lines.get(place);
        line.is_some_and(|line| must_use(&line.kind).is_some())
    }

    /// The places of the current turn's lines that the replay must use and has
    /// yet to.
    fn unused_now(&self) -> Vec<usize> {
        let thread = self.turn.and_then(|turn| {
            let thread = self.process.threads.get(&turn.thread)?;
            Some((turn, thread))
        });
        thread.map_or_else(Vec::new, |(turn, thread)| {
            self.unused_in(thread, (turn.from, turn.limit), turn.panicked)
        })
    }

    /// The first line of the current turn's that the replay has yet to use, by
    /// its name.
    #[must_use]
    pub fn unused(&self) -> Option<String> {
        self.unused_now().first().map(|place| self.named(*place))
    }

    /// Where the current turn's thread is in its log, or, where `callback` names
    /// one by its `delivered` line, that callback inside a call of it: the one
    /// answer to whether the live thread went on past what the replay does now.
    ///
    /// - A turn that another follows, and a callback that the next callback or
    ///   its call's answer follows, ran to its end.
    /// - A turn that panicked stopped there, whatever followed it.
    /// - Any other goes on while it holds a line that the replay must use and
    ///   has yet to. On the near side of the turn's panic, only a line before
    ///   it counts, and past it only one after it. No line of a callback that
    ///   ran already does: the replay is past them, though it matches what
    ///   that callback heard only at the turn's end.
    fn position(&self, callback: Option<usize>) -> Position {
        let Some(turn) = self.turn else {
            return Position::WentOn;
        };
        let working = turn.panicked.is_some() && !turn.unwound;
        let over = |delivered| {
            let end = self.process.callback_end(delivered);
            end.is_some_and(|end| end < self.process.lines.len())
        };
        if !turn.last && !working || callback.is_some_and(over) {
            return Position::WentOn;
        }
        let ran = |place: usize| {
            self.ran.iter().any(|delivered| {
                let end = self.process.callback_end(*delivered);
                (*delivered..end.unwrap_or(usize::MAX)).contains(&place)
            })
        };
        let this_side = |place: usize| turn.panicked.is_none_or(|at| (place > at) == turn.unwound);
        let ahead = self.unused_now();
        let ahead = ahead.into_iter().find(|at| this_side(*at) && !ran(*at));
        match ahead {
            Some(place) => Position::Before(self.named(place)),
            None if turn.panicked.is_some() => Position::Past(Past::Panic),
            None => Position::Past(Past::LastLine {
                clean: self.process.quit(),
            }),
        }
    }

    /// The places of the lines of `thread`'s turn from `from` to `limit` in
    /// them that the replay must use ([`must_use`]) and has yet to. Past the
    /// turn's panic, at `panicked`, if it holds one, only what the replay runs
    /// again there: what it handed on, and on Core's thread the
    /// acts of Core's end, which sends its unsent keys. None of a callback
    /// delivered inside a call that panicked, since the replay drops it.
    fn unused_in(
        &self,
        thread: &Thread,
        (from, limit): (usize, usize),
        panicked: Option<usize>,
    ) -> Vec<usize> {
        let lines = &thread.lines;
        let end = panicked.unwrap_or(usize::MAX);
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
            if self.owed(place) && !used {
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
                let panicked = self.process.panicked(*number, (at, limit));
                for place in self.unused_in(thread, (at, limit), panicked) {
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
    /// departure of that hand-off. On Core's thread it is the first on its
    /// route, since what Core hands speech, and what is posted there from
    /// outside its turns, are matched otherwise or by nothing. One the turn
    /// holds none for is lacking.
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
    /// returned, so it is judged by that callback's place in the log.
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
            self.judge_lack(self.position(callback), Lack::HandOff(content.clone()));
        }
        matched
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
        let on = |place: usize| match self.process.lines.get(place).map(|line| &line.kind) {
            Some(Kind::Send(Sent::Hand { route, .. })) => Some(*route),
            _ => None,
        };
        let thread = self
            .turn
            .and_then(|turn| self.process.threads.get(&turn.thread));
        let core = thread.is_some_and(|thread| thread.role == Role::Core);
        let sends = self.hand_offs(inside);
        let mut sends = sends.iter();
        let (place, recorded) = sends.find(|(place, _)| !core || on(*place) == Some(route))?;
        let on = on(*place);
        self.used.insert(*place);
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
    /// miss or a departure, unless the live thread's lines end here, where its
    /// replay stops with a note ([`Judge::lacks`]). It is judged at once: a
    /// line the replay has yet to use now lies ahead, though it uses it later.
    pub fn lacks(&self, lack: Lack) {
        self.judge_lack(self.position(self.calling), lack);
    }

    /// Judges `lack`, made at `position`.
    fn judge_lack(&self, position: Position, lack: Lack) {
        self.judge
            .borrow_mut()
            .lacks(&self.process.id, position, lack);
    }

    /// Judges the answer of the call at `call`, whose recorded one never
    /// returned, as `asked` made it, once the callbacks delivered inside it ran: its thread's lines end inside it, so
    /// any later one of its turn's lies ahead.
    fn left_unreturned(&self, call: usize, asked: Call) {
        let after = self.turn.and_then(|turn| {
            let lines = &self.process.threads.get(&turn.thread)?.lines;
            let limit = lines.get(turn.limit).copied().unwrap_or(usize::MAX);
            let end = turn.panicked.unwrap_or(limit);
            let at = lines.iter().position(|place| *place == call)?;
            let own = self.process.own_lines(lines, at, |place| place >= end);
            own.first().copied()
        });
        let position = after.map_or_else(
            || self.position(self.calling),
            |place| Position::Before(self.named(place)),
        );
        self.judge_lack(position, Lack::Answer(asked));
    }

    /// The replayed reader's root ended its reader in the current turn, with
    /// exit code `code`, for a reason of its own, `why`, by its kind and the
    /// reason's text. The log tells a reader's end only by its quit and its exit
    /// code, which finalizing a recording writes: where the live reader quit in
    /// its main thread's last turn with the same code, the two agree, and
    /// otherwise the log lacks the end.
    pub fn reader_ended(&self, code: u32, (reader, why): (&'static str, String)) {
        let quit = self.turn.is_some_and(|turn| turn.last) && self.process.quit();
        if quit && self.process.exit() == Some(code) {
            return;
        }
        self.lacks(Lack::ReaderEnd(reader, why));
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

    /// The turn's next unused recorded call of which `is` gives something: its
    /// index in the thread's lines, its place, and what was given.
    fn next_call<T>(&self, is: impl Fn(&Call) -> Option<T>) -> Option<(usize, usize, T)> {
        let unused = self.ahead().into_iter();
        let mut unused = unused.filter(|(_, place)| !self.used.contains(place));
        unused.find_map(|(at, place)| {
            let Kind::Typed(Typed(recorded)) = &self.process.lines.get(place)?.kind else {
                return None;
            };
            is(recorded).map(|found| (at, place, found))
        })
    }

    /// The id that the line of the call `asked` gives, made now, holds of what
    /// it registers: that of the turn's next unused recorded call so asked,
    /// which [`typed`](Self::typed) then answers; none, listed as a miss,
    /// where the turn holds none.
    pub fn registering(&mut self, asked: &Asked) -> Option<ObjectId> {
        let found = self.next_call(|recorded| {
            let Call::Registration(Registration::Sink { asked: of, id }) = recorded else {
                return None;
            };
            (of == asked).then_some(*id)
        });
        if found.is_none() {
            self.lacks(Lack::Registration(asked.clone()));
        }
        found.map(|(_, _, id)| id)
    }

    /// The recorded answer to the typed `call` made now: the turn's next
    /// unused recorded call equal to it; failing that, none, listed as a
    /// miss, since a call is never answered across a world input's arrival.
    pub fn typed(&mut self, call: &Call) -> Option<Json> {
        let found = self.next_call(|recorded| (recorded == call).then_some(()));
        let Some((at, place, ())) = found else {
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
        self.unreturned = Some((place, call.clone()));
        None
    }
}

mod turns;
pub use turns::Turns;

mod runs;
#[cfg(test)]
pub(crate) mod tests;
