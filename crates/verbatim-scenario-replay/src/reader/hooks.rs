//! The listener's hooks in the replay: set over the recording from the
//! start of its event thread, and each recorded callback of theirs delivered
//! into its hook's sink.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use verbatim_listener_logic::root::ListenerRoot;
use verbatim_protocol::peer::FromListener;
use verbatim_reader_rules::bench::{Element, Handed};
use verbatim_reader_rules::callbacks::{self, Callbacks, HookCallbacks};
use verbatim_reader_rules::event::{EventTraces, Listened};
use verbatim_reader_rules::shell::Item;
use verbatim_reader_rules::win_event::{HooksFailed, set_hooks};
use verbatim_recording::ids::ThreadNo;
use verbatim_recording::line::Delivered;
use verbatim_recording::threads;
use verbatim_windows_calls::api::{
    Callback, MsaaCallback, Refusal, Replayed, ReplayedTurns, Source as _, WinEventSink,
};

use super::Reading;
use crate::world::{Turns, World};

/// The listener's hooks in the replay.
#[derive(Clone, Copy, Debug)]
pub enum Hooks {
    /// Not asked for yet: its root has no rules, and hears nothing.
    Unasked,
    /// Set, their sinks kept by the world under each hook's id, each handing
    /// the root what it heard.
    Set,
    /// Not all of them: Windows refused one, as the recording holds, the
    /// recording lacks one, which was judged, or it holds no event thread. The
    /// reader ended as it was to set them.
    Unset,
}

/// Delivers the recorded callback `delivered`, the hook thread's line at
/// `place`, into the sink of the hook it names, which hands the root what it
/// heard.
pub(super) fn delivered_to_hooks(
    reading: &mut Reading<ListenerRoot<Element>>,
    hooks: Hooks,
    (thread, place): (ThreadNo, usize),
    delivered: &Delivered,
) {
    if matches!(hooks, Hooks::Unset) {
        return;
    }
    if !reading.world.borrow_mut().enter(thread, place) {
        return;
    }
    let sink = reading.world.borrow().hook_sink(delivered.to);
    let Some(sink) = sink else {
        reading.world.borrow_mut().stops(format_args!(
            "a callback of hook {}, which the listener never set",
            delivered.to
        ));
        return;
    };
    let Callback::Msaa(callback) = delivered.callback else {
        return;
    };
    let Some(number) = reading.numbered(place) else {
        return;
    };
    // Dropped where its line says so, and nothing is written of it.
    let _dropped = sink.numbered(callback, number);
}

/// The callbacks of the listener's hooks: over the recording's answers,
/// what is heard handed to the root.
struct HookHearing {
    world: Weak<RefCell<World>>,
    traces: Rc<EventTraces>,
    root: Handed<FromListener>,
}

impl Callbacks<Listened<Element>> for HookHearing {
    type Api = Replayed<Turns>;

    fn traces(&self) -> &EventTraces {
        &self.traces
    }

    fn reading<T>(&self, read: impl FnOnce(&mut Self::Api) -> T) -> Result<T, Refusal> {
        // The world keeps the sink that holds this, so it is there.
        let world = self.world.upgrade().ok_or(Refusal::InUse)?;
        let mut turns = Turns(world);
        match turns.dropped() {
            Some(why) => Err(why),
            None => Ok(read(&mut Replayed::new(turns))),
        }
    }

    fn hand(&self, heard: Listened<Element>) {
        // The world keeps the sink that holds this, so it is there.
        if let Some(world) = self.world.upgrade() {
            let by = ReplayedTurns(Turns(world));
            self.root.hand(Item::Delivered(heard), &by);
        }
    }
}

impl HookCallbacks<Listened<Element>> for HookHearing {
    /// Nothing: only the live log says it.
    fn received(&self, _: MsaaCallback) -> impl FnOnce(bool) {
        |_| {}
    }
}

/// The sink of one of the listener's hooks, which hands the root by `handed`
/// what it keeps of each callback.
pub(super) fn hook_sink(
    world: &Rc<RefCell<World>>,
    traces: &Rc<EventTraces>,
    handed: &Handed<FromListener>,
) -> WinEventSink {
    let hearing = HookHearing {
        world: Rc::downgrade(world),
        traces: Rc::clone(traces),
        root: handed.clone(),
    };
    // The replay delivers each callback with its line's number
    // (`WinEventSink::numbered`), never drawing one from the count.
    WinEventSink::new(traces.numbers(), move |callback, number| {
        callbacks::win_event(&hearing, callback, number)
    })
}

/// Sets the listener's hooks over the recording, from the start of its
/// event thread, with the live hooks' sinks, and hands its root each hook's
/// event and recorded id, as the live thread does. A log with no event thread is of a
/// listener that ended before it, so what its main thread did after its start is
/// a miss.
pub(super) fn set_listener_hooks(
    world: &Rc<RefCell<World>>,
    traces: &Rc<EventTraces>,
    handed: &Handed<FromListener>,
) -> Hooks {
    let Some(thread) = world.borrow().named(threads::EVENTS) else {
        return Hooks::Unset;
    };
    world.borrow_mut().from_start(thread);
    let mut api = Replayed::new(Turns(Rc::clone(world)));
    match set_hooks(&mut api, || hook_sink(world, traces, handed)) {
        Ok((_, desktop)) => {
            let by = ReplayedTurns(Turns(Rc::clone(world)));
            handed.hand(Item::Delivered(Listened::HooksSet(desktop)), &by);
            Hooks::Set
        }
        Err(HooksFailed::Refused { .. } | HooksFailed::Missed(_)) => Hooks::Unset,
    }
}
