//! The windows a scenario's input may go to, and the input itself: nothing else
//! sends a step's keys.

use std::fs;
use std::io;
use std::time::Duration;

use verbatim_agent::protocol::{KeysTo, WindowInfo};
use verbatim_scenario::files::Found;
use verbatim_scenario::scenario::{Action, Evidence, Fault, Keys, Step};

use super::{Reader, held};
use crate::scenario::{ScenarioRun, WINDOW_TIMEOUT};

/// Windows' default keyboard auto-repeat: the first repeat 500 ms after the
/// press, then about 30 a second.
const REPEAT_DELAY: Duration = Duration::from_millis(500);
const REPEAT_INTERVAL: Duration = Duration::from_millis(33);

/// The windows a scenario's input may go to.
#[derive(Debug, Default)]
pub(crate) struct Windows {
    /// Those the fixtures opened, to which, their dialogs and the reader's own
    /// windows alone the input goes when there are any.
    opened: Vec<Window>,
    /// The text box a `start body` scenario opened before the reader started.
    /// Its input goes to the reader's own windows, and only Alt+Tab, which no
    /// application receives, is pressed in this one ([`Self::may_send`]).
    started_on: Option<Window>,
    /// The windows that `await-front` steps found in front, Windows' own or another
    /// program's, which the scenario's keys opened.
    awaited: Vec<Awaited>,
}

/// A window by its handle, which names it until it goes, and its process, so that
/// none of another program's that is given the handle after it is taken for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Awaited {
    window: u64,
    pid: u32,
}

impl Awaited {
    const fn of(window: &WindowInfo) -> Self {
        Self {
            window: window.window,
            pid: window.pid,
        }
    }
}

#[derive(Debug)]
pub(super) struct Window {
    fixture: &'static str,
    /// What its title held when it opened. File Explorer retitles its window
    /// as it navigates.
    title: String,
    /// Its handle.
    root_owner: u64,
    /// Its process.
    pid: u32,
}

impl Window {
    /// The window in front, which `fixture` opened titled with `title`.
    pub(super) fn in_front(
        scenario: &mut ScenarioRun,
        fixture: &'static str,
        title: String,
    ) -> io::Result<Self> {
        let front = scenario.agent().foreground_info()?.foreground;
        match front {
            Some(front) if front.title.contains(&title) => Ok(Self::of(fixture, title, &front)),
            other => Err(io::Error::other(format!(
                "the window in front is not titled {title:?}: {other:?}"
            ))),
        }
    }

    /// Fails unless it is the window that the launch titled as it is opened.
    pub(super) fn require_launched(&self, scenario: &ScenarioRun) -> io::Result<()> {
        let launched = scenario.launched_window(&self.title);
        if launched.is_some_and(|launched| launched.root_owner == self.root_owner) {
            return Ok(());
        }
        Err(io::Error::other(format!(
            "the window in front, {self:?}, is not the one the scenario opened: {launched:?}"
        )))
    }

    /// The window that `fixture` opened titled with `title`, wherever it is: a box of
    /// the reader's own may be in front of it as soon as the reader has started.
    pub(super) fn shown(
        scenario: &mut ScenarioRun,
        fixture: &'static str,
        title: String,
    ) -> io::Result<Self> {
        let windows = scenario.top_level_windows()?;
        match windows.iter().find(|window| window.title.contains(&title)) {
            Some(window) => Ok(Self::of(fixture, title, window)),
            None => Err(io::Error::other(format!(
                "no window is titled {title:?}: {windows:?}"
            ))),
        }
    }

    const fn of(fixture: &'static str, title: String, window: &WindowInfo) -> Self {
        Self {
            fixture,
            title,
            root_owner: window.root_owner,
            pid: window.pid,
        }
    }
}

impl Windows {
    /// Those of a `start body` scenario, whose fixture, if it has one, opened `window`.
    pub(super) fn started_on(window: Option<Window>) -> Self {
        Self {
            started_on: window,
            ..Self::default()
        }
    }

    /// Adds `window`, which a fixture has opened.
    pub(super) fn add(&mut self, window: Window) {
        self.opened.push(window);
    }

