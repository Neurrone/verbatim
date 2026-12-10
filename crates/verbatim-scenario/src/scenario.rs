//! The scenario file (`docs/design/rewrite/scenarios.md`, "The scenario
//! file"): one statement per line, parsed once into [`Scenario`], which
//! holds only a scenario the runner can drive.

use std::fmt;

use verbatim_input::keys::vk_from_name;
use verbatim_world::format::{self, Part, WorldTime};

use crate::mockapp::Mode;
use crate::text;

/// What stands for this run's token in a window's title.
pub const RUN: &str = "{run}";

/// One scenario.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scenario {
    /// Its file's stem, which names it everywhere.
    pub name: String,
    /// The parity entries it exercises, each a path from the repository's
    /// root with its anchor.
    pub parity: Vec<String>,
    /// Why it cannot hold on GitHub's runner, with what would let it back.
    pub local_only: Option<String>,
    /// Whether NVDA runs it for its reference speech.
    pub reference: Reference,
    /// Which reader it launches, until the old app is deleted.
    pub reader: Reader,
    /// Whether the reader starts before the body, or as its first step.
    pub start: Start,
    /// Its fixtures, in the order they run.
    pub fixtures: Vec<Fixture>,
    /// Its steps, of which there is at least one.
    pub steps: Vec<Step>,
    /// The fact of the reader's own run checked after the last step, if
    /// any.
    pub check: Option<Check>,
}

/// Whether NVDA runs a scenario for its reference speech.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reference {
    /// It does: `reference nvda`, the default.
    Nvda,
    /// It does not, for this reason: `reference none <reason>`.
    None(String),
}

/// Which reader a scenario launches, until the old app is deleted
/// (`docs/design/live-focus.md`, step 7): one value per scenario, so no
/// scenario runs on both unless a tool is asked to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reader {
    /// The old app, `verbatim.exe`: the default.
    OldApp,
    /// The rewrite, started by its guardian: `reader rewrite`.
    Rewrite,
}

/// When the reader starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// Before the body, as every run starts it: the default.
    BeforeBody,
    /// As the body's first step, `start-reader`, which `start body` asks
    /// for.
    InBody,
}

/// A fact of the reader's own run that is not speech, checked once the
/// last step has ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// `check exit-code <code>`: the reader's process exited with this
    /// code, which the check waits for.
    ExitCode(i32),
}

impl Check {
    fn parse(line: &str) -> Result<Self, String> {
        match head(line) {
            ("exit-code", code) => code
                .parse()
                .map(Self::ExitCode)
                .map_err(|error| format!("{code:?} is no exit code: {error}")),
            _ => Err(format!("{line:?} is no fact the runner checks")),
        }
    }
}

impl fmt::Display for Check {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExitCode(code) => write!(formatter, "check exit-code {code}"),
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
    /// A shell at its prompt in Windows Terminal.
    WindowsTerminal,
    /// File Explorer on a folder of empty files named as those in this
    /// folder beside the scenario.
    ExplorerFolder(String),
    /// mockapp over UI Automation in one of its scripted modes, whose
    /// fixture file the files' check reads ([`crate::mockapp::Tree`]).
    Mockapp(Mode),
}

