//! Core in the replay: its real reducer, stepped as its shell steps it,
//! with each recorded item it took read back into the input the shell
//! makes of it, and its shell's effects done by the shell's neutral half
//! over the recording's answers.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::rc::Rc;

use verbatim_core::{HeldWork, Reducer, ToChild};
use verbatim_core_shell_logic::Composing;
use verbatim_core_shell_logic::checkpoint::ShellFacts;
use verbatim_core_shell_logic::child::FromChild;
use verbatim_core_shell_logic::recording::Recording;
use verbatim_core_shell_logic::serve::Lost;
use verbatim_core_shell_logic::start::{Ignored, KeysStart, Reducing};
use verbatim_core_shell_logic::{items, serve};
use verbatim_input::{KeyDecider, TableGeneration};
use verbatim_protocol::peer::PeerGeneration;
use verbatim_protocol::speech::SpeechAsk;
use verbatim_recording::ids::{LogId, PipePlace, ThreadNo};
use verbatim_recording::line::{CoreStop, Kind, Over, Profile, Take};
use verbatim_recording::threads;
use verbatim_speech::Renderer;
use verbatim_speech::reducer::ToSpeech;
use verbatim_windows_calls::api::{Missed, Replayed, ReplayedTurns, Turn, Untaken};
use verbatim_windows_calls::object::ObjectId;

use crate::caught::catching;
use crate::keys::{Hook, Keys};
use crate::speech::FromSpeech;
use crate::tables;
use crate::world::{CatchLine, Turns, World};
use breaking::Breaking;
use finished::Finished;
pub use read_back::Line;
use read_back::Waking;
pub(crate) use read_back::{Item, awaits_idle};
use replaying::Replaying;
pub use started::{Started, core_start, started};

/// A generation's number, as a departure gives it.
const fn number(generation: PeerGeneration) -> u64 {
    generation.0.0.get()
}

/// Where Core's reducer is.
#[derive(Debug)]
enum State {
    /// Before its start's `take`, with what its reducer begins with of the settings file.
    Unstarted(Box<verbatim_settings::Begins>),
    /// Stepping.
    Running(Box<Reducer>),
    /// It asked its shell to exit, which holds its records until the process
    /// ends.
    Leaving(Box<Reducer>),
    /// Its loop stopped, and its end sent its unsent keys.
    Exited,
    /// Its root part, or what a `take` of its thread names, did not read
    /// back: the replay listed it, which fails it, and steps nothing after.
    Unread,
    /// A read of its shell's that the recording does not answer stopped
    /// it: the replay listed the miss, which fails it, and steps nothing
    /// after it on a read it does not have.
    Missed(Missed),
}

/// How the replayed Core's loop stopped ([`Shell::Exited`]).
#[derive(Debug)]
enum Stopped {
    /// Core asked its shell to exit.
    Exit(verbatim_core::Exit),
    /// A read of its shell's missed ([`State::Missed`]).
    Missed(Missed),
    /// What its thread took did not read back ([`State::Unread`]).
    Unread,
    /// Its thread panicked, a wait of its failed, another of Core's threads
    /// was lost or no synthesizer could be started: its loop stopped, and its
    /// end sends its unsent keys.
    Ends(CoreStop),
}

/// Runs `run`, work of Core's thread, under the replay's catch: it unwound where
/// the live one did (`World::unwound`).
fn contained(
    world: &Rc<RefCell<World>>,
    run: impl FnOnce() -> Result<(), Stopped>,
) -> Result<(), Stopped> {
    let panicked = CoreStop::Panicked;
    let line = CatchLine::Over(Over::Stopped(panicked));
    world.borrow_mut().contain(line);
    let (ran, caught) = match catching(run) {
        Ok(ran) => (ran, None),
        Err(caught) => (Ok(()), Some(caught)),
    };
    if world.borrow_mut().unwound(caught.as_ref()) {
        return Err(Stopped::Ends(panicked));
    }
    ran
}

impl std::convert::From<Missed> for Stopped {
    fn from(miss: Missed) -> Self {
        Self::Missed(miss)
    }
}

impl std::convert::From<verbatim_core::Exit> for Stopped {
    fn from(asked: verbatim_core::Exit) -> Self {
        Self::Exit(asked)
    }
}