    /// Marks `step` of `found` in the run's recording, does it, and waits for its
    /// evidence. `reader` waits for what the reader does of what the step did
    /// last, and presses its keys.
    pub(crate) fn step(
        &mut self,
        found: &Found,
        step: &Step,
        scenario: &mut ScenarioRun,
        reader: &mut dyn Reader,
    ) -> io::Result<()> {
        if let Evidence::Saved(saved) = &step.until {
            scenario.require_unsaved(saved)?;
        }
        scenario.mark_step(step)?;
        // The application shows it did the step before the listener is
        // crashed, so nothing of it is left for the new one to hear.
        if let Action::Unheard(unheard) = &step.action {
            self.in_front(scenario)?;
            scenario.suspend_listener()?;
            self.act(unheard, scenario, reader)?;
            held(&step.until, scenario)?;
            return scenario.crash_readers(verbatim_scenario::scenario::ReaderCrash::Listener);
        }
        // The program hangs after it gave its control the focus and before
        // the reader hears of that, which the listener held still meanwhile
        // makes sure of.
        if let Action::Hang(fixture) = step.action {
            self.in_front(scenario)?;
            let window = self.of(fixture)?;
            let listener = scenario.suspend_listener()?;
            scenario.bring_window_forward(&window.title)?;
            held(&step.until, scenario)?;
            scenario.hold_still(window.pid, true)?;
            scenario.hold_still(listener, false)?;
            for (after, action) in step.then_after() {
                reader.wait(scenario, after)?;
                self.act(action, scenario, reader)?;
            }
            return Ok(());
        }
        if let Action::Reload(reload) = &step.action {
            self.in_front(scenario)?;
            let rules = fs::read(found.beside.join(&reload.file))?;
            let asked = scenario.ask_reload(&reload.module, &rules)?;
            for (after, action) in step.then_after() {
                reader.wait(scenario, after)?;
                self.act(action, scenario, reader)?;
            }
            scenario.reloaded(asked)?;
            return held(&step.until, scenario);
        }
        self.act(&step.action, scenario, reader)?;
        for (after, action) in step.then_after() {
            reader.wait(scenario, after)?;
            self.act(action, scenario, reader)?;
        }
        held(&step.until, scenario)
    }

    /// Does `action`. This alone sends a scenario's input, and only where
    /// [`Self::may_send`] says it may go, asked before each combination and each
    /// character, and held to by the agent as it sends it.
    fn act(
        &mut self,
        action: &Action,
        scenario: &mut ScenarioRun,
        reader: &mut dyn Reader,
    ) -> io::Result<()> {
        match action {
            // The run's start, just before the body
            // (`ScenarioRun::starts_and_quits_in_its_place`), started the
            // reader, with nothing between: its speech is this step's.
            Action::StartReader => Ok(()),
            Action::QuitReader => scenario.send_quit(),
            // The focus spoken again is in the fixture's window, which the
            // parser holds a fault's scenario to opening.
            Action::Fault(fault) => {
                self.in_front(scenario)?;
                match fault {
                    Fault::Core(fault) => scenario.inject_fault(*fault),
                    Fault::Reader(crash) => scenario.crash_readers(*crash),
                }
            }
            Action::Unheard(_) => Err(io::Error::other("unheard is a step's first action")),
            Action::Press(keys) => {
                let ask = |scenario: &mut ScenarioRun, keys: &&Keys| {
                    self.may_send(Taker::of(keys), scenario)
                };
                one_by_one(scenario, keys, ask, |scenario, keys, to| {
                    reader.press(scenario, keys, to)
                })
            }
            Action::Hold(key, times) => {
                let to = self.may_send(Taker::Window, scenario)?;
                scenario
                    .repeat_key(&key.pressed(), REPEAT_DELAY, REPEAT_INTERVAL, times - 1, to)
                    .map(drop)
            }
            Action::KeyDown(key) => {
                let to = self.may_send(Taker::of(key.alone()), scenario)?;
                scenario.hold_keys(&key.alone().pressed(), to)
            }
            // Wherever it goes, since a key that is down must come up.
            Action::KeyUp(key) => scenario.release_keys(&key.alone().pressed()),
            Action::AwaitFront(awaited) => {
                let is = |window: &WindowInfo| awaited.is(&window.image, &window.title);
                let agent = scenario.agent();
                let front = agent.await_front(awaited.title(), WINDOW_TIMEOUT, is)?;
                self.awaited.push(Awaited::of(&front));
                Ok(())
            }
            Action::Type(text) => {
                // The text is looked up in the layout of the window in front.
                self.may_send(Taker::Window, scenario).map(drop)?;
                scenario.start_typing(text)?;
                let ask =
                    |scenario: &mut ScenarioRun, _: &char| self.may_send(Taker::Window, scenario);
                one_by_one(scenario, text.chars(), ask, ScenarioRun::type_character)
            }
            Action::Front(fixture) => {
                if !self.awaited_in_front(scenario)? {
                    self.in_front(scenario)?;
                }
                scenario.bring_window_forward(&self.of(fixture)?.title)
            }
            Action::Hang(_) => Err(io::Error::other("hang is a step's only action")),
            Action::Reload(_) => Err(io::Error::other("reload is a step's first action")),
            Action::Recover(fixture) => scenario.hold_still(self.of(fixture)?.pid, false),
            Action::Close => {
                let title = self.in_front(scenario)?.title.clone();
                scenario.close_launched(&title)
            }
        }
    }

