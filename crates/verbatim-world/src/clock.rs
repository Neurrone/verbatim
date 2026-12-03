//! Simulated time against the recording's, and the reactions a reader's
//! own actions release.
//!
//! A step's recorded changes run at their recorded times until the first
//! thing the recorded reader did to an application in that step, its
//! [`Gate`]. There the world stands still until the reader in the replay
//! does the same, and so on at each gate. A passed key's reaction keeps its
//! recorded delays from the key; any other action's reaction keeps its
//! recorded times, and its gate closes when its first event would have
//! come. The next step starts at its recorded time whatever was done, and a
//! reaction still held then is never released.

use serde::{Deserialize, Serialize};

use crate::format::{Action, WorldTime};
use crate::reads::Why;
use crate::world::World;

/// A time on the simulator's clock, in microseconds since the run started.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SimTime(pub u64);

/// What a reader does to an application.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Deed {
    /// Passes a key's press or release to it.
    Pass {
        /// The virtual key code.
        vk: u16,
        /// Whether it is an extended key.
        extended: bool,
        /// Whether it is the release.
        released: bool,
    },
    /// Acts on it.
    Act(Action),
}

/// A recorded deed the changes after it wait for.
#[derive(Debug)]
struct Gate {
    at: WorldTime,
    deed: Deed,
    /// The first event after it, before the next gate or step.
    first_event: Option<WorldTime>,
    done: Option<SimTime>,
}

/// The world's clock over one replay.
#[derive(Debug)]
pub(crate) struct Clock {
    /// Each step's start and number, after the stretch before the first.
    steps: Vec<(u64, Option<u32>)>,
    gates: Vec<Gate>,
}

impl Clock {
    pub(crate) fn new(world: &World) -> Self {
        let mut steps = vec![(0, None)];
        steps.extend(world.steps().map(|step| (step.t.0, Some(step.n))));
        let mut clock = Self {
            steps,
            gates: Vec::new(),
        };
        for (i, (at, deed)) in world.deeds.iter().enumerate() {
            let end = clock.end(clock.step(at.0));
            let end = world.deeds.get(i + 1).map_or(end, |next| end.min(next.0.0));
            let event = world.events.partition_point(|event| event.t < *at);
            clock.gates.push(Gate {
                at: *at,
                deed: deed.clone(),
                first_event: world
                    .events
                    .get(event)
                    .map(|event| event.t)
                    .filter(|t| t.0 < end),
                done: None,
            });
        }
        clock
    }

    /// The step a time falls in. Both clocks agree on each step's start.
    fn step(&self, t: u64) -> usize {
        self.steps.partition_point(|step| step.0 <= t) - 1
    }

    fn end(&self, step: usize) -> u64 {
        self.steps.get(step + 1).map_or(u64::MAX, |next| next.0)
    }

    /// The first gate at or after `t`.
    fn gate(&self, t: u64) -> usize {
        self.gates.partition_point(|gate| gate.at.0 < t)
    }

    fn gates(&self, step: usize) -> &[Gate] {
        &self.gates[self.gate(self.steps[step].0)..self.gate(self.end(step))]
    }

    /// The number of the step running at `now`, `None` before the first.
    pub(crate) fn step_number(&self, now: SimTime) -> Option<u32> {
        self.steps[self.step(now.0)].1
    }

    /// How far the recording has run at `now`.
    pub(crate) fn at(&self, now: SimTime) -> WorldTime {
        let step = self.step(now.0);
        let mut at = now.0;
        for gate in self.gates(step) {
            match gate.done.filter(|done| *done <= now) {
                Some(done) if gate.is_key() => at = gate.at.0 + (now.0 - done.0),
                Some(_) => {}
                None => {
                    at = at.min(gate.at.0.saturating_sub(1));
                    break;
                }
            }
        }
        WorldTime(at.min(self.end(step) - 1))
    }

