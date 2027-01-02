//! The focus listener's part that hears the desktop: its `WinEvent` hooks on
//! its hook thread, or its UI Automation registration, each made by the
//! function the listener's shell calls, handing what they hear to the test.

use std::sync::{Arc, mpsc};
use std::time::Instant;

use verbatim_model::WindowHandle;
use verbatim_protocol::peer::{EventKind, EventThread, FromListener, WinEventTell};
use verbatim_reader_live::platform::Element;
use verbatim_reader_process::heard::Listened;
use verbatim_reader_process::registration::Asked;
use verbatim_reader_process::role::ListenerAnswer;
use verbatim_reader_process::shell::Item;
use verbatim_reader_process::win_event::HookRefusals;
use verbatim_reader_shell::events::{Hearing, Hooks, Registering};
use verbatim_reader_shell::worker::InTurn;
use verbatim_reading::event::{DesktopSaid, Heard};
use verbatim_recording::recorder::testing::by;
use verbatim_rule_types::ListenerRules;
use verbatim_win32::threads::Mta;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::NotifyWinEvent;
use windows::Win32::UI::WindowsAndMessaging::EVENT_SYSTEM_ALERT;

use super::{CLIENT, WAIT};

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
        // None refused, so that a test hears all that Windows raises.
        let rules = ListenerRules {
            windows: verbatim_extension_rules::built_in_window_rules(),
            refusals: Vec::new(),
        };
        let hooks =
            Hooks::start(HookRefusals::of(&rules), &hearing).expect("the listener's hooks are set");
        let set = heard.recv_timeout(WAIT).expect("the hooks set");
        assert!(matches!(set, Listened::HooksSet(_)), "{set:?}");
        Self {
            heard,
            hooks: Some(hooks),
            registering: None,
            mta: None,
        }
    }

    /// Has the hook thread judge by `refusals`, and waits until it does. What it hears
    /// before is left out.
    ///
    /// # Panics
    ///
    /// When it does not within [`WAIT`], or this has no hooks.
    pub fn refuses(&self, refusals: HookRefusals) {
        let hooks = self.hooks.as_ref().expect("it has hooks");
        hooks.change(refusals, &by()).expect("the hook thread runs");
        self.next("answers that the refusals are taken", 1, |heard| {
            matches!(heard, Listened::RefusalsTaken(_)).then_some(())
        })
        .unwrap_or_else(|missed| panic!("{missed}"));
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
        let what = format!("events {kinds:?} of {windows:?}");
        self.next(&what, count, |heard| match heard {
            Listened::WinEvent(tell)
                if windows.contains(&tell.ids.window) && kinds.contains(&tell.event.kind()) =>
            {
                Some(tell)
            }
            Listened::WinEvent(_)
            | Listened::Uia(_)
            | Listened::HooksSet(_)
            | Listened::RefusalsTaken(_) => None,
        })
        .unwrap_or_else(|missed| panic!("{missed}"))
    }

    /// The `WinEvent`s of `kinds` that name a window of `windows` and that
    /// Windows was told of before this call: every one until it hears an event
    /// this process raises now of `windows`' first, an alert of a child no
    /// control has. Windows hands a hook's thread its events in the order they
    /// were raised.
    ///
    /// # Panics
    ///
    /// When the alert does not come within [`WAIT`].
    pub fn win_events_left(
        &self,
        windows: &[WindowHandle],
        kinds: &[EventKind],
    ) -> Vec<WinEventTell> {
        const LAST: i32 = 0x7EAD;
        let marked = *windows.first().expect("a window to raise an alert of");
        #[expect(unsafe_code, reason = "an event raised of another process's window")]
        // SAFETY: the call takes no pointer.
        unsafe {
            NotifyWinEvent(
                EVENT_SYSTEM_ALERT,
                HWND(isize::from(marked) as *mut _),
                CLIENT,
                LAST,
            );
        }
        let left = std::cell::RefCell::new(Vec::new());
        self.next("alerts that mark the last event", 1, |heard| {
            let Listened::WinEvent(tell) = heard else {
                return None;
            };
            let last = (EventKind::Alert, marked, LAST);
            if (tell.event.kind(), tell.ids.window, tell.ids.child) == last {
                return Some(());
            }
            if windows.contains(&tell.ids.window) && kinds.contains(&tell.event.kind()) {
                left.borrow_mut().push(tell);
            }
            None
        })
        .unwrap_or_else(|missed| panic!("{missed}"));
        left.into_inner()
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
        let what = format!("events {kinds:?} of {thread:?}");
        self.next(&what, count, |heard| match heard {
            Listened::WinEvent(tell)
                if tell.thread == thread && kinds.contains(&tell.event.kind()) =>
            {
                Some(tell)
            }
            Listened::WinEvent(_)
            | Listened::Uia(_)
            | Listened::HooksSet(_)
            | Listened::RefusalsTaken(_) => None,
        })
        .unwrap_or_else(|missed| panic!("{missed}"))
    }

    /// The next `count` focus events of the process `process`, in the order
    /// UI Automation gave them.
    ///
    /// # Panics
    ///
    /// When fewer come within [`WAIT`].
    pub fn focuses(&self, process: u32, count: usize) -> Vec<Heard<Element, DesktopSaid>> {
        self.uia_events(process, &[EventKind::UiaFocus], count)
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
    ) -> Vec<Heard<Element, DesktopSaid>> {
        self.uia_events_in_time(process, kinds, count)
            .unwrap_or_else(|missed| panic!("{missed}"))
    }

    /// As [`Self::uia_events`], for a test that has more to say when fewer come.
    ///
    /// # Errors
    ///
    /// What was awaited and what came instead, when fewer come within [`WAIT`].
    pub fn uia_events_in_time(
        &self,
        process: u32,
        kinds: &[EventKind],
        count: usize,
    ) -> Result<Vec<Heard<Element, DesktopSaid>>, String> {
        let what = format!("events {kinds:?} of process {process}");
        self.next(&what, count, |heard| match heard {
            Listened::Uia(heard)
                if kinds.contains(&heard.about.kind()) && heard.about.process.get() == process =>
            {
                Some(heard)
            }
            Listened::Uia(_)
            | Listened::WinEvent(_)
            | Listened::HooksSet(_)
            | Listened::RefusalsTaken(_) => None,
        })
    }

    /// The next `count` that `of` takes, which `what` names, or what came instead
    /// when fewer come within [`WAIT`].
    fn next<T>(
        &self,
        what: &str,
        count: usize,
        of: impl Fn(Listened<Element>) -> Option<T>,
    ) -> Result<Vec<T>, String> {
        let until = Instant::now() + WAIT;
        let mut found = Vec::new();
        let mut came = Vec::new();
        while found.len() < count {
            let left = until.saturating_duration_since(Instant::now());
            let heard = self.heard.recv_timeout(left).map_err(|error| {
                format!(
                    "{} of {count} {what} came: {error}; all: {came:#?}",
                    found.len()
                )
            })?;
            came.push(match &heard {
                Listened::HooksSet(_) => "the hooks set".to_owned(),
                Listened::RefusalsTaken(_) => "refusals taken".to_owned(),
                Listened::WinEvent(tell) => {
                    format!("{:?} of {:?}", tell.event.kind(), tell.ids)
                }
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
        Ok(found)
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