/// Something heard of Core, or asked of speech by it, in order, as the checks
/// ([`crate::checks`]) compare them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spoken {
    /// An utterance said: its id, and its `Say` hand-off's content, whole.
    Say(u64, serde_json::Value),
    /// An event's sound played: which, how loud and its number, as its line
    /// writes it.
    Sound(serde_json::Value),
    /// What Core asked of speech.
    Asked(SpeechAsk),
}

/// Core, replayed: its reducer, and its shell's replayed half, which the
/// loop's neutral half steps a turn at a time, as the recording woke Core's
/// thread (`verbatim_core_shell_logic::serve`).
#[derive(Debug)]
pub struct Core {
    thread: ThreadNo,
    /// Its thread's turns, over the recording.
    turns: ReplayedTurns<Turns>,
    state: State,
    shell: Replaying,
    /// Whether the checkpoint check runs, at each quiet turn restoring
    /// Core from its own saved form ([`Core::restore_quiet`]), with how
    /// many times it restored Core so far; none where it does not run.
    restores: Option<usize>,
    /// Whether it ran its start's turn to its end and went on ([`Core::start_ended`]).
    start_ended: bool,
}

impl Core {
    /// Core of log `log`, whose thread is `thread`, over `world`, from
    /// `from`, with the checkpoint check when `restores`.
    #[must_use]
    pub fn new(
        ids: (LogId, ThreadNo),
        world: Rc<RefCell<World>>,
        started: Started,
        from: (From, bool),
    ) -> Self {
        // From a root part, they are its shell's facts.
        let held = match from.0 {
            From::Start => Held::read(&world, &started),
            From::Checkpoint(_) => Ok(Held::nothing()),
        };
        Self::holding(ids, world, started, from, held)
    }

    /// [`Self::new`], with what its main thread `held`. A Core whose ignored
    /// processes the recording does not hold never starts: its replay listed
    /// the miss, which fails it.
    fn holding(
        (log, thread): (LogId, ThreadNo),
        world: Rc<RefCell<World>>,
        started: Started,
        (from, restores): (From, bool),
        held: Result<Held, Missed>,
    ) -> Self {
        let hook = match from {
            // The first table is given before Core's first turn, by the body the
            // live start runs, and held against its line there.
            From::Start => {
                world.borrow_mut().from_start(thread);
                let before = ReplayedTurns(Turns(Rc::clone(&world)));
                let first = KeysStart::new(started.begins.settings()).tell(&before);
                let recorded = tables::recorded(world.borrow().process(), first.generation);
                let tables = (first, recorded.unwrap_or_default());
                let decider = KeyDecider::fresh();
                let hook = (started.frequency, started.profile == Profile::Debug);
                Hook::Decided(Box::new(Keys::over(decider, tables, hook)))
            }
            From::Checkpoint(_) => Hook::Taken,
        };
        let (Held { ignored, renderer }, state) = match held {
            Ok(held) => (held, State::Unstarted(Box::new(started.begins))),
            Err(miss) => (Held::nothing(), State::Missed(miss)),
        };
        let mut core = Self {
            thread,
            turns: ReplayedTurns(Turns(Rc::clone(&world))),
            state,
            restores: restores.then_some(0),
            start_ended: false,
            shell: Replaying {
                log,
                windows: Composing::new(Replayed::new(Turns(Rc::clone(&world)))),
                menu: Replayed::new(Turns(Rc::clone(&world))),
                ready: (started.ready, Replayed::new(Turns(Rc::clone(&world)))),
                world,
                tickets: Vec::new(),
                children: replaying::Children::default(),
                hook,
                view: None,
                table: TableGeneration::FIRST,
                at: 0,
                facts: ShellFacts {
                    recording: Recording::Off,
                    ignored,
                    renderer,
                },
                outbox: Vec::new(),
                to_speech: Vec::new(),
                held_work: Vec::new(),
                spoken: Vec::new(),
                decisions: Vec::new(),
                finished: Finished::new(),
                breaking: Breaking::default(),
            },
        };
        match from {
            From::Checkpoint(place) => core.restore_at(place),
            From::Start => {}
        }
        core
    }

    /// Its log.
    #[must_use]
    pub const fn log(&self) -> LogId {
        self.shell.log
    }

    /// The answers of its process.
    #[must_use]
    pub const fn world(&self) -> &Rc<RefCell<World>> {
        &self.shell.world
    }