    /// The window `fixture` opened.
    fn of(&self, fixture: &str) -> io::Result<&Window> {
        let mut windows = self.opened.iter();
        windows
            .find(|window| window.fixture == fixture)
            .ok_or_else(|| io::Error::other(format!("{fixture} opened no window")))
    }

    /// Where input that `taker` takes may be sent: to the window in front while
    /// it is one that an `await-front` step found, and otherwise while it is one
    /// of the opened windows, a dialog of one or a window of the reader's own
    /// process; in a scenario that opens none,
    /// of the reader's own windows, a reader gesture whatever is in front,
    /// Alt+Tab while [`Self::may_switch`] says so, and other input once a window
    /// of the reader's own process is in front, waited for up to the window
    /// bound. The agent is told that window, but for a gesture, which the
    /// reader's hook takes before any window could.
    fn may_send(&self, taker: Taker, scenario: &mut ScenarioRun) -> io::Result<KeysTo> {
        let front = scenario.agent().foreground_info()?.foreground;
        let own = scenario.own_windows();
        if let Some(front) = &front {
            let is_own = || front.image.eq_ignore_ascii_case(own);
            let is_opened = || is_own() || self.among_opened(Some(front)).is_ok();
            if self.is_awaited(front) || (!self.opened.is_empty() && is_opened()) {
                return Ok(match taker {
                    Taker::Reader => KeysTo::AnyWindow,
                    Taker::Windows | Taker::Window => to(front),
                });
            }
        }
        if !self.opened.is_empty() {
            return Err(elsewhere(front.as_ref()));
        }
        match taker {
            Taker::Reader => Ok(KeysTo::AnyWindow),
            Taker::Windows => match &front {
                Some(window) if self.may_switch(Some(window), own) => Ok(to(window)),
                _ => Err(elsewhere(front.as_ref())),
            },
            Taker::Window => scenario.await_own_window().map(|front| to(&front)),
        }
    }

    /// Whether the window in front is one that an `await-front` step found.
    fn awaited_in_front(&self, scenario: &mut ScenarioRun) -> io::Result<bool> {
        if self.awaited.is_empty() {
            return Ok(false);
        }
        let front = scenario.agent().foreground_info()?.foreground;
        Ok(front.is_some_and(|front| self.is_awaited(&front)))
    }

    /// Whether `front` is a window that an `await-front` step found, and answers.
    fn is_awaited(&self, front: &WindowInfo) -> bool {
        !front.hung && self.awaited.contains(&Awaited::of(front))
    }

    /// Whether Alt+Tab may be pressed while `front` is in front: in a window of
    /// the reader's process, whose image is `own`, and in the text box the
    /// scenario started on.
    fn may_switch(&self, front: Option<&WindowInfo>, own: &str) -> bool {
        front.is_some_and(|front| {
            let started_on = self.started_on.as_ref();
            front.image.eq_ignore_ascii_case(own)
                || started_on.is_some_and(|window| window.root_owner == front.root_owner)
        })
    }

    /// The window in front, which must be one of these, or own the one that
    /// is, or be the hung one whose place Windows' "Ghost" window has, titled
    /// as it is and then "(Not Responding)".
    fn in_front(&self, scenario: &mut ScenarioRun) -> io::Result<&Window> {
        let front = scenario.agent().foreground_info()?.foreground;
        self.among_opened(front.as_ref())
    }

    /// [`Self::in_front`], where `front` is.
    fn among_opened(&self, front: Option<&WindowInfo>) -> io::Result<&Window> {
        let owner = front.map(|front| front.root_owner);
        let mut windows = self.opened.iter();
        let ghost = front.filter(|front| front.class == "Ghost");
        windows
            .find(|window| {
                Some(window.root_owner) == owner
                    || ghost.is_some_and(|ghost| ghost.title.contains(&window.title))
            })
            .ok_or_else(|| elsewhere(front))
    }
}

/// Input to the window `front`, and to a dialog of it or what it is a dialog of,
/// if that comes to the front before the input is sent.
const fn to(front: &WindowInfo) -> KeysTo {
    KeysTo::Window(front.root_owner)
}

/// Sends each of `inputs` to `target` with `send`, once `ask` has said where it goes: a window
/// can close by itself between two, and the rest would go to the one behind it.
///
/// # Errors
///
/// Returns the first error of either, with nothing after it asked for or sent.
fn one_by_one<Target, Input, To>(
    target: &mut Target,
    inputs: impl IntoIterator<Item = Input>,
    mut ask: impl FnMut(&mut Target, &Input) -> io::Result<To>,
    mut send: impl FnMut(&mut Target, Input, To) -> io::Result<()>,
) -> io::Result<()> {
    for input in inputs {
        let to = ask(target, &input)?;
        send(target, input, to)?;
    }
    Ok(())
}