impl Fixture {
    /// Its name, which `front` takes.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Notepad(_) => "notepad",
            Self::TextBox(_) => "text-box",
            Self::WindowsTerminal => "windows-terminal",
            Self::ExplorerFolder(_) => "explorer-folder",
            Self::Mockapp(_) => "mockapp",
        }
    }

    fn parse(written: &str) -> Result<Self, String> {
        let (name, argument) = head(written);
        let argument = argument
            .split_once('=')
            .filter(|(_, value)| !value.is_empty());
        let shown = |value: &str| {
            Ok::<_, String>(if value.starts_with('"') {
                Text::Inline(text::read(value)?)
            } else {
                Text::File(value.to_owned())
            })
        };
        match (name, argument) {
            ("notepad", Some(("text", value))) => shown(value).map(Self::Notepad),
            ("text-box", Some(("text", value))) => shown(value).map(Self::TextBox),
            ("explorer-folder", Some(("files", folder))) => {
                Ok(Self::ExplorerFolder(folder.to_owned()))
            }
            ("mockapp", Some(("mode", mode))) => Mode::parse(mode).map(Self::Mockapp),
            _ if written == "windows-terminal" => Ok(Self::WindowsTerminal),
            _ => Err(format!("{written:?} is no fixture with its argument")),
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

    /// How many keys it has.
    #[must_use]
    pub fn count(&self) -> usize {
        self.0.split('+').count()
    }

    /// Whether it is a reader gesture, with the reader's modifier, which
    /// the reader's hook takes so that no application receives it.
    #[must_use]
    pub fn is_gesture(&self) -> bool {
        self.0.split('+').any(|key| key == "verbatim")
    }
}

/// One thing a step does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// `press`: the combinations, back to back.
    Press(Vec<Keys>),
    /// `hold`: a key held until its auto-repeat has pressed it this many
    /// times.
    Hold(Keys, u32),
    /// `type`.
    Type(String),
    /// `front`: brings the named fixture's window forward, as its taskbar
    /// button does.
    Front(&'static str),
    /// `close`: closes the application in front.
    Close,
    /// `start-reader`: starts the reader, as a run's start does, in a
    /// `start body` scenario.
    StartReader,
    /// `quit-reader`: quits the reader through its control plane.
    QuitReader,
}

impl Action {
    fn parse(line: &str, fixtures: &[Fixture]) -> Result<Self, String> {
        let (verb, rest) = head(line);
        match verb {
            "press" => {
                let keys = rest.split(' ').map(Keys::parse);
                keys.collect::<Result<_, _>>().map(Self::Press)
            }
            "hold" => {
                let (key, times) = head(rest);
                let keys = Keys::parse(key)?;
                match times.parse() {
                    Ok(times) if times > 1 && keys.count() == 1 => Ok(Self::Hold(keys, times)),
                    _ => Err(format!("{rest:?} is not one key and how often it repeats")),
                }
            }
            "type" => text::read(rest).map(Self::Type),
            "front" => fixtures
                .iter()
                .map(Fixture::name)
                .find(|name| *name == rest)
                .map(Self::Front)
                .ok_or_else(|| format!("no fixture opens {rest:?}")),
            "close" if rest.is_empty() => Ok(Self::Close),
            "start-reader" if rest.is_empty() => Ok(Self::StartReader),
            "quit-reader" if rest.is_empty() => Ok(Self::QuitReader),
            _ => Err(format!("{line:?} is no step")),
        }
    }

    /// Its verb.
    #[must_use]
    pub fn verb(&self) -> &'static str {
        match self {
            Self::Press(_) => "press",
            Self::Hold(..) => "hold",
            Self::Type(_) => "type",
            Self::Front(_) => "front",
            Self::Close => "close",
            Self::StartReader => "start-reader",
            Self::QuitReader => "quit-reader",
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.verb())?;
        match self {
            Self::Press(keys) => keys
                .iter()
                .try_for_each(|keys| write!(formatter, " {}", keys.0)),
            Self::Hold(keys, times) => write!(formatter, " {} {times}", keys.0),
            Self::Type(typed) => write!(formatter, " {}", text::write(typed)),
            Self::Front(fixture) => write!(formatter, " {fixture}"),
            Self::Close | Self::StartReader | Self::QuitReader => Ok(()),
        }
    }
}

/// What shows that the application has done what a step caused, read by the
/// agent whichever reader runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Evidence {
    /// `caret`: the focused text's caret is at this character offset.
    Caret(u32),
    /// `focus`: the element with the focus has this name.
    Focus(String),
    /// `last-line`: the last line the terminal in front shows that is not
    /// blank.
    LastLine(String),
    /// `handled`: the agent can read nothing of what changes, so the
    /// reader's report that it handled the step's input; after
    /// `start-reader`, which sends no input, its readiness and its idle
    /// report.
    Handled,
    /// `exit`: the reader's process has exited.
    Exit,
}