    /// Whether it ran its start's turn to its end and went on: not one that never
    /// took its start, that stopped or was to exit inside that turn, or that began at
    /// a root part, whose start is not run.
    #[must_use]
    pub const fn start_ended(&self) -> bool {
        self.start_ended
    }

    /// Core's records, while it runs.
    #[must_use]
    pub fn reducer(&self) -> Option<&Reducer> {
        match &self.state {
            State::Running(reducer) => Some(reducer),
            State::Unstarted(_)
            | State::Leaving(_)
            | State::Exited
            | State::Unread
            | State::Missed(_) => None,
        }
    }

    /// When Core's own timer is next due, while it runs.
    #[must_use]
    pub fn next_due(&self) -> Option<u64> {
        self.reducer()?.next_due().map(|due| due.at().0)
    }

    /// The messages Core wrote to its children since the last call, each
    /// at its place.
    pub fn written(&mut self) -> std::vec::Drain<'_, (PipePlace, ToChild)> {
        self.shell.outbox.drain(..)
    }

    /// What Core gave speech since the last call, each by the number of its
    /// `send`'s line.
    pub fn to_speech(&mut self) -> std::vec::Drain<'_, (NonZeroU64, ToSpeech)> {
        self.shell.to_speech.drain(..)
    }

    /// The held work it asked for since the last call.
    pub(crate) fn held_work(&mut self) -> std::vec::Drain<'_, (NonZeroU64, HeldWork)> {
        self.shell.held_work.drain(..)
    }

    /// The answers Core gave the control plane since the last call, in
    /// order.
    pub fn answered(&mut self) -> Vec<String> {
        self.shell.finished.answered()
    }

    /// What Core said, played and asked of speech, in order, each with the
    /// number of the line its turn began at, taken.
    pub fn spoken(&mut self) -> Vec<(u64, Spoken)> {
        std::mem::take(&mut self.shell.spoken)
    }

    /// Runs the turn Core's thread's line at `place` begins: a key the hook
    /// decided, or a `take`, given what the replayed readers wrote to Core's
    /// pipes, by the place of each message's `receive`, and what the replayed
    /// speech told it, `told`, by the number of its `send`'s line.
    pub fn woken(
        &mut self,
        place: usize,
        received: &mut BTreeMap<usize, FromChild>,
        told: &mut FromSpeech,
    ) {
        let line = self.shell.line(place);
        // From a later root part, the hook is not run again. A key's record is no
        // turn of its thread's.
        if let Some(Kind::Key(record)) = &line {
            if let Hook::Decided(keys) = &mut self.shell.hook
                && let Err(differs) = keys.decide(record)
            {
                self.shell
                    .wrong(format_args!("a key decided otherwise: {differs}"));
            }
            return;
        }
        if !self.shell.begin(self.thread, place) {
            return self.shell.finished.discard();
        }
        match line {
            Some(Kind::Take(take)) if matches!(self.state, State::Unstarted(_)) => {
                self.start(&take);
            }
            // A failed wait stopped its loop.
            Some(Kind::Halt(_)) => self.ended(&Err(Stopped::Ends(CoreStop::WaitFailed))),
            Some(Kind::Take(Take::Timer { .. })) => {
                let due = self.next_due();
                match (due, &self.state) {
                    (Some(due), _) => self.turn(Untaken::due(due)),
                    (None, State::Running(_)) => {
                        let mut world = self.shell.world.borrow_mut();
                        world.stops("a step of Core's timer, which the replayed Core has not set");
                    }
                    (None, _) => self.turn(Untaken::items([])),
                }
            }
            Some(Kind::Take(take)) => {
                let (told, message) = match &take {
                    Take::Line(number) => {
                        if let Some(told) = told.remove(number) {
                            (Some(told), None)
                        } else {
                            let sent = self.shell.sent(*number);
                            (None, sent.and_then(|sent| received.remove(&sent)))
                        }
                    }
                    Take::Key { .. } | Take::Off { .. } | Take::Timer { .. } => (None, None),
                };
                match told {
                    Some(told) if matches!(self.state, State::Running(_)) => {
                        self.turn(Untaken::items([told.map(Waking::Item)]));
                    }
                    // Past its end Core takes what it was told as recorded.
                    Some(_) | None => self.take(&take, message),
                }
            }
            Some(_) | None => {}
        }
    }

    /// Runs the turn of `take`, with the message a replayed reader wrote for
    /// it, if one did. What it names is read back first: Core stops where it
    /// does not.
    fn take(&mut self, take: &Take, message: Option<FromChild>) {
        match self.state {
            State::Running(_) => {}
            State::Leaving(_) | State::Exited => return self.at_exit(take),
            State::Unstarted(_) | State::Missed(_) | State::Unread => {
                return self.turn(Untaken::items([]));
            }
        }
        match self.shell.read_back(take, message) {
            Some(waking) => self.turn(Untaken::items([self.turns.given(waking)])),
            None => self.ended(&Err(Stopped::Unread)),
        }
    }

    /// Starts Core's reducer from its start's `take`, as Core's thread does
    /// before its loop, and begins the loop.
    fn start(&mut self, take: &Take) {
        let reducing = match take {
            Take::Line(number) => self.shell.hand(*number),
            Take::Key { .. } | Take::Off { .. } | Take::Timer { .. } => None,
        };
        let Some(text) = reducing else {
            self.shell
                .wrong(format_args!("Core took {take:?} before its start"));
            return;
        };
        let reducing = match serde_json::from_str::<Reducing>(&text) {
            Ok(reducing) => reducing,
            Err(error) => {
                self.shell
                    .wrong(format_args!("a malformed `Reducing` line: {error}"));
                return;
            }
        };
        let Some(generation) = self.shell.log.generation() else {
            self.shell.wrong("Core's log names no generation");
            return;
        };
        let State::Unstarted(begins) = std::mem::replace(&mut self.state, State::Unread) else {
            self.shell.wrong("Core started twice");
            return;
        };
        self.shell.facts.recording = Recording::launched(reducing.recording.clone(), ());
        // The start's own line gives its first time.
        let given = self.turns.given(reducing);
        let started = Turn::start(&mut self.turns, given);
        let (mut turn, reducer) = match started.and_then(|(reducing, mut turn)| {
            let reducer = reducing.reducer(&mut turn, generation, *begins)?;
            Ok((turn, reducer))
        }) {
            Ok(started) => started,
            Err(miss) => {
                self.state = State::Missed(miss);
                return;
            }
        };
        self.state = State::Running(Box::new(reducer));
        let State::Running(reducer) = &mut self.state else {
            return;
        };
        let world = Rc::clone(&self.shell.world);
        let ran = contained(&world, || {
            serve::begin(reducer.as_mut(), &mut self.shell, &mut turn)
        });
        self.start_ended = ran.is_ok();
        self.ended(&ran);
    }

    /// One turn of Core's loop, as its shell's neutral half makes it.
    fn turn(&mut self, woken: Untaken<Waking>) {
        self.break_at();
        let reducer = match &mut self.state {
            State::Running(reducer) => reducer,
            // Stopped at a miss its replay listed, which fails it, or
            // noted, and then this turn is its thread's last.
            State::Missed(_) | State::Unread => return,
            State::Unstarted(_) | State::Leaving(_) | State::Exited => {
                self.shell.world.borrow_mut().stops(format_args!(
                    "Core's thread woke at line {} after Core's run ended",
                    self.shell.at
                ));
                return;
            }
        };
        let world = Rc::clone(&self.shell.world);
        let ran = contained(&world, || {
            match serve::turn(reducer.as_mut(), &mut self.shell, &mut self.turns, woken) {
                Ok(()) => Ok(()),
                Err(serve::Stop::Exited(stopped)) => Err(stopped),
                Err(serve::Stop::NoSpeech(_)) => Err(Stopped::Ends(CoreStop::NoSpeech)),
                Err(serve::Stop::Released(lost)) => Err(Stopped::Ends(match lost {
                    Lost::Panicked { .. } => CoreStop::ThreadLost,
                    Lost::GuiLoopEnded => CoreStop::GuiEnded,
                })),
            }
        });
        self.ended(&ran);
    }

    /// Takes what `take` names after Core's end, by the body the live one runs
    /// at its exit. A reader's message is dropped unread, as the live one drops it,
    /// whose child's exit may have been taken before it; a key is dropped too, held
    /// against what the replayed hook gave.
    fn at_exit(&mut self, take: &Take) {
        let world = Rc::clone(&self.shell.world);
        let left = contained(&world, || {
            let received = |number: &NonZeroU64| {
                let world = self.shell.world.borrow();
                matches!(world.numbered(*number), Some((_, Kind::Receive(_))))
            };
            if !matches!(take, Take::Line(number) if received(number))
                && let Some(Waking::Item(item)) = self.shell.read_back(take, None)
            {
                // A read the recording lacks is judged where it is made.
                let _: Result<(), Missed> = items::at_exit(&mut self.shell, item);
            }
            Ok(())
        });
        // The live one drops what it takes there.
        self.shell.finished.discard();
        if left.is_err() {
            self.end();
        }
    }

    /// Core's end once its loop stopped, by the body the live one runs: its
    /// unsent keys sent. Its records, which the live one holds until its
    /// process ends, are dropped here, and what that drop tells is not
    /// Core's.
    fn end(&mut self) {
        let state = std::mem::replace(&mut self.state, State::Exited);
        if let State::Running(reducer) | State::Leaving(reducer) = state {
            // A send the recording lacks is judged where it is made.
            drop(serve::send_unsent(
                &mut self.shell.ready.1,
                *reducer,
                |_| {},
            ));
        }
        self.shell.finished.discard();
    }

    /// A turn ended as `ran` says. One a miss stopped is judged only on
    /// what it finished: the stop drops the reducer, which live Core never
    /// does, and what that drop tells is neither Core's answer nor its
    /// defect.
    fn ended(&mut self, ran: &Result<(), Stopped>) {
        match *ran {
            Ok(()) => self.shell.settle(),
            Err(Stopped::Exit(asked)) => {
                let state = std::mem::replace(&mut self.state, State::Exited);
                if let State::Running(reducer) = state {
                    self.state = State::Leaving(reducer);
                }
                self.shell.settle();
                let world = Rc::clone(&self.shell.world);
                world.borrow_mut().ended("Core", &Over::Exit);
                let left = contained(&world, || {
                    self.shell.end_menu(asked, &self.turns);
                    Ok(())
                });
                if left.is_err() {
                    self.end();
                }
            }
            Err(Stopped::Missed(miss)) => {
                self.state = State::Missed(miss);
                self.shell.finished.discard();
            }
            Err(Stopped::Unread) => {
                self.state = State::Unread;
                self.shell.world.borrow_mut().leave();
                self.shell.finished.discard();
            }
            Err(Stopped::Ends(stop)) => {
                let over = Over::Stopped(stop);
                self.shell.world.borrow_mut().ended("Core", &over);
                self.end();
            }
        }
        self.restore_quiet();
    }
}

