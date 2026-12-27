//! One process's recorded world, as the replay answers its calls from it: a
//! cursor for each of its threads, the one the replay runs now, and the sinks of
//! the hooks and handlers the replay set, by their recorded ids.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;

use verbatim_recording::ids::ThreadNo;
use verbatim_recording::line::{Kind, Over, Take};
use verbatim_windows_calls::api::{Asked, Call, Refusal, ReplayedSink, WinEventSink};
use verbatim_windows_calls::object::ObjectId;

use crate::caught::Caught;
use crate::judge::Judge;
use crate::recording::{Process, ReaderThread, Role};
use crate::starts::ThreadStart;
use cursor::{Cursor, Within};

/// The turn the replay runs now.
#[derive(Clone, Copy, Debug)]
struct Turn {
    /// Its thread.
    thread: ThreadNo,
    /// The place of the line that begins it.
    from: usize,
}

/// One process's world.
#[derive(Debug)]
pub struct World {
    process: Rc<Process>,
    judge: Rc<RefCell<Judge>>,
    turn: Option<Turn>,
    /// Where the replay of each thread is, of each it has come to.
    cursors: BTreeMap<ThreadNo, Cursor>,
    /// The sinks of the hooks the replay set, by each hook's recorded id.
    hooks: BTreeMap<ObjectId, Rc<WinEventSink>>,
    /// The sinks of the UI Automation handlers the replay added, by each
    /// handler's recorded id.
    handlers: BTreeMap<ObjectId, Rc<ReplayedSink>>,
    /// The event numbers given to the callbacks delivered, each its
    /// `delivered` line's.
    numbered: BTreeSet<NonZeroU64>,
    /// What [`World::wrote`] is next to say.
    wrote: Vec<Option<NonZeroU32>>,
    /// The place of the process's start point: the replay makes nothing
    /// recorded before it, which its restored state holds.
    start: usize,
    /// The start of each thread that does not start at the process's start
    /// point: speech's, or a reader's root's, its workers' and its registration
    /// thread's.
    starts: BTreeMap<ThreadNo, ThreadStart>,
}

impl World {
    /// The world of `process`, whose misses and departures `judge` lists.
    #[must_use]
    pub fn new(process: Rc<Process>, judge: Rc<RefCell<Judge>>) -> Self {
        Self {
            process,
            judge,
            turn: None,
            cursors: BTreeMap::new(),
            hooks: BTreeMap::new(),
            handlers: BTreeMap::new(),
            numbered: BTreeSet::new(),
            wrote: Vec::new(),
            start: 0,
            starts: BTreeMap::new(),
        }
    }

    /// The process whose log this is.
    pub(crate) fn process(&self) -> &Rc<Process> {
        &self.process
    }

    /// The number and the kind of the line at `place` that opens a span of its
    /// thread's, or is a key's record; none for any other, which its thread's
    /// cursor alone gives.
    #[must_use]
    pub fn opener(&self, place: usize) -> Option<(u64, &Kind)> {
        let kind = &self.process.lines.get(place)?.kind;
        let opens = self.process.begins_span(place) || matches!(kind, Kind::Key(_));
        let number = self.process.numbers.get(place).copied()?;
        opens.then_some((number, kind))
    }

    /// The place and the kind of the line that another names by `number`.
    #[must_use]
    pub fn numbered(&self, number: NonZeroU64) -> Option<(usize, &Kind)> {
        let place = self.process.place(number.get())?;
        Some((place, &self.process.lines.get(place)?.kind))
    }

    /// The first thread named `name`.
    #[must_use]
    pub fn named(&self, name: &str) -> Option<ThreadNo> {
        self.process.named(name)
    }

    /// The cursor of `thread`, at its start point where the replay first comes
    /// to it; none for a thread the process has not.
    fn cursor(&mut self, thread: ThreadNo) -> Option<&mut Cursor> {
        if !self.cursors.contains_key(&thread) {
            let start = self.start_of(thread);
            let cursor = Cursor::new((&self.process, &self.judge), thread, start)?;
            self.cursors.insert(thread, cursor);
        }
        self.cursors.get_mut(&thread)
    }

    /// The cursor of the turn the replay runs now.
    fn now_at(&mut self) -> Option<&mut Cursor> {
        let thread = self.turn?.thread;
        self.cursors.get_mut(&thread)
    }