impl Evidence {
    fn parse(line: &str) -> Result<Self, String> {
        let (kind, rest) = head(line);
        match kind {
            "caret" => rest
                .parse()
                .ok()
                .filter(|_| !rest.starts_with('+'))
                .map(Self::Caret)
                .ok_or_else(|| format!("{rest:?} is not a caret offset")),
            "focus" => text::read(rest).map(Self::Focus),
            "last-line" => text::read(rest).map(Self::LastLine),
            "handled" if rest.is_empty() => Ok(Self::Handled),
            "exit" if rest.is_empty() => Ok(Self::Exit),
            _ => Err(format!("{line:?} is no evidence")),
        }
    }

    /// Its kind.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Caret(_) => "caret",
            Self::Focus(_) => "focus",
            Self::LastLine(_) => "last-line",
            Self::Handled => "handled",
            Self::Exit => "exit",
        }
    }
}

impl fmt::Display for Evidence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = self.kind();
        match self {
            Self::Caret(offset) => write!(formatter, "{kind} {offset}"),
            Self::Focus(text) | Self::LastLine(text) => {
                write!(formatter, "{kind} {}", text::write(text))
            }
            Self::Handled | Self::Exit => formatter.write_str(kind),
        }
    }
}

/// A step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// Its number, from 1.
    pub n: u32,
    /// What it does.
    pub action: Action,
    /// What it does next, each once the reader speaks of the one before.
    pub then: Vec<Action>,
    /// What ends it.
    pub until: Evidence,
}

impl Step {
    /// All it does, in order.
    pub fn actions(&self) -> impl Iterator<Item = &Action> {
        std::iter::once(&self.action).chain(&self.then)
    }

    /// All it does, as the recording's markers and the speech files hold it.
    fn words(&self) -> String {
        let actions: Vec<_> = self.actions().map(ToString::to_string).collect();
        actions.join(", then ")
    }

    /// Its marker in a recording, its input sent at `t`.
    #[must_use]
    pub fn marker(&self, t: WorldTime) -> format::Step {
        let words = self.words();
        let (action, target) = head(&words);
        format::Step {
            t,
            n: self.n,
            part: Part::Body,
            action: action.to_owned(),
            target: target.to_owned(),
            until: Some(self.until.to_string()),
        }
    }

    /// Its heading in a speech file.
    #[must_use]
    pub fn heading(&self) -> String {
        format!("step {}: {}", self.n, self.words())
    }
}

impl Scenario {
    /// Parses the scenario `name` from its file's `text`.
    ///
    /// # Errors
    ///
    /// Returns an error naming the line that makes it no valid scenario.
    pub fn parse(name: &str, text: &str) -> Result<Self, String> {
        let mut scenario = Self {
            name: name.to_owned(),
            parity: Vec::new(),
            local_only: None,
            reference: Reference::Nvda,
            reader: Reader::OldApp,
            start: Start::BeforeBody,
            fixtures: Vec::new(),
            steps: Vec::new(),
            check: None,
        };
        let mut lines = (1..)
            .zip(text.lines().map(str::trim_end))
            .filter(|(_, line)| !line.is_empty() && !line.starts_with('#'));
        let at = |number: u32| move |error: String| format!("line {number}: {error}");
        for (number, line) in lines.by_ref().take_while(|(_, line)| *line != "body") {
            scenario.header(line).map_err(at(number))?;
        }
        while let Some((number, line)) = lines.next() {
            if let ("check", fact) = head(line) {
                scenario.check = Some(Check::parse(fact).map_err(at(number))?);
                if let Some((number, _)) = lines.next() {
                    return Err(at(number)("nothing comes after the check".to_owned()));
                }
                break;
            }
            let parse = |line| Action::parse(line, &scenario.fixtures);
            let action = parse(line).map_err(at(number))?;
            let mut then = Vec::new();
            let until = loop {
                let below = lines
                    .next()
                    .and_then(|(number, line)| Some((number, line.strip_prefix(' ')?.trim_start())))
                    .ok_or_else(|| at(number)("the step has no until".to_owned()))?;
                match (below.0, head(below.1)) {
                    (number, ("then", next)) => then.push(parse(next).map_err(at(number))?),
                    (number, ("until", until)) => {
                        break Evidence::parse(until).map_err(at(number))?;
                    }
                    (number, _) => return Err(at(number)("this is no then or until".to_owned())),
                }
            };
            scenario.steps.push(Step {
                n: u32::try_from(scenario.steps.len().saturating_add(1))
                    .map_err(|error| error.to_string())?,
                action,
                then,
                until,
            });
        }
        if scenario.steps.is_empty() {
            return Err("there is no body step".to_owned());
        }
        scenario.closes_no_notepad()?;
        scenario.focuses_no_item_by_front()?;
        scenario.starts_and_quits_in_its_place()?;
        Ok(scenario)
    }

