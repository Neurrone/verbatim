//! Scenario files run (`docs/design/rewrite/scenarios.md`): their fixtures,
//! their steps and the application's evidence, the same whichever reader
//! runs, and Verbatim's live run ([`Live`]), each step of which is held to
//! the snapshot. NVDA's recording runs are in [`crate::nvda_run`].

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::OnceLock;

use verbatim_agent::protocol::WindowCondition;
use verbatim_config::Settings;
use verbatim_model::UtteranceEnding;
use verbatim_scenario::files::{self, Found};
use verbatim_scenario::live::{self, Judged, Span};
use verbatim_scenario::scenario::{
    Action, Evidence, Fixture, Group, RUN, Scenario as File, Setting, Text,
};
use verbatim_scenario::speech::{self, Both, Expected, Line, Units};

use crate::artifacts;
use crate::registry::ScenarioState;
use crate::scenario::{Document, Scenario, WINDOW_TIMEOUT, run_token, workspace_root};
use crate::scenarios::{terminal, text_box};
use crate::speech::{Heard, STEP_TIMEOUT};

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

/// `text` with this run's token in place of [`RUN`].
pub(crate) fn with_token(text: &str) -> String {
    text.replace(RUN, run_token())
}

/// What a reader said, with [`RUN`] in place of this run's token.
pub(crate) fn without_token(said: &str) -> String {
    speech::without_token(said, run_token())
}

/// Whether `said` starts with `text`, as a reader words it.
pub(crate) fn says(said: &str, text: &str) -> bool {
    without_token(said).starts_with(&without_token(text))
}

/// Applies the scenario's settings.
pub(crate) fn configure(scenario: &File, settings: &mut Settings) {
    for setting in &scenario.settings {
        match setting {
            Setting::ReportBackgroundProgressBars(on) => {
                settings.reader.report_background_progress_bars = *on;
            }
        }
    }
}

fn text_of(found: &Found, text: &Text) -> io::Result<String> {
    match text {
        Text::Inline(text) => Ok(text.clone()),
        // Git may check the file out with either line ending.
        Text::File(file) => Ok(fs::read_to_string(found.beside.join(file))?.replace("\r\n", "\n")),
    }
}

/// The document the scenario's Notepad fixture opens before the reader
/// starts.
pub(crate) fn document(found: &'static Found) -> io::Result<Option<Document>> {
    let text = found
        .scenario
        .fixtures
        .iter()
        .find_map(|fixture| match fixture {
            Fixture::Notepad(text) => Some(text),
            _ => None,
        });
    text.map(|text| {
        Ok(Document {
            name: &found.scenario.name,
            contents: text_of(found, text)?,
        })
    })
    .transpose()
}

/// The line the caret starts on, as a reader says it.
fn first_line(text: &str) -> &str {
    text.lines()
        .next()
        .filter(|line| !line.is_empty())
        .unwrap_or("blank")
}

