//! The scenario file (`docs/design/rewrite/scenarios.md`, "The scenario
//! file"): one statement per line, parsed once into [`Scenario`], which
//! holds only a scenario the runner can drive.

use std::fmt;

use verbatim_input::keys::vk_from_name;
use verbatim_world::format::{Part, Step as Line, WorldTime};

use crate::text;

/// What stands for this run's token in a window's title.
pub const RUN: &str = "{run}";

/// One scenario.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scenario {
    /// Its file's stem, which names it everywhere.
    pub name: String,
    /// What its speech is recorded from.
    pub reference: Reference,
    /// The parity entries it exercises, each a path from the repository's
    /// root with its anchor.
    pub parity: Vec<String>,
    /// Why it cannot hold on GitHub's runner, with what would let it back.
    pub local_only: Option<String>,
    /// Which runs include it.
    pub group: Group,
    /// The settings it changes from the fixed end-to-end ones.
    pub settings: Vec<Setting>,
    /// Its fixtures, in the order they run.
    pub fixtures: Vec<Fixture>,
    /// Its setup, after the fixtures.
    pub setup: Vec<Step>,
    /// Its body, in the units its speech is compared by.
    pub body: Vec<Unit>,
    /// Its teardown.
    pub teardown: Vec<Step>,
}

/// What a scenario's speech is recorded from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reference {
    /// NVDA's two runs.
    Nvda,
    /// Nothing: NVDA has no counterpart of it, for this reason.
    None(String),
}

/// Which runs include a scenario.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Group {
    /// The end-to-end suite.
    #[default]
    Suite,
    /// The demonstrations, recorded as videos.
    Demo,
    /// The measurement workloads, which assert no speech.
    Measure,
}

/// A setting a scenario changes. [`Setting::nvda`] is the one table of what
/// each is in NVDA's configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    /// `report-background-progress-bars`.
    ReportBackgroundProgressBars(bool),
}

impl Setting {
    /// Its path in NVDA's configuration, section by section, and its value
    /// there.
    #[must_use]
    pub fn nvda(self) -> (&'static [&'static str], &'static str) {
        match self {
            Self::ReportBackgroundProgressBars(on) => (
                &[
                    "presentation",
                    "progressBarUpdates",
                    "reportBackgroundProgressBars",
                ],
                if on { "True" } else { "False" },
            ),
        }
    }

    fn parse(rest: &str) -> Result<Self, String> {
        let (key, value) = head(rest);
        let on = match value {
            "true" => true,
            "false" => false,
            other => return Err(format!("{other:?} is not true or false")),
        };
        match key {
            "report-background-progress-bars" => Ok(Self::ReportBackgroundProgressBars(on)),
            _ => Err(format!("no setting {key:?} is in the runner's table")),
        }
    }
}

/// Text a fixture shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    /// A file beside the scenario.
    File(String),
    /// The text itself.
    Inline(String),
}

/// A common setup, with its cleanup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fixture {
    /// Windows 11 Notepad with a document, opened before the reader starts.
    Notepad(Text),
    /// The harness's Windows Forms text box.
    TextBox(Text),
    /// A shell at its prompt in the console host.
    Console,
    /// A shell at its prompt in Windows Terminal.
    WindowsTerminal,
    /// File Explorer on a folder of empty files named as those in this
    /// folder beside the scenario.
    ExplorerFolder(String),
    /// A page of the Settings app, by its URI.
    SettingsPage(String),
}