    /// What `ask` gives of the current turn's cursor; none, listed, with no turn
    /// entered.
    fn asks<T>(&mut self, ask: impl FnOnce(&mut Cursor) -> Option<T>) -> Option<T> {
        if let Some(cursor) = self.now_at() {
            return ask(cursor);
        }
        self.wrong("asked in no turn");
        None
    }

    /// Enters the turn of `thread` that its line at `place` begins, and says
    /// whether it did. Its replay is over where it did not, at a miss listed
    /// now or before: the turn is not to be run.
    pub fn enter(&mut self, thread: ThreadNo, place: usize) -> bool {
        self.turn = None;
        let Some(cursor) = self.cursor(thread) else {
            self.wrong(format_args!("thread {thread:?} has no lines"));
            return false;
        };
        let opened = cursor.open(place);
        self.turn = Some(Turn {
            thread,
            from: place,
        });
        opened
    }

    /// Begins a turn of `thread` at its first line that opens a span, for the
    /// calls it made as it started, before any input.
    pub fn from_start(&mut self, thread: ThreadNo) -> bool {
        let of = self.process.threads.get(&thread);
        let mut lines = of.into_iter().flat_map(|of| of.lines.iter().copied());
        let first = lines.find(|place| self.process.begins_span(*place));
        self.enter(thread, first.unwrap_or(usize::MAX))
    }

    /// Goes on with what the registration thread did after its last turn, and
    /// says whether it has any lines.
    pub fn enter_end(&mut self) -> bool {
        let registrations = verbatim_recording::threads::REGISTRATIONS;
        let Some(thread) = self.process.named(registrations) else {
            return false;
        };
        self.turn = Some(Turn {
            thread,
            from: usize::MAX,
        });
        self.cursor(thread).map(Cursor::go_on).is_some()
    }

    /// The current turn's work is what its thread's catch contains, which tells
    /// of a panic inside the recorder's lock by `line`.
    pub fn contain(&mut self, line: CatchLine) {
        if let Some(cursor) = self.now_at() {
            cursor.contain(line);
        }
    }

    /// The current turn's contained work is over, by `caught`, a panic of the
    /// replay's own, if it had one: whether it unwound, as the live one did or
    /// as the replay did alone, which is listed.
    pub fn unwound(&mut self, caught: Option<&Caught>) -> bool {
        self.now_at()
            .map_or(caught.is_some(), |cursor| cursor.unwound(caught))
    }

    /// Whether the current turn is still held against its thread's lines: false from what
    /// was asked for and not given, a miss or a note, to the turn's end.
    pub fn goes_on(&mut self) -> bool {
        self.now_at().is_some_and(|cursor| cursor.goes_on())
    }

    /// Whether the replay of the reader's root is over at a miss, from which
    /// what its other threads never got of it follows.
    #[must_use]
    pub fn root_stopped(&self) -> bool {
        self.stopped(ReaderThread::Root)
    }

    /// Whether the replay of the reader's thread `which` is over, as
    /// [`Self::root_stopped`] says of its root's.
    #[must_use]
    pub fn stopped(&self, which: ReaderThread) -> bool {
        let is = |thread: &ThreadNo| {
            let of = self.process.threads.get(thread);
            of.is_some_and(|of| of.role == Role::Reader(which))
        };
        let mut cursors = self.cursors.iter();
        cursors.any(|(thread, cursor)| cursor.stopped() && is(thread))
    }

    /// Whether the replay of `thread` is over with lines of its own left, at a
    /// miss.
    pub fn cut_short(&mut self, thread: ThreadNo) -> bool {
        self.cursor(thread).is_some_and(Cursor::cut_short)
    }

    /// Notes that this process had not taken `what` as its log ended
    /// ([`Judge::untaken`]).
    pub fn untaken(&self, what: String) {
        self.judge.borrow_mut().untaken(&self.process.id, what);
    }

    /// Ends the current turn's thread's replay at `what`, a miss, listed unless
    /// it is over already.
    pub fn stops(&mut self, what: impl std::fmt::Display) {
        match self.now_at() {
            Some(cursor) => cursor.stop(what),
            None => self.wrong(what),
        }
    }

