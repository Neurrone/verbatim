//! Commands: what a key press runs, found as the key arrives, in Core's
//! thread, against the focus committed then (ADR 0003, "Keys and commands";
//! ADR 0007, "The rewrite", "How the source is organized"). Each feature lists
//! its commands, and [`resolve`] walks NVDA's layers in NVDA's order
//! (`scriptHandler.py` 161 to 211), checking the user's map at each layer
//! before the layer's own bindings (53 to 81). A
//! command's scope carries the function that makes its job, which takes the
//! press, so a control's command is bound at the press to the control it
//! matched.

mod binding;

use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use verbatim_input::{DecisionConfig, GestureMap, HookRules, KeyUse};
use verbatim_model::{GestureId, KeyboardLayout};
use verbatim_protocol::peer::Time;
use verbatim_settings::Settings as SettingsFile;

use super::msaa_events::MayFlush;
use crate::control_behaviours::behaviours::{Composed, Is};
use crate::core::{Core, NotSend};
use crate::features::{self, CommandName};
use crate::machinery::cx::Cx;
use crate::machinery::focus::{AncestorNode, FocusHandle};
use crate::machinery::jobs::failure::GaveUp;
use crate::machinery::jobs::queue::{Entry, Running};
use crate::machinery::reducer::started::About;
use crate::machinery::saved::{self, Held};

#[cfg(test)]
pub(crate) use binding::resolve_in;
pub use binding::{Chord, Emulated, Layer, Remap, RemapTo, UserMap, resolve, unmapped};

/// A command: its name, where it applies with the job it makes there, the
/// gestures that run it, and how the machinery treats it.
#[derive(Debug)]
pub struct Command {
    /// Its name, by which the user's map names it and presses are counted.
    name: CommandName,
    /// Where it applies, and the job it makes there.
    scope: Scope,
    /// Its gestures, by the keyboard layouts they belong to.
    gestures: Gestures,
    /// How the machinery treats it.
    flags: Flags,
}

/// A command's gestures, each as
/// [`GestureId::as_str`](verbatim_model::GestureId::as_str) gives it.
#[derive(Debug)]
struct Gestures {
    /// Those of every layout: NVDA's `kb:`.
    every: &'static [&'static str],
    /// Those of the desktop layout alone: NVDA's `kb(desktop):`.
    desktop: &'static [&'static str],
    /// Those of the laptop layout alone: NVDA's `kb(laptop):`.
    laptop: &'static [&'static str],
}

/// The command named `name`: a feature's, or the fixture's, by which a
/// press's command is restored.
pub(crate) fn named(name: CommandName) -> Option<&'static Command> {
    let commands = features::COMMANDS.iter().flat_map(|layer| layer.iter());
    #[cfg(any(test, feature = "sim"))]
    let commands = commands.chain(std::iter::once(&FIXTURE));
    commands.into_iter().find(|command| command.name == name)
}

impl Command {
    /// The command `name`, which applies as `scope` says, run by `gestures`
    /// in every keyboard layout, each as [`GestureId::as_str`](verbatim_model::GestureId::as_str) gives it, and
    /// treated as `flags` say.
    #[must_use]
    pub const fn new(
        name: CommandName,
        scope: Scope,
        gestures: &'static [&'static str],
        flags: Flags,
    ) -> Self {
        Self {
            name,
            scope,
            gestures: Gestures {
                every: gestures,
                desktop: &[],
                laptop: &[],
            },
            flags,
        }
    }

    /// This command, run by `desktop` too in the desktop layout alone, and by
    /// `laptop` in the laptop layout alone.
    #[must_use]
    pub const fn by_layout(
        self,
        desktop: &'static [&'static str],
        laptop: &'static [&'static str],
    ) -> Self {
        Self {
            gestures: Gestures {
                every: self.gestures.every,
                desktop,
                laptop,
            },
            ..self
        }
    }

    /// What the hook does with its gestures' keys: swallows those of a command
    /// that applies everywhere, and passes the others as its scope says.
    #[must_use]
    pub const fn at_hook(&self) -> KeyUse {
        match &self.scope {
            Scope::Global(..) | Scope::Profiles(..) => KeyUse::Swallowed,
            Scope::Focus(_, passes, _) | Scope::FocusOrAncestor(_, passes, _) => match passes {
                KeyPasses::Held => KeyUse::Held,
                KeyPasses::HeldOnly => KeyUse::HeldOnly,
                KeyPasses::Observed => KeyUse::Observed,
            },
        }
    }

    /// Its gestures in the keyboard layout `settings` choose, each as
    /// [`GestureId::as_str`](verbatim_model::GestureId::as_str) gives it. The
    /// hook's table and [`resolve`] both read them here, so a key the hook
    /// takes for a command in one layout runs it.
    pub fn gestures(&self, settings: &SettingsFile) -> impl Iterator<Item = &'static str> {
        let of_layout = match settings.per_profile.keyboard.layout {
            KeyboardLayout::Desktop => self.gestures.desktop,
            KeyboardLayout::Laptop => self.gestures.laptop,
        };
        self.gestures.every.iter().chain(of_layout).copied()
    }
}

