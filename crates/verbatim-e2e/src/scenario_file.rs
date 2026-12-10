//! Scenario files run (`docs/design/rewrite/scenarios.md`): their fixtures,
//! their steps and the application's evidence, the same whichever reader
//! runs, and Verbatim's live run ([`Live`]), each step of which is held to
//! the snapshot. NVDA's recording runs are in [`crate::nvda_run`].

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use verbatim_model::UtteranceEnding;
use verbatim_scenario::files::{self, Found};
use verbatim_scenario::mockapp;
use verbatim_scenario::scenario::{Action, Check, Evidence, Fixture, Keys, Start, Step, Text};
use verbatim_scenario::speech::{self, Both, Expected, Line, Steps, listed};

use crate::artifacts;
use crate::registry::ScenarioState;
use crate::scenario::ReaderChoice;
use crate::scenario::{
    Document, Opened, Scenario, TextBox, WINDOW_TIMEOUT, harness_marker, run_token, workspace_root,
};
use crate::scenarios::measure::{REPEAT_DELAY_MS, REPEAT_INTERVAL_MS};
use crate::scenarios::{self, terminal, text_box};
use crate::speech::Heard;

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

/// What either reader said as the speech files hold it: with `{run}` in place
/// of this run's token, and with no white space around it, which is not heard
/// (NVDA removes it, `speech/speech.py`, `processText`).
pub(crate) fn spoken(said: &str) -> String {
    speech::without_token(said.trim(), run_token())
}

/// Whether `said` holds `text`, whatever white space is in either: NVDA breaks
/// a word where letters and digits meet ([`crate::compare::substituted`]), as
/// in every harness window's title.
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
/// on (`docs/design/rewrite/scenarios.md`, "Header fields").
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
                | Fixture::ExplorerFolder(_)
                | Fixture::Mockapp(_) => Err(io::Error::other(format!(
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
        | Fixture::Mockapp(_) => None,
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
        | Fixture::Mockapp(_) => format!("{}-{}", found.scenario.name, fixture.name()),
    }
}

/// Which reader the fixtures are opened for, which decides what is heard
/// once Notepad's document is in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Opener {
    /// NVDA, in its reference runs.
    Nvda,
    /// Verbatim, the old app or the rewrite.
    Verbatim(ReaderChoice),
}

/// The rewrite's speech of Notepad's text editor until the text build says
/// its caret line, as it says a text box's name and role alone.
const NOTEPAD_FOCUS: &str = "Text editor document";

/// The line the caret starts on, as a reader says it.
fn first_line(text: &str) -> &str {
    text.lines()
        .next()
        .filter(|line| !line.is_empty())
        .unwrap_or("blank")
}

/// Runs the scenario's fixtures once the reader is ready. `hear` waits for
/// the reader to have said something that holds a text, and nothing more
/// since.
pub(crate) fn open(
    found: &Found,
    opener: Opener,
    scenario: &mut Scenario,
    hear: &mut dyn FnMut(&mut Scenario, &str) -> io::Result<()>,
) -> io::Result<Windows> {
    let mut windows = Windows::default();
    for fixture in &found.scenario.fixtures {
        let name = window_name(found, fixture);
        open_one(found, opener, fixture, &name, scenario, hear)?;
        windows.add(scenario, fixture.name(), harness_marker(&name))?;
    }
    Ok(windows)
}

