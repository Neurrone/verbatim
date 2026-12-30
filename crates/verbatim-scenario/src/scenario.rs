//! The scenario file: one statement per line, parsed once into [`Scenario`], which
//! holds only a scenario the runner can drive.

mod action;
mod application;
mod awaited;
mod key;
mod reload;
mod saved;
mod settings_file;

use std::fmt;

use verbatim_config::Theme;
use verbatim_config::themes::is_valid_theme_id;
use verbatim_input::keys::vk_from_name;

pub use action::{Action, CoreFault, Fault, ReaderCrash, Reload};
pub use application::{Application, Playlist};
pub use awaited::AwaitedWindow;
pub use key::Key;
pub use saved::Saved;
pub use settings_file::SettingsFile;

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
    /// Whether the reader starts before the body, or as its first step.
    pub start: Start,
    /// The theme Verbatim runs with, the folder of this name beside it: `theme
    /// <name>`; none for the default theme.
    pub theme: Option<String>,
    /// The settings the readers start with that are not a run's own: `setting
    /// <path> <value>`, by Verbatim's name and value, which NVDA is given by its
    /// own.
    pub settings: Vec<Saved>,
    /// The settings file the reader finds: `settings-file`.
    pub settings_file: SettingsFile,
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
    /// `check traced`: the trace of the last thing said is in the listener's
    /// lines, Core's and the latency record, once the run's logs are
    /// collected.
    Traced,
    /// `check dump`: the run, traced on a small ring instead of recorded, is
    /// dumped through the control plane's `DumpRecorder` once the last step
    /// has ended, and the dump replays from Core's checkpoints saying what
    /// the run said (`books/dev/src/explanation/design/dumps.md`, "Replaying a
    /// dump"). The reader must still run then, so no step ends `until exit`.
    Dump,
}

impl Check {
    fn parse(line: &str) -> Result<Self, String> {
        match head(line) {
            ("exit-code", code) => code
                .parse()
                .map(Self::ExitCode)
                .map_err(|error| format!("{code:?} is no exit code: {error}")),
            ("traced", "") => Ok(Self::Traced),
            ("dump", "") => Ok(Self::Dump),
            _ => Err(format!("{line:?} is no fact the runner checks")),
        }
    }
}

impl fmt::Display for Check {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExitCode(code) => write!(formatter, "check exit-code {code}"),
            Self::Traced => formatter.write_str("check traced"),
            Self::Dump => formatter.write_str("check dump"),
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
    /// Windows' File Explorer Options, a dialog of classic controls, which no
    /// step may confirm, so that it changes no setting.
    FolderOptions,
    /// A browser on a page, with a profile of the run's own.
    WebPage {
        /// The browser, which the scenario always names.
        browser: Browser,
        /// The page's file, beside the scenario, which refers to no other:
        /// it alone is copied to where Edge reads it.
        page: String,
        /// The accessible name of the element the page gives the focus as it
        /// loads.
        focus: String,
    },
    /// A program that is no part of Windows, the release the harness pins, with
    /// settings of the run's own.
    Application(Application),
}

/// A browser that a [`Fixture::WebPage`] opens its page in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Browser {
    /// Microsoft Edge: `edge`.
    Edge,
}

