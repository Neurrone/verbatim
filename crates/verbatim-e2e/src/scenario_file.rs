//! Scenario files run: their fixtures,
//! their steps and the application's evidence, the same whichever reader
//! runs, and Verbatim's live run ([`Live`]), each step of which is held to
//! the snapshot. NVDA's recording runs are in [`crate::nvda_run`].

use std::fs;
use std::io;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use verbatim_agent::protocol::WindowInfo;
use verbatim_model::UtteranceEnding;
use verbatim_scenario::files::{self, Found};
use verbatim_scenario::held::{Held, Run, Said, spoken};
use verbatim_scenario::scenario::{
    Action, After, Browser, Check, Evidence, Fault, Fixture, Keys, Start, Step, Text,
};
use verbatim_scenario::speech;

use crate::artifacts;
use crate::scenario::{
    Document, Opened, ScenarioRun, TextBox, WINDOW_TIMEOUT, harness_marker, run_token,
    workspace_root,
};
use crate::scenarios::{terminal, text_box, web_page};

/// Windows' default keyboard auto-repeat: the first repeat 500 ms after the
/// press, then about 30 a second.
const REPEAT_DELAY: Duration = Duration::from_millis(500);
const REPEAT_INTERVAL: Duration = Duration::from_millis(33);
use crate::speech::{Heard, SpeechCollector, playing_limit};

/// What Verbatim said in a live run, in the snapshot's layout, in its
/// artifacts.
pub const SAID: &str = "said.txt";

/// Every scenario file of the repository.
///
/// # Panics
///
/// Panics, naming each, if a file is no valid scenario.
pub fn walked() -> &'static [Found] {
    static WALKED: OnceLock<Vec<Found>> = OnceLock::new();
    WALKED.get_or_init(|| {
        files::walk(&workspace_root()).unwrap_or_else(|problems| panic!("{}", problems.join("\n")))
    })
}

/// What either reader said as the speech files hold it ([`spoken`]), this
/// run's token its own.
pub(crate) fn spoken_here(said: &str) -> String {
    spoken(said, run_token())
}

/// Whether `said` holds `text`, whatever white space is in either: NVDA breaks
/// a word where letters and digits meet, as in every harness window's title.
pub(crate) fn says(said: &str, text: &str) -> bool {
    let joined = |text: &str| text.split_whitespace().collect::<String>();
    joined(said).contains(&joined(text))
}

fn text_of(found: &Found, text: &Text) -> io::Result<String> {
    match text {
        Text::Inline(text) => Ok(text.clone()),
        // Git may check the file out with either line ending.
        Text::File(file) => Ok(fs::read_to_string(found.beside.join(file))?.replace("\r\n", "\n")),
    }
}

/// What the scenario's fixtures open before the reader starts: its Notepad
/// fixture's document, which the start minimizes and the fixture brings
/// forward once the reader has started; or, in a `start body` scenario, its
/// one fixture, a text box, brought to the front for the reader to start
/// on.
pub(crate) fn opened(found: &'static Found) -> io::Result<Option<Opened>> {
    let fixtures = &found.scenario.fixtures;
    if found.scenario.start == Start::InBody {
        return fixtures
            .first()
            .map(|fixture| match fixture {
                Fixture::TextBox(text) => Ok(Opened::InFront(TextBox {
                    name: window_name(found, fixture),
                    box_name: text_box::BOX_NAME,
                    text: text_of(found, text)?.replace('\n', "\r\n"),
                })),
                Fixture::Notepad(_)
                | Fixture::WindowsTerminal
                | Fixture::FolderOptions
                | Fixture::ExplorerFolder(_)
                | Fixture::WebPage { .. } => Err(io::Error::other(format!(
                    "a start body scenario's fixture is a text box, which the parser holds it to, not {}",
                    fixture.name()
                ))),
            })
            .transpose();
    }
    let text = fixtures.iter().find_map(|fixture| match fixture {
        Fixture::Notepad(text) => Some(text),
        Fixture::TextBox(_)
        | Fixture::WindowsTerminal
        | Fixture::ExplorerFolder(_)
        | Fixture::FolderOptions
        | Fixture::WebPage { .. } => None,
    });
    text.map(|text| {
        Ok(Opened::Document(Document {
            name: &found.scenario.name,
            contents: text_of(found, text)?,
        }))
    })
    .transpose()
}

