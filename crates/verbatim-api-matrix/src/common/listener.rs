//! The focus listener's part that hears the desktop: its `WinEvent` hooks on
//! its hook thread, or its UI Automation registration, each made by the
//! function the listener's shell calls, handing what they hear to the test.

use std::sync::{Arc, mpsc};
use std::time::Instant;

use verbatim_live::reader::events::{Hearing, Hooks, Registering};
use verbatim_live::reader::platform::Element;
use verbatim_live::reader::worker::InTurn;
use verbatim_model::WindowHandle;
use verbatim_protocol::peer::{EventKind, EventThread, FromListener, WinEventTell};
use verbatim_reader_rules_rewrite::event::{Heard, Listened};
use verbatim_reader_rules_rewrite::registration::Asked;
use verbatim_reader_rules_rewrite::role::ListenerAnswer;
use verbatim_reader_rules_rewrite::shell::Item;
use verbatim_recording::recorder::testing::by;
use verbatim_win32::threads::Mta;

use super::WAIT;

/// What listens to the desktop until it is dropped.
pub struct Listener {
    heard: mpsc::Receiver<Listened<Element>>,
    hooks: Option<Hooks>,
    registering: Option<Registering<FromListener>>,
    mta: Option<Mta>,
}

impl Listener {
    /// The listener's `WinEvent` hooks, set.
    ///
    /// # Panics
    ///
    /// When Windows refuses a hook.
    pub fn hooks() -> Self {
        let (heard, hearing) = hearing();
        let (hooks, _) = Hooks::start(&hearing).expect("the listener's hooks are set");
        Self {
            heard,
            hooks: Some(hooks),
            registering: None,
            mta: None,
        }
    }

    /// The listener's registration for the desktop's UI Automation events,
    /// made. What it hears before it is answered is left out: UI Automation
    /// tells a new registration one focus, the one it takes to be there
    /// already, before it answers, and that can be a window's behind the one
    /// in front (run 51590861278, once in each of 96 registrations).
    ///
    /// # Panics
    ///
    /// When it is not made within [`WAIT`].
    pub fn desktop() -> Self {
        let mta = Mta::join().expect("the thread joins the apartment");
        let (heard, hearing) = hearing();
        let (answered, answers) = mpsc::channel();
        let registering =
            Registering::<FromListener>::start(&hearing, move |item, _: &InTurn<'_>| {
                if let Item::Answered(made) = item {
                    // The test may have stopped waiting.
                    let _ = answered.send(made);
                }
            })
            .expect("the registration thread starts");
        registering.ask(Asked::register(()), &by());
        let made = answers
            .recv_timeout(WAIT)
            .expect("the registration answers");
        assert_eq!(made, ListenerAnswer::Registered(Ok(())));
        while heard.try_recv().is_ok() {}
        Self {
            heard,
            hooks: None,
            registering: Some(registering),
            mta: Some(mta),
        }
    }

    /// The next `count` `WinEvent`s of `kinds` that name a window of
    /// `windows`, in the order the hook thread heard them; every other is
    /// another window's, or another part of the same change.
    ///
    /// # Panics
    ///
    /// When fewer come within [`WAIT`].
    pub fn win_events(
        &self,
        windows: &[WindowHandle],
        kinds: &[EventKind],
        count: usize,
    ) -> Vec<WinEventTell> {
        self.next(count, |heard| match heard {
            Listened::WinEvent(tell)
                if windows.contains(&tell.ids.window) && kinds.contains(&tell.event.kind()) =>
            {
                Some(tell)
            }
            Listened::WinEvent(_) | Listened::Uia(_) => None,
        })
    }

    /// The next `count` `WinEvent`s of `kinds` that the thread of `window` raised,
    /// whatever window each names, in the order the hook thread heard them: a
    /// menu's window is made as it opens, and may be gone before its last event
    /// is heard, which then names the desktop's.
    ///
    /// # Panics
    ///
    /// When `window` is gone, or fewer come within [`WAIT`].
    pub fn thread_events(
        &self,
        window: WindowHandle,
        kinds: &[EventKind],
        count: usize,
    ) -> Vec<WinEventTell> {
        let thread = verbatim_win32::window::window_thread(isize::from(window));
        let thread = EventThread::Known(thread.expect("the window has a thread"));
        self.next(count, |heard| match heard {
            Listened::WinEvent(tell)
                if tell.thread == thread && kinds.contains(&tell.event.kind()) =>
            {
                Some(tell)
            }
            Listened::WinEvent(_) | Listened::Uia(_) => None,
        })
    }

    /// The next `count` focus events of the process `process`, in the order
    /// UI Automation gave them.
    ///
    /// # Panics
    ///
    /// When fewer come within [`WAIT`].
    pub fn focuses(&self, process: u32, count: usize) -> Vec<Heard<Element>> {
        self.next(count, |heard| match heard {
            Listened::Uia(heard)
                if heard.about.kind() == EventKind::UiaFocus
                    && heard.about.process.get() == process =>
            {
                Some(heard)
            }
            Listened::Uia(_) | Listened::WinEvent(_) => None,
        })
    }

    /// The next `count` UI Automation events of the process `process` whose
    /// kinds are of `kinds`, in the order UI Automation gave them.
    ///
    /// # Panics
    ///
    /// When fewer come within [`WAIT`].
    pub fn uia_events(
        &self,
        process: u32,
        kinds: &[EventKind],
        count: usize,
    ) -> Vec<Heard<Element>> {
        self.next(count, |heard| match heard {
            Listened::Uia(heard)
                if kinds.contains(&heard.about.kind()) && heard.about.process.get() == process =>
            {
                Some(heard)
            }
            Listened::Uia(_) | Listened::WinEvent(_) => None,
        })
    }

    fn next<T>(&self, count: usize, of: impl Fn(Listened<Element>) -> Option<T>) -> Vec<T> {
        let until = Instant::now() + WAIT;
        let mut found = Vec::new();
        let mut came = Vec::new();
        while found.len() < count {
            let left = until.saturating_duration_since(Instant::now());
            let heard = self.heard.recv_timeout(left).unwrap_or_else(|error| {
                panic!(
                    "{} of {count} events came: {error}; all: {came:#?}",
                    found.len()
                )
            });
            came.push(match &heard {
                Listened::WinEvent(tell) => format!("{:?} of {:?}", tell.event.kind(), tell.ids),
                Listened::Uia(heard) => {
                    format!(
                        "{:?} of process {:?}",
                        heard.about.kind(),
                        heard.about.process
                    )
                }
            });
            found.extend(of(heard));
        }
        found
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        drop(self.hooks.take());
        if let Some(registering) = self.registering.take() {
            registering.end();
        }
        if let Some(mta) = self.mta.take() {
            mta.leave();
        }
    }
}

/// Callbacks that hand what they hear to the receiver.
fn hearing() -> (
    mpsc::Receiver<Listened<Element>>,
    Hearing<Listened<Element>>,
) {
    let (sent, heard) = mpsc::channel();
    let hearing = Hearing::new(
        Arc::new(move |delivered| {
            // The test may have stopped waiting; a later event goes nowhere.
            let _ = sent.send(delivered);
        }),
        verbatim_protocol::peer::fixtures::TRACE.origin(),
        verbatim_recording::recorder::unrecorded(),
    );
    (heard, hearing)
}