impl Browser {
    fn parse(written: &str) -> Result<Self, String> {
        match written {
            "edge" => Ok(Self::Edge),
            _ => Err(format!(
                "{written:?} is no browser a web-page opens in; today there is edge"
            )),
        }
    }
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
            Self::FolderOptions => "folder-options",
            Self::WebPage { .. } => "web-page",
            Self::Application(_) => "application",
        }
    }

    fn parse(written: &str) -> Result<Self, String> {
        let (name, rest) = head(written);
        let argument = rest.split_once('=').filter(|(_, value)| !value.is_empty());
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
            ("web-page", _) => Self::web_page(written),
            ("application", _) => Application::parse(rest).map(Self::Application),
            _ if written == "windows-terminal" => Ok(Self::WindowsTerminal),
            _ if written == "folder-options" => Ok(Self::FolderOptions),
            _ => Err(format!("{written:?} is no fixture with its argument")),
        }
    }

    fn web_page(written: &str) -> Result<Self, String> {
        let parts = written
            .strip_prefix("web-page browser=")
            .and_then(|rest| rest.split_once(" page="))
            .and_then(|(browser, rest)| Some((browser, rest.split_once(" focus=")?)))
            .filter(|(_, (page, focus))| !page.is_empty() && !focus.is_empty());
        let Some((browser, (page, focus))) = parts else {
            return Err(format!(
                "{written:?} is not web-page browser=<browser> page=<file> focus=<name>, the name of what the page gives the focus"
            ));
        };
        Ok(Self::WebPage {
            browser: Browser::parse(browser)?,
            page: page.to_owned(),
            focus: focus.to_owned(),
        })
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

    /// Whether it is Shift alone, which pauses speech and resumes it.
    fn is_pause(&self) -> bool {
        self.0 == "shift"
    }

    /// Whether it moves an edit's caret: an arrow, Home, End, Page Up or
    /// Page Down, with at most Control and Shift held.
    #[must_use]
    pub fn is_caret_key(&self) -> bool {
        let mut keys = self.0.rsplit('+');
        let moves = keys.next().is_some_and(|key| {
            matches!(
                key,
                "leftarrow"
                    | "rightarrow"
                    | "uparrow"
                    | "downarrow"
                    | "home"
                    | "end"
                    | "pageup"
                    | "pagedown"
            )
        });
        moves && keys.all(|key| matches!(key, "control" | "shift"))
    }

    /// Whether it is a reader gesture, with the reader's modifier, which
    /// the reader's hook takes so that no application receives it.
    #[must_use]
    pub fn is_gesture(&self) -> bool {
        self.0.split('+').any(|key| key == "verbatim")
    }

    /// Whether it is Alt+Tab, which Windows takes to bring the window before
    /// this one to the front, so that no application receives it.
    #[must_use]
    pub fn switches_windows(&self) -> bool {
        self.0 == "alt+tab"
    }
}

/// What shows that what a step caused is done: read by the agent, from the
/// application whichever reader runs, or from the settings file; or else told
/// by the reader.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Evidence {
    /// `caret`: the focused text's caret is at this character offset.
    Caret(u32),
    /// `focus`: the element with the focus has this name.
    Focus(String),
    /// `last-line`: the last line the terminal in front shows that is not
    /// blank.
    LastLine(String),
    /// `saved`: Verbatim's settings file has this setting at this value, which
    /// it had not as the step began.
    Saved(Saved),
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
            "saved" => Saved::parse(rest).map(Self::Saved),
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
            Self::Saved(_) => "saved",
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
            Self::Saved(saved) => write!(formatter, "{kind} {saved}"),
            Self::Handled | Self::Exit => formatter.write_str(kind),
        }
    }
}

/// What of the reader's a step's next action waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum After {
    /// Nothing, since no reader says anything of it (`Action::is_silent`), or the
    /// next action, an `await-front`, waits by itself.
    AtOnce,
    /// It has begun to speak: its speech is queued.
    Speech,
    /// Its speech has begun to play, for a Shift that is to pause it.
    Playing,
    /// Its speech is paused, or with `false` resumed, by the Shift before.
    Paused(bool),
}

/// A step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// Its number, from 1.
    pub n: u32,
    /// What it does.
    pub action: Action,
    /// What it does next, each once the reader has done something of the one
    /// before ([`Step::then_after`]).
    pub then: Vec<Action>,
    /// What ends it.
    pub until: Evidence,
}

impl Step {
    /// All it does, in order.
    pub fn actions(&self) -> impl Iterator<Item = &Action> {
        std::iter::once(&self.action).chain(&self.then)
    }