impl Fixture {
    fn parse(rest: &str) -> Result<Self, String> {
        let words = text::words(rest)?;
        let (name, arguments) = words.split_first().ok_or("a fixture has a name")?;
        let argument = |key: &str| match arguments {
            [one] => one
                .strip_prefix(key)
                .and_then(|rest| rest.strip_prefix('='))
                .filter(|value| !value.is_empty())
                .ok_or_else(|| format!("{name} takes {key}=, not {one}")),
            _ => Err(format!("{name} takes {key}= and nothing else")),
        };
        let shown = || {
            let value = argument("text")?;
            Ok::<_, String>(if value.starts_with('"') {
                Text::Inline(text::read(value)?)
            } else {
                Text::File(value.to_owned())
            })
        };
        let plain = |key: &str| argument(key).and_then(text::read);
        let alone = |fixture| {
            if arguments.is_empty() {
                Ok(fixture)
            } else {
                Err(format!("{name} takes no argument"))
            }
        };
        match name.as_str() {
            "notepad" => Ok(Self::Notepad(shown()?)),
            "text-box" => Ok(Self::TextBox(shown()?)),
            "console" => alone(Self::Console),
            "windows-terminal" => alone(Self::WindowsTerminal),
            "explorer-folder" => Ok(Self::ExplorerFolder(plain("files")?)),
            "settings-page" => Ok(Self::SettingsPage(plain("uri")?)),
            _ => Err(format!("no fixture is named {name:?}")),
        }
    }
}

/// A key combination whose every key has a name Verbatim knows, the last
/// pressed with the rest held; `verbatim` is the reader's modifier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys(String);

impl Keys {
    fn parse(written: &str) -> Result<Self, String> {
        let known = |key: &str| {
            matches!(key, "verbatim" | "control" | "shift" | "alt" | "windows")
                || vk_from_name(key).is_some()
        };
        match written.split('+').find(|key| !known(key)) {
            None => Ok(Self(written.to_owned())),
            Some(key) => Err(format!("{key:?} is no key's name")),
        }
    }

    /// The combination with the reader's modifier pressed as Insert, which
    /// is both Verbatim's and NVDA's.
    #[must_use]
    pub fn pressed(&self) -> String {
        self.0
            .split('+')
            .map(|key| if key == "verbatim" { "insert" } else { key })
            .collect::<Vec<_>>()
            .join("+")
    }
}

/// A window by its process's image and its title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    /// Such as `notepad.exe`.
    pub image: String,
    /// Its title, with [`RUN`] for the run's token.
    pub title: String,
}

impl Window {
    fn parse(rest: &str) -> Result<Self, String> {
        let (image, title) = rest
            .split_once('=')
            .filter(|(image, _)| !image.is_empty())
            .ok_or_else(|| format!("{rest:?} is not <image>=<title>"))?;
        Ok(Self {
            image: image.to_owned(),
            title: text::read(title)?,
        })
    }
}

impl fmt::Display for Window {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}={}", self.image, text::write(&self.title))
    }
}

/// What a step does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// `press`.
    Press(Keys),
    /// `press-twice`, within the multi-press timeout.
    PressTwice(Keys),
    /// `type`.
    Type(String),
    /// `focus`: an element of the foreground window, by its automation id.
    Focus(String),
    /// `front`: a window is brought forward as its taskbar button does.
    Front(Window),
    /// `close`: a window the scenario opened, by its title.
    Close(String),
}

impl Action {
    fn parse(line: &str) -> Result<Self, String> {
        let (verb, rest) = head(line);
        match verb {
            "press" => Keys::parse(rest).map(Self::Press),
            "press-twice" => Keys::parse(rest).map(Self::PressTwice),
            "type" => text::read(rest).map(Self::Type),
            "focus" => text::read(rest).map(Self::Focus),
            "front" => Window::parse(rest).map(Self::Front),
            "close" => text::read(rest).map(Self::Close),
            _ => Err(format!("no step is named {verb:?}")),
        }
    }

    /// Its verb and its argument, as the scenario and the recording's
    /// markers hold them.
    #[must_use]
    pub fn words(&self) -> (&'static str, String) {
        match self {
            Self::Press(keys) => ("press", keys.0.clone()),
            Self::PressTwice(keys) => ("press-twice", keys.0.clone()),
            Self::Type(typed) => ("type", text::write(typed)),
            Self::Focus(id) => ("focus", text::write(id)),
            Self::Front(window) => ("front", window.to_string()),
            Self::Close(title) => ("close", text::write(title)),
        }
    }

    /// Whether it sends the reader a key.
    #[must_use]
    pub fn is_input(&self) -> bool {
        matches!(self, Self::Press(_) | Self::PressTwice(_) | Self::Type(_))
    }
}

impl fmt::Display for Action {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (verb, target) = self.words();
        write!(formatter, "{verb} {target}")
    }
}

