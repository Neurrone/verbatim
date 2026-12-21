//! The listener's hooks in the replay: set over the recording from the
//! start of its event thread, and each recorded callback of theirs delivered
//! into its hook's sink.

use std::cell::RefCell;
use std::rc::Rc;

use verbatim_listener_logic_rewrite::root::ListenerRoot;
use verbatim_reader_rules_rewrite::bench::Element;
use verbatim_reader_rules_rewrite::event::{EventTraces, Listened};
use verbatim_reader_rules_rewrite::shell::Item;
use verbatim_reader_rules_rewrite::win_event::{DesktopHook, hooked_tell, set_hooks};
use verbatim_recording::ids::ThreadNo;
use verbatim_recording::line::Delivered;
use verbatim_windows_calls::api::{Callback, Replayed, WinEventSink};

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
    /// Their setting failed, which was listed.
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

/// The sink of one of the listener's hooks, as the live hook thread's:
/// what it keeps of each callback goes to `heard`, for the root.
pub(super) fn hook_sink(
    world: &Rc<RefCell<World>>,
    traces: &Rc<EventTraces>,
    heard: &Rc<RefCell<Vec<Listened<Element>>>>,
) -> WinEventSink {
    let world = Rc::downgrade(world);
    let (heard, traces) = (Rc::clone(heard), Rc::clone(traces));
    // The replay delivers each callback with its line's number
    // (`WinEventSink::numbered`), never drawing one from the count.
    WinEventSink::new(traces.numbers(), move |callback, number| {
        let Some(world) = world.upgrade() else {
            return;
        };
        let mut api = Replayed::new(Turns(world));
        if let Some(tell) = hooked_tell(&mut api, callback, traces.of(number)) {
            heard.borrow_mut().push(Listened::WinEvent(tell));
        }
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
        Ok(set) => {
            let set = set.into_iter().map(|(event, hook)| DesktopHook {
                event,
                hook: Some(hook),
            });
            (Hooks::Set { heard }, set.collect())
        }
        Err(failed) => {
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
