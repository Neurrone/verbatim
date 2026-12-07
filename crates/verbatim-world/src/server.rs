//! The server over one replay of a world.

use serde::{Deserialize, Serialize};

use crate::clock::{Clock, Deed, SimTime};
use crate::format::{Event, Key, Reader, Step, StepEnd};
use crate::reads::{Read, View, Why};
use crate::world::World;

/// Something the world releases to the reader or its driver.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Due {
    /// When it was due.
    pub at: SimTime,
    /// What.
    pub what: What,
}

/// What is released.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// An event, with its number for [`Server::event_sender`]. The caller
    /// delivers it only where its reader registered for it.
    Event(usize, Event),
    /// A key to inject at the reader's hook.
    Key(Key),
    /// A step begins.
    Step(Step),
    /// A step ended in the recording.
    End(StepEnd),
    /// The recorded reader's start, readiness or exit.
    Reader(Reader),
}

/// The next thing to release, before it is taken.
enum Release<'a> {
    /// The event, with its number.
    Event(usize, &'a Event),
    /// The script's next entry.
    Script(&'a What),
}

/// A read or a deed the recording does not answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Miss {
    /// When it was made; for a deed never done, when that was found.
    pub now: SimTime,
    /// The step it fails, `None` before the first. A key's miss
    /// ([`Deed::Pass`]) fails every later step too.
    pub step: Option<u32>,
    /// What missed.
    pub what: Missed,
    /// Why.
    pub why: Why,
}

/// What missed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Missed {
    /// A read.
    Read(Read),
    /// Something the reader did, or did not do.
    Deed(Deed),
}

/// A world being replayed to one reader.
#[derive(Debug)]
pub struct Server {
    world: World,
    clock: Clock,
    /// The next event, and the next input or marker, to release.
    next: (usize, usize),
    /// How many recorded deeds were judged.
    judged: usize,
    misses: Vec<Miss>,
}

impl Server {
    /// Starts a replay at simulated time 0, the recording's own.
    #[must_use]
    pub fn new(mut world: World) -> Self {
        Self {
            clock: Clock::new(&mut world),
            world,
            next: (0, 0),
            judged: 0,
            misses: Vec::new(),
        }
    }

    pub(crate) fn view(&self, now: SimTime) -> View<'_> {
        let at = self.clock.at(now);
        View {
            world: &self.world,
            now,
            at,
            untaken: self.clock.untaken(now),
            held: self.world.held(at),
        }
    }

    pub(crate) fn log(&mut self, now: SimTime, what: Missed, why: Why) {
        let step = self.clock.step_number(now.0);
        self.misses.push(Miss {
            now,
            step,
            what,
            why,
        });
    }

    /// Every miss so far.
    #[must_use]
    pub fn misses(&self) -> &[Miss] {
        &self.misses
    }

    /// The recording served.
    #[must_use]
    pub fn world(&self) -> &World {
        &self.world
    }

    /// Logs what the reader never did in the units over by `now`, or in
    /// every unit for `None`.
    fn judge(&mut self, now: SimTime, over_by: Option<SimTime>) {
        let (judged, undone) = self.clock.undone(self.judged, over_by);
        self.judged = judged;
        self.misses
            .extend(undone.into_iter().map(|(step, deed)| Miss {
                now,
                step,
                what: Missed::Deed(deed),
                why: Why::NotDone,
            }));
    }

    /// The next thing released, and when it is due.
    fn peek(&mut self, now: SimTime) -> Option<(SimTime, Release<'_>)> {
        self.judge(now, Some(now));
        let script = self.world.script.get(self.next.1);
        let script = script.map(|(t, what)| (SimTime(t.0), Release::Script(what)));
        let event = loop {
            let Some(event) = self.world.events.get(self.next.0) else {
                break None;
            };
            match self.clock.release(event.t) {
                // Its reaction was never released, and its unit is over.
                None if self.clock.over(event.t, now) => {
                    self.next.0 = self.next.0.saturating_add(1);
                }
                due => break due.map(|due| (due, Release::Event(self.next.0, event))),
            }
        };
        // An input goes before an event due with it.
        match (script, event) {
            (Some(script), Some(event)) if event.0 < script.0 => Some(event),
            (Some(script), _) => Some(script),
            (None, event) => event,
        }
    }

    /// When the next release is due, `None` when nothing is left but what
    /// waits for the reader. It can come sooner once the reader acts.
    pub fn next_due(&mut self, now: SimTime) -> Option<SimTime> {
        self.peek(now).map(|(at, _)| at)
    }

    /// Releases the next thing due by `now`, in order.
    pub fn next(&mut self, now: SimTime) -> Option<Due> {
        let (at, release) = self.peek(now).filter(|(at, _)| *at <= now)?;
        let (what, event) = match release {
            Release::Event(number, event) => (What::Event(number, event.clone()), true),
            Release::Script(what) => (what.clone(), false),
        };
        if event {
            self.next.0 = self.next.0.saturating_add(1);
        } else {
            self.next.1 = self.next.1.saturating_add(1);
        }
        Some(Due { at, what })
    }

    /// Takes what the reader does to an application, releasing its recorded
    /// reaction.
    ///
    /// # Errors
    ///
    /// When the recording does not have it in this step, or it comes too
    /// late. It is logged as a miss, and its step fails.
    pub fn did(&mut self, now: SimTime, deed: Deed) -> Result<(), Why> {
        let done = self.clock.did(now, &deed);
        if let Err(why) = &done {
            self.log(now, Missed::Deed(deed), why.clone());
        }
        done
    }

    /// Ends the replay: logs every recorded deed the reader never did.
    pub fn finish(&mut self, now: SimTime) {
        self.judge(now, None);
    }
}