/// What shows that the application has done what a step caused, read by the
/// agent whichever reader runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Evidence {
    /// `caret <n>`: the focused text's caret is at this character offset.
    CaretAt(u32),
    /// `caret +<n>` or `caret -<n>`: it has moved by this since before the
    /// step.
    CaretBy(i32),
    /// `focus`: the element with the focus has this name.
    Focus(String),
    /// `front`: the window in the foreground.
    Front(Window),
    /// `gone`: a window the scenario opened has closed.
    Gone(String),
    /// `last-line`: the last line the terminal in front shows that is not
    /// blank.
    LastLine(String),
    /// `handled`: the agent can read nothing of what changes, so the
    /// reader's report that it handled the step's input.
    Handled,
}

impl Evidence {
    fn parse(line: &str) -> Result<Self, String> {
        let (kind, rest) = head(line);
        match kind {
            "caret" => {
                let moved = rest.starts_with(['+', '-']);
                let parsed = if moved {
                    rest.parse().ok().map(Self::CaretBy)
                } else {
                    rest.parse().ok().map(Self::CaretAt)
                };
                parsed.ok_or_else(|| format!("{rest:?} is not a caret offset"))
            }
            "focus" => text::read(rest).map(Self::Focus),
            "front" => Window::parse(rest).map(Self::Front),
            "gone" => text::read(rest).map(Self::Gone),
            "last-line" => text::read(rest).map(Self::LastLine),
            "handled" if rest.is_empty() => Ok(Self::Handled),
            _ => Err(format!("{line:?} is no evidence")),
        }
    }

    /// Its kind and what it names.
    #[must_use]
    pub fn words(&self) -> (&'static str, String) {
        match self {
            Self::CaretAt(offset) => ("caret", offset.to_string()),
            Self::CaretBy(moved) => ("caret", format!("{moved:+}")),
            Self::Focus(name) => ("focus", text::write(name)),
            Self::Front(window) => ("front", window.to_string()),
            Self::Gone(title) => ("gone", text::write(title)),
            Self::LastLine(line) => ("last-line", text::write(line)),
            Self::Handled => ("handled", String::new()),
        }
    }
}

impl fmt::Display for Evidence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, rest) = self.words();
        formatter.write_str(kind)?;
        if rest.is_empty() {
            Ok(())
        } else {
            write!(formatter, " {rest}")
        }
    }
}

/// A step of the setup or the teardown, which ends on its verb's own
/// evidence, and on `until` when it has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// What it does.
    pub action: Action,
    /// What else shows it is done.
    pub until: Option<Evidence>,
}

/// A step of the body with the steps before it that say nothing and so have
/// no end of their own (`until next`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    /// The silent steps joined to it, in order.
    pub joined: Vec<Action>,
    /// Its last step.
    pub action: Action,
    /// What ends it.
    pub until: Evidence,
}

/// The parts of the run, in order, each with its heading in the scenario.
const PARTS: [(Part, &str); 3] = [
    (Part::Setup, "setup"),
    (Part::Body, "body"),
    (Part::Teardown, "teardown"),
];

/// A step as the recording's marker holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    /// Its number, from 1 over the whole run.
    pub n: u32,
    /// Its part.
    pub part: Part,
    /// Its verb.
    pub action: &'static str,
    /// Its argument.
    pub target: String,
    /// Its evidence, `next` for a joined step.
    pub until: Option<String>,
}

impl Marker {
    /// Its line in a recording, its input sent at `t`.
    #[must_use]
    pub fn at(&self, t: WorldTime) -> Line {
        Line {
            t,
            n: self.n,
            part: self.part,
            action: self.action.to_owned(),
            target: self.target.clone(),
            until: self.until.clone(),
        }
    }

    /// Its heading in a speech file.
    #[must_use]
    pub fn heading(&self) -> String {
        format!("step {}: {} {}", self.n, self.action, self.target)
    }
}