/// The name `fixture`'s window is titled with ([`harness_marker`]): the
/// scenario's for its Notepad document, and with the fixture's after it for
/// the others, so no two windows share a title.
fn window_name(found: &Found, fixture: &Fixture) -> String {
    match fixture {
        Fixture::Notepad(_) => found.scenario.name.clone(),
        Fixture::TextBox(_)
        | Fixture::WindowsTerminal
        | Fixture::ExplorerFolder(_)
        | Fixture::WebPage { .. } => {
            format!("{}-{}", found.scenario.name, fixture.name())
        }
        Fixture::FolderOptions => crate::scenario::FOLDER_OPTIONS.to_owned(),
    }
}

/// What the title of the window that `fixture` opens as `name` holds: the
/// harness's mark, but for a window of Windows' own.
fn window_title(fixture: &Fixture, name: &str) -> String {
    match fixture {
        Fixture::Notepad(_)
        | Fixture::TextBox(_)
        | Fixture::WindowsTerminal
        | Fixture::ExplorerFolder(_)
        | Fixture::WebPage { .. } => harness_marker(name),
        Fixture::FolderOptions => name.to_owned(),
    }
}

/// The line the caret starts on, as a reader says it.
fn first_line(text: &str) -> &str {
    text.lines()
        .next()
        .filter(|line| !line.is_empty())
        .unwrap_or("blank")
}

/// Runs the scenario's fixtures once the reader is ready. `hear` waits for
/// the reader to have said, of the fixture it is given, something that holds
/// a text, and nothing more since.
pub(crate) fn open(
    found: &Found,
    scenario: &mut ScenarioRun,
    hear: &mut dyn FnMut(&mut ScenarioRun, &Fixture, &str) -> io::Result<()>,
) -> io::Result<Windows> {
    let mut windows = Windows::default();
    for fixture in &found.scenario.fixtures {
        let name = window_name(found, fixture);
        open_one(found, fixture, &name, scenario, &mut |scenario, text| {
            hear(scenario, fixture, text)
        })?;
        let title = window_title(fixture, &name);
        windows
            .opened
            .push(Window::in_front(scenario, fixture.name(), title)?);
    }
    Ok(windows)
}

fn open_one(
    found: &Found,
    fixture: &Fixture,
    name: &str,
    scenario: &mut ScenarioRun,
    hear: &mut dyn FnMut(&mut ScenarioRun, &str) -> io::Result<()>,
) -> io::Result<()> {
    match fixture {
        Fixture::Notepad(text) => {
            scenario.bring_document_forward(name)?;
            // A reader says a text's name, role and caret line in one
            // utterance (`speech/speech.py`, `getObjectSpeech`).
            hear(scenario, first_line(&text_of(found, text)?))
        }
        Fixture::TextBox(text) => {
            let text = text_of(found, text)?.replace('\n', "\r\n");
            text_box::open(scenario, name, text_box::BOX_NAME, &text)?;
            // As Notepad's.
            hear(scenario, first_line(&text))
        }
        Fixture::WindowsTerminal => {
            let terminal::TerminalWindow { title, directory } =
                &terminal::open_windows_terminal(scenario, name, &[])?;
            // NVDA says the window as its focus enters it, and the terminal,
            // which has the same name (`NVDAObjects/__init__.py`,
            // `event_focusEntered` and `event_gainFocus`).
            hear(scenario, title)?;
            terminal::show_first_prompt(scenario, title, directory)?;
            // NVDA says each new line on its own, once the focused terminal
            // is monitored (`NVDAObjects/behaviors.py`, `LiveText`).
            hear(scenario, terminal::PROMPT)
        }
        Fixture::FolderOptions => {
            scenario.open_folder_options()?;
            // NVDA says the dialog's title, then its text, then the control
            // focused in it.
            hear(scenario, "combo box")
        }
        Fixture::ExplorerFolder(folder) => {
            let mut items = Vec::new();
            list(&found.beside.join(folder), "", &mut items)?;
            let names: Vec<&str> = items.iter().map(String::as_str).collect();
            scenario.open_folder(name, &names)?;
            // File Explorer lists folders first, each kind by name.
            let first = names
                .iter()
                .find(|name| name.contains('\\'))
                .or(names.first())
                .and_then(|name| name.split('\\').next())
                .ok_or_else(|| io::Error::other(format!("{folder} holds no file")))?;
            held(&Evidence::Focus(first.to_owned()), scenario)?;
            // NVDA says the item's name, whether it is selected and its place
            // (`NVDAObjects/UIA/__init__.py`, `UIItem`), after any
            // placeholder that had the focus before it.
            hear(scenario, first)
        }
        Fixture::WebPage {
            browser: Browser::Edge,
            page,
            focus,
        } => {
            let page = fs::read_to_string(found.beside.join(page))?;
            let focused = Evidence::Focus(focus.clone());
            web_page::open(scenario, name, &page)?;
            held(&focused, scenario)?;
            // As Edge starts, its foreground event comes before its window is
            // in front, and its focus may come before a reader knows its
            // process: either reader may then say nothing. So its window comes
            // to the front once more, as a person switches back to it.
            scenario.switch_away_and_back(&harness_marker(name))?;
            held(&focused, scenario)?;
            // A reader says the focused element's name with what it is.
            hear(scenario, focus)
        }
    }
}