#[cfg(test)]
impl Command {
    /// Its name.
    pub(crate) const fn name(&self) -> CommandName {
        self.name
    }

    /// The layer it is found at.
    pub(crate) const fn layer(&self) -> Layer {
        match &self.scope {
            Scope::Global(..) => Layer::Global,
            Scope::Profiles(..) => Layer::Profiles,
            Scope::Focus(is, ..) | Scope::FocusOrAncestor(is, ..) => Layer::Behaviour(*is),
        }
    }
}

/// What the hook judges keys by, whole, as `settings` say: the one place it is made,
/// so that what Core does with a key and what the hook does come of one file.
#[must_use]
pub fn hook_rules(settings: &SettingsFile) -> HookRules {
    let (keyboard, modifier) = (
        &settings.per_profile.keyboard,
        &settings.per_profile.verbatim_keys,
    );
    HookRules {
        config: DecisionConfig {
            keys: modifier.keys.in_layout(keyboard.layout),
            share_modifier: modifier.share_modifier,
            multi_press_timeout: keyboard.multi_press_timeout(),
            interrupt_for_characters: keyboard.speech_interrupt_for_characters,
            interrupt_for_enter: keyboard.speech_interrupt_for_enter,
        },
        gestures: hook_gestures(settings),
    }
}

/// The hook's gestures: every command's in the keyboard layout `settings`
/// choose, with the use the command gives it, so that the hook acts on no key
/// Core has no command for. Tests over every command check, in each layout,
/// that each gesture parses and has one use, and that none means two commands.
fn hook_gestures(settings: &SettingsFile) -> GestureMap {
    let commands = features::COMMANDS.iter().flat_map(|layer| layer.iter());
    let gestures = commands.flat_map(|command| {
        let parsed = command.gestures(settings).map(GestureId::parse);
        parsed.flatten().map(|gesture| (gesture, command.at_hook()))
    });
    gestures.collect()
}

/// The commands `gesture` runs in any keyboard layout, by name, for a report.
#[must_use]
pub fn run_by(gesture: &str) -> Vec<CommandName> {
    let commands = features::COMMANDS.iter().flat_map(|layer| layer.iter());
    let run = commands.filter(|command| {
        let Gestures {
            every,
            desktop,
            laptop,
        } = &command.gestures;
        [every, desktop, laptop]
            .iter()
            .any(|gestures| gestures.contains(&gesture))
    });
    run.map(|command| command.name).collect()
}