/// The error for input not sent, since `front` has the foreground.
fn elsewhere(front: Option<&WindowInfo>) -> io::Error {
    io::Error::other(format!(
        "another window is in front, so nothing more was sent: {front:?}"
    ))
}

/// What takes some input before an application could.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Taker {
    /// The reader's hook, which takes its gestures.
    Reader,
    /// Windows, which takes Alt+Tab.
    Windows,
    /// Neither: the window in front receives it.
    Window,
}

impl Taker {
    fn of(keys: &Keys) -> Self {
        if keys.is_gesture() {
            Self::Reader
        } else if keys.switches_windows() {
            Self::Windows
        } else {
            Self::Window
        }
    }
}

#[cfg(test)]
mod tests {
    use verbatim_scenario::scenario::Scenario;

    use super::*;
    use crate::scenario::tests::window;

    fn front(image: &str, root_owner: u64) -> WindowInfo {
        WindowInfo {
            window: 7,
            root_owner,
            minimized: false,
            ..window("a dialog", image, 1)
        }
    }

    /// Alt+Tab goes only from the reader's own windows and the text box the
    /// scenario opened, by its handle: never from another window, one of the text
    /// box's program among them, nor where nothing is in front.
    #[test]
    fn alt_tab_is_pressed_only_in_the_scenarios_windows() {
        let windows = Windows {
            opened: Vec::new(),
            started_on: Some(Window {
                fixture: "text-box",
                title: "a text box".to_owned(),
                root_owner: 5,
                pid: 2,
            }),
            awaited: Vec::new(),
        };
        let may = |front: Option<&WindowInfo>| windows.may_switch(front, "reader.exe");
        assert!(may(Some(&front("Reader.exe", 7))));
        assert!(may(Some(&front("text_box_form.exe", 5))));
        assert!(!may(Some(&front("text_box_form.exe", 7))));
        assert!(!may(Some(&front("WindowsTerminal.exe", 7))));
        assert!(!may(None));
        assert!(!Windows::default().may_switch(Some(&front("text_box_form.exe", 5)), "reader.exe"));
    }

    /// An awaited window is known by its handle and process, whatever its title has
    /// become: not another of its program, nor one of another program that has its
    /// handle now, nor while it does not answer.
    #[test]
    fn an_awaited_window_takes_keys_until_it_goes() {
        let search = front("SearchHost.exe", 7);
        let mut windows = Windows::default();
        assert!(!windows.is_awaited(&search));
        windows.awaited.push(Awaited::of(&search));
        let changed = |change: &dyn Fn(&mut WindowInfo)| {
            let mut window = search.clone();
            change(&mut window);
            windows.is_awaited(&window)
        };
        assert!(changed(&|window| window.title = "n".to_owned()));
        assert!(!changed(&|window| window.window = 8));
        assert!(!changed(&|window| window.pid = 2));
        assert!(!changed(&|window| window.hung = true));
    }

    /// Windows and what they were sent, where the one in front closes by itself after
    /// `closes_after` inputs.
    struct Closing {
        closes_after: usize,
        sent: String,
    }

    /// Input stops where the window it went to has closed, and is not sent to the one
    /// behind it.
    #[test]
    fn what_follows_a_window_that_closed_is_not_sent() {
        let sent = |closes_after| {
            let mut windows = Closing {
                closes_after,
                sent: String::new(),
            };
            let ask = |windows: &mut Closing, _: &char| {
                if windows.sent.len() < windows.closes_after {
                    Ok(())
                } else {
                    Err(elsewhere(None))
                }
            };
            let ended = one_by_one(
                &mut windows,
                "text".chars(),
                ask,
                |windows, character, ()| {
                    windows.sent.push(character);
                    Ok(())
                },
            );
            (ended.is_ok(), windows.sent)
        };
        assert_eq!(sent(0), (false, String::new()));
        assert_eq!(sent(2), (false, "te".to_owned()));
        assert_eq!(sent(4), (true, "text".to_owned()));
    }

    /// Only Alt+Tab alone is Windows' own: any other key goes to the window in front.
    #[test]
    fn a_plain_key_goes_to_the_window_in_front() {
        let taker = |step: &str| {
            let file = format!(
                "reference none a test\nstart body\nbody\nstart-reader\n  until handled\npress {step}\n  until handled\n"
            );
            let scenario = Scenario::parse("x", &file).expect("a scenario");
            match &scenario.steps[1].action {
                Action::Press(keys) => keys.iter().map(Taker::of).collect::<Vec<_>>(),
                other => panic!("not a press: {other:?}"),
            }
        };
        assert_eq!(taker("verbatim+v"), [Taker::Reader]);
        assert_eq!(taker("alt+tab enter"), [Taker::Windows, Taker::Window]);
        assert_eq!(taker("shift+alt+tab"), [Taker::Window]);
    }
}
