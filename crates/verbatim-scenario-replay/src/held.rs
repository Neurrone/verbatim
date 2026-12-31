//! The threads of Core's held work, replayed.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::rc::Rc;

use verbatim_core::{HeldWork, Posted};
use verbatim_core_shell_logic::held;
use verbatim_recording::ids::ThreadNo;
use verbatim_recording::line::{Kind, Take};
use verbatim_windows_calls::api::{Hands as _, Replayed, ReplayedTurns};

use crate::caught::catching;
use crate::core::Item;
use crate::world::{Turns, World};

/// Runs the one turn of `thread`, a held work's, which its line at `place`
/// begins, with the work of `given`, by the number of each one's `send`.
pub(crate) fn turn(
    world: &Rc<RefCell<World>>,
    (thread, place): (ThreadNo, usize),
    given: &mut BTreeMap<NonZeroU64, HeldWork>,
) {
    let line = {
        let mut world = world.borrow_mut();
        let entered = world.enter(thread, place);
        let line = world.opener(place).map(|(_, kind)| kind.clone());
        line.filter(|_| entered)
    };
    let Some(Kind::Take(Take::Line(number))) = line else {
        return;
    };
    // Asked for before the part that Core started at, or not asked for again, which Core's
    // own line lists.
    let Some(work) = given.remove(&number) else {
        return world.borrow_mut().leave();
    };
    let (request, _, work) = work.into_parts();
    let mut turns = ReplayedTurns(Turns(Rc::clone(world)));
    let mut api = Replayed::new(Turns(Rc::clone(world)));
    let given = turns.given(work);
    let ran = catching(|| {
        if let Ok(done) = held::does(&mut turns, &mut api, given) {
            let done = done.ok();
            let _ = turns.send(Item::Posted(Posted::Worked { request, done }));
        }
    });
    let _ = world.borrow_mut().unwound(ran.err().as_ref());
}

#[cfg(test)]
mod tests;