    /// Refuses the reader's own verbs and evidence out of their place: a
    /// `start body` scenario's first step, and its only, is `start-reader`,
    /// which sends no input and so ends `until handled` alone; `quit-reader`
    /// is only in such a scenario, which has no NVDA run and opens at most
    /// one fixture, a text box, before the reader starts, in front for the
    /// reader to start on, since the text box is the one target whose
    /// startup speech is the same on every machine; and `until exit` ends
    /// only the last step.
    fn starts_and_quits_in_its_place(&self) -> Result<(), String> {
        let in_front_alone = matches!(self.fixtures.as_slice(), [] | [Fixture::TextBox(_)]);
        if self.start == Start::InBody && !in_front_alone {
            return Err(
                "a start body scenario opens at most one fixture, a text box, the one the reader starts on"
                    .to_owned(),
            );
        }
        if self.start == Start::InBody && self.reference == Reference::Nvda {
            return Err("NVDA's run starts NVDA before the body, so a start body scenario says reference none".to_owned());
        }
        let last = self.steps.len();
        for (index, step) in self.steps.iter().enumerate() {
            let first = index == 0;
            for (place, action) in step.actions().enumerate() {
                let starts = self.start == Start::InBody && first && place == 0;
                if (*action == Action::StartReader) != starts {
                    let why = if starts {
                        "a start body scenario's first step is start-reader"
                    } else {
                        "start-reader comes only first, in a start body scenario"
                    };
                    return Err(format!("{}: {why}", step.heading()));
                }
                if *action == Action::QuitReader && self.start != Start::InBody {
                    return Err(format!(
                        "{}: quit-reader comes only in a start body scenario",
                        step.heading()
                    ));
                }
            }
            let starting = step.action == Action::StartReader;
            if starting && (step.until != Evidence::Handled || !step.then.is_empty()) {
                return Err(format!(
                    "{}: start-reader sends no input, so it ends until handled alone",
                    step.heading()
                ));
            }
            if step.until == Evidence::Exit && index.saturating_add(1) != last {
                return Err(format!(
                    "{}: only the last step ends until exit",
                    step.heading()
                ));
            }
        }
        Ok(())
    }

    /// Refuses a step that closes Notepad, which can have tabs from its last
    /// session, so that what is said would depend on them.
    fn closes_no_notepad(&self) -> Result<(), String> {
        // The fixture opened last is in front.
        let mut front = self.fixtures.last().map(Fixture::name);
        for step in &self.steps {
            for action in step.actions() {
                match action {
                    Action::Front(fixture) => front = Some(fixture),
                    Action::Close if front == Some("notepad") => {
                        return Err(format!(
                            "{}: Notepad may show another of its tabs as one closes, and the reader would say that",
                            step.heading()
                        ));
                    }
                    Action::Close => front = None,
                    Action::Press(_)
                    | Action::Hold(..)
                    | Action::Type(_)
                    | Action::StartReader
                    | Action::QuitReader => {}
                }
            }
        }
        Ok(())
    }