fn open_one(
    found: &Found,
    opener: Opener,
    fixture: &Fixture,
    name: &str,
    scenario: &mut Scenario,
    hear: &mut dyn FnMut(&mut Scenario, &str) -> io::Result<()>,
) -> io::Result<()> {
    match fixture {
        Fixture::Notepad(text) => {
            scenario.bring_document_forward(name)?;
            match opener {
                // NVDA says a text's name, role and caret line in one
                // utterance (`speech/speech.py`, `getObjectSpeech`).
                Opener::Nvda | Opener::Verbatim(ReaderChoice::OldApp) => {
                    hear(scenario, first_line(&text_of(found, text)?))
                }
                // The rewrite says the focus as `docs/design/live-focus.md`,
                // section 7, expects, without the caret line, which the
                // text build adds and with it removes this arm.
                Opener::Verbatim(ReaderChoice::Rewrite) => hear(scenario, NOTEPAD_FOCUS),
            }
        }
        Fixture::TextBox(text) => {
            let text = text_of(found, text)?.replace('\n', "\r\n");
            text_box::open(scenario, name, text_box::BOX_NAME, &text)?;
            // As Notepad's.
            match opener {
                Opener::Nvda | Opener::Verbatim(ReaderChoice::OldApp) => {
                    hear(scenario, first_line(&text))
                }
                Opener::Verbatim(ReaderChoice::Rewrite) => {
                    hear(scenario, &format!("{} edit", text_box::BOX_NAME))
                }
            }
        }
        Fixture::WindowsTerminal => {
            let state = terminal::open_windows_terminal(scenario, name, &[])?;
            let ScenarioState::Window {
                title, directory, ..
            } = &state
            else {
                return Err(io::Error::other("a terminal fixture opens a window"));
            };
            // NVDA says the window as its focus enters it, and the terminal,
            // which has the same name (`NVDAObjects/__init__.py`,
            // `event_focusEntered` and `event_gainFocus`).
            hear(scenario, title)?;
            terminal::show_first_prompt(scenario, title, directory)?;
            // NVDA says each new line on its own, once the focused terminal
            // is monitored (`NVDAObjects/behaviors.py`, `LiveText`).
            hear(scenario, terminal::PROMPT)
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
        Fixture::Mockapp(mode) => {
            let titled = mockapp::Tree::load(&workspace_root(), mode)
                .map_err(io::Error::other)?
                .titled(&harness_marker(name))
                .map_err(io::Error::other)?;
            scenarios::mockapp::open_without_input(scenario, name, &titled.json, "uia")?;
            // NVDA says the window as its focus enters it, then the focused
            // element (`NVDAObjects/__init__.py`, `event_focusEntered` and
            // `event_gainFocus`), which is the window itself where the
            // fixture focuses its root.
            hear(scenario, &titled.focused)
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

/// The windows the fixtures opened, to which alone a scenario's input goes.
#[derive(Debug, Default)]
pub(crate) struct Windows(Vec<Window>);

#[derive(Debug)]
struct Window {
    fixture: &'static str,
    /// What its title held when it opened. File Explorer retitles its window
    /// as it navigates.
    title: String,
    /// Its handle.
    root_owner: u64,
}

impl Windows {
    /// Adds the window in front, which `fixture` opened titled with `title`.
    fn add(
        &mut self,
        scenario: &mut Scenario,
        fixture: &'static str,
        title: String,
    ) -> io::Result<()> {
        let front = scenario.agent().foreground_info()?.foreground;
        match front {
            Some(front) if front.title.contains(&title) => {
                self.0.push(Window {
                    fixture,
                    title,
                    root_owner: front.root_owner,
                });
                Ok(())
            }
            other => Err(io::Error::other(format!(
                "the window in front is not titled {title:?}: {other:?}"
            ))),
        }
    }

    /// Does `step`, and waits for its evidence. `speaking` waits for the
    /// reader to speak of what the step did last.
    pub(crate) fn step(
        &self,
        step: &Step,
        scenario: &mut Scenario,
        speaking: &mut dyn FnMut(&mut Scenario) -> io::Result<()>,
    ) -> io::Result<()> {
        self.act(&step.action, scenario)?;
        for action in &step.then {
            speaking(scenario)?;
            self.act(action, scenario)?;
        }
        held(&step.until, scenario)
    }

    /// Does `action`. This alone sends a scenario's input, and only while one
    /// of these windows, or a dialog of one, is in front ([`Self::may_send`]).
    fn act(&self, action: &Action, scenario: &mut Scenario) -> io::Result<()> {
        match action {
            // The run's start, just before the body
            // (`Scenario::starts_and_quits_in_its_place`), started the
            // reader, with nothing between: its speech is this step's.
            Action::StartReader => Ok(()),
            Action::QuitReader => scenario.send_quit(),
            Action::Press(keys) => {
                self.may_send(keys.iter().all(Keys::is_gesture), scenario)?;
                let keys: Vec<String> = keys.iter().map(Keys::pressed).collect();
                scenario.send_keys(&keys.iter().map(String::as_str).collect::<Vec<_>>())
            }
            Action::Hold(key, times) => {
                self.may_send(false, scenario)?;
                scenario
                    .repeat_key(
                        &key.pressed(),
                        REPEAT_DELAY_MS,
                        REPEAT_INTERVAL_MS,
                        times - 1,
                    )
                    .map(drop)
            }
            Action::Type(text) => {
                self.may_send(false, scenario)?;
                scenario.type_text(text)
            }
            Action::Front(fixture) => {
                self.in_front(scenario)?;
                let mut windows = self.0.iter();
                let window = windows
                    .find(|window| window.fixture == *fixture)
                    .ok_or_else(|| io::Error::other(format!("{fixture} opened no window")))?;
                scenario.bring_window_forward(&window.title)
            }
            Action::Close => {
                let title = self.in_front(scenario)?.title.clone();
                scenario.close_launched(&title)
            }
        }
    }

    /// Whether input may be sent: while one of these windows, or a dialog
    /// of one, is in front; in a scenario that opens none, of the reader's
    /// own windows, a reader `gesture` whatever is in front, since the
    /// reader's hook takes it so that no application receives it, and
    /// other input once a window of the reader's own process is in front,
    /// waited for up to the window bound.
    fn may_send(&self, gesture: bool, scenario: &mut Scenario) -> io::Result<()> {
        match (self.0.is_empty(), gesture) {
            (false, _) => self.in_front(scenario).map(drop),
            (true, true) => Ok(()),
            (true, false) => scenario.await_own_window(),
        }
    }

    /// The window in front, which must be one of these or own the one that
    /// is.
    fn in_front(&self, scenario: &mut Scenario) -> io::Result<&Window> {
        let front = scenario.agent().foreground_info()?.foreground;
        let owner = front.as_ref().map(|front| front.root_owner);
        let mut windows = self.0.iter();
        windows
            .find(|window| Some(window.root_owner) == owner)
            .ok_or_else(|| {
                io::Error::other(format!(
                    "another window is in front, so no input was sent: {front:?}"
                ))
            })
    }
}

/// Waits for `until` in the application.
fn held(until: &Evidence, scenario: &mut Scenario) -> io::Result<()> {
    let (held, got) = match until {
        Evidence::Caret(offset) => {
            let got = scenario.agent().caret_offset(*offset, WINDOW_TIMEOUT)?;
            (got == *offset, got.to_string())
        }
        Evidence::Focus(name) => {
            let got = scenario.agent().focus_named(name, WINDOW_TIMEOUT)?;
            (got == *name, got)
        }
        Evidence::LastLine(line) => {
            return scenario.wait_for_last_shown_line(line, WINDOW_TIMEOUT);
        }
        Evidence::Handled => return Ok(()),
        Evidence::Exit => return scenario.reader_exit().map(drop),
    };
    if held {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "until {until}: waited {WINDOW_TIMEOUT:?}, and it was {got:?}"
        )))
    }
}

/// Verbatim's live run of a scenario file.
#[derive(Debug)]
pub struct Live {
    found: &'static Found,
    windows: Windows,
    /// `None` until the scenario has one.
    snapshot: Option<Steps<Expected>>,
    /// NVDA's worlds whose snapshot the run has said so far, from 0.
    worlds: Vec<usize>,
    said: Steps<Expected>,
}

impl Live {
    pub(crate) fn set_up(found: &'static Found, scenario: &mut Scenario) -> io::Result<Self> {
        let path = found.folder().join(files::SNAPSHOT);
        let snapshot = if path.exists() {
            let parsed = speech::parse_snapshot(&fs::read_to_string(&path)?);
            let refused = |error| io::Error::other(format!("{}: {error}", path.display()));
            Some(parsed.map_err(refused)?)
        } else {
            None
        };
        scenario.speech().collect_only();
        // The reader's start is the body's first step, whose speech it is.
        // Such a scenario's fixture opened before the reader started
        // ([`opened`]), for the startup focus alone: its input goes to the
        // reader's own windows ([`Windows::may_send`]), as in a scenario
        // that opens none.
        if found.scenario.start == Start::InBody {
            return Ok(Self {
                found,
                windows: Windows::default(),
                snapshot,
                worlds: vec![0, 1],
                said: Vec::new(),
            });
        }
        // Each fixture's opening is waited for by the line that says it is
        // open, then for Core to be idle; nothing said before the first step
        // is compared, so no race of the start's or the fixtures' speech is
        // part of the snapshot (`docs/design/rewrite/scenarios.md`).
        let opener = Opener::Verbatim(crate::scenario::reader_of(found.scenario.reader));
        let windows = open(found, opener, scenario, &mut |scenario, text| {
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
            snapshot,
            worlds: vec![0, 1],
            said: Vec::new(),
        };
        Ok(live)
    }

    /// Walks the steps, holding each one's speech to the snapshot.
    pub(crate) fn walk(&mut self, scenario: &mut Scenario) {
        for step in &self.found.scenario.steps {
            let heading = step.heading();
            let mut heard = Vec::new();
            let speaking = &mut |scenario: &mut Scenario| {
                heard.extend(scenario.speech().take_collected());
                heard.push({
                    let speech = scenario.speech();
                    speech.take_next(speech.bound())
                });
                Ok(())
            };
            let end = match step.until {
                Evidence::Exit => StepEnd::End,
                Evidence::Caret(_)
                | Evidence::Focus(_)
                | Evidence::LastLine(_)
                | Evidence::Handled => StepEnd::Idle,
            };
            self.windows
                .step(step, scenario, speaking)
                .map_err(|error| error.to_string())
                .and_then(|()| {
                    let starts = matches!(step.action, Action::StartReader);
                    self.hear((&heading, starts), heard, end, scenario)
                })
                .unwrap_or_else(|problem| panic!("{heading}: {problem}"));
        }
        // Once the reader has exited, its speech was taken to the
        // connection's end at the last step.
        if !scenario.exited() {
            let late = scenario.take_all_queued();
            assert!(late.is_empty(), "said after the last step: {late:?}");
        }
        if let Some(Check::ExitCode(code)) = self.found.scenario.check {
            let exited = scenario.reader_exit();
            let exited = exited.unwrap_or_else(|error| panic!("check exit-code {code}: {error}"));
            assert_eq!(exited, Some(code), "check exit-code {code}");
        }
        assert!(
            self.snapshot.is_some(),
            "{} has no {}: what this run said is in its artifacts, {SAID}, for cargo xtask scenario accept {}",
            self.found.folder().display(),
            files::SNAPSHOT,
            self.found.scenario.name
        );
    }

    /// Takes the rest of one step's speech after what was `heard` as it was
    /// done, keeps it among the artifacts, and holds it to the snapshot of
    /// some world that the steps before it met too.
    fn hear(
        &mut self,
        (heading, starts): (&str, bool),
        mut heard: Vec<Heard>,
        end: StepEnd,
        scenario: &mut Scenario,
    ) -> Result<(), String> {
        if end == StepEnd::End {
            heard.extend(scenario.take_to_the_end()?);
            return self.keep((heading, starts), &heard, Duration::ZERO, scenario);
        }
        heard.extend(scenario.speech().take_collected());
        let expected = self.expected(heading)?;
        while let Some(expected) = &expected {
            let lines: Vec<Line> = heard.iter().map(|said| line(said, None)).collect();
            if !more_to_come(&self.worlds, expected, &lines) {
                break;
            }
            heard.push({
                let speech = scenario.speech();
                speech.take_next(speech.bound())
            });
        }
        heard.extend(scenario.take_until_idle());
        self.keep(
            (heading, starts),
            &heard,
            scenario.speech().bound(),
            scenario,
        )
    }

    /// The snapshot's speech for the step headed `heading`, in both
    /// worlds; `None` while the scenario has no snapshot.
    fn expected(&self, heading: &str) -> Result<Option<[Vec<Line>; 2]>, String> {
        match &self.snapshot {
            None => Ok(None),
            Some(steps) => {
                let step = steps.iter().find(|(of, _)| of == heading);
                Ok(Some(
                    step.ok_or("the snapshot does not have it")?
                        .1
                        .speech
                        .0
                        .clone(),
                ))
            }
        }
    }

    /// Keeps what was `heard` at one step among the artifacts, each
    /// utterance's ending waited for up to `wait`, and holds it to the
    /// snapshot of some world that the steps before it met too; at the
    /// reader's start, `starts`, after taking out the recording's
    /// announcement.
    fn keep(
        &mut self,
        (heading, starts): (&str, bool),
        heard: &[Heard],
        wait: Duration,
        scenario: &mut Scenario,
    ) -> Result<(), String> {
        let expected = self.expected(heading)?;
        let mut lines = Vec::new();
        for said in heard {
            let ending = scenario.speech().ending_of(said, wait);
            let ending = ending.ok_or_else(|| format!("{:?} did not end", said.text))?;
            lines.push(line(said, Some(&ending)));
        }
        if starts && let Some(announcement) = scenario.recording_announcement() {
            take_announcement(&mut lines, &spoken(announcement))?;
        }
        let problem =
            expected.and_then(|expected| kept_worlds(&mut self.worlds, &expected, &lines));
        let expected = Expected {
            speech: Both([lines.clone(), lines]),
            differs: None,
        };
        self.said.push((heading.to_owned(), expected));
        let name = &self.found.scenario.name;
        let dir = artifacts::scenario_dir(&artifacts::artifacts_root(), name);
        fs::create_dir_all(&dir)
            .and_then(|()| fs::write(dir.join(SAID), speech::write_snapshot(name, &self.said)))
            .map_err(|error| format!("{SAID}: {error}"))?;
        problem.map_or(Ok(()), Err)
    }
}

/// How a step's speech is taken once it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StepEnd {
    /// Until the reader reports it idle.
    Idle,
    /// To the speech connection's end, as the reader has exited.
    End,
}

/// Whether more of a step's speech is to come after `lines`: some world
/// still met has its snapshot's start in them and more left, and none is
/// whole, since once one is whole what follows comes with the idle report.
fn more_to_come(worlds: &[usize], expected: &[Vec<Line>; 2], lines: &[Line]) -> bool {
    let left: Vec<usize> = worlds
        .iter()
        .filter_map(|world| left(&expected[*world], lines))
        .collect();
    !left.is_empty() && !left.contains(&0)
}

/// Holds a step's whole `lines` to the snapshot of the `worlds` the steps
/// before it met, keeping the worlds whose snapshot they are; the
/// difference, when none is left.
fn kept_worlds(
    worlds: &mut Vec<usize>,
    expected: &[Vec<Line>; 2],
    lines: &[Line],
) -> Option<String> {
    let mut differs = format!("Verbatim said\n{}", listed(lines));
    for world in worlds.iter() {
        let snapshot = listed(&expected[*world]);
        let _ = write!(
            differs,
            "and its snapshot on world {} is\n{snapshot}",
            world + 1
        );
    }
    worlds.retain(|world| expected[*world] == lines);
    worlds.is_empty().then_some(differs)
}

/// How many of `expected`'s lines are left to say after `lines`, however
/// those ended; `None` when they are not its start.
fn left(expected: &[Line], lines: &[Line]) -> Option<usize> {
    let mut both = expected.iter().zip(lines);
    let left = expected.len().checked_sub(lines.len());
    left.filter(|_| both.all(|(expected, line)| expected.says_as(line)))
}

/// Takes the recording's announcement, `announcement`, out of the first
/// step's `lines`, since it is the run's level and not the scenario's
/// speech, after holding it to its rule: heard in full, right after the
/// start sound and before the focus (`docs/design/recording.md`, section
/// 7.6).
fn take_announcement(lines: &mut Vec<Line>, announcement: &str) -> Result<(), String> {
    let said = |line: &Line| match line {
        Line::Say(text) | Line::Cut(text) => text == announcement,
        Line::Sound(_) | Line::Tone { .. } => false,
    };
    match lines.iter().position(said) {
        Some(1) if lines.first() == Some(&Line::Sound("start".to_owned())) => {
            match lines.remove(1) {
                Line::Say(_) => Ok(()),
                cut @ (Line::Cut(_) | Line::Sound(_) | Line::Tone { .. }) => Err(format!(
                    "the recording's announcement was not heard in full: {cut:?}"
                )),
            }
        }
        Some(at) => Err(format!(
            "the recording's announcement was said at {at}, not right after the start sound: {lines:?}"
        )),
        None => Err(format!(
            "the recording's announcement was not said: {lines:?}"
        )),
    }
}

/// What Verbatim said as a line of the snapshot, cut off when it ended so,
/// and taken as heard in full while it has no ending.
fn line(heard: &Heard, ending: Option<&UtteranceEnding>) -> Line {
    if let Some(sound) = heard.text.strip_prefix("sound: ") {
        return Line::Sound(sound.to_owned());
    }
    let said = spoken(&heard.text);
    match ending {
        None | Some(UtteranceEnding::Completed) => Line::Say(said),
        Some(_) => Line::Cut(said),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first step's announcement is taken out when heard in full right
    /// after the start sound, and refused when cut or out of place.
    #[test]
    fn the_announcement_is_taken_only_when_heard_in_its_place() {
        let start = || Line::Sound("start".to_owned());
        let say = |text: &str| Line::Say(text.to_owned());
        let mut lines = vec![start(), say("rec"), say("focus")];
        assert_eq!(take_announcement(&mut lines, "rec"), Ok(()));
        assert_eq!(lines, [start(), say("focus")]);
        let mut cut = vec![start(), Line::Cut("rec".to_owned()), say("focus")];
        assert!(take_announcement(&mut cut, "rec").is_err());
        let mut late = vec![start(), say("focus"), say("rec")];
        assert!(take_announcement(&mut late, "rec").is_err());
        assert!(take_announcement(&mut vec![start()], "rec").is_err());
    }

    #[test]
    fn a_live_run_waits_for_the_rest_of_a_worlds_speech() {
        let say = |text: &str| Line::Say(text.to_owned());
        let expected = [say("a"), Line::Cut("b".to_owned())];
        assert_eq!(left(&expected, &[]), Some(2));
        assert_eq!(left(&expected, &[say("a")]), Some(1));
        assert_eq!(left(&expected, &[say("b")]), None);
        // An utterance still playing has no ending to judge.
        assert_eq!(left(&expected, &[say("a"), say("b")]), Some(0));
        assert_eq!(left(&expected, &[say("a"), say("b"), say("c")]), None);
    }

    #[test]
    fn a_step_waits_while_a_world_still_met_has_more_and_none_is_whole() {
        let say = |text: &str| Line::Say(text.to_owned());
        let expected = [vec![say("a"), say("b")], vec![say("a")]];
        // World 2 is whole at "a": the rest comes with the idle report.
        assert!(!more_to_come(&[0, 1], &expected, &[say("a")]));
        // World 2 no longer met, world 1 has "b" to come.
        assert!(more_to_come(&[0], &expected, &[say("a")]));
        assert!(!more_to_come(&[0], &expected, &[say("a"), say("b")]));
        // Speech that is no world's start waits for nothing more.
        assert!(!more_to_come(&[0, 1], &expected, &[say("c")]));
    }

    #[test]
    fn a_step_keeps_the_worlds_whose_snapshot_it_said_whole() {
        let say = |text: &str| Line::Say(text.to_owned());
        let expected = [vec![say("a"), say("b")], vec![say("a")]];
        let mut worlds = vec![0, 1];
        assert_eq!(kept_worlds(&mut worlds, &expected, &[say("a")]), None);
        assert_eq!(worlds, [1]);
        // A step's speech that is no world's fails, naming every world
        // still met.
        let problem = kept_worlds(&mut worlds, &expected, &[say("c")]);
        assert_eq!(
            problem.as_deref(),
            Some("Verbatim said\n  say c\nand its snapshot on world 2 is\n  say a\n")
        );
        assert_eq!(worlds, [0usize; 0]);
    }

    #[test]
    fn a_readers_words_hold_a_title_however_it_is_broken() {
        assert!(says(
            "verbatim-e 2e-x-mwp 1l terminal",
            "verbatim-e2e-x-mwp1l"
        ));
        assert!(!says("terminal", "verbatim-e2e-x-mwp1l"));
        assert_eq!(spoken("text editor alpha\r\n"), "text editor alpha");
    }
}