/// Where a command applies, and the job it makes there. `None` says "not
/// here", and resolution goes on to the command's next binding or the next
/// layer, each with a press of its own, since a press names its command.
// TODO(port): the focus's document (`Document`, `scriptHandler.py` 129 to
// 144) with browse mode, and the modules' layers with the extension host.
#[derive(Debug)]
pub enum Scope {
    /// Everywhere: `globalCommands.py`'s. What it is called in logs, and
    /// what it runs.
    Global(&'static str, Script),
    /// The focus, when it has this behaviour.
    Focus(
        Is,
        KeyPasses,
        fn(&OnFocus<'_>, Pressed) -> Option<features::Job>,
    ),
    /// The focus or, failing that, its nearest ancestor with this behaviour:
    /// NVDA's `canPropagate` (`scriptHandler.py` 147 to 158).
    FocusOrAncestor(
        Is,
        KeyPasses,
        fn(&OnAncestry<'_>, Pressed) -> Option<features::Job>,
    ),
    /// A profile's activation (`globalCommands.py` 5652), said as a global
    /// command's.
    Profiles(&'static str, Script),
}

/// What the hook does with the key of a command that applies to some controls
/// only: every [`KeyUse`] but [`KeyUse::Swallowed`], which takes the key from
/// the application before Core knows whether the command applies.
///
/// So a command of the focus whose key must never reach the application has no
/// value here: swallowed by its gesture alone, the key would be taken from every
/// other control too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPasses {
    /// [`KeyUse::Held`].
    Held,
    /// [`KeyUse::HeldOnly`].
    HeldOnly,
    /// [`KeyUse::Observed`].
    Observed,
}

/// What a command bound to no control runs, with its press.
pub type Script = fn(Cx, Pressed) -> Running;

/// The committed focus, as a command scoped to one of its behaviours sees it.
#[derive(Debug)]
pub struct OnFocus<'a> {
    /// The focus.
    focus: FocusHandle,
    /// Its behaviours, with their facts.
    composed: &'a Composed,
}

/// The focus or one of its ancestors, as a command that propagates sees it.
#[derive(Debug)]
pub struct OnAncestry<'a> {
    /// Which.
    at: AncestryNode,
    /// Its behaviours, with their facts.
    composed: &'a Composed,
}

impl OnFocus<'_> {
    /// The focus.
    #[must_use]
    pub const fn focus(&self) -> &FocusHandle {
        &self.focus
    }

    /// Its behaviours, with their facts.
    #[must_use]
    pub const fn composed(&self) -> &Composed {
        self.composed
    }
}

impl OnAncestry<'_> {
    /// Which control of the ancestry.
    #[must_use]
    pub const fn at(&self) -> &AncestryNode {
        &self.at
    }

    /// Its behaviours, with their facts.
    #[must_use]
    pub const fn composed(&self) -> &Composed {
        self.composed
    }
}

/// A control of the focus ancestry.
#[derive(Debug)]
pub enum AncestryNode {
    /// The focus.
    Focus(FocusHandle),
    /// An ancestor.
    Ancestor(AncestorNode),
}

/// How the machinery treats a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flags {
    /// Whether say-all goes on after it: `resumeSayAllMode`.
    say_all: AfterSayAll,
    /// Whether it speaks in on-demand speech mode: `speakOnDemand`.
    on_demand: OnDemand,
    /// What it does while input help is on: `bypassInputHelp`.
    input_help: InputHelp,
    /// Whether it runs in sleep mode: `allowInSleepMode`.
    sleep: InSleep,
    /// Whether it runs on the lock screen: `getSafeScripts`.
    lock_screen: Locked,
}

impl Flags {
    /// What a command is unless it says otherwise, as NVDA's script
    /// decorator's defaults.
    pub const DEFAULT: Self = Self {
        say_all: AfterSayAll::Stays,
        on_demand: OnDemand::Silent,
        input_help: InputHelp::Described,
        sleep: InSleep::Passes,
        lock_screen: Locked::Refused,
    };

    /// These flags, but say-all goes on after the command when it read in
    /// `mode` at the press.
    #[must_use]
    pub const fn resumes_say_all(self, mode: SayAllMode) -> Self {
        Self {
            say_all: AfterSayAll::Resumes(mode),
            ..self
        }
    }

    /// These flags, but the command speaks in on-demand speech mode.
    #[must_use]
    pub const fn speaks_on_demand(self) -> Self {
        Self {
            on_demand: OnDemand::Speaks,
            ..self
        }
    }