    /// Refuses a step that waits for the focus File Explorer does not take:
    /// its window is minimized and restored to bring it forward, after which
    /// none of its items has the focus
    /// (`books/dev/src/how-to/troubleshooting.md`).
    fn focuses_no_item_by_front(&self) -> Result<(), String> {
        let waits = |step: &&Step| {
            step.actions().last() == Some(&Action::Front("explorer-folder"))
                && matches!(step.until, Evidence::Focus(_))
        };
        self.steps.iter().find(waits).map_or(Ok(()), |step| {
            Err(format!(
                "{}: no item of a folder brought forward has the focus; close the window in front of it instead",
                step.heading()
            ))
        })
    }

    fn header(&mut self, line: &str) -> Result<(), String> {
        let (field, rest) = head(line);
        if rest.is_empty() {
            return Err(format!("{line:?} says nothing after its first word"));
        }
        if field != "fixture" && !self.fixtures.is_empty() {
            return Err("fields come before fixtures".to_owned());
        }
        match field {
            "parity" => self.parity.push(rest.to_owned()),
            "local-only" if self.local_only.is_none() => self.local_only = Some(rest.to_owned()),
            "local-only" => return Err("this field comes once".to_owned()),
            "reference" if self.reference != Reference::Nvda => {
                return Err("this field comes once".to_owned());
            }
            "reference" => match head(rest) {
                ("nvda", "") => {}
                ("none", reason) if !reason.is_empty() => {
                    self.reference = Reference::None(reason.to_owned());
                }
                _ => return Err(format!("{rest:?} is not nvda or none with a reason")),
            },
            "reader" if self.reader != Reader::OldApp => {
                return Err("this field comes once".to_owned());
            }
            "reader" if rest == "rewrite" => self.reader = Reader::Rewrite,
            "reader" => return Err(format!("{rest:?} is no reader but rewrite")),
            "start" if rest == "body" && self.start == Start::BeforeBody => {
                self.start = Start::InBody;
            }
            "start" => return Err(format!("start {rest:?} is not start body, once")),
            "fixture" => {
                let fixture = Fixture::parse(rest)?;
                if self.fixtures.iter().any(|old| old.name() == fixture.name()) {
                    return Err("this fixture comes once".to_owned());
                }
                self.fixtures.push(fixture);
            }
            _ => return Err(format!("no field is named {field:?}")),
        }
        Ok(())
    }

    /// The speech files' headings.
    #[must_use]
    pub fn headings(&self) -> Vec<String> {
        self.steps.iter().map(Step::heading).collect()
    }

    /// The files beside the scenario its fixtures read.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.fixtures.iter().filter_map(|fixture| match fixture {
            Fixture::Notepad(Text::File(file))
            | Fixture::TextBox(Text::File(file))
            | Fixture::ExplorerFolder(file) => Some(file.as_str()),
            Fixture::Notepad(_)
            | Fixture::TextBox(_)
            | Fixture::WindowsTerminal
            | Fixture::Mockapp(_) => None,
        })
    }
}