    /// When a change recorded at `t` is released, `None` while a gate holds
    /// it.
    pub(crate) fn release(&self, t: WorldTime) -> Option<SimTime> {
        let step = self.step(t.0);
        let mut release = t.0;
        let mut latest = self.end(step);
        for gate in self.gates(step) {
            if gate.at > t {
                // A later key already passed lets go of what came before it.
                if let Some(done) = gate.done.filter(|_| gate.is_key()) {
                    latest = latest.min(done.0);
                }
            } else if gate.is_key() {
                release = gate.done?.0 + (t.0 - gate.at.0);
            } else {
                release = release.max(gate.done?.0);
            }
        }
        Some(SimTime(release.min(latest)))
    }

    /// Whether a change recorded at `t` belongs to a step over by `now`.
    pub(crate) fn over(&self, t: WorldTime, now: SimTime) -> bool {
        self.step(t.0) < self.step(now.0)
    }

    /// The reader did `deed`: opens the gate it was recorded at.
    pub(crate) fn did(&mut self, now: SimTime, deed: &Deed) -> Result<(), Why> {
        let step = self.step(now.0);
        let gates = self.gates(step);
        let Some(next) = gates.iter().position(|gate| gate.done.is_none()) else {
            return Err(Why::NotExpected(None));
        };
        let gate = &gates[next];
        if gate.deed != *deed {
            return Err(Why::NotExpected(Some(gate.deed.clone())));
        }
        if !gate.is_key()
            && let Some(event) = gate.first_event
        {
            // When the event would have come, had the gate been open.
            let key = gates[..next].iter().rev().find(|gate| gate.is_key());
            let due = match key.and_then(|key| key.done.map(|done| (key.at, done))) {
                Some((at, done)) => done.0 + (event.0 - at.0),
                None => event.0,
            };
            if now.0 >= due {
                return Err(Why::TooLate);
            }
        }
        let first = self.gate(self.steps[step].0);
        self.gates[first + next].done = Some(now);
        Ok(())
    }

    /// The deeds never done, from gate `from` to the last of those whose
    /// step is over by `now` (every one for `None`), with how many gates
    /// that is and each one's step.
    pub(crate) fn undone(
        &self,
        from: usize,
        now: Option<SimTime>,
    ) -> (usize, Vec<(Option<u32>, Deed)>) {
        let to = now.map_or(self.gates.len(), |now| {
            self.gate(self.steps[self.step(now.0)].0)
        });
        let undone = self.gates[from.min(to)..to]
            .iter()
            .filter(|gate| gate.done.is_none())
            .map(|gate| (self.steps[self.step(gate.at.0)].1, gate.deed.clone()))
            .collect();
        (from.max(to), undone)
    }
}

impl Gate {
    fn is_key(&self) -> bool {
        matches!(self.deed, Deed::Pass { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::{Clock, Deed, Gate, SimTime};
    use crate::format::{Action, Hwnd, WorldTime};

    /// A change is released exactly when the recording's clock reaches it,
    /// whenever the reader passed the first key, acted and passed the
    /// second, or never did.
    #[test]
    fn a_change_is_released_as_the_clock_reaches_it() {
        let key = || Deed::Pass {
            vk: 1,
            extended: false,
            released: false,
        };
        let act = Deed::Act(Action::SetForeground(Hwnd(1)));
        let gate = |at, deed, done: u64| Gate {
            at: WorldTime(at),
            deed,
            first_event: None,
            done: (done < 12).then_some(SimTime(done)),
        };
        for first in 2..=12 {
            for second in first..=12 {
                for third in second..=12 {
                    let clock = Clock {
                        steps: vec![(0, None), (2, Some(1)), (12, Some(2))],
                        gates: vec![
                            gate(4, key(), first),
                            gate(6, act.clone(), second),
                            gate(9, key(), third),
                        ],
                    };
                    for t in 0..15 {
                        let reached = (0..15).find(|now| clock.at(SimTime(*now)).0 >= t);
                        // A held change is passed by as the next step starts.
                        let release = clock.release(WorldTime(t)).unwrap_or(SimTime(12));
                        let done = (first, second, third);
                        assert_eq!(Some(release.0), reached, "{t} with {done:?}");
                    }
                }
            }
        }
    }
}