    /// Its `then` actions in order, each with what it waits for. Each Shift
    /// alone in a row of them turns the pause over.
    pub fn then_after(&self) -> impl Iterator<Item = (After, &Action)> {
        let mut paused = None;
        self.actions().zip(&self.then).map(move |(before, next)| {
            paused = before.is_pause().then(|| !paused.unwrap_or(false));
            let after = match paused {
                None if before.is_silent() || matches!(next, Action::AwaitFront(_)) => {
                    After::AtOnce
                }
                Some(paused) => After::Paused(paused),
                None if next.is_pause() => After::Playing,
                None => After::Speech,
            };
            (after, next)
        })
    }

    /// Which step it is, as its heading begins.
    #[must_use]
    pub fn name(&self) -> String {
        format!("step {}", self.n)
    }

    /// All it does, as the speech files hold it.
    #[must_use]
    pub fn words(&self) -> String {
        let actions: Vec<_> = self.actions().map(ToString::to_string).collect();
        actions.join(", then ")
    }

    /// Its heading in a speech file.
    #[must_use]
    pub fn heading(&self) -> String {
        format!("{}: {}", self.name(), self.words())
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
            start: Start::BeforeBody,
            theme: None,
            settings: Vec::new(),
            settings_file: SettingsFile::Own,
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
        if scenario.theme.is_some() && scenario.reference == Reference::Nvda {
            return Err(
                "NVDA has no themes, so a scenario with a theme says reference none".to_owned(),
            );
        }
        if scenario.reference == Reference::Nvda
            && let Some(why) = scenario.settings.iter().find_map(|set| set.nvda().err())
        {
            return Err(format!("{why}, so its scenario says reference none"));
        }
        scenario.finds_its_settings_file()?;
        scenario.closes_no_notepad()?;
        scenario.starts_and_quits_in_its_place()?;
        scenario.caret_keys_wait_for_the_caret()?;
        scenario.faults_in_their_place()?;
        scenario.hangs_in_their_place()?;
        scenario.reloads_in_their_place()?;
        scenario.applies_nothing()?;
        scenario.keys_down_come_up()?;
        Ok(scenario)
    }

    /// Refuses a `settings-file` in a scenario NVDA runs, whose settings are in a
    /// file of its own.
    fn finds_its_settings_file(&self) -> Result<(), String> {
        if self.settings_file != SettingsFile::Own && self.reference == Reference::Nvda {
            return Err("NVDA has a settings file of its own, so a scenario with a settings-file says reference none".to_owned());
        }
        Ok(())
    }