/// What Core's main thread held and read for Core's thread.
struct Held {
    /// The processes Core ignores.
    ignored: Ignored<ObjectId>,
    /// What Core's words are rendered with.
    renderer: Renderer,
}

impl Held {
    /// No process, and the built-in theme in English.
    fn nothing() -> Self {
        Self {
            ignored: Ignored::none(),
            renderer: Renderer::builtin(),
        }
    }

    /// As the live main thread did, through its recorded calls, in a turn of
    /// its from its start: the processes `started` names held, then the theme
    /// and the language its settings name read.
    ///
    /// # Errors
    ///
    /// A process call the recording lacks. A file it lacks is listed, which
    /// fails the replay, and read as unreadable.
    fn read(world: &Rc<RefCell<World>>, started: &Started) -> Result<Self, Missed> {
        let main = world.borrow().named(threads::MAIN);
        if let Some(main) = main {
            world.borrow_mut().from_start(main);
        }
        let mut calls = Replayed::new(Turns(Rc::clone(world)));
        let ignored = Ignored::hold(&mut calls, &started.ignored)?;
        let renderer = Renderer::read(&mut calls, &started.folder, started.begins.settings());
        Ok(Self { ignored, renderer })
    }
}

#[cfg(test)]
mod act_tests;
mod breaking;
#[cfg(test)]
mod effect_tests;
mod finished;
mod keys_left;
mod read_back;
mod replaying;
mod restored;
#[cfg(test)]
mod sound_tests;
mod started;
#[cfg(test)]
pub(crate) mod stop_tests;

#[cfg(test)]
mod table_tests;
#[cfg(test)]
mod tests;

/// Where the replayed Core starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    /// At its start, the hook run again from its `key` lines.
    Start,
    /// At its root part, the line at this place: the hook is not run
    /// again, and each key is taken from its `take`.
    Checkpoint(usize),
}
