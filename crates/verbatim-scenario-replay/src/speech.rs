//! Speech's thread in the replay: the speech reducer, stepped by the body its
//! live thread runs (`verbatim_core_shell_logic::speech`) at each input's
//! recorded place and time. Whatever it hands on, and each line it writes, is
//! held against its thread's next line, and nothing of it is carried out.
//!
//! - What Core's turns gave it, it takes as the replayed Core made it, and tells
//!   the replayed Core what it reaches. Any other input it takes from its line,
//!   since a live thing alone gives it: the hook, a host's pipe and process, and
//!   the audio thread.
//! - **From a root part of Core's**, it starts at its own part, which comes later:
//!   what its thread sent Core before that part Core takes from the recording,
//!   and everything after it from the replayed reducer, by its own thread's order.
//! - Not made here, since only its live shell knows it: that a sound was not
//!   played.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::rc::Rc;

use verbatim_core_shell_logic::speech;
use verbatim_model::UtteranceId;
use verbatim_recording::ids::ThreadNo;
use verbatim_recording::line::{Checkpoint, Kind, Part, Recorded, Sent, Take};
use verbatim_recording::load::Log;
use verbatim_speech::hosting::ToHost;
use verbatim_speech::reducer::{
    Control, HostNumber, Record, SpeechReducer, ToHosts, ToPlane, ToSpeech,
};
use verbatim_windows_calls::api::{ReplayedTurns, Stamp, Stamped, Untaken};

use crate::caught::catching;
use crate::commands;
use crate::core::{Item, Line};
use crate::judge::Judge;
use crate::recording::{Process, Role};
use crate::turns;
use crate::world::{Turns, World};

/// What the replayed speech told Core, each by the number of its `send`'s line,
/// until Core takes it.
pub(crate) type FromSpeech = BTreeMap<NonZeroU64, Stamped<Item>>;

/// Speech's thread, replayed.
#[derive(Debug)]
pub struct Speech {
    thread: ThreadNo,
    turns: ReplayedTurns<Turns>,
    /// None once its thread panicked, or did not restore, which is listed.
    reducer: Option<SpeechReducer>,
    outside: Replaying,
    /// How many times the checkpoint check restored it; none where that does not
    /// run.
    restores: Option<usize>,
}

/// What its step reaches, in the replay.
#[derive(Debug)]
struct Replaying {
    world: Rc<RefCell<World>>,
    /// What it told Core, not yet given to it.
    told: Vec<(NonZeroU64, Stamped<Item>)>,
}

impl Speech {
    /// Speech's thread of the process of `world`, `process`, from its start, or
    /// from its part of the root part of Core's numbered `root`; none where that
    /// process has no such thread. From its start, `new` makes its reducer. With `restores`, it is restored from its own
    /// saved form after each turn.
    pub(crate) fn of(
        process: &Process,
        world: &Rc<RefCell<World>>,
        (root, new): (Option<NonZeroU64>, fn() -> SpeechReducer),
        restores: bool,
    ) -> Option<Self> {
        let thread = process.thread_as(Role::Speech)?;
        let reducer = match root {
            None => Some(new()),
            Some(root) => restored(process, world, thread, root),
        };
        Some(Self {
            thread,
            turns: ReplayedTurns(Turns(Rc::clone(world))),
            reducer,
            outside: Replaying {
                world: Rc::clone(world),
                told: Vec::new(),
            },
            restores: restores.then_some(0),
        })
    }

    /// Runs the turn its thread's line at `place` begins, with what Core's
    /// replayed turns gave speech and it has not taken, `given`, by the number of
    /// each one's `send`.
    pub(crate) fn turn(&mut self, place: usize, given: &mut BTreeMap<NonZeroU64, ToSpeech>) {
        let world = Rc::clone(&self.outside.world);
        let line = {
            let mut world = world.borrow_mut();
            let entered = world.enter(self.thread, place);
            let line = world.opener(place).map(|(_, kind)| kind.clone());
            line.filter(|_| entered)
        };
        let (Some(reducer), Some(Kind::Take(take))) = (&mut self.reducer, line) else {
            return;
        };
        let woken = if let Take::Timer { .. } = take {
            let Some(due) = reducer.wake() else {
                let what = "a step of speech's timer, which the replayed reducer has not set";
                return world.borrow_mut().stops(what);
            };
            Untaken::due(due.0)
        } else {
            let item = taken(&mut world.borrow_mut(), &take, given);
            match item {
                Ok(item) => Untaken::items([self.turns.given(item)]),
                Err(why) => return world.borrow_mut().stops(why),
            }
        };
        let ran = catching(|| speech::turn(reducer, &mut self.outside, &mut self.turns, woken));
        // A read the recording lacks is judged where it is made.
        let caught = ran.err();
        if world.borrow_mut().unwound(caught.as_ref()) {
            self.reducer = None;
        }
        self.restore_quiet();
    }

    /// What it told Core since the last call.
    pub(crate) fn told(&mut self) -> std::vec::Drain<'_, (NonZeroU64, Stamped<Item>)> {
        self.outside.told.drain(..)
    }

    /// How many times the checkpoint check restored it.
    pub(crate) fn restored(&self) -> usize {
        self.restores.unwrap_or_default()
    }

    /// The checkpoint check: speech goes on from its own saved form.
    fn restore_quiet(&mut self) {
        let (Some(count), Some(reducer)) = (&mut self.restores, &mut self.reducer) else {
            return;
        };
        let saved = reducer.save();
        match saved.and_then(|saved| SpeechReducer::restore(saved.text())) {
            Ok(restored) => {
                *reducer = restored;
                *count = count.saturating_add(1);
            }
            Err(why) => self.outside.world.borrow().wrong(why),
        }
    }
}