impl Scenario {
    /// Parses the scenario `name` from its file's `text`.
    ///
    /// # Errors
    ///
    /// Returns an error naming the line that makes it no valid scenario.
    pub fn parse(name: &str, text: &str) -> Result<Self, String> {
        let mut parser = Parser::default();
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            parser
                .line(line.trim_end())
                .map_err(|error| format!("line {}: {error}", index + 1))?;
        }
        parser.finish(name)
    }

    /// Every step's marker, in order.
    #[must_use]
    pub fn markers(&self) -> Vec<Marker> {
        let plain = |part, steps: &[Step]| -> Vec<_> {
            steps
                .iter()
                .map(|step| {
                    (
                        part,
                        step.action.words(),
                        step.until.as_ref().map(ToString::to_string),
                    )
                })
                .collect()
        };
        let mut steps = plain(Part::Setup, &self.setup);
        for unit in &self.body {
            for action in &unit.joined {
                steps.push((Part::Body, action.words(), Some("next".to_owned())));
            }
            steps.push((
                Part::Body,
                unit.action.words(),
                Some(unit.until.to_string()),
            ));
        }
        steps.extend(plain(Part::Teardown, &self.teardown));
        (1..)
            .zip(steps)
            .map(|(n, (part, (action, target), until))| Marker {
                n,
                part,
                action,
                target,
                until,
            })
            .collect()
    }

    /// The speech files' headings, one list for each unit of the body.
    #[must_use]
    pub fn headings(&self) -> Vec<Vec<String>> {
        let mut headings = self
            .markers()
            .into_iter()
            .filter(|marker| marker.part == Part::Body)
            .map(|marker| marker.heading());
        self.body
            .iter()
            .map(|unit| headings.by_ref().take(unit.joined.len() + 1).collect())
            .collect()
    }

    /// The files beside the scenario its fixtures read.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.fixtures.iter().filter_map(|fixture| match fixture {
            Fixture::Notepad(Text::File(file))
            | Fixture::TextBox(Text::File(file))
            | Fixture::ExplorerFolder(file) => Some(file.as_str()),
            _ => None,
        })
    }
}

/// `line`'s first word and the rest.
fn head(line: &str) -> (&str, &str) {
    line.split_once(' ').unwrap_or((line, ""))
}

/// A step whose `until` line may follow.
struct Open {
    action: Action,
    until: Option<Until>,
}

/// What an `until` line says.
enum Until {
    /// The next step ends this one too.
    Next,
    /// This does.
    Held(Evidence),
}

#[derive(Default)]
struct Parser {
    reference: Option<Reference>,
    parity: Vec<String>,
    local_only: Option<String>,
    group: Option<Group>,
    settings: Vec<Setting>,
    fixtures: Vec<Fixture>,
    /// The parts begun, each with its steps.
    parts: Vec<(Part, Vec<Open>)>,
}

impl Parser {
    fn line(&mut self, line: &str) -> Result<(), String> {
        for (part, name) in PARTS {
            if line == name {
                if self
                    .parts
                    .last()
                    .is_some_and(|(last, _)| *last as u8 >= part as u8)
                {
                    return Err(format!("{line} comes once, in its order"));
                }
                self.parts.push((part, Vec::new()));
                return Ok(());
            }
        }
        let Some((_, steps)) = self.parts.last_mut() else {
            return self.header(line);
        };
        if let Some(until) = line.trim_start().strip_prefix("until ")
            && line.starts_with(char::is_whitespace)
        {
            let step = steps.last_mut().ok_or("until follows a step")?;
            let until = match until {
                "next" => Until::Next,
                held => Until::Held(Evidence::parse(held)?),
            };
            return match step.until.replace(until) {
                None => Ok(()),
                Some(_) => Err("a step has one until".to_owned()),
            };
        }
        steps.push(Open {
            action: Action::parse(line)?,
            until: None,
        });
        Ok(())
    }