    /// These flags, but the command runs while input help is on.
    #[must_use]
    pub const fn runs_in_input_help(self) -> Self {
        Self {
            input_help: InputHelp::Runs,
            ..self
        }
    }

    /// These flags, but the command runs in sleep mode.
    #[must_use]
    pub const fn runs_in_sleep(self) -> Self {
        Self {
            sleep: InSleep::Runs,
            ..self
        }
    }

    /// These flags, but the command runs on the lock screen.
    #[must_use]
    pub const fn safe_on_lock_screen(self) -> Self {
        Self {
            lock_screen: Locked::Safe,
            ..self
        }
    }
}

/// Whether say-all goes on after a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterSayAll {
    /// It does not.
    Stays,
    /// It does, if it was reading in this mode at the press.
    Resumes(SayAllMode),
}

/// What say-all reads by: `sayAll.CURSOR`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SayAllMode {
    /// The caret.
    Caret,
    /// The review cursor.
    Review,
}

/// Whether a command speaks in on-demand speech mode.
// TODO(port): read by on-demand speech mode, when it is built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnDemand {
    /// It does not.
    Silent,
    /// It does.
    Speaks,
}

/// What a command does while input help is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputHelp {
    /// It is described, not run.
    Described,
    /// It runs.
    Runs,
}

/// Whether a command runs in sleep mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InSleep {
    /// It does not, and the key goes to the program.
    Passes,
    /// It does.
    Runs,
}

/// Whether a command runs on the lock screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locked {
    /// It does not.
    Refused,
    /// It does: one of NVDA's safe scripts.
    Safe,
}

/// Whether say-all was reading as the key was pressed, a stamp of the press
/// (async rule 8): NVDA's `wasInSayAll`, with the mode it read in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SayAllAtPress {
    /// It was not.
    NotRunning,
    /// It was, in this mode.
    Running(SayAllMode),
}

/// A press bound to a command, as the command's job holds it: the proof that
/// a job is a command's, which shows the [`MayFlush`] a drain's flush asks
/// for. Only the machinery makes one, and it is not `Clone`. It has no
/// serde of its own: Core's save writes it and its restore makes it,
/// through [`Held`], which nothing outside the crate can name.
#[derive(Debug)]
pub struct Pressed {
    command: &'static Command,
    say_all: SayAllAtPress,
}

/// A press's saved form: its command by name.
#[derive(serde::Serialize, serde::Deserialize)]
struct SavedPress {
    command: CommandName,
    say_all: SayAllAtPress,
}

/// A press saved only in Core's save and restored only in its restore,
/// with the command of its name.
impl Held for Pressed {
    fn save<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        saved::saving()?;
        let saved = SavedPress {
            command: self.command.name,
            say_all: self.say_all,
        };
        saved.serialize(serializer)
    }

    fn restore<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let SavedPress { command, say_all } = SavedPress::deserialize(deserializer)?;
        saved::restoring()?;
        let command = named(command)
            .ok_or_else(|| serde::de::Error::custom(format!("no command {command:?}")))?;
        Ok(Self { command, say_all })
    }
}

/// A press of a command bound to no control, with what it runs: the one job of
/// every global command and profile. It is saved as its press alone, and
/// restored with what the command of that name runs, or refused.
#[derive(Debug)]
pub struct Unbound {
    press: Pressed,
    name: &'static str,
    script: Script,
}

impl Unbound {
    /// The job of `press`, `None` for a command bound to a control.
    pub(crate) fn of(press: Pressed) -> Option<Self> {
        match press.command.scope {
            Scope::Global(name, script) | Scope::Profiles(name, script) => Some(Self {
                press,
                name,
                script,
            }),
            Scope::Focus(..) | Scope::FocusOrAncestor(..) => None,
        }
    }
}

impl Held for Unbound {
    fn save<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.press.save(serializer)
    }

    fn restore<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let press = Pressed::restore(deserializer)?;
        let command = press.command();
        Self::of(press)
            .ok_or_else(|| serde::de::Error::custom(format!("{command:?} is bound to a control")))
    }
}

/// The one [`MayFlush`] a command's job shows.
static MAY_FLUSH: MayFlush = MayFlush::new();