    /// Ends the current turn's thread's replay with nothing listed, at what follows
    /// from another thread's miss.
    pub fn leave(&mut self) {
        if let Some(cursor) = self.now_at() {
            cursor.leave();
        }
    }

    /// The sink of the hook the recording names `hook`, as the replay set
    /// it.
    #[must_use]
    pub fn hook_sink(&self, hook: ObjectId) -> Option<Rc<WinEventSink>> {
        self.hooks.get(&hook).cloned()
    }

    /// The sink of the handler the replay added under recorded id
    /// `handler`.
    #[must_use]
    pub fn handler_sink(&self, handler: ObjectId) -> Option<Rc<ReplayedSink>> {
        self.handlers.get(&handler).cloned()
    }

    /// Starts the process at its start point, the line at `place`.
    pub fn start_at(&mut self, place: usize) {
        self.start_threads(place, BTreeMap::new());
    }

    /// Starts each thread `starts` names as it says, the others at the
    /// process's start point, the line at `place`.
    pub fn start_threads(&mut self, place: usize, starts: BTreeMap<ThreadNo, ThreadStart>) {
        self.start = place;
        self.starts = starts;
        self.cursors.clear();
    }

    /// Starts `thread` at the line at `place`, its part's, and the others where
    /// they do.
    pub fn start_thread(&mut self, thread: ThreadNo, place: usize) {
        self.starts.insert(thread, ThreadStart::At(place));
        self.cursors.remove(&thread);
    }

    /// Starts each worker with no part of its restored root's by the number of the
    /// next one that root starts, `next`: a later one at its thread's first line,
    /// since the re-run root starts it and gives it every job; one that root had
    /// let go before, never.
    pub fn start_workers(&mut self, next: u64) {
        for (number, thread) in &self.process.threads {
            let Role::Reader(ReaderThread::Worker(worker)) = thread.role else {
                continue;
            };
            let first = thread.lines.first().filter(|_| worker >= next);
            let start = first.map_or(ThreadStart::Never, |first| ThreadStart::At(*first));
            self.starts.entry(*number).or_insert(start);
        }
    }

    /// Where the replay of `thread` starts.
    pub(crate) fn start_of(&self, thread: ThreadNo) -> ThreadStart {
        let own = self.starts.get(&thread).copied();
        own.unwrap_or(ThreadStart::At(self.start))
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
        let start = thread.map_or(ThreadStart::At(self.start), |thread| self.start_of(thread));
        let began = self.process.began(place);
        began.is_none_or(|began| !start.runs(began))
    }

    /// Ends the replay, once it has run every turn: lists the first line left of
    /// each thread it runs, whose replay is not over at a miss already. A thread
    /// that no replay runs owes only its acts.
    pub fn every_line_used(&mut self) {
        let process = Rc::clone(&self.process);
        for thread in process.threads.keys() {
            if let Some(cursor) = self.cursor(*thread) {
                cursor.finish();
            }
        }
    }

    /// Lets go of the sinks of the handlers the replay added, as it ends: each
    /// holds this world, which holds it, so neither would ever be freed.
    pub fn let_go_of_handlers(&mut self) {
        self.handlers.clear();
    }

    /// The loop of the current turn's thread, `whose`, ended in the turn, as
    /// `over` says: its `over` line comes next, and says the same.
    pub fn ended(&mut self, whose: &'static str, over: &Over) {
        let _ = self.asks(|cursor| cursor.over(whose, over));
    }

    /// Lists what no recording holds ([`Judge::wrong`]).
    pub fn wrong(&self, what: impl std::fmt::Display) {
        self.judge.borrow_mut().wrong(&self.process.id, what);
    }

    /// Lists `what` ([`Self::wrong`]), found in the turn that a line begins, with
    /// that line's number.
    pub fn wrong_here(&self, what: impl std::fmt::Display) {
        let number = self
            .turn
            .and_then(|turn| self.process.numbers.get(turn.from));
        match number {
            Some(number) => self.wrong(format_args!("at line {number}, {what}")),
            None => self.wrong(what),
        }
    }

    /// Lists what the recording holds otherwise ([`Judge::differs`]).
    pub fn differs(&self, what: impl std::fmt::Display) {
        self.judge.borrow_mut().differs(&self.process.id, what);
    }

