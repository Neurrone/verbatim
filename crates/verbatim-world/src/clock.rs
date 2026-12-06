//! Simulated time against the recording's, and the reactions a reader's
//! own actions release.
//!
//! One rule: a recorded change comes its recorded delay after each [`Deed`]
//! recorded before it in its unit, so the latest of them counts, and it
//! waits while one of them is undone. A unit is a step, with the steps
//! `until next` joins to it. Deeds are done in any order, and the next unit
//! starts at its recorded time whatever was done.
//!
//! A key's release is a deed the reader must do, but nothing waits for it.

use std::ops::Range;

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

/// A recorded deed.
#[derive(Debug)]
pub(crate) struct Gate {
    pub(crate) at: WorldTime,
    pub(crate) deed: Deed,
    /// The first event its target raised after it, for an action.
    pub(crate) event: Option<WorldTime>,
    pub(crate) done: Option<SimTime>,
}

impl Gate {
    /// Whether the changes after it wait for it.
    fn holds(&self) -> bool {
        !matches!(self.deed, Deed::Pass { released: true, .. })
    }
}

/// When what was recorded at `t` comes, after every one of `gates`: `None`
/// while one is undone, and `t` itself after none.
fn after(gates: &[Gate], t: WorldTime) -> Option<u64> {
    let mut latest = None;
    for gate in gates.iter().filter(|gate| gate.holds()) {
        latest = latest.max(Some(gate.done?.0 + (t.0 - gate.at.0)));
    }
    Some(latest.unwrap_or(t.0))
}

/// The world's clock over one replay.
#[derive(Debug)]
pub(crate) struct Clock {
    /// Each step's start and number, after the stretch before the first.
    steps: Vec<(u64, Option<u32>)>,
    /// Each unit's start, from 0.
    units: Vec<u64>,
    /// By time.
    gates: Vec<Gate>,
}

impl Clock {
    pub(crate) fn new(world: &mut World) -> Self {
        let (mut steps, mut units) = (vec![(0, None)], vec![0]);
        let mut joined = false;
        for step in world.steps() {
            steps.push((step.t.0, Some(step.n)));
            if !joined {
                units.push(step.t.0);
            }
            joined = step.until.as_deref() == Some("next");
        }
        Self {
            steps,
            units,
            gates: std::mem::take(&mut world.gates),
        }
    }

    /// The number of the step running at `t`, `None` before the first. Both
    /// clocks agree on each step's start.
    pub(crate) fn step_number(&self, t: u64) -> Option<u32> {
        self.steps[self.steps.partition_point(|step| step.0 <= t) - 1].1
    }

    fn unit(&self, t: u64) -> usize {
        self.units.partition_point(|start| *start <= t) - 1
    }

    fn end(&self, unit: usize) -> u64 {
        self.units.get(unit + 1).copied().unwrap_or(u64::MAX)
    }

    /// The first gate at or after `t`.
    fn gate(&self, t: u64) -> usize {
        self.gates.partition_point(|gate| gate.at.0 < t)
    }

    fn gates(&self, unit: usize) -> Range<usize> {
        self.gate(self.units[unit])..self.gate(self.end(unit))
    }

    /// How far the recording has run at `now`.
    pub(crate) fn at(&self, now: SimTime) -> WorldTime {
        let unit = self.unit(now.0);
        let mut at = now.0;
        let mut first = true;
        let gates = self.gates[self.gates(unit)].iter();
        for gate in gates.filter(|gate| gate.holds()) {
            let Some(done) = gate.done.filter(|done| *done <= now) else {
                at = at.min(gate.at.0.saturating_sub(1));
                break;
            };
            let since = gate.at.0 + (now.0 - done.0);
            at = if first { since } else { at.min(since) };
            first = false;
        }
        WorldTime(at.min(self.end(unit) - 1))
    }

    /// When the recorded reader did the first thing that this one has still
    /// to do and that changes wait for.
    pub(crate) fn untaken(&self, now: SimTime) -> Option<WorldTime> {
        let gates = &self.gates[self.gate(self.units[self.unit(now.0)])..];
        let mut holding = gates.iter().filter(|gate| gate.holds());
        let next = holding.find(|gate| gate.done.is_none_or(|done| done > now));
        next.map(|gate| gate.at)
    }

    /// When a change recorded at `t` is released, `None` while it waits.
    pub(crate) fn release(&self, t: WorldTime) -> Option<SimTime> {
        let unit = self.unit(t.0);
        let gates = &self.gates[self.gates(unit)];
        let before = gates.partition_point(|gate| gate.at <= t);
        let mut release = after(&gates[..before], t)?;
        // What came before the first deed is past once that is done.
        if let Some(first) = gates.iter().find(|gate| gate.holds())
            && first.at > t
            && let Some(done) = first.done
        {
            release = release.min(done.0);
        }
        Some(SimTime(release.min(self.end(unit))))
    }

    /// Whether a change recorded at `t` belongs to a unit over by `now`.
    pub(crate) fn over(&self, t: WorldTime, now: SimTime) -> bool {
        self.unit(t.0) < self.unit(now.0)
    }

    /// The reader did `deed`.
    pub(crate) fn did(&mut self, now: SimTime, deed: &Deed) -> Result<(), Why> {
        let range = self.gates(self.unit(now.0));
        let gates = &mut self.gates[range];
        let undone = |gate: &&Gate| gate.done.is_none();
        let Some(this) = (gates.iter()).position(|gate| undone(&gate) && gate.deed == *deed) else {
            let next = gates.iter().find(undone);
            return Err(Why::NotExpected(next.map(|gate| gate.deed.clone())));
        };
        // Too late once its first event would have come, had it been done.
        // An earlier deed done early brings no deadline forward.
        if let Some(event) = gates[this].event
            && let Some(due) = after(&gates[..this], event)
            && now.0 >= due.max(event.0)
        {
            return Err(Why::TooLate);
        }
        gates[this].done = Some(now);
        Ok(())
    }

    /// The deeds never done, from gate `from` to the last of those whose
    /// unit is over by `now` (every one for `None`), with how many gates
    /// that is and each one's step.
    pub(crate) fn undone(
        &self,
        from: usize,
        now: Option<SimTime>,
    ) -> (usize, Vec<(Option<u32>, Deed)>) {
        let to = now.map_or(self.gates.len(), |now| {
            self.gate(self.units[self.unit(now.0)])
        });
        let undone = self.gates[from.min(to)..to]
            .iter()
            .filter(|gate| gate.done.is_none())
            .map(|gate| (self.step_number(gate.at.0), gate.deed.clone()))
            .collect();
        (from.max(to), undone)
    }
}

#[cfg(test)]
mod tests {
    use super::{Clock, Deed, Gate, SimTime};
    use crate::format::{Action, Hwnd, WorldTime};

    /// A change is released exactly when the recording's clock reaches it,
    /// whenever and in whatever order the reader passed the first key, acted
    /// and passed the second, or never did.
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
            event: None,
            done: (done < 12).then_some(SimTime(done)),
        };
        for first in 2..=12 {
            for second in 2..=12 {
                for third in 2..=12 {
                    let clock = Clock {
                        steps: Vec::new(),
                        units: vec![0, 2, 12],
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