    fn header(&mut self, line: &str) -> Result<(), String> {
        fn once<T>(field: &mut Option<T>, value: T) -> Result<(), String> {
            match field.replace(value) {
                None => Ok(()),
                Some(_) => Err("this field comes once".to_owned()),
            }
        }
        let (field, rest) = head(line);
        if rest.is_empty() {
            return Err(format!("{line:?} says nothing after its first word"));
        }
        if field != "fixture" && !self.fixtures.is_empty() {
            return Err("fields come before fixtures".to_owned());
        }
        match field {
            "reference" => {
                let reference = match head(rest) {
                    ("nvda", "") => Reference::Nvda,
                    ("none", why) if !why.is_empty() => Reference::None(why.to_owned()),
                    _ => return Err("reference is nvda, or none and a reason".to_owned()),
                };
                once(&mut self.reference, reference)
            }
            "parity" => {
                self.parity.push(rest.to_owned());
                Ok(())
            }
            "local-only" => once(&mut self.local_only, rest.to_owned()),
            "group" => {
                let group = match rest {
                    "suite" => Group::Suite,
                    "demo" => Group::Demo,
                    "measure" => Group::Measure,
                    _ => return Err(format!("no group is named {rest:?}")),
                };
                once(&mut self.group, group)
            }
            "setting" => {
                self.settings.push(Setting::parse(rest)?);
                Ok(())
            }
            "fixture" => {
                self.fixtures.push(Fixture::parse(rest)?);
                Ok(())
            }
            _ => Err(format!("no field is named {field:?}")),
        }
    }

    fn finish(self, name: &str) -> Result<Scenario, String> {
        let mut scenario = Scenario {
            name: name.to_owned(),
            reference: self.reference.unwrap_or(Reference::Nvda),
            parity: self.parity,
            local_only: self.local_only,
            group: self.group.unwrap_or_default(),
            settings: self.settings,
            fixtures: self.fixtures,
            setup: Vec::new(),
            body: Vec::new(),
            teardown: Vec::new(),
        };
        for (part, steps) in self.parts {
            match part {
                Part::Setup => scenario.setup = plain(steps)?,
                Part::Body => scenario.body = units(steps)?,
                Part::Teardown => scenario.teardown = plain(steps)?,
            }
        }
        if scenario.body.is_empty() {
            return Err("there is no body step".to_owned());
        }
        Ok(scenario)
    }
}

fn plain(steps: Vec<Open>) -> Result<Vec<Step>, String> {
    steps
        .into_iter()
        .map(|step| {
            let until = match step.until {
                None => None,
                Some(Until::Held(until)) => Some(until),
                Some(Until::Next) => {
                    return Err(format!("{}: only a body step joins the next", step.action));
                }
            };
            fits(&step.action, until.as_ref())?;
            Ok(Step {
                action: step.action,
                until,
            })
        })
        .collect()
}

fn units(steps: Vec<Open>) -> Result<Vec<Unit>, String> {
    let mut units = Vec::new();
    let mut joined = Vec::new();
    for step in steps {
        let until = match step.until {
            None => return Err(format!("{}: a body step has an until", step.action)),
            Some(Until::Next) => {
                joined.push(step.action);
                continue;
            }
            Some(Until::Held(until)) => until,
        };
        fits(&step.action, Some(&until))?;
        units.push(Unit {
            joined: std::mem::take(&mut joined),
            action: step.action,
            until,
        });
    }
    match joined.last() {
        None => Ok(units),
        Some(action) => Err(format!("{action}: no step follows its until next")),
    }
}