/// Runs `fixture` once the reader is ready. `hear` waits for the reader to
/// have said something that starts with a text, and nothing more since.
pub(crate) fn open(
    found: &Found,
    fixture: &Fixture,
    scenario: &mut Scenario,
    hear: &mut dyn FnMut(&mut Scenario, &str) -> io::Result<()>,
) -> io::Result<()> {
    let name = &found.scenario.name;
    match fixture {
        Fixture::Notepad(text) => {
            scenario.bring_document_forward(name)?;
            hear(scenario, first_line(&text_of(found, text)?))
        }
        Fixture::TextBox(text) => {
            let text = text_of(found, text)?.replace('\n', "\r\n");
            text_box::open(scenario, name, text_box::BOX_NAME, &text)?;
            hear(scenario, first_line(&text))
        }
        Fixture::Console | Fixture::WindowsTerminal => {
            let state = if *fixture == Fixture::Console {
                terminal::open_console_host(scenario, name, &[])?
            } else {
                terminal::open_windows_terminal(scenario, name, &[])?
            };
            let ScenarioState::Window {
                title, directory, ..
            } = &state
            else {
                return Err(io::Error::other("a terminal fixture opens a window"));
            };
            hear(scenario, title)?;
            terminal::show_first_prompt(scenario, title, directory)?;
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
            held(&Evidence::Focus(first.to_owned()), None, scenario)?;
            hear(scenario, first)
        }
        Fixture::SettingsPage(uri) => {
            let window = scenario.open_settings_page(uri)?;
            hear(scenario, &window.title)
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

/// Does `action`.
pub(crate) fn perform(action: &Action, scenario: &mut Scenario) -> io::Result<()> {
    match action {
        Action::Press(keys) => scenario.send_keys(&[&keys.pressed()]),
        Action::PressTwice(keys) => scenario.send_keys(&[&keys.pressed(), &keys.pressed()]),
        Action::Type(text) => scenario.type_text(text),
        Action::Focus(id) => scenario.focus_by_automation_id(id).map(|_| ()),
        Action::Front(window) => scenario.bring_window_forward(&with_token(&window.title)),
        Action::Close(title) => scenario.close_launched(&with_token(title)),
    }
}

/// Where the caret is, when `until` is about its having moved since.
pub(crate) fn before(until: &Evidence, scenario: &mut Scenario) -> io::Result<Option<u32>> {
    match until {
        Evidence::CaretBy(_) => scenario
            .agent()
            .caret_offset(None, WINDOW_TIMEOUT)
            .map(Some),
        _ => Ok(None),
    }
}

/// Waits for `until` in the application, the caret having been at `before`.
pub(crate) fn held(
    until: &Evidence,
    before: Option<u32>,
    scenario: &mut Scenario,
) -> io::Result<()> {
    let (wanted, got) = match until {
        Evidence::CaretAt(_) | Evidence::CaretBy(_) => {
            let wanted = match until {
                Evidence::CaretAt(offset) => Some(*offset),
                Evidence::CaretBy(moved) => {
                    before.and_then(|before| before.checked_add_signed(*moved))
                }
                _ => None,
            };
            let wanted =
                wanted.ok_or_else(|| io::Error::other(format!("{until} from {before:?}")))?;
            let got = scenario
                .agent()
                .caret_offset(Some(wanted), WINDOW_TIMEOUT)?;
            (wanted.to_string(), got.to_string())
        }
        Evidence::Focus(name) => {
            let name = with_token(name);
            let got = scenario.agent().focus_named(&name, WINDOW_TIMEOUT)?;
            (name, got)
        }
        Evidence::Front(window) => {
            let title = with_token(&window.title);
            let front = scenario.wait_for_window_in_front(&title, WINDOW_TIMEOUT)?;
            (window.image.to_lowercase(), front.image.to_lowercase())
        }
        Evidence::Gone(title) => {
            let title_contains = with_token(title);
            let absent = WindowCondition::Absent { title_contains };
            let (gone, _) = scenario.agent().wait_for_window(absent, WINDOW_TIMEOUT)?;
            (
                "gone".to_owned(),
                if gone { "gone" } else { "open" }.to_owned(),
            )
        }
        Evidence::LastLine(line) => {
            return scenario.wait_for_last_shown_line(line, WINDOW_TIMEOUT);
        }
        Evidence::Handled => return Ok(()),
    };
    if got == wanted {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "until {until}: waited {WINDOW_TIMEOUT:?}, and it was {got:?}"
        )))
    }
}

/// Does the scenario's teardown.
pub(crate) fn tear_down(found: &Found, scenario: &mut Scenario) {
    for step in &found.scenario.teardown {
        perform(&step.action, scenario)
            .and_then(|()| {
                step.until
                    .as_ref()
                    .map_or(Ok(()), |until| held(until, None, scenario))
            })
            .unwrap_or_else(|error| panic!("{}: {error}", step.action));
    }
}

/// What a scenario's folder says a live run may say.
#[derive(Debug)]
struct Snapshot {
    units: Units<Expected>,
    spans: Units<Vec<Span>>,
}

/// Verbatim's live run of a scenario file.
#[derive(Debug)]
pub struct Live {
    found: &'static Found,
    /// `None` until the scenario has one.
    snapshot: Option<Snapshot>,
    /// NVDA's worlds whose snapshot the run has said so far, from 0.
    worlds: Vec<usize>,
    said: Units<Expected>,
}

fn read<T>(
    folder: &Path,
    name: &str,
    parse: impl Fn(&str) -> Result<T, String>,
) -> io::Result<Option<T>> {
    let path = folder.join(name);
    if !path.exists() {
        return Ok(None);
    }
    let text = fs::read_to_string(&path)?;
    parse(&text)
        .map(Some)
        .map_err(|error| io::Error::other(format!("{}: {error}", path.display())))
}

impl Live {
    pub(crate) fn set_up(found: &'static Found, scenario: &mut Scenario) -> io::Result<Self> {
        let folder = found.folder();
        let snapshot = match read(&folder, files::SNAPSHOT, speech::parse_snapshot)? {
            None => None,
            Some(units) => Some(Snapshot {
                units,
                spans: read(&folder, files::LIVE, live::parse)?.unwrap_or_default(),
            }),
        };
        for fixture in &found.scenario.fixtures {
            open(found, fixture, scenario, &mut |scenario, text| {
                while !says(&scenario.speech().take_next(STEP_TIMEOUT).text, text) {}
                scenario.take_until_idle();
                Ok(())
            })?;
        }
        for step in &found.scenario.setup {
            perform(&step.action, scenario)?;
            if let Some(until) = &step.until {
                held(until, None, scenario)?;
            }
            scenario.take_until_idle();
        }
        Ok(Self {
            found,
            snapshot,
            worlds: vec![0, 1],
            said: Vec::new(),
        })
    }

