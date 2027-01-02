//! `event HungWindow` through UI Automation: the listener's report, in place of
//! an event, that the window of the event's element is hung as the event arrives.
//!
//! The window so reported is the ghost Windows shows for a hung window. The hung
//! window's own is not: UI Automation holds an event of an element with a window
//! whose thread handles no message, and those raised after it, for about 2
//! seconds, and drops it unless the thread has answered
//! (`uia-facts/a-focus-change-in-a-window-busy-past-both-of-uias-waits-is-dropped`). An element with no
//! window of its own is told as itself: like NVDA's, the check reads the
//! element's own window alone, from the event's cache
//! (`_shouldSkipEventForHungWindow`, `UIAHandler/utils.py` 438 to 459). Each test
//! waits for Windows to call the window hung, about 5 seconds.

use std::time::Instant;

use verbatim_model::WindowHandle;
use verbatim_model::objects::ElementKey;
use verbatim_protocol::peer::EventKind::{HungWindow, UiaFocus, UiaWindowOpened};
use verbatim_protocol::peer::{EventKind, ListenerTell};
use verbatim_reader_live::platform::Element;
use verbatim_reading::event::{DesktopSaid, Heard};
use verbatim_win32::window::{ghost_of, thread_and_process};
use verbatim_window_facts::answers::Readability;

use super::event_uia_focus::in_front;
use crate::common::{Listener, MockApp, OwnWindow, readability, until_ghosted};

/// The kind of the report `heard` makes, with its window, as the listener's root
/// makes it; none for an event told as itself.
fn report(heard: &Heard<Element, DesktopSaid>) -> Option<(EventKind, WindowHandle)> {
    let program = heard.about.program.as_ref().expect("the program runs");
    let hung = heard.about.hang(program.key)?;
    let window = hung.window.window.handle;
    Some((ListenerTell::Hung(hung).kind(), window))
}

/// The process of `ghost`, which is Windows' own and not the application's.
fn process(ghost: WindowHandle) -> u32 {
    let (_, process) = thread_and_process(isize::from(ghost)).expect("the ghost has a process");
    process.get()
}

/// The runtime ids of the elements of `heard`.
fn runtime_ids(heard: &[Heard<Element, DesktopSaid>]) -> Vec<ElementKey> {
    let ids = heard.iter().map(|heard| heard.object.runtime_id.clone());
    ids.collect()
}

/// mockapp in front and what listens to the desktop, with the runtime ids of
/// "level" and "notes", each heard as it takes the focus: reading an element of an
/// application that has hung can fail for some seconds after it answers.
fn known() -> (MockApp, OwnWindow, Listener, Vec<ElementKey>) {
    let (mut app, own, listener) = in_front();
    app.apply("focus level");
    app.apply("focus notes");
    let ids = runtime_ids(&listener.focuses(app.process(), 2));
    (app, own, listener, ids)
}

/// `heard` of `app`, whose window has hung since `hung`, or a failure with the state
/// of the window and its ghost, and whether UI Automation held what did not come: what
/// it holds comes once the window answers, before the focus "notes" takes then, and
/// what is lost does not.
fn in_time(
    heard: Result<Vec<Heard<Element, DesktopSaid>>, String>,
    (app, listener, notes): (&mut MockApp, &Listener, &ElementKey),
    hung: Instant,
) -> Vec<Heard<Element, DesktopSaid>> {
    let missed = match heard {
        Ok(heard) => return heard,
        Err(missed) => missed,
    };
    let took = hung.elapsed();
    let window = isize::from(app.window());
    let (state, ghost) = (readability(app.window()), ghost_of(window));
    app.release();
    app.apply("focus notes");
    let mut held = Vec::new();
    let end = loop {
        match listener.uia_events_in_time(app.process(), &[UiaFocus], 1) {
            Ok(focus) => held.extend(runtime_ids(&focus)),
            Err(none) => break none,
        }
        if held.last() == Some(notes) {
            break "\"notes\" was heard".to_owned();
        }
    };
    panic!(
        "{missed}; {took:?} into the hang, the window {window} was {state:?} and its ghost \
         {ghost:?}; the focuses heard once it answered: {held:?}, and then: {end}"
    );
}

/// The ghost of a hung window opens: the event arrives, and is a report of the
/// ghost's window. Of the focus of the hung window's own element, and then of one
/// in it, both raised while it hangs, the second alone arrives, as itself.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let (mut app, _own, listener, ids) = known();
    app.hang();
    let hung = Instant::now();
    let ghost = until_ghosted(app.window());
    let opened = listener.uia_events_in_time(process(ghost), &[UiaWindowOpened], 1);
    let heard = in_time(opened, (&mut app, &listener, &ids[1]), hung);
    assert_eq!(report(&heard[0]), Some((HungWindow, ghost)));
    app.while_hung("focus root");
    app.while_hung("focus level");
    let focus = listener.uia_events_in_time(app.process(), &[UiaFocus], 1);
    let focus = in_time(focus, (&mut app, &listener, &ids[1]), hung);
    let hangs = readability(app.window());
    app.release();
    assert_eq!((hangs, report(&focus[0])), (Readability::Ghosted, None));
    assert_eq!(runtime_ids(&focus), ids[..1]);
}

/// The focus changes that two elements raise while their window hangs come in
/// the order they were raised. Both are raised after the report of the ghost is
/// heard, so this shows nothing of its order among them.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let (mut app, _own, listener, ids) = known();
    app.hang();
    let ghost = until_ghosted(app.window());
    let _reported = listener.uia_events(process(ghost), &[UiaWindowOpened], 1);
    app.while_hung("focus level");
    app.while_hung("focus notes");
    let heard = listener.focuses(app.process(), 2);
    app.release();
    assert_eq!(runtime_ids(&heard), ids);
}