/// The reducer restored from its part of the root part numbered `root`, its
/// thread started there; none, listed, where there is none that reads.
fn restored(
    process: &Process,
    world: &Rc<RefCell<World>>,
    thread: ThreadNo,
    root: NonZeroU64,
) -> Option<SpeechReducer> {
    let mut lines = process.lines.iter().enumerate();
    let part = lines.find_map(|(place, line)| {
        if let Kind::Checkpoint(Checkpoint {
            part: Part::Speech { root: of, state },
            ..
        }) = &line.kind
            && *of == root
        {
            Some((place, state.text()))
        } else {
            None
        }
    });
    let Some((place, state)) = part else {
        let why = format_args!("Core's root part {root} has no part of speech's");
        world.borrow().wrong(why);
        return None;
    };
    world.borrow_mut().start_thread(thread, place);
    let restored = SpeechReducer::restore(state);
    restored.map_err(|error| world.borrow().wrong(error)).ok()
}

/// What `take` names: what the replayed Core made of it, in `given`, where a turn
/// of Core's that the replay runs did, else what the recording holds.
///
/// # Errors
///
/// It names nothing that reads as an input of the reducer's.
fn taken(
    world: &mut World,
    take: &Take,
    given: &mut BTreeMap<NonZeroU64, ToSpeech>,
) -> Result<ToSpeech, String> {
    let text = match take {
        Take::Timer { .. } => return Err("a timer's take, which holds no item".to_owned()),
        Take::Key { item, .. } | Take::Off { item } => item.text().to_owned(),
        Take::Line(number) => {
            if let Some(made) = given.remove(number) {
                return Ok(made);
            }
            match world.numbered(*number) {
                Some((place, Kind::Send(Sent::Hand { route, item }))) => {
                    let (made_here, text) = (!route.outside(), item.text().to_owned());
                    if made_here {
                        world.not_given(place);
                    }
                    text
                }
                _ => return Err(format!("a take of line {number}, which holds no hand-off")),
            }
        }
    };
    serde_json::from_str(&text)
        .map_err(|error| format!("an input of speech's that does not read back: {error}: {text}"))
}

/// Each effect's line is held against the recording's as it is written, and what
/// comes of it is the recording's own input.
impl speech::Outside for Replaying {
    type Parts = Line;

    fn observe(&mut self, line: impl FnOnce() -> Result<Recorded, serde_json::Error>) {
        match line() {
            Ok(line) => self.world.borrow_mut().observed(&line),
            Err(error) => self.world.borrow().wrong(error),
        }
    }

    fn core(&mut self, told: Stamped<Item>) {
        // One with no line is listed as it is made.
        if let Stamp::Line(number) = told.stamp() {
            self.told.push((number, told));
        }
    }

    fn plane(&mut self, _: ToPlane) {}

    fn host(&mut self, _: HostNumber, _: &ToHost) {}

    fn read_on(&mut self, _: HostNumber) {}

    fn hosts(&mut self, _: ToHosts) {}

    fn lane(&mut self, _: Record) {}

    fn control(&mut self, _: Control) {}

    fn ended(&mut self, _: UtteranceId) {}

    fn stepped(&mut self) {}
}

/// What a replay of speech's thread alone found.
#[derive(Debug)]
pub struct Alone {
    /// The misses and departures.
    pub judge: Judge,
    /// How many of its turns were run.
    pub turns: usize,
    /// What it told Core, each by the number of its `send`'s line, in order.
    pub told: Vec<NonZeroU64>,
}

/// Replays speech's thread of Core's log `log` alone, from its start or from its
/// part of the root part numbered `root`, for a test that runs a real one with no
/// Core: what Core's turns gave it is taken from its lines. What no step can tell
/// is held too, over the whole log ([`commands::unlike`]). `new` makes the reducer
/// that the live run started from.
///
/// # Errors
///
/// `log` holds no line of speech's thread.
pub fn replay_alone(
    log: Log,
    root: Option<NonZeroU64>,
    new: fn() -> SpeechReducer,
) -> Result<Alone, &'static str> {
    let process = Rc::new(Process::of(log));
    let judge = Rc::new(RefCell::new(Judge::default()));
    let world = World::new(Rc::clone(&process), Rc::clone(&judge));
    let world = Rc::new(RefCell::new(world));
    let speech = Speech::of(&process, &world, (root, new), root.is_some());
    let mut speech = speech.ok_or("the log holds no line of speech's thread")?;
    let mut ran = 0_usize;
    for turn in turns(std::slice::from_ref(&process)) {
        let own = turn.thread == speech.thread;
        if own && !world.borrow().turn_before_start(turn.place) {
            speech.turn(turn.place, &mut BTreeMap::new());
            ran = ran.saturating_add(1);
        }
    }
    world.borrow_mut().every_line_used();
    for what in commands::unlike(&process) {
        judge.borrow_mut().wrong(&process.id, what);
    }
    let judge = std::mem::take(&mut *judge.borrow_mut());
    let told = speech.told().map(|(number, _)| number).collect();
    Ok(Alone {
        judge,
        turns: ran,
        told,
    })
}