impl Pressed {
    /// That its job may run what waits in the queue
    /// ([`Drain::Flush`](super::msaa_events::Drain::Flush)).
    #[must_use]
    pub const fn may_flush(&self) -> &'static MayFlush {
        &MAY_FLUSH
    }

    /// The command it runs.
    #[must_use]
    pub const fn command(&self) -> CommandName {
        self.command.name
    }

    /// Whether say-all goes on once the command ends, NVDA's
    /// `willSayAllResume` (`scriptHandler.py` 256 to 261), so a command
    /// leaves say-all to speak, with skim reading as `skim`, the
    /// `AllowSkimReadingInSayAll` setting read where this is asked.
    #[must_use]
    pub const fn will_say_all_resume(&self, skim: SkimReading) -> bool {
        resumes(self.command.flags.say_all, self.say_all, skim).is_some()
    }

    /// A press of a command no feature has, for a test or a replay,
    /// whose job runs what is pending.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub const fn fixture() -> Self {
        Self {
            command: &FIXTURE,
            say_all: SayAllAtPress::NotRunning,
        }
    }

    /// A press of `command` with say-all as `say_all` was at the press, for
    /// a test.
    #[cfg(test)]
    pub(crate) const fn stamped(command: &'static Command, say_all: SayAllAtPress) -> Self {
        Self { command, say_all }
    }
}

/// The command of [`Pressed::fixture`].
#[cfg(any(test, feature = "sim"))]
static FIXTURE: Command = Command {
    name: CommandName::Probe(0),
    scope: Scope::Global("fixture", |_cx, _press| Box::pin(async { Ok(()) })),
    gestures: Gestures {
        every: &[],
        desktop: &[],
        laptop: &[],
    },
    flags: Flags::DEFAULT,
};

/// Whether say-all goes on after a command that moves the caret:
/// `AllowSkimReadingInSayAll`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SkimReading {
    /// It does not.
    Off,
    /// It does.
    On,
}

/// The mode say-all goes on in after a command that `after` says of, when it
/// read as `at_press` at the press and skim reading is as `skim`:
/// `willSayAllResume` (`scriptHandler.py` 256 to 261), which compares the
/// command's mode with say-all's last.
#[must_use]
pub const fn resumes(
    after: AfterSayAll,
    at_press: SayAllAtPress,
    skim: SkimReading,
) -> Option<SayAllMode> {
    let mode = match after {
        AfterSayAll::Stays => return None,
        AfterSayAll::Resumes(mode) => mode,
    };
    let read = match at_press {
        SayAllAtPress::NotRunning => return None,
        SayAllAtPress::Running(read) => read,
    };
    match skim {
        SkimReading::Off => None,
        SkimReading::On => {
            match (mode, read) {
                (SayAllMode::Caret, SayAllMode::Caret)
                | (SayAllMode::Review, SayAllMode::Review) => Some(mode),
                (SayAllMode::Caret, SayAllMode::Review)
                | (SayAllMode::Review, SayAllMode::Caret) => None,
            }
        }
    }
}

/// What a press comes to.
#[derive(Debug)]
#[must_use]
pub enum Resolved {
    /// This command's job runs, in turn.
    Runs(features::Job),
    /// No command runs, and the key goes to the program.
    Refused(Refused),
}

/// What becomes of a press that runs no command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The key goes to the program, and the last command run is forgotten in
    /// turn, so that the next press is not counted as a repeat
    /// (`inputCore.py` 648 to 654).
    Unbound,
    /// The key goes to the program and nothing is forgotten: a modifier key
    /// (629 to 630), or sleep mode (564 to 569).
    Passes,
    /// Input help is on: the press is described, and nothing runs (621 to
    /// 624).
    // TODO(port): input help's report, with the input-help command.
    Described,
}

/// The state that decides whether a found command may run: the lock screen,
/// sleep mode and input help.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gate {
    /// The session's lock state.
    session: Session,
    /// The focus's program's sleep mode.
    sleep: Sleep,
    /// Whether input help is on.
    input_help: Help,
}

