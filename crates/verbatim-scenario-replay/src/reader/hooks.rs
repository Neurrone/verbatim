//! The listener's hooks in the replay: set over the recording from the
//! start of its event thread, and each recorded callback of theirs delivered
//! into its hook's sink.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use verbatim_listener_logic_rewrite::root::ListenerRoot;
use verbatim_reader_rules_rewrite::bench::Element;
use verbatim_reader_rules_rewrite::callbacks::{self, Callbacks, HookCallbacks};
use verbatim_reader_rules_rewrite::event::{EventTraces, Listened};
use verbatim_reader_rules_rewrite::shell::Item;
use verbatim_reader_rules_rewrite::win_event::{DesktopHook, HooksFailed, set_hooks};
use verbatim_recording::ids::ThreadNo;
use verbatim_recording::line::Delivered;
use verbatim_windows_calls::api::{Callback, MsaaCallback, Replayed, WinEventSink};

use super::Reading;
use crate::world::{Turns, World};

/// The listener's hooks in the replay.
#[derive(Debug)]
pub enum Hooks {
    /// Set, their sinks kept by the world under each hook's id, each
    /// putting what it heard in `heard` for the root.
    Set {
        /// What the hooks heard, until it is handed to the root.
        heard: Rc<RefCell<Vec<Listened<Element>>>>,
    },
    /// Windows refused one, as the recording holds, so the reader ended
    /// before its root's start.
    Refused,
    /// The recording lacks one, which was listed.
    Failed,
}

/// Delivers the recorded callback `delivered`, the hook thread's line at
/// `place`, into the sink of the hook it names, and hands the root what the
/// sink heard.
pub(super) fn delivered_to_hooks(
    reading: &mut Reading<ListenerRoot<Element>>,
    hooks: &Hooks,
    (thread, place): (ThreadNo, usize),
    delivered: &Delivered,
) {
    let Hooks::Set { heard } = hooks else {
        return;
    };
    let heard = Rc::clone(heard);
    reading.world.borrow_mut().enter(thread, place);
    let sink = reading.world.borrow().hook_sink(delivered.to);
    let Some(sink) = sink else {
        reading.world.borrow().miss(format_args!(
            "a callback of hook {}, which the listener never set",
            delivered.to
        ));
        return;
    };
    let Callback::Msaa(callback) = delivered.callback else {
        return;
    };
    let Some((number, false)) = reading.numbered((thread, place)) else {
        return;
    };
    sink.numbered(callback, number);
    let made: Vec<_> = heard.borrow_mut().drain(..).collect();
    for heard in made {
        reading.hand(thread, Item::Delivered(heard));
    }
    reading.hand_heard(thread);
}

/// The callbacks of the listener's hooks: over the recording's answers,
/// what is heard kept in `heard` for the root.
struct HookHearing {
    world: Weak<RefCell<World>>,
    traces: Rc<EventTraces>,
    heard: Rc<RefCell<Vec<Listened<Element>>>>,
}

impl Callbacks<Listened<Element>> for HookHearing {
    type Api = Replayed<Turns>;

    fn traces(&self) -> &EventTraces {
        &self.traces
    }

    fn reading<T>(&self, read: impl FnOnce(&mut Self::Api) -> T) -> Option<T> {
        let world = self.world.upgrade()?;
        Some(read(&mut Replayed::new(Turns(world))))
    }

    fn hand(&self, heard: Listened<Element>) {
        self.heard.borrow_mut().push(heard);
    }
}

impl HookCallbacks<Listened<Element>> for HookHearing {
    /// Nothing: only the live log says it.
    fn received(&self, _: MsaaCallback) -> impl FnOnce(bool) {
        |_| {}
    }
}

/// The sink of one of the listener's hooks: what it keeps of each callback
/// goes to `heard`, for the root.
pub(super) fn hook_sink(
    world: &Rc<RefCell<World>>,
    traces: &Rc<EventTraces>,
    heard: &Rc<RefCell<Vec<Listened<Element>>>>,
) -> WinEventSink {
    let hearing = HookHearing {
        world: Rc::downgrade(world),
        traces: Rc::clone(traces),
        heard: Rc::clone(heard),
    };
    // The replay delivers each callback with its line's number
    // (`WinEventSink::numbered`), never drawing one from the count.
    WinEventSink::new(traces.numbers(), move |callback, number| {
        callbacks::win_event(&hearing, callback, number);
    })
}

/// Sets the listener's hooks over the recording, from the start of its
/// event thread, with the live hooks' sinks, and gives each hook's event
/// and recorded id, which its root holds. A log with no event thread, a
/// test's of the main thread alone, sets none, so a callback of a hook
/// there is a miss at its delivery.
pub(super) fn set_listener_hooks(
    world: &Rc<RefCell<World>>,
    traces: &Rc<EventTraces>,
) -> (Hooks, Vec<DesktopHook>) {
    let heard = Rc::new(RefCell::new(Vec::new()));
    let Some(thread) = world.borrow().process().named(EVENT_THREAD) else {
        return (Hooks::Set { heard }, Vec::new());
    };
    world.borrow_mut().from_start(thread);
    let mut api = Replayed::new(Turns(Rc::clone(world)));
    match set_hooks(&mut api, || hook_sink(world, traces, &heard)) {
        Ok((_, desktop)) => (Hooks::Set { heard }, desktop),
        Err(HooksFailed::Refused { .. }) => (Hooks::Refused, Vec::new()),
        Err(failed @ HooksFailed::Missed(_)) => {
            world.borrow().miss(format_args!(
                "the listener's hooks were not set: {failed:?}"
            ));
            (Hooks::Failed, Vec::new())
        }
    }
}

/// The name of the listener's event thread, which sets its hooks and runs
/// their callbacks (`verbatim-live`'s `Hooks::start`).
const EVENT_THREAD: &str = "verbatim-event";
