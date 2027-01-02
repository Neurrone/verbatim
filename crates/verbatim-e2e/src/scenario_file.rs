//! Scenario files run: their fixtures,
//! their steps and the application's evidence, the same whichever reader
//! runs, and Verbatim's live run ([`Live`]), each step of which is held to
//! the snapshot. NVDA's recording runs are in [`crate::nvda_run`].

use std::fs;
use std::io;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use verbatim_agent::protocol::KeysTo;
use verbatim_model::UtteranceEnding;
use verbatim_scenario::files::{self, Found};
use verbatim_scenario::held::{Ending, Held, Run, Said, spoken};
use verbatim_scenario::scenario::{
    Action, After, Application, Browser, Check, Evidence, Fault, Fixture, Keys, Start, Step, Text,
};
use verbatim_scenario::speech;

use crate::artifacts;
use crate::scenario::{
    Document, Opened, ScenarioRun, TextBox, WINDOW_TIMEOUT, harness_marker, is_remote, run_token,
    stage_directory, workspace_root,
};
use crate::scenarios::{terminal, text_box, web_page};
use crate::speech::{Heard, SpeechCollector, playing_limit};
use crate::{portable, vlc};

mod windows;

use windows::Window;
pub(crate) use windows::Windows;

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
/// on. An application that a fixture opens is unpacked on the stage first.
pub(crate) fn opened(found: &'static Found) -> io::Result<Option<Opened>> {
    // Before the reader starts, since a download takes a while. The other
    // machine of a remote run has the stage's folders copied to it.
    if let Some(application) = found.scenario.application()
        && !is_remote()
    {
        let release = match application {
            Application::Vlc(_) => &vlc::RELEASE,
        };
        portable::prepare(release, &stage_directory()).map_err(|error| {
            io::Error::other(format!(
                "{} {} is not here, so the scenario did not run: {error}",
                release.name, release.version
            ))
        })?;
    }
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
                | Fixture::WebPage { .. }
                | Fixture::Application(_) => Err(io::Error::other(format!(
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
        | Fixture::WebPage { .. }
        | Fixture::Application(_) => None,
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
        Fixture::Application(Application::Vlc(_)) => vlc::TITLE.to_owned(),
    }
}

/// What the title of the window that `fixture` opens as `name` holds: the
/// harness's mark, but for a window that the harness cannot title.
fn window_title(fixture: &Fixture, name: &str) -> String {
    match fixture {
        Fixture::Notepad(_)
        | Fixture::TextBox(_)
        | Fixture::WindowsTerminal
        | Fixture::ExplorerFolder(_)
        | Fixture::WebPage { .. } => harness_marker(name),
        Fixture::FolderOptions | Fixture::Application(_) => name.to_owned(),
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
        let window = Window::in_front(scenario, fixture.name(), title)?;
        // Its title is not the run's own, so the user can have one in front.
        if matches!(fixture, Fixture::FolderOptions) {
            window.require_launched(scenario)?;
        }
        windows.add(window);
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
        Fixture::Application(Application::Vlc(playlist)) => {
            vlc::open(scenario, playlist)?;
            // NVDA says the window that comes to the front (`event_foreground`,
            // `NVDAObjects/__init__.py`).
            hear(scenario, vlc::TITLE)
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

/// What a step needs of the reader it is done with.
pub(crate) trait Reader {
    /// Waits for what the reader does of what the step did last.
    fn wait(&mut self, scenario: &mut ScenarioRun, after: After) -> io::Result<()>;

    /// Presses one combination, its keys together, where `to` is in front.
    fn press(&mut self, scenario: &mut ScenarioRun, keys: &Keys, to: KeysTo) -> io::Result<()> {
        scenario.send_keys(&[&keys.pressed()], to)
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
                windows: Windows::started_on(started_on.transpose()?),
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
    /// not local-only has no snapshot: where what it said was kept and is not
    /// the snapshot's, as a run whose speech is to be accepted
    /// ([`FailureKind::NotAccepted`](crate::speech::FailureKind)).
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
                .unwrap_or_else(|problem| {
                    let problem = format!("{heading}: {problem}");
                    if self.held.kept(step) {
                        scenario.speech().fail_not_accepted(&problem);
                    }
                    panic!("{problem}")
                });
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
        if self.found.scenario.local_only.is_none() {
            scenario.speech().fail_not_accepted(&format!(
                "{} has no {}: what this run said is in its artifacts, {SAID}, for cargo xtask scenario accept {}",
                self.found.folder().display(),
                files::SNAPSHOT,
                self.found.scenario.name
            ));
        }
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
            return self.keep_step(step, &heard, end, scenario).map(|()| heard);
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
        self.keep_step(step, &heard, end, scenario).map(|()| heard)
    }

    /// Holds and keeps what was `heard` at one step ([`keep`]).
    fn keep_step(
        &mut self,
        step: &Step,
        heard: &[Heard],
        end: StepEnd,
        scenario: &mut ScenarioRun,
    ) -> Result<(), String> {
        let name = &self.found.scenario.name;
        let dir = artifacts::scenario_dir(&artifacts::artifacts_root(), name);
        let speech = scenario.speech();
        keep(&mut self.held, name, step, heard, end, speech, &dir)
    }
}

/// Holds what was `heard` at one step to the snapshot ([`Held::step`]),
/// each utterance's ending waited for unless the reader has exited, and
/// keeps what the run said so far in `dir`, the run's artifacts.
///
/// # Panics
///
/// Panics, once that is kept, if the wait for an utterance's ending ran out.
fn keep(
    held: &mut Held<'_>,
    name: &str,
    step: &Step,
    heard: &[Heard],
    end: StepEnd,
    speech: &mut SpeechCollector,
    dir: &Path,
) -> Result<(), String> {
    let mut unended = None;
    let whole: Vec<Said> = heard
        .iter()
        .map(|heard| {
            let wait = match end {
                StepEnd::Idle => speech.bound().saturating_add(playing_limit(&heard.text)),
                StepEnd::End => Duration::ZERO,
            };
            let ending = speech.ending_of(heard, wait);
            if ending.is_none() {
                unended.get_or_insert(heard);
            }
            said(heard, ending, speech)
        })
        .collect();
    let judged = held.step(step, &whole);
    fs::create_dir_all(dir)
        .and_then(|()| fs::write(dir.join(SAID), speech::write_snapshot(name, held.said())))
        .map_err(|error| format!("{SAID}: {error}"))?;
    match (judged, unended, end) {
        // No wait ran out where the reader has exited: nothing is left to end
        // it, nor to dump.
        (Err(problem), Some(unended), StepEnd::Idle) => {
            speech.fail_unended(unended, &format!("{}: {problem}", step.heading()))
        }
        (judged, _, _) => judged,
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
            // Verbatim tells of an utterance's start before its end.
            ending: ending.map(|ending| {
                let started = speech.audio_started_at(heard).is_some();
                Ending::of(ending, started)
            }),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use verbatim_scenario::scenario::Scenario;

    use super::*;
    use crate::scenario::tests::temp_dir;
    use crate::speech::tests::{ended, queued, started, waited_out};
    use crate::speech::{FailureKind, SpeechFailure};

    /// An utterance that never ends is a wait on Verbatim that ran out, so
    /// the run dumps it, only where there was a wait: not once the reader has
    /// exited. What the steps before it said is kept either way.
    #[test]
    fn an_utterance_that_never_ends_is_waited_out_unless_the_reader_exited() {
        let scenario = Scenario::parse(
            "two",
            "reference none a test\nfixture text-box text=\"a\"\n\nbody\npress a\n  until handled\npress b\n  until handled\n",
        )
        .expect("a scenario");
        let [first, second] = scenario.steps.as_slice() else {
            panic!("two steps");
        };
        // What comes of the second step ended so, and what is kept of the run.
        let second_ended = |end: StepEnd| {
            let dir = temp_dir("unended");
            let run = Run {
                token: "mwp1l".to_owned(),
                level: None,
            };
            let mut held = Held::new(&scenario, None, run);
            let mut speech = waited_out(vec![
                queued(1, "a"),
                started(1),
                ended(1, UtteranceEnding::Completed),
                queued(2, "b"),
            ]);
            let bound = speech.bound();
            let [a, b] = [(); 2].map(|()| speech.take_next(bound));
            let mut keep =
                |step, heard, end| keep(&mut held, "two", step, &[heard], end, &mut speech, &dir);
            assert_eq!(keep(first, a, StepEnd::Idle), Ok(()));
            fs::remove_file(dir.join(SAID)).expect("the first step kept it");
            let outcome = catch_unwind(AssertUnwindSafe(|| keep(second, b, end)));
            let said = fs::read_to_string(dir.join(SAID)).expect("the second step kept it");
            assert!(said.contains("say a"), "{said}");
            outcome
        };
        let failure = second_ended(StepEnd::Idle)
            .expect_err("the wait ran out")
            .downcast::<SpeechFailure>()
            .expect("a failure of speech");
        assert_eq!(failure.kind, FailureKind::WaitedOut);
        assert_eq!(failure.message, "step 2: press b: \"b\" did not end");
        let exited = second_ended(StepEnd::End).expect("no wait ran out");
        assert_eq!(exited, Err("\"b\" did not end".to_owned()));
    }

    /// Whether an utterance sounded is what Verbatim told of its start.
    #[test]
    fn an_utterance_sounded_where_its_start_was_told() {
        let mut speech = waited_out(vec![
            queued(1, "a"),
            started(1),
            ended(1, UtteranceEnding::Completed),
            queued(2, "b"),
            ended(2, UtteranceEnding::Completed),
        ]);
        let bound = speech.bound();
        let endings = [(); 2].map(|()| {
            let heard = speech.take_next(bound);
            let ending = speech.ending_of(&heard, bound);
            said(&heard, ending, &speech)
        });
        let ended = |text: &str, ending| Said::Utterance {
            text: text.to_owned(),
            ending: Some(ending),
        };
        assert_eq!(
            endings,
            [ended("a", Ending::Heard), ended("b", Ending::Silent)]
        );
    }

    #[test]
    fn a_readers_words_hold_a_title_however_it_is_broken() {
        assert!(says(
            "verbatim-e 2e-x-mwp 1l terminal",
            "verbatim-e2e-x-mwp1l"
        ));
        assert!(!says("terminal", "verbatim-e2e-x-mwp1l"));
    }
}