    /// Refuses the reader's own verbs and evidence out of their place: a
    /// `start body` scenario's first step, and its only, is `start-reader`,
    /// which sends no input and so ends `until handled` alone; such a scenario
    /// has no NVDA run and opens at most
    /// one fixture, a text box, before the reader starts, in front for the
    /// reader to start on, since the text box is the one target whose
    /// startup speech is the same on every machine; `quit-reader` is only in a
    /// scenario with no NVDA run; and `until exit` ends only the last step.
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
                if *action == Action::QuitReader && self.reference == Reference::Nvda {
                    return Err(format!(
                        "{}: Verbatim is quit through its own control plane, so a scenario that quits it says reference none",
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
            // NVDA writes its settings when it exits or is asked to
            // (`nvda/source/config/__init__.py`, `saveOnExit`), not as one changes.
            if matches!(step.until, Evidence::Saved(_)) && self.reference == Reference::Nvda {
                return Err(format!(
                    "{}: NVDA saves no setting as it changes, so a scenario with a step until saved says reference none",
                    step.heading()
                ));
            }
            if step.until == Evidence::Exit && self.check == Some(Check::Dump) {
                return Err(format!(
                    "{}: check dump asks the running reader for its dump, so no step ends until exit",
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

    /// Refuses `until handled`, and `until saved`, on a step that only moves a text's caret, in
    /// a scenario whose input goes to its fixtures: its evidence is the
    /// caret, which the agent reads, and a step that cannot read it fails
    /// rather than ending on the reader's report, because a measurement
    /// once ended on that report over a text the agent could no longer
    /// read (2026-12-19). A key that moves nothing waits for the caret
    /// where it is. A program held still answers the agent nothing.
    fn caret_keys_wait_for_the_caret(&self) -> Result<(), String> {
        if self.start == Start::InBody {
            return Ok(());
        }
        let mut front = self.fixtures.last();
        let mut hung = None;
        for step in &self.steps {
            for action in step.actions() {
                if let Action::Hang(fixture) = action {
                    hung = Some(*fixture);
                } else if matches!(action, Action::Recover(_)) {
                    hung = None;
                }
            }
            let in_text = matches!(front, Some(Fixture::Notepad(_) | Fixture::TextBox(_)))
                && front.map(Fixture::name) != hung;
            let caret_keys = match step.action.heard_or_not() {
                Action::Press(keys) => keys.iter().all(Keys::is_caret_key),
                Action::Hold(key, _) => key.is_caret_key(),
                Action::KeyDown(_)
                | Action::KeyUp(_)
                | Action::Type(_)
                | Action::Front(_)
                | Action::AwaitFront(_)
                | Action::Close
                | Action::Hang(_)
                | Action::Recover(_)
                | Action::StartReader
                | Action::QuitReader
                | Action::Unheard(_)
                | Action::Fault(_)
                | Action::Reload(_) => false,
            };
            let readers = matches!(step.until, Evidence::Handled | Evidence::Saved(_));
            if in_text && caret_keys && step.then.is_empty() && readers {
                return Err(format!(
                    "{}: a caret key's step waits until caret, the agent's evidence, not until {}",
                    step.heading(),
                    step.until
                ));
            }
            for action in step.actions().map(Action::heard_or_not) {
                match action {
                    Action::Front(name) | Action::Hang(name) => {
                        front = self.fixtures.iter().find(|fixture| fixture.name() == *name);
                    }
                    Action::Close | Action::AwaitFront(_) => front = None,
                    Action::Press(_)
                    | Action::Hold(..)
                    | Action::KeyDown(_)
                    | Action::KeyUp(_)
                    | Action::Type(_)
                    | Action::Recover(_)
                    | Action::StartReader
                    | Action::QuitReader
                    | Action::Unheard(_)
                    | Action::Fault(_)
                    | Action::Reload(_) => {}
                }
            }
        }
        Ok(())
    }

    /// Refuses a `hang` that no later step ends with `recover`, of another
    /// program than the text box's, which alone runs for one scenario and has
    /// one process, or in a scenario NVDA runs too, since only Verbatim's own
    /// listener can be held still until the program hangs.
    fn hangs_in_their_place(&self) -> Result<(), String> {
        let mut hung = false;
        for step in &self.steps {
            for action in step.actions() {
                let (hangs, fixture) = match action {
                    Action::Hang(fixture) => (true, *fixture),
                    Action::Recover(fixture) => (false, *fixture),
                    Action::Press(_)
                    | Action::Hold(..)
                    | Action::KeyDown(_)
                    | Action::KeyUp(_)
                    | Action::Type(_)
                    | Action::Front(_)
                    | Action::AwaitFront(_)
                    | Action::Close
                    | Action::StartReader
                    | Action::QuitReader
                    | Action::Fault(_)
                    | Action::Reload(_)
                    | Action::Unheard(_) => continue,
                };
                let why = if fixture != "text-box" || hangs == hung {
                    "only the text box hangs, until a later step's recover"
                } else if *action != step.action || (!hangs && !step.then.is_empty()) {
                    "a hang is a step's first action, and a recover its only one"
                } else if hangs != matches!(step.until, Evidence::Caret(_)) {
                    "a hang waits until caret before the program hangs, and its recover until handled"
                } else if self.reference == Reference::Nvda {
                    "Verbatim's own listener is held still for a hang, so its scenario says reference none"
                } else {
                    hung = hangs;
                    continue;
                };
                return Err(format!("{}: {why}", step.heading()));
            }
        }
        if hung {
            return Err("the text box hangs and never recovers".to_owned());
        }
        Ok(())
    }

    /// Refuses Space or Enter in File Explorer Options but on a control whose
    /// focus the step before waited for by name, since either would apply the
    /// person's settings if it met another button: it did once, where one more
    /// Tab than meant led to Apply (2026-12-25).
    fn applies_nothing(&self) -> Result<(), String> {
        let opens = matches!(self.fixtures.last(), Some(Fixture::FolderOptions));
        let mut named = false;
        for step in &self.steps {
            let activates = |keys: &Keys| ["space", "enter"].iter().any(|key| keys.0.contains(key));
            let pressed = step.actions().any(|action| match action {
                Action::Press(keys) => keys.iter().any(activates),
                Action::Hold(key, _) => activates(key),
                Action::KeyDown(key) => activates(key.alone()),
                Action::KeyUp(_)
                | Action::Type(_)
                | Action::Front(_)
                | Action::AwaitFront(_)
                | Action::Close
                | Action::Hang(_)
                | Action::Recover(_)
                | Action::StartReader
                | Action::QuitReader
                | Action::Fault(_)
                | Action::Reload(_)
                | Action::Unheard(_) => false,
            });
            if opens && pressed && !named {
                return Err(format!(
                    "{}: Space and Enter in File Explorer Options come after a step until focus",
                    step.heading()
                ));
            }
            // A control that Space changed keeps the focus.
            named = matches!(step.until, Evidence::Focus(_)) || (named && pressed);
        }
        Ok(())
    }

    /// Refuses a `fault` out of its place: a step's only action, ending
    /// `until handled`, which for a fault is its replacement's readiness
    /// and Core's idle report, since the fault sends no input and changes
    /// nothing the agent reads; in a scenario that says `reference none`,
    /// since NVDA has no counterpart of Verbatim's own processes; and
    /// before the reader's
    /// start or after its quit nowhere, so in a scenario that starts the
    /// reader before the body and opens a fixture, whose window the focus
    /// spoken again is in. Such a scenario neither starts the
    /// reader in its body ([`Scenario::starts_and_quits_in_its_place`]) nor
    /// quits it,
    /// so the restart's generations count from one launch. The same holds of an
    /// `unheard` step, which crashes the listener, but that it ends on the
    /// agent's evidence, since no reader hears what it does.
    fn faults_in_their_place(&self) -> Result<(), String> {
        let faulted = |action: &Action| matches!(action, Action::Fault(_) | Action::Unheard(_));
        let quits = |step: &Step| step.actions().any(|action| *action == Action::QuitReader);
        if self.steps.iter().any(|step| faulted(&step.action))
            && let Some(step) = self.steps.iter().find(|step| quits(step))
        {
            return Err(format!(
                "{}: a fault's scenario does not quit the reader",
                step.heading()
            ));
        }
        for step in &self.steps {
            if step.then.iter().any(faulted) {
                return Err(format!(
                    "{}: a fault is a step's only action",
                    step.heading()
                ));
            }
            if !faulted(&step.action) {
                continue;
            }
            let unheard = matches!(step.action, Action::Unheard(_));
            let readers = matches!(step.until, Evidence::Handled | Evidence::Saved(_));
            if unheard && (!step.then.is_empty() || readers) {
                return Err(format!(
                    "{}: no reader hears an unheard step, so it ends alone, on the agent's evidence",
                    step.heading()
                ));
            }
            if !unheard && (!step.then.is_empty() || step.until != Evidence::Handled) {
                return Err(format!(
                    "{}: a fault sends no input, so it ends until handled alone",
                    step.heading()
                ));
            }
            if self.reference == Reference::Nvda {
                return Err(format!(
                    "{}: NVDA has no counterpart of Verbatim's own processes, so a fault's scenario says reference none",
                    step.heading()
                ));
            }
            if self.start == Start::InBody || self.fixtures.is_empty() {
                return Err(format!(
                    "{}: a fault's scenario starts the reader before the body and opens a fixture, whose focus is spoken again",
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
            for action in step.actions().map(Action::heard_or_not) {
                match action {
                    Action::Front(fixture) | Action::Hang(fixture) => front = Some(fixture),
                    Action::Close if front == Some("notepad") => {
                        return Err(format!(
                            "{}: Notepad may show another of its tabs as one closes, and the reader would say that",
                            step.heading()
                        ));
                    }
                    Action::Close | Action::AwaitFront(_) => front = None,
                    Action::Press(_)
                    | Action::Hold(..)
                    | Action::KeyDown(_)
                    | Action::KeyUp(_)
                    | Action::Type(_)
                    | Action::Recover(_)
                    | Action::StartReader
                    | Action::QuitReader
                    | Action::Unheard(_)
                    | Action::Fault(_)
                    | Action::Reload(_) => {}
                }
            }
        }
        Ok(())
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
            "start" if rest == "body" && self.start == Start::BeforeBody => {
                self.start = Start::InBody;
            }
            "start" => return Err(format!("start {rest:?} is not start body, once")),
            "theme" if self.theme.is_some() => return Err("this field comes once".to_owned()),
            "theme" if rest == Theme::DEFAULT_ID || !is_valid_theme_id(rest) => {
                return Err(format!("{rest:?} is not the name of a theme beside it"));
            }
            "theme" => self.theme = Some(rest.to_owned()),
            "setting" => {
                let set = Saved::parse(rest)?;
                if set.path() == "theme.id" {
                    return Err("a theme is named by the field theme".to_owned());
                }
                if self.settings.iter().any(|old| old.path() == set.path()) {
                    return Err("this setting comes once".to_owned());
                }
                self.settings.push(set);
            }
            "settings-file" if self.settings_file != SettingsFile::Own => {
                return Err("this field comes once".to_owned());
            }
            "settings-file" => self.settings_file = SettingsFile::parse(rest)?,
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

    /// The application it opens, if any: such a scenario is in no run of the
    /// whole suite, only in GitHub's `applications` job and where it is named.
    #[must_use]
    pub fn application(&self) -> Option<&Application> {
        self.fixtures.iter().find_map(|fixture| match fixture {
            Fixture::Application(application) => Some(application),
            Fixture::Notepad(_)
            | Fixture::TextBox(_)
            | Fixture::WindowsTerminal
            | Fixture::ExplorerFolder(_)
            | Fixture::FolderOptions
            | Fixture::WebPage { .. } => None,
        })
    }

    /// Whether every run of the whole suite on GitHub has it.
    #[must_use]
    pub fn in_suite(&self) -> bool {
        self.local_only.is_none() && self.application().is_none()
    }

    /// The files beside the scenario that its fixtures and reloads read.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        let rules = self.steps.iter().filter_map(|step| {
            if let Action::Reload(reload) = &step.action {
                Some(reload.file.as_str())
            } else {
                None
            }
        });
        let fixtures = self.fixtures.iter().filter_map(|fixture| match fixture {
            Fixture::Notepad(Text::File(file))
            | Fixture::TextBox(Text::File(file))
            | Fixture::ExplorerFolder(file)
            | Fixture::WebPage { page: file, .. } => Some(file.as_str()),
            Fixture::Notepad(_)
            | Fixture::TextBox(_)
            | Fixture::WindowsTerminal
            | Fixture::FolderOptions
            | Fixture::Application(_) => None,
        });
        fixtures.chain(rules)
    }
}

/// `line`'s first word and the rest.
fn head(line: &str) -> (&str, &str) {
    line.split_once(' ').unwrap_or((line, ""))
}

#[cfg(test)]
mod tests;