/// `line`'s first word and the rest.
fn head(line: &str) -> (&str, &str) {
    line.split_once(' ').unwrap_or((line, ""))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: &str = r#"# A comment.
parity docs/parity/text.md#caret
parity docs/parity/review.md
local-only no Notepad there
fixture notepad text=words.txt
fixture text-box text="a b"
fixture explorer-folder files=folder
fixture windows-terminal
fixture mockapp mode=owned_dialog

body
type " a"
  until caret 2

press verbatim+t verbatim+t
  until handled
hold tab 3
  then front text-box
  then close
  until focus alpha
"#;

    #[test]
    fn a_scenario_holds_its_header_fixtures_and_steps() {
        let scenario = Scenario::parse("whole", WHOLE).expect("parses");
        assert_eq!(
            scenario.parity,
            ["docs/parity/text.md#caret", "docs/parity/review.md"]
        );
        assert_eq!(scenario.local_only.as_deref(), Some("no Notepad there"));
        assert_eq!(
            scenario.fixtures,
            [
                Fixture::Notepad(Text::File("words.txt".to_owned())),
                Fixture::TextBox(Text::Inline("a b".to_owned())),
                Fixture::ExplorerFolder("folder".to_owned()),
                Fixture::WindowsTerminal,
                Fixture::Mockapp(Mode::parse("owned_dialog").unwrap()),
            ]
        );
        assert_eq!(
            scenario.files().collect::<Vec<_>>(),
            ["words.txt", "folder"]
        );
        assert_eq!(
            scenario.headings(),
            [
                "step 1: type \" a\"",
                "step 2: press verbatim+t verbatim+t",
                "step 3: hold tab 3, then front text-box, then close",
            ]
        );
        assert_eq!(scenario.steps[0].until, Evidence::Caret(2));
        let Action::Press(keys) = &scenario.steps[1].action else {
            panic!("a double press");
        };
        assert_eq!(keys.len(), 2);
        assert_eq!(
            (keys[0].pressed().as_str(), keys[0].count()),
            ("insert+t", 2)
        );
        assert!(keys[0].is_gesture());
        assert!(!Keys::parse("control+v").unwrap().is_gesture());
        assert_eq!(
            scenario.steps[2].then,
            [Action::Front("text-box"), Action::Close]
        );
        let marker = scenario.steps[1].marker(WorldTime(5));
        assert_eq!(
            serde_json::to_string(&marker).expect("a line"),
            r#"{"t":5,"n":2,"part":"body","action":"press","target":"verbatim+t verbatim+t","until":"handled"}"#
        );
    }

    const MENU: &str = "reference none Verbatim's own menu
reader rewrite
start body

body
start-reader
  until handled
press verbatim+v
  until handled
quit-reader
  until exit
check exit-code 0
";

    #[test]
    fn a_scenario_of_the_readers_start_and_exit_holds_its_fields_verbs_and_check() {
        let scenario = Scenario::parse("menu", MENU).expect("parses");
        assert_eq!(
            scenario.reference,
            Reference::None("Verbatim's own menu".to_owned())
        );
        assert_eq!(scenario.reader, Reader::Rewrite);
        assert_eq!(scenario.start, Start::InBody);
        assert_eq!(scenario.steps[0].action, Action::StartReader);
        assert_eq!(scenario.steps[2].action, Action::QuitReader);
        assert_eq!(scenario.steps[2].until, Evidence::Exit);
        assert_eq!(scenario.check, Some(Check::ExitCode(0)));
        // A text box the reader starts on is its one fixture.
        let boxed = MENU.replace("start body\n", "start body\nfixture text-box text=\"a\"\n");
        let boxed = Scenario::parse("menu", &boxed).expect("parses");
        assert_eq!(
            boxed.fixtures,
            [Fixture::TextBox(Text::Inline("a".to_owned()))]
        );
        let plain = Scenario::parse("plain", "body\npress a\n  until handled").expect("parses");
        assert_eq!(
            (plain.reference, plain.reader, plain.start, plain.check),
            (Reference::Nvda, Reader::OldApp, Start::BeforeBody, None)
        );
    }

    #[test]
    fn the_readers_own_verbs_are_refused_out_of_their_place() {
        let refused = [
            (
                "reader old\nbody\npress a\n  until handled",
                "line 1: \"old\" is no reader but rewrite",
            ),
            (
                "reader rewrite\nreader rewrite",
                "line 2: this field comes once",
            ),
            (
                "reference none",
                "line 1: \"none\" is not nvda or none with a reason",
            ),
            (
                "reference maybe",
                "line 1: \"maybe\" is not nvda or none with a reason",
            ),
            (
                "start later",
                "line 1: start \"later\" is not start body, once",
            ),
            (
                "body\nstart-reader\n  until handled",
                "step 1: start-reader: start-reader comes only first, in a start body scenario",
            ),
            (
                "reference none r\nstart body\nbody\npress a\n  until handled",
                "step 1: press a: a start body scenario's first step is start-reader",
            ),
            (
                "reference none r\nstart body\nbody\nstart-reader\n  until handled\nstart-reader\n  until handled",
                "step 2: start-reader: start-reader comes only first, in a start body scenario",
            ),
            (
                "reference none r\nstart body\nfixture windows-terminal\nbody\nstart-reader\n  until handled",
                "a start body scenario opens at most one fixture, a text box, the one the reader starts on",
            ),
            (
                "reference none r\nstart body\nfixture text-box text=a\nfixture windows-terminal\nbody\nstart-reader\n  until handled",
                "a start body scenario opens at most one fixture, a text box, the one the reader starts on",
            ),
            (
                "start body\nbody\nstart-reader\n  until handled",
                "NVDA's run starts NVDA before the body, so a start body scenario says reference none",
            ),
            (
                "body\nquit-reader\n  until exit",
                "step 1: quit-reader: quit-reader comes only in a start body scenario",
            ),
            (
                "reference none r\nstart body\nbody\nstart-reader\n  until focus a",
                "step 1: start-reader: start-reader sends no input, so it ends until handled alone",
            ),
            (
                "body\npress a\n  until exit\npress b\n  until handled",
                "step 1: press a: only the last step ends until exit",
            ),
            (
                "body\npress a\n  until handled\ncheck toggled a",
                "line 4: \"toggled a\" is no fact the runner checks",
            ),
            (
                "body\npress a\n  until handled\ncheck exit-code 0\npress b",
                "line 5: nothing comes after the check",
            ),
        ];
        for (text, error) in refused {
            assert_eq!(Scenario::parse("x", text), Err(error.to_owned()), "{text}");
        }
    }

    #[test]
    fn every_evidence_reads_back_as_it_is_written() {
        for line in [
            "caret 3",
            "focus Items View",
            "last-line ready> echo a",
            "handled",
            "exit",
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
            ("body\npress a", "line 2: the step has no until"),
            (
                "body\npress a\nuntil handled",
                "line 2: the step has no until",
            ),
            (
                "body\npress f13x\n  until handled",
                "line 2: \"f13x\" is no key's name",
            ),
            (
                "fixture windows-terminal\nparity x",
                "line 2: fields come before fixtures",
            ),
            (
                "fixture notepad",
                "line 1: \"notepad\" is no fixture with its argument",
            ),
            (
                "local-only a\nlocal-only b",
                "line 2: this field comes once",
            ),
            ("body\nclose x", "line 2: \"close x\" is no step"),
            (
                "body\nhold shift+tab 3",
                "line 2: \"shift+tab 3\" is not one key and how often it repeats",
            ),
            (
                "body\nhold tab 1",
                "line 2: \"tab 1\" is not one key and how often it repeats",
            ),
            (
                "body\nfront notepad",
                "line 2: no fixture opens \"notepad\"",
            ),
            (
                "body\npress a\n  and press b",
                "line 3: this is no then or until",
            ),
            (
                "fixture windows-terminal\nfixture windows-terminal",
                "line 2: this fixture comes once",
            ),
            (
                "fixture windows-terminal\nfixture notepad text=a.txt\nbody\nclose\n  until handled",
                "step 1: close: Notepad may show another of its tabs as one closes, and the reader would say that",
            ),
            (
                "fixture explorer-folder files=items\nbody\npress a\n  then front explorer-folder\n  until focus b",
                "step 1: press a, then front explorer-folder: no item of a folder brought forward has the focus; close the window in front of it instead",
            ),
            (
                "body\npress a\n  until soon",
                "line 3: \"soon\" is no evidence",
            ),
            (
                "body\npress a\n  until caret +1",
                "line 3: \"+1\" is not a caret offset",
            ),
        ];
        for (text, error) in refused {
            assert_eq!(Scenario::parse("x", text), Err(error.to_owned()), "{text}");
        }
    }
}