impl Gate {
    /// The gate of a session in `session`, a program in `sleep` and input
    /// help as `input_help` is.
    #[must_use]
    pub const fn new(session: Session, sleep: Sleep, input_help: Help) -> Self {
        Self {
            session,
            sleep,
            input_help,
        }
    }

    /// The state now.
    // TODO(port): the lock state Core is told with the secure desktop's
    // build (ADR 0003, "The secure desktop and the lock state"), the
    // application's sleep mode with its record, and input help with its
    // command. None is built, so no session is locked, no program sleeps and
    // input help is off.
    const NOW: Self = Self {
        session: Session::Unlocked,
        sleep: Sleep::Awake,
        input_help: Help::Off,
    };
}

/// The session's lock state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Session {
    /// Unlocked.
    Unlocked,
    /// On the lock screen.
    Locked,
}

/// A program's sleep mode, NVDA's `sleepMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sleep {
    /// It does not sleep.
    Awake,
    /// It sleeps: only a command that runs in sleep mode runs.
    Asleep,
    /// It sleeps fully: nothing runs (`SLEEP_FULL`).
    Full,
}

/// Whether input help is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Help {
    /// It is off.
    Off,
    /// It is on.
    On,
}

/// Whether a command found with `flags` runs, in NVDA's order: the lock
/// screen refuses all but the safe scripts as the script is found, which
/// leaves the press with none (`scriptHandler.py` 97 to 101); sleep mode
/// passes the key (`inputCore.py` 564 to 569); and input help describes it
/// (621 to 624, 670).
///
/// # Errors
///
/// What becomes of the press when the command does not run.
pub const fn may_run(flags: Flags, gate: Gate) -> Result<(), Refused> {
    if matches!(gate.session, Session::Locked) && matches!(flags.lock_screen, Locked::Refused) {
        return Err(unbound(gate));
    }
    match (gate.sleep, flags.sleep) {
        (Sleep::Full, _) | (Sleep::Asleep, InSleep::Passes) => return Err(Refused::Passes),
        (Sleep::Asleep, InSleep::Runs) | (Sleep::Awake, _) => {}
    }
    match (gate.input_help, flags.input_help) {
        (Help::On, InputHelp::Described) => Err(Refused::Described),
        (Help::On, InputHelp::Runs) | (Help::Off, _) => Ok(()),
    }
}

/// What becomes of a press for which no command was found, in the same
/// order: sleep mode passes the key, input help describes it, and otherwise
/// it is unbound.
#[must_use]
pub const fn unbound(gate: Gate) -> Refused {
    match (gate.sleep, gate.input_help) {
        (Sleep::Asleep | Sleep::Full, _) => Refused::Passes,
        (Sleep::Awake, Help::On) => Refused::Described,
        (Sleep::Awake, Help::Off) => Refused::Unbound,
    }
}

/// Whether say-all reads now, by its record: for a key's arrival, the
/// settings' hold and its profile's trigger.
pub(crate) const fn say_all_reads(core: &Core) -> SayAllAtPress {
    core.features.say_all.reads()
}

/// The press count: how many times the last command run was run again,
/// each within the multi-press timeout of the one before
/// (`scriptHandler.py` 283 to 291, 304 to 311). Only the machinery writes
/// it, as a command's entry starts and as a press that ran no command comes
/// to its turn.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Presses {
    tally: Tally,
    _not_send: NotSend,
}

/// The last command run.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
enum Tally {
    /// None, or it was forgotten.
    #[default]
    None,
    /// This one, last run at `at`, run again `repeats` times.
    Last {
        command: CommandName,
        at: Time,
        repeats: u32,
    },
}

impl Presses {
    /// How many times the command running was run again before it, each
    /// within `timeout` of the one before, as of `now`: 0 for the first
    /// press, and once the timeout has passed (`getLastScriptRepeatCount`).
    /// [`Core::press_count`] asks it with the setting.
    #[must_use]
    pub fn count(&self, now: Time, timeout: Duration) -> u32 {
        match self.tally {
            Tally::Last { at, repeats, .. } if !past(at, now, timeout) => repeats,
            Tally::Last { .. } | Tally::None => 0,
        }
    }