/// Adds to `items` the files in `folder`, each by its path under it.
fn list(folder: &Path, under: &str, items: &mut Vec<String>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = format!("{under}{}", entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() {
            list(&entry.path(), &format!(r"{name}\"), items)?;
        } else {
            items.push(name);
        }
    }
    items.sort();
    Ok(())
}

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
struct Window {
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
    fn in_front(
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

    /// The window that `fixture` opened titled with `title`, wherever it is: a box of
    /// the reader's own may be in front of it as soon as the reader has started.
    fn shown(scenario: &mut ScenarioRun, fixture: &'static str, title: String) -> io::Result<Self> {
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
    /// [`Self::may_send`] says it may go.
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
                self.may_send(Taker::of(keys), scenario)?;
                reader.press(scenario, keys)
            }
            Action::Hold(key, times) => {
                self.may_send(Taker::Window, scenario)?;
                scenario
                    .repeat_key(&key.pressed(), REPEAT_DELAY, REPEAT_INTERVAL, times - 1)
                    .map(drop)
            }
            Action::KeyDown(key) => {
                self.may_send(Taker::of(std::slice::from_ref(key.alone())), scenario)?;
                scenario.hold_keys(&key.alone().pressed())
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
                self.may_send(Taker::Window, scenario)?;
                scenario.type_text(text)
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

    /// Whether input that `taker` takes may be sent: while a window that an
    /// `await-front` step found is in front, and otherwise while one of the opened
    /// windows, a dialog of one or a window of the reader's own process is in
    /// front; in a scenario that opens none,
    /// of the reader's own windows, a reader gesture whatever is in front,
    /// Alt+Tab while [`Self::may_switch`] says so, and other input once a window
    /// of the reader's own process is in front, waited for up to the window
    /// bound.
    fn may_send(&self, taker: Taker, scenario: &mut ScenarioRun) -> io::Result<()> {
        if self.awaited_in_front(scenario)? {
            return Ok(());
        }
        if !self.opened.is_empty() {
            let front = scenario.agent().foreground_info()?.foreground;
            let own = scenario.own_windows();
            if front.is_some_and(|front| front.image.eq_ignore_ascii_case(own)) {
                return Ok(());
            }
            return self.in_front(scenario).map(drop);
        }
        match taker {
            Taker::Reader => Ok(()),
            Taker::Windows => {
                let front = scenario.agent().foreground_info()?.foreground;
                if self.may_switch(front.as_ref(), scenario.own_windows()) {
                    Ok(())
                } else {
                    Err(elsewhere(front.as_ref()))
                }
            }
            Taker::Window => scenario.await_own_window(),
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
        let owner = front.as_ref().map(|front| front.root_owner);
        let mut windows = self.opened.iter();
        let ghost = front.as_ref().filter(|front| front.class == "Ghost");
        windows
            .find(|window| {
                Some(window.root_owner) == owner
                    || ghost.is_some_and(|ghost| ghost.title.contains(&window.title))
            })
            .ok_or_else(|| elsewhere(front.as_ref()))
    }
}

/// The error for input not sent, since `front` has the foreground.
fn elsewhere(front: Option<&WindowInfo>) -> io::Error {
    io::Error::other(format!(
        "another window is in front, so no input was sent: {front:?}"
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
    fn of(keys: &[Keys]) -> Self {
        if keys.iter().all(Keys::is_gesture) {
            Self::Reader
        } else if keys.iter().all(Keys::switches_windows) {
            Self::Windows
        } else {
            Self::Window
        }
    }
}

/// What a step needs of the reader it is done with.
pub(crate) trait Reader {
    /// Waits for what the reader does of what the step did last.
    fn wait(&mut self, scenario: &mut ScenarioRun, after: After) -> io::Result<()>;

    /// Presses `keys` one after another, a combination's keys together.
    fn press(&mut self, scenario: &mut ScenarioRun, keys: &[Keys]) -> io::Result<()> {
        let keys: Vec<String> = keys.iter().map(Keys::pressed).collect();
        scenario.send_keys(&keys.iter().map(String::as_str).collect::<Vec<_>>())
    }
}

/// Verbatim's wait. Its hook takes a combination however fast it is.
impl<Wait: FnMut(&mut ScenarioRun, After) -> io::Result<()>> Reader for Wait {
    fn wait(&mut self, scenario: &mut ScenarioRun, after: After) -> io::Result<()> {
        self(scenario, after)
    }
}

/// Waits for `until` in the application. A wait that ends unmet names
/// the element it read.
fn held(until: &Evidence, scenario: &mut ScenarioRun) -> io::Result<()> {
    let (held, got, element) = match until {
        Evidence::Caret(offset) => {
            let (got, element) = scenario.agent().caret_offset(*offset, WINDOW_TIMEOUT)?;
            (got == *offset, got.to_string(), element)
        }
        Evidence::Focus(name) => {
            let (got, element) = scenario.agent().focus_named(name, WINDOW_TIMEOUT)?;
            (got == *name, got, element)
        }
        Evidence::LastLine(line) => {
            return scenario.wait_for_last_shown_line(line, WINDOW_TIMEOUT);
        }
        Evidence::Saved(saved) => return scenario.wait_for_saved(saved, WINDOW_TIMEOUT),
        Evidence::Handled => return Ok(()),
        Evidence::Exit => return scenario.reader_exit().map(drop),
    };
    if held {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "until {until}: waited {WINDOW_TIMEOUT:?}, a bound reached, and it was {got:?}; the element: {}",
            element.as_deref().unwrap_or("not read")
        )))
    }
}

/// Verbatim's live run of a scenario file.
#[derive(Debug)]
pub struct Live {
    found: &'static Found,
    windows: Windows,
    /// What it said, held to the scenario's snapshot, if it has one.
    held: Held<'static>,
}

impl Live {
    pub(crate) fn set_up(found: &'static Found, scenario: &mut ScenarioRun) -> io::Result<Self> {
        let snapshot = found.snapshot().map_err(io::Error::other)?;
        let run = Run {
            token: run_token().to_owned(),
            level: scenario.recorded(),
        };
        let held = Held::new(&found.scenario, snapshot, run);
        // The reader's start is the body's first step, whose speech it is.
        // Such a scenario's fixture opened before the reader started
        // ([`opened`]), for the startup focus: its input goes to the
        // reader's own windows ([`Windows::may_send`]), as in a scenario
        // that opens none.
        if found.scenario.start == Start::InBody {
            let fixture = found.scenario.fixtures.first();
            let started_on = fixture.map(|fixture| {
                let title = window_title(fixture, &window_name(found, fixture));
                Window::shown(scenario, fixture.name(), title)
            });
            return Ok(Self {
                found,
                windows: Windows {
                    opened: Vec::new(),
                    started_on: started_on.transpose()?,
                    awaited: Vec::new(),
                },
                held,
            });
        }
        // Each fixture's opening is waited for by the line that says it is
        // open, then for Core to be idle; nothing said before the first step
        // is compared, so no race of the start's or the fixtures' speech is
        // part of the snapshot.
        let windows = open(found, scenario, &mut |scenario, _, text| {
            loop {
                let _ = scenario.speech().take_collected();
                let said = {
                    let speech = scenario.speech();
                    speech.take_next(speech.bound())
                };
                if says(&said.text, text) {
                    let _ = scenario.take_until_idle();
                    return Ok(());
                }
            }
        })?;
        let live = Self {
            found,
            windows,
            held,
        };
        Ok(live)
    }

    /// Walks the steps, holding each one's speech to the snapshot, and
    /// says whether there was one: a local-only scenario may have none, and
    /// its run then holds what it said to nothing ([`Walked::NoSnapshot`]).
    ///
    /// # Panics
    ///
    /// Panics at a step that fails, and at the end when a scenario that is
    /// not local-only has no snapshot.
    pub(crate) fn walk(&mut self, scenario: &mut ScenarioRun) -> Walked {
        for step in &self.found.scenario.steps {
            let heading = step.heading();
            let mut heard = Vec::new();
            let wait = &mut |scenario: &mut ScenarioRun, after: After| {
                heard.extend(scenario.speech().take_collected());
                let speech = scenario.speech();
                match after {
                    After::AtOnce => {}
                    After::Speech => heard.push(speech.take_next(speech.bound())),
                    After::Playing => {
                        let next = speech.take_next(speech.bound());
                        speech.await_started(&next);
                        heard.push(next);
                    }
                    After::Paused(true) => speech.expect_paused(),
                    After::Paused(false) => speech.expect_resumed(),
                }
                Ok(())
            };
            let end = match step.until {
                Evidence::Exit => StepEnd::End,
                Evidence::Caret(_)
                | Evidence::Focus(_)
                | Evidence::LastLine(_)
                | Evidence::Saved(_)
                | Evidence::Handled => StepEnd::Idle,
            };
            let heard = self
                .windows
                .step(self.found, step, scenario, wait)
                .map_err(|error| error.to_string())
                .and_then(|()| self.hear(step, heard, end, scenario))
                .unwrap_or_else(|problem| panic!("{heading}: {problem}"));
            if matches!(step.action, Action::Fault(Fault::Core(_))) {
                scenario.restart_spoken(&heard);
            }
        }
        // Once the reader has exited, its speech was taken to the
        // connection's end at the last step.
        if !scenario.exited() {
            scenario.expect_nothing_more();
            // The steps' speech ends here in the recording. The run's windows
            // close only after the walk, once Verbatim has quit, so nothing
            // is said between here and the walk's end either, which `check
            // dump` holds it to.
            if let Err(error) = scenario.mark_end() {
                panic!("the steps' end could not be marked: {error}");
            }
        }
        match self.found.scenario.check {
            Some(Check::ExitCode(code)) => {
                let exited = scenario.reader_exit();
                let exited =
                    exited.unwrap_or_else(|error| panic!("check exit-code {code}: {error}"));
                assert_eq!(exited, Some(code), "check exit-code {code}");
            }
            // Replayed once the run's artifacts are collected
            // (`crate::registry`).
            Some(Check::Dump) => {
                if let Err(error) = scenario.ask_dump() {
                    panic!("check dump: {error}");
                }
                // Verbatim must be idle again after the dump, with its speech
                // connection whole and nothing said meanwhile: the quit takes
                // the connection's failure for its end.
                scenario.expect_nothing_more();
            }
            // Checked once the run's logs are collected (`crate::registry`).
            Some(Check::Traced) | None => {}
        }
        if self.held.has_snapshot() {
            return Walked::HeldToSnapshot;
        }
        assert!(
            self.found.scenario.local_only.is_some(),
            "{} has no {}: what this run said is in its artifacts, {SAID}, for cargo xtask scenario accept {}",
            self.found.folder().display(),
            files::SNAPSHOT,
            self.found.scenario.name
        );
        Walked::NoSnapshot
    }

    /// Takes the rest of one step's speech after what was `heard` as it was
    /// done, keeps it among the artifacts, holds it to the snapshot of
    /// some world that the steps before it met too, and returns it all.
    fn hear(
        &mut self,
        step: &Step,
        mut heard: Vec<Heard>,
        end: StepEnd,
        scenario: &mut ScenarioRun,
    ) -> Result<Vec<Heard>, String> {
        if end == StepEnd::End {
            heard.extend(scenario.take_to_the_end()?);
            return self.keep(step, &heard, end, scenario).map(|()| heard);
        }
        heard.extend(scenario.speech().take_collected());
        loop {
            let so_far: Vec<Said> = heard
                .iter()
                .map(|heard| said(heard, None, scenario.speech()))
                .collect();
            if !self.held.more_to_come(step, &so_far)? {
                break;
            }
            heard.push({
                let speech = scenario.speech();
                speech.take_next(speech.bound())
            });
        }
        heard.extend(scenario.take_until_idle());
        self.keep(step, &heard, end, scenario).map(|()| heard)
    }

    /// Holds what was `heard` at one step to the snapshot ([`Held::step`]),
    /// each utterance's ending waited for unless the reader has exited, and
    /// keeps what the run said so far among the artifacts.
    fn keep(
        &mut self,
        step: &Step,
        heard: &[Heard],
        end: StepEnd,
        scenario: &mut ScenarioRun,
    ) -> Result<(), String> {
        let whole: Vec<Said> = heard
            .iter()
            .map(|heard| {
                let speech = scenario.speech();
                let wait = match end {
                    StepEnd::Idle => speech.bound().saturating_add(playing_limit(&heard.text)),
                    StepEnd::End => Duration::ZERO,
                };
                let ending = speech.ending_of(heard, wait);
                said(heard, ending, scenario.speech())
            })
            .collect();
        let judged = self.held.step(step, &whole);
        let name = &self.found.scenario.name;
        let dir = artifacts::scenario_dir(&artifacts::artifacts_root(), name);
        fs::create_dir_all(&dir)
            .and_then(|()| {
                fs::write(
                    dir.join(SAID),
                    speech::write_snapshot(name, self.held.said()),
                )
            })
            .map_err(|error| format!("{SAID}: {error}"))?;
        judged
    }
}

/// How a live run's walk ended, once every step was done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Walked {
    /// Every step's speech was held to the snapshot.
    HeldToSnapshot,
    /// The local-only scenario has no snapshot, so nothing was held; what
    /// it said is in its artifacts ([`SAID`]).
    NoSnapshot,
}

/// How a step's speech is taken once it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StepEnd {
    /// Until the reader reports it idle.
    Idle,
    /// To the speech connection's end, as the reader has exited.
    End,
}

/// What was `heard`, for the comparison, with how it ended, if it has.
fn said(heard: &Heard, ending: Option<UtteranceEnding>, speech: &SpeechCollector) -> Said {
    match speech.sound_of(heard) {
        Some(sound) => Said::Sound(sound.to_owned()),
        None => Said::Utterance {
            text: heard.text.clone(),
            ending,
        },
    }
}

#[cfg(test)]
mod tests {
    use verbatim_scenario::scenario::Scenario;

    use super::*;

    #[test]
    fn a_readers_words_hold_a_title_however_it_is_broken() {
        assert!(says(
            "verbatim-e 2e-x-mwp 1l terminal",
            "verbatim-e2e-x-mwp1l"
        ));
        assert!(!says("terminal", "verbatim-e2e-x-mwp1l"));
    }

    fn front(image: &str, root_owner: u64) -> WindowInfo {
        WindowInfo {
            window: 7,
            pid: 1,
            title: "a dialog".to_owned(),
            class: "#32770".to_owned(),
            image: image.to_owned(),
            cloaked: false,
            minimized: false,
            hung: false,
            no_activate: false,
            hidden: false,
            root_owner,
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

    /// Only Alt+Tab alone is Windows' own: any other key with it goes to the
    /// window in front.
    #[test]
    fn a_step_with_any_plain_key_goes_to_the_window_in_front() {
        let taker = |step: &str| {
            let file = format!(
                "reference none a test\nstart body\nbody\nstart-reader\n  until handled\npress {step}\n  until handled\n"
            );
            let scenario = Scenario::parse("x", &file).expect("a scenario");
            match &scenario.steps[1].action {
                Action::Press(keys) => Taker::of(keys),
                other => panic!("not a press: {other:?}"),
            }
        };
        assert_eq!(taker("verbatim+v"), Taker::Reader);
        assert_eq!(taker("alt+tab"), Taker::Windows);
        assert_eq!(taker("alt+tab enter"), Taker::Window);
        assert_eq!(taker("enter"), Taker::Window);
    }
}