    /// Walks the body, holding each unit's speech to the snapshot.
    pub(crate) fn walk(&mut self, scenario: &mut Scenario) {
        let found = self.found;
        for (unit, headings) in found.scenario.body.iter().zip(found.scenario.headings()) {
            let name = headings.join(", ");
            let moved = before(&unit.until, scenario).and_then(|caret| {
                for action in unit.joined.iter().chain([&unit.action]) {
                    perform(action, scenario)?;
                }
                held(&unit.until, caret, scenario)
            });
            moved.unwrap_or_else(|error| panic!("{name}: {error}"));
            self.hear(headings, scenario)
                .unwrap_or_else(|problem| panic!("{name}: {problem}"));
        }
        let folder = found.folder();
        assert!(
            self.snapshot.is_some() || found.scenario.group == Group::Measure,
            "{} has no {}: what this run said is in its artifacts, {SAID}, for cargo xtask scenario accept {}",
            folder.display(),
            files::SNAPSHOT,
            found.scenario.name
        );
    }

    /// Takes one unit's speech, keeps it among the artifacts, and holds it to
    /// the snapshot of some world that the units before it met too.
    fn hear(&mut self, headings: Vec<String>, scenario: &mut Scenario) -> Result<(), String> {
        let expected = match &self.snapshot {
            None => None,
            Some(snapshot) => {
                let unit = |(of, _): &&(Vec<String>, _)| *of == headings;
                let (_, expected) = snapshot
                    .units
                    .iter()
                    .find(unit)
                    .ok_or("the snapshot does not have it")?;
                let spans = snapshot.spans.iter().find(|(of, _)| *of == headings);
                Some((expected.worlds(), spans.map_or(&[][..], |spans| &spans.1)))
            }
        };
        let judge = |worlds: &[usize], lines: &[Line], ended| -> Vec<(usize, Judged)> {
            let judged = |world: &usize| {
                expected.map(|(of, spans)| (*world, live::judge(of[*world], spans, lines, ended)))
            };
            worlds.iter().filter_map(judged).collect()
        };
        let mut heard: Vec<Heard> = Vec::new();
        loop {
            let lines: Vec<Line> = heard.iter().map(|said| line(said, None)).collect();
            let judged = judge(&self.worlds, &lines, false);
            let whole = judged.iter().any(|(_, judged)| *judged == Judged::Whole);
            let more = judged.iter().any(|(_, judged)| *judged == Judged::More);
            if whole || !more {
                break;
            }
            heard.push(scenario.speech().take_next(STEP_TIMEOUT));
        }
        heard.extend(scenario.take_until_idle());
        let mut lines = Vec::new();
        for said in &heard {
            let ending = scenario.speech().ending_of(said, STEP_TIMEOUT);
            let ending = ending.ok_or_else(|| format!("{:?} did not end", said.text))?;
            lines.push(line(said, Some(&ending)));
        }
        let met: Vec<usize> = judge(&self.worlds, &lines, true)
            .into_iter()
            .filter(|(_, judged)| *judged == Judged::Whole)
            .map(|(world, _)| world)
            .collect();
        let problem = expected.filter(|_| met.is_empty()).map(|(of, _)| {
            let mut problem = "Verbatim said\n".to_owned();
            listed(&lines, &mut problem);
            for world in &self.worlds {
                let _ = writeln!(problem, "and its snapshot on world {} is", world + 1);
                listed(of[*world], &mut problem);
            }
            problem
        });
        if expected.is_some() {
            self.worlds = met;
        }
        let speech = Both([lines.clone(), lines]);
        let differs = None;
        self.said
            .push((headings, Expected::Nvda { speech, differs }));
        let name = &self.found.scenario.name;
        let dir = artifacts::scenario_dir(&artifacts::artifacts_root(), name);
        fs::create_dir_all(&dir)
            .and_then(|()| fs::write(dir.join(SAID), speech::write_snapshot(name, &self.said)))
            .map_err(|error| format!("{SAID}: {error}"))?;
        problem.map_or(Ok(()), Err)
    }
}

fn listed(lines: &[Line], out: &mut String) {
    if lines.is_empty() {
        out.push_str("  nothing\n");
    }
    for line in lines {
        let _ = writeln!(out, "  {line}");
    }
}

/// What Verbatim said as a line of the snapshot, cut off when it ended so,
/// and taken as heard in full while it has no ending.
fn line(heard: &Heard, ending: Option<&UtteranceEnding>) -> Line {
    if let Some(sound) = heard.text.strip_prefix("sound: ") {
        return Line::Sound(sound.to_owned());
    }
    let said = without_token(&heard.text);
    match ending {
        None | Some(UtteranceEnding::Completed) => Line::Say(said),
        Some(_) => Line::Cut(said),
    }
}