    /// A command's entry starts at `now`, counted again within `timeout`:
    /// `None` for a job that is no command's, a key's emulation, which NVDA
    /// makes a new script of at each press, so it is never repeated.
    pub(crate) fn started(&mut self, command: Option<CommandName>, now: Time, timeout: Duration) {
        let repeats = match (&self.tally, command) {
            (
                Tally::Last {
                    command: last,
                    at,
                    repeats,
                },
                Some(command),
            ) if *last == command && !past(*at, now, timeout) => repeats.saturating_add(1),
            _ => 0,
        };
        self.tally = match command {
            Some(command) => Tally::Last {
                command,
                at: now,
                repeats,
            },
            None => Tally::None,
        };
    }

    /// A press that ran no command came to its turn.
    pub(crate) fn forget(&mut self) {
        self.tally = Tally::None;
    }
}

/// Whether `timeout` has passed between `at` and `now`.
fn past(at: Time, now: Time, timeout: Duration) -> bool {
    let timeout = u64::try_from(timeout.as_micros()).unwrap_or(u64::MAX);
    now.0.saturating_sub(at.0) > timeout
}

/// The machinery's jobs for a press.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub enum Job {
    /// A command bound to no control, which runs its script.
    Runs(#[serde(with = "crate::machinery::saved::held")] Unbound),
    /// A press that ran no command: forgets the last command run, as NVDA's
    /// `clearLastScript` (`inputCore.py` 650 to 654).
    Forget,
    /// A user's map entry's emulation (`scriptHandler.py` 40 to 48): its
    /// gesture is resolved at the job's turn and what it resolves to
    /// queued, or its chord sent when it resolves to no command, as NVDA's
    /// `emulateGesture` (`inputCore.py` 767 to 781).
    Emulate(Emulated),
    /// A key's cut of speech, queued ahead of its press's job, as NVDA queues
    /// `speech.cancelSpeech` (`inputCore.py` 584 to 603): it stops say-all,
    /// as `cancelSpeech` does (`speech/speech.py` 217 to 222), and sends no
    /// cut, since the shell has cut speech as the key arrived.
    Cut,
}

impl Job {
    /// The command whose press it is, `None` for the machinery's own.
    pub(crate) const fn command(&self) -> Option<CommandName> {
        match self {
            Self::Runs(unbound) => Some(unbound.press.command()),
            Self::Forget | Self::Emulate(_) | Self::Cut => None,
        }
    }
}

impl From<Job> for features::Job {
    fn from(job: Job) -> Self {
        Self::Commands(job)
    }
}

impl Entry for Job {
    fn name(&self) -> &'static str {
        match self {
            Self::Runs(unbound) => unbound.name,
            Self::Forget => "forget",
            Self::Emulate(_) => "emulate",
            Self::Cut => "cut",
        }
    }

    fn about(&self) -> About {
        About::NOTHING
    }

    fn run(self, mut cx: Cx) -> Running {
        Box::pin(async move {
            match self {
                Self::Runs(unbound) => (unbound.script)(cx, unbound.press).await?,
                Self::Forget => cx.change(|core| core.presses.forget()),
                Self::Emulate(emulated) => cx.emulate(&emulated)?,
                Self::Cut => cx.change(|core| core.features.say_all.stop()),
            }
            Ok::<(), GaveUp>(())
        })
    }
}

#[cfg(test)]
mod names {
    use super::{FIXTURE, features};

    /// A press is restored by the first command with its name, so no two
    /// commands share one.
    #[test]
    fn no_two_commands_share_a_name() {
        let commands = features::COMMANDS.iter().flat_map(|layer| layer.iter());
        let names: Vec<_> = commands
            .chain(std::iter::once(&FIXTURE))
            .map(|command| command.name)
            .collect();
        for (at, name) in names.iter().enumerate() {
            let again = names[at + 1..].iter().find(|other| *other == name);
            assert_eq!(again, None, "{name:?} names two commands");
        }
    }
}