/// `handled` is the reader's report of a key, so its step sends one.
fn fits(action: &Action, until: Option<&Evidence>) -> Result<(), String> {
    if until == Some(&Evidence::Handled) && !action.is_input() {
        return Err(format!("{action}: sends no key, so no reader handles it"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: &str = r#"# A comment.
reference nvda
parity docs/parity/text.md#caret
parity docs/parity/review.md
local-only no Notepad there
group demo
setting report-background-progress-bars true
fixture notepad text=words.txt
fixture text-box text="a b"
fixture explorer-folder files=folder

setup
front notepad.exe=verbatim {run}
press control+home
  until caret 0

body
press f13x
"#;

    #[test]
    fn a_scenario_holds_its_header_fixtures_and_steps() {
        let text = WHOLE.replace(
            "press f13x",
            "press escape\n  until next\ntype \" a\"\n  until caret +2\npress-twice verbatim+t\n  until handled\n\nteardown\nclose a # b",
        );
        let scenario = Scenario::parse("whole", &text).expect("parses");
        assert_eq!(scenario.reference, Reference::Nvda);
        assert_eq!(
            scenario.parity,
            ["docs/parity/text.md#caret", "docs/parity/review.md"]
        );
        assert_eq!(scenario.local_only.as_deref(), Some("no Notepad there"));
        assert_eq!(scenario.group, Group::Demo);
        assert_eq!(
            scenario.settings,
            [Setting::ReportBackgroundProgressBars(true)]
        );
        assert_eq!(
            scenario.fixtures,
            [
                Fixture::Notepad(Text::File("words.txt".to_owned())),
                Fixture::TextBox(Text::Inline("a b".to_owned())),
                Fixture::ExplorerFolder("folder".to_owned()),
            ]
        );
        assert_eq!(
            scenario.files().collect::<Vec<_>>(),
            ["words.txt", "folder"]
        );
        assert_eq!(scenario.setup.len(), 2);
        assert_eq!(scenario.setup[1].until, Some(Evidence::CaretAt(0)));
        assert_eq!(scenario.body.len(), 2);
        assert_eq!(scenario.body[0].joined.len(), 1);
        assert_eq!(scenario.body[0].until, Evidence::CaretBy(2));
        assert_eq!(
            scenario.teardown[0].action,
            Action::Close("a # b".to_owned())
        );
        let Action::PressTwice(keys) = &scenario.body[1].action else {
            panic!("a double press");
        };
        assert_eq!(keys.pressed(), "insert+t");
        assert_eq!(
            scenario.headings(),
            [
                vec!["step 3: press escape", "step 4: type \" a\""],
                vec!["step 5: press-twice verbatim+t"]
            ]
        );
        let markers = scenario.markers();
        assert_eq!(markers.len(), 6);
        assert_eq!(markers[2].until.as_deref(), Some("next"));
        assert_eq!(markers[3].until.as_deref(), Some("caret +2"));
        assert_eq!(markers[5].until, None);
        assert_eq!(markers[5].part, Part::Teardown);
    }

    #[test]
    fn every_action_and_evidence_reads_back_as_it_is_written() {
        for line in [
            "press shift+rightarrow",
            "press-twice numpad8",
            "type cat",
            "focus 1001",
            "front notepad.exe=a=b",
            "close \"\"",
        ] {
            let action = Action::parse(line).expect("parses");
            assert_eq!(action.to_string(), line);
        }
        for line in [
            "caret 3",
            "caret +1",
            "caret -2",
            "focus Items View",
            "front explorer.exe=x",
            "gone x",
            "last-line ready>",
            "handled",
        ] {
            let evidence = Evidence::parse(line).expect("parses");
            assert_eq!(evidence.to_string(), line);
        }
    }

    #[test]
    fn what_is_no_valid_scenario_is_refused() {
        let refused = [
            ("press a", "line 1: no field is named \"press\""),
            ("", "there is no body step"),
            ("body\npress a", "press a: a body step has an until"),
            (
                "body\npress a\n  until next",
                "press a: no step follows its until next",
            ),
            (
                "body\npress f13x\n  until handled",
                "line 2: \"f13x\" is no key's name",
            ),
            (
                "body\npress a\n  until handled\nsetup",
                "line 4: setup comes once, in its order",
            ),
            (
                "fixture console\nparity x",
                "line 2: fields come before fixtures",
            ),
            ("fixture console x=1", "line 1: console takes no argument"),
            (
                "fixture notepad",
                "line 1: notepad takes text= and nothing else",
            ),
            ("group suite\ngroup demo", "line 2: this field comes once"),
            (
                "reference none",
                "line 1: reference is nvda, or none and a reason",
            ),
            ("body\n  until handled", "line 2: until follows a step"),
            (
                "body\nclose x\n  until handled",
                "close x: sends no key, so no reader handles it",
            ),
            (
                "body\npress a\n  until soon",
                "line 3: \"soon\" is no evidence",
            ),
            (
                "body\npress a\n  until caret x",
                "line 3: \"x\" is not a caret offset",
            ),
        ];
        for (text, error) in refused {
            assert_eq!(Scenario::parse("x", text), Err(error.to_owned()), "{text}");
        }
    }
}
