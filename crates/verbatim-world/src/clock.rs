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
/// while one is undone, and `t` itself after none. Every one of `gates` was
/// recorded by `t`.
fn after(gates: &[Gate], t: WorldTime) -> Option<u64> {
    let mut latest = None;
    for gate in gates.iter().filter(|gate| gate.holds()) {
        let since = t.0.saturating_sub(gate.at.0);
        latest = latest.max(Some(gate.done?.0.saturating_add(since)));
    }
    Some(latest.unwrap_or(t.0))
}

/// `items`, sorted for `before`, split where `before` stops holding.
fn split_where<T>(items: &[T], before: impl FnMut(&T) -> bool) -> (&[T], &[T]) {
    items.split_at(items.partition_point(before))
}

/// [`split_where`] for changing the items.
fn split_where_mut<T>(items: &mut [T], before: impl FnMut(&T) -> bool) -> (&mut [T], &mut [T]) {
    let at = items.partition_point(before);
    items.split_at_mut(at)
}

/// The first of `items` that `pred` accepts, with every one before it.
fn first_with_earlier<T>(items: &mut [T], pred: impl FnMut(&T) -> bool) -> Option<(&[T], &mut T)> {
    let at = items.iter().position(pred)?;
    let (earlier, rest) = items.split_at_mut(at);
    let (found, _) = rest.split_first_mut()?;
    Some((earlier, found))
}

/// A unit's time on the recording's clock.
#[derive(Clone, Copy, Debug)]
struct Unit {
    start: u64,
    /// The next unit's start, `u64::MAX` for the last.
    end: u64,
}

/// The world's clock over one replay.
#[derive(Debug)]
pub(crate) struct Clock {
    /// Each step's start and number. The stretch before the first has none.
    steps: Vec<(u64, u32)>,
    /// Each unit's start after the first, which starts at 0.
    units: Vec<u64>,
    /// By time.
    gates: Vec<Gate>,
}

impl Clock {
    pub(crate) fn new(world: &mut World) -> Self {
        let (mut steps, mut units) = (Vec::new(), Vec::new());
        let mut joined = false;
        for step in world.steps() {
            steps.push((step.t.0, step.n));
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
        let (started, _) = split_where(&self.steps, |step| step.0 <= t);
        started.last().map(|step| step.1)
    }

    fn unit(&self, t: u64) -> Unit {
        let (started, later) = split_where(&self.units, |start| *start <= t);
        Unit {
            // The first unit starts at 0, so it runs until the first start.
            start: started.last().copied().unwrap_or(0),
            end: later.first().copied().unwrap_or(u64::MAX),
        }
    }

    /// The gates from `t` on.
    fn gates_from(&self, t: u64) -> &[Gate] {
        split_where(&self.gates, |gate| gate.at.0 < t).1
    }

    fn gates(&self, unit: Unit) -> &[Gate] {
        let (before_end, _) = split_where(&self.gates, |gate| gate.at.0 < unit.end);
        split_where(before_end, |gate| gate.at.0 < unit.start).1
    }

    fn gates_mut(&mut self, unit: Unit) -> &mut [Gate] {
        let (before_end, _) = split_where_mut(&mut self.gates, |gate| gate.at.0 < unit.end);
        split_where_mut(before_end, |gate| gate.at.0 < unit.start).1
    }

    /// How far the recording has run at `now`.
    pub(crate) fn at(&self, now: SimTime) -> WorldTime {
        let unit = self.unit(now.0);
        let mut at = now.0;
        let mut first = true;
        for gate in self.gates(unit).iter().filter(|gate| gate.holds()) {
            let Some(done) = gate.done.filter(|done| *done <= now) else {
                at = at.min(gate.at.0.saturating_sub(1));
                break;
            };
            let since = gate.at.0.saturating_add(now.0.saturating_sub(done.0));
            at = if first { since } else { at.min(since) };
            first = false;
        }
        WorldTime(at.min(unit.end.saturating_sub(1)))
    }

    /// When the recorded reader did the first thing that this one has still
    /// to do and that changes wait for.
    pub(crate) fn untaken(&self, now: SimTime) -> Option<WorldTime> {
        let gates = self.gates_from(self.unit(now.0).start);
        let mut holding = gates.iter().filter(|gate| gate.holds());
        let next = holding.find(|gate| gate.done.is_none_or(|done| done > now));
        next.map(|gate| gate.at)
    }

    /// When a change recorded at `t` is released, `None` while it waits.
    pub(crate) fn release(&self, t: WorldTime) -> Option<SimTime> {
        let unit = self.unit(t.0);
        let gates = self.gates(unit);
        let (before, _) = split_where(gates, |gate| gate.at <= t);
        let mut release = after(before, t)?;
        // What came before the first deed is past once that is done.
        if let Some(first) = gates.iter().find(|gate| gate.holds())
            && first.at > t
            && let Some(done) = first.done
        {
            release = release.min(done.0);
        }
        Some(SimTime(release.min(unit.end)))
    }

    /// Whether a change recorded at `t` belongs to a unit over by `now`.
    pub(crate) fn over(&self, t: WorldTime, now: SimTime) -> bool {
        self.unit(t.0).start < self.unit(now.0).start
    }

    /// The reader did `deed`.
    pub(crate) fn did(&mut self, now: SimTime, deed: &Deed) -> Result<(), Why> {
        let gates = self.gates_mut(self.unit(now.0));
        let undone = |gate: &Gate| gate.done.is_none();
        let Some((earlier, this)) =
            first_with_earlier(gates, |gate| undone(gate) && gate.deed == *deed)
        else {
            let next = self
                .gates(self.unit(now.0))
                .iter()
                .find(|gate| undone(gate));
            return Err(Why::NotExpected(next.map(|gate| gate.deed.clone())));
        };
        // Too late once its first event would have come, had it been done.
        // An earlier deed done early brings no deadline forward.
        if let Some(event) = this.event
            && let Some(due) = after(earlier, event)
            && now.0 >= due.max(event.0)
        {
            return Err(Why::TooLate);
        }
        this.done = Some(now);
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
            let start = self.unit(now.0).start;
            self.gates.partition_point(|gate| gate.at.0 < start)
        });
        let undone = (self.gates.iter().take(to).skip(from))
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
                        units: vec![2, 12],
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