    /// Whether the gate refuses now: by its `refused` line, where that is next. A
    /// gate that let a call through is known by the call's own line, which the
    /// replay asks for next.
    pub fn refused(&mut self) -> bool {
        let abandoned = |why| matches!(why, Refusal::Abandoned);
        let cursor = self.now_at();
        cursor.is_some_and(|cursor| cursor.refusal(abandoned).is_some())
    }

    /// Why the callback just entered dropped its event, where its `refused` line
    /// is next.
    pub fn dropped(&mut self) -> Option<Refusal> {
        let dropped = |why| matches!(why, Refusal::InUse | Refusal::NoApartment);
        self.now_at()?.refusal(dropped)
    }

    /// The time of the line that begins the current turn.
    fn opened(&self) -> Option<u64> {
        let line = self.process.lines.get(self.turn?.from);
        line.map(|line| line.t)
    }

    /// Whether the thread's timer, set for `due`, is stepped now, at its own
    /// `take`, whose due it is held against ([`Source::timer`]).
    ///
    /// [`Source::timer`]: verbatim_windows_calls::api::Source::timer
    #[must_use]
    pub fn timer(&self, due: u64) -> bool {
        let line = self.turn.and_then(|turn| self.process.lines.get(turn.from));
        let recorded = match line.map(|line| &line.kind) {
            Some(Kind::Take(Take::Timer { due })) => Some(*due),
            Some(_) | None => None,
        };
        if recorded != Some(due) {
            self.due_differs(due, recorded);
        }
        self.has_come(due)
    }

    /// Whether the thread's timer, set for `due`, is stepped before the turn's
    /// input: where it had come as the turn began, as live, whose step's `due`
    /// line is then next ([`Source::due`]).
    ///
    /// [`Source::due`]: verbatim_windows_calls::api::Source::due
    pub fn due(&mut self, due: Option<u64>) -> bool {
        let Some(due) = due.filter(|due| self.has_come(*due)) else {
            return false;
        };
        let Some(recorded) = self.asks(|cursor| cursor.due(due)) else {
            return false;
        };
        if recorded != due {
            self.due_differs(due, Some(recorded));
        }
        true
    }

    /// Lists that the thread's timer was set for `due` where the recording holds
    /// `recorded`.
    fn due_differs(&self, due: u64, recorded: Option<u64>) {
        self.differs(format_args!(
            "a thread's timer due otherwise: replayed {due}, recorded {recorded:?}"
        ));
    }

    /// Whether `due` had come as the current turn began.
    fn has_come(&self, due: u64) -> bool {
        self.opened().is_some_and(|began| due <= began)
    }

    /// A clock read made now, by its line.
    pub fn now(&mut self) -> Option<u64> {
        self.asks(Cursor::clock)
    }

    /// The time of the line that begins the current turn; none where that turn
    /// is not run, or, listed as a miss, with no turn entered.
    #[must_use]
    pub fn began(&mut self) -> Option<u64> {
        self.asks(|cursor| (!cursor.stopped()).then_some(()))?;
        self.opened()
    }

    /// The id that the line of the call `asked` gives, made now, holds of what
    /// it registers, which [`Turns`] then answers.
    pub fn registering(&mut self, asked: &Asked) -> Option<ObjectId> {
        self.asks(|cursor| cursor.registering(asked))
    }

    /// The number of the line of the typed `call` made now.
    fn called(&mut self, call: &Call) -> Option<NonZeroU64> {
        self.asks(|cursor| cursor.call(call))
    }

    /// What the call `asked`, at the line numbered `call`, did next.
    fn within(&mut self, call: NonZeroU64, asked: &Call) -> Option<Within> {
        self.asks(|cursor| cursor.within(call, asked))
    }

    /// The recorded answer to a typed call that no callback ran inside.
    #[cfg(test)]
    pub(crate) fn typed(&mut self, call: &Call) -> Option<verbatim_recording::line::Json> {
        let number = self.called(call)?;
        match self.within(number, call)? {
            Within::Returned(answer) => Some(answer),
            Within::Calls(place) => panic!("a callback at {place}"),
        }
    }
}

mod cursor;
pub use cursor::CatchLine;

mod turns;
pub use turns::Turns;

mod sends;
pub use sends::SPOKEN;

mod runs;
#[cfg(test)]
pub(crate) mod tests;
