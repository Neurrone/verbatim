//! Commands: what a key press runs, found as the key arrives, in Core's
//! thread, against the focus committed then (ADR 0003, "Keys and commands";
//! `docs/design/rewrite/design.md`, "Keys and commands"). Each feature lists
//! its commands, and [`resolve`] walks NVDA's layers in NVDA's order
//! (`scriptHandler.py` 161 to 211), checking the user's map at each layer
//! before the layer's own bindings (53 to 81; Dickson, 2026-12-05). A
//! command's scope carries the function that makes its job, which takes the
//! press, so a control's command is bound at the press to the control it
//! matched (Dickson, 2026-11-13).

use std::time::Duration;

use verbatim_model::GestureId;
use verbatim_model::stroke::Modifier;
use verbatim_protocol::peer::Time;

use super::cx::Cx;
use super::drain::MayFlush;
use super::failure::GaveUp;
use super::focus::{AncestorNode, FocusHandle};
use super::queue::{Entry, Running};
use crate::core::{Core, NotSend};
use crate::features::behaviours::{Composed, Is};
use crate::features::{self, CommandName};

/// A command: its name, where it applies with the job it makes there, the
/// gestures that run it, and how the machinery treats it.
#[derive(Debug)]
pub struct Command {
    /// Its name, by which the user's map names it and presses are counted.
    name: CommandName,
    /// Where it applies, and the job it makes there.
    scope: Scope,
    /// Its gestures, each as [`GestureId::as_str`] gives it.
    gestures: &'static [&'static str],
    /// How the machinery treats it.
    flags: Flags,
}

impl Command {
    /// The command `name`, which applies as `scope` says, run by `gestures`,
    /// each as [`GestureId::as_str`] gives it, and treated as `flags` say.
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
            gestures,
            flags,
        }
    }

    /// Its gestures, each as [`GestureId::as_str`] gives it.
    #[must_use]
    pub const fn gestures(&self) -> &'static [&'static str] {
        self.gestures
    }
}

/// Where a command applies, and the job it makes there. `None` says "not
/// here", and resolution goes on to the command's next binding or the next
/// layer, each with a press of its own, since a press names its command.
// TODO(port): the focus's document (`Document`, `scriptHandler.py` 129 to
// 144) with browse mode, and the modules' layers with the extension host.
#[derive(Debug)]
pub enum Scope {
    /// Everywhere: `globalCommands.py`'s.
    Global(fn(Pressed) -> features::Job),
    /// The focus, when it has this behaviour.
    Focus(Is, fn(&OnFocus<'_>, Pressed) -> Option<features::Job>),
    /// The focus or, failing that, its nearest ancestor with this behaviour:
    /// NVDA's `canPropagate` (`scriptHandler.py` 147 to 158).
    FocusOrAncestor(Is, fn(&OnLine<'_>, Pressed) -> Option<features::Job>),
    /// A profile's activation (`globalCommands.py` 5652).
    Profiles(fn(Pressed) -> features::Job),
}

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
pub struct OnLine<'a> {
    /// Which.
    at: LineNode,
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

impl OnLine<'_> {
    /// Which control of the line.
    #[must_use]
    pub const fn at(&self) -> &LineNode {
        &self.at
    }

    /// Its behaviours, with their facts.
    #[must_use]
    pub const fn composed(&self) -> &Composed {
        self.composed
    }
}

/// A control of the focus line.
#[derive(Debug)]
pub enum LineNode {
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SayAllAtPress {
    /// It was not.
    NotRunning,
    /// It was, in this mode.
    Running(SayAllMode),
}

/// A press bound to a command, as the command's job holds it: the proof that
/// a job is a command's, which shows the [`MayFlush`] a drain's flush asks
/// for. Only the machinery makes one, and it is not `Clone`.
#[derive(Debug)]
pub struct Pressed {
    command: &'static Command,
    say_all: SayAllAtPress,
}

/// The one [`MayFlush`] a command's job shows.
static MAY_FLUSH: MayFlush = MayFlush::new();

impl Pressed {
    /// That its job may run what waits in the queue
    /// ([`Drain::Flush`](super::drain::Drain::Flush)).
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
    scope: Scope::Global(|_press| features::Job::Commands(Job::Forget)),
    gestures: &[],
    flags: Flags::DEFAULT,
};

/// Whether say-all goes on after a command that moves the caret:
/// `AllowSkimReadingInSayAll`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// What a user's map says of a gesture at one layer: NVDA's `gestures.ini`
/// entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remap {
    /// The gesture.
    gesture: GestureId,
    /// The layer it applies at.
    layer: Layer,
    /// What the gesture does there.
    to: RemapTo,
}

impl Remap {
    /// The entry that `gesture` does `to` at `layer`.
    #[must_use]
    pub const fn new(gesture: GestureId, layer: Layer, to: RemapTo) -> Self {
        Self { gesture, layer, to }
    }
}

/// The layer a user's map entry applies at: NVDA's class of the entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    /// A control with this behaviour, the focus or an ancestor.
    Behaviour(Is),
    /// The profiles' activation.
    Profiles,
    /// The global commands.
    Global,
}

/// What a gesture does at a layer, by the user's map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemapTo {
    /// It runs this command, if the layer holds it; at an ancestor, only
    /// if the command propagates. A layer that does not hold it goes on to
    /// its next entry (`scriptHandler.py` 72 to 75).
    Command(CommandName),
    /// It runs nothing at this layer, and resolution goes on to the next.
    Unbound,
    /// It emulates this key (`kb:`), at any layer but an ancestor, where the
    /// emulation does not propagate and the layer runs nothing
    /// (`scriptHandler.py` 69 to 71, 147 to 158).
    Emulates(Emulated),
}

/// A key a user's map entry emulates: its gesture, which is resolved again
/// as the emulation runs, and the chord sent when that resolves to no
/// command (`inputCore.py` 767 to 781). Both are parsed from the entry's one
/// name at the settings file's boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Emulated {
    gesture: GestureId,
    chord: Chord,
}

impl Emulated {
    /// The emulation of `gesture`, whose key is `chord`.
    #[must_use]
    pub const fn new(gesture: GestureId, chord: Chord) -> Self {
        Self { gesture, chord }
    }

    /// The gesture emulated.
    #[must_use]
    pub const fn gesture(&self) -> &GestureId {
        &self.gesture
    }

    /// Its key.
    #[must_use]
    pub const fn chord(&self) -> &Chord {
        &self.chord
    }
}

/// A key with its modifiers, which Core sends the program through its key
/// line ([`Cx::press`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chord {
    /// The modifiers, pressed first and released after, in the order Shift,
    /// Control, Alt.
    modifiers: Vec<Modifier>,
    /// The virtual-key code.
    vk: u16,
    /// The hardware scan code.
    scan_code: u32,
    /// Whether it is an extended key.
    extended: bool,
}

impl Chord {
    /// The key `vk`, of `scan_code`, extended if `extended` is, with
    /// `modifiers`.
    #[must_use]
    pub const fn new(modifiers: Vec<Modifier>, vk: u16, scan_code: u32, extended: bool) -> Self {
        Self {
            modifiers,
            vk,
            scan_code,
            extended,
        }
    }

    /// The modifiers, in the order they are pressed.
    #[must_use]
    pub fn modifiers(&self) -> &[Modifier] {
        &self.modifiers
    }

    /// The virtual-key code.
    #[must_use]
    pub const fn vk(&self) -> u16 {
        self.vk
    }

    /// The hardware scan code.
    #[must_use]
    pub const fn scan_code(&self) -> u32 {
        self.scan_code
    }

    /// Whether it is an extended key.
    #[must_use]
    pub const fn extended(&self) -> bool {
        self.extended
    }
}

/// The user's map, in its order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserMap(Vec<Remap>);

impl UserMap {
    /// The map of `entries`, in their order.
    #[must_use]
    pub const fn new(entries: Vec<Remap>) -> Self {
        Self(entries)
    }
}

/// What a press of `gesture` runs, as it arrives: the features' commands,
/// checked at each layer against the user's map first.
// TODO(port): the user's map, read from the settings file once its format
// holds one (the configurability phase); until then no gesture is remapped.
pub fn resolve(core: &Core, gesture: &GestureId) -> Resolved {
    resolve_in(
        core,
        gesture,
        features::COMMANDS,
        &UserMap::default(),
        Gate::NOW,
    )
}

/// What becomes of a press of the key `vk` that the hook names no gesture
/// for, a key with no command anywhere: a modifier passes, as NVDA's
/// `isModifier` (`keyboardHandler.py` 477 to 489, 553 to 554;
/// `inputCore.py` 629 to 630), after input help has had it.
#[must_use]
pub const fn unmapped(vk: u16) -> Refused {
    match unbound(Gate::NOW) {
        Refused::Unbound if is_modifier_key(vk) => Refused::Passes,
        refused @ (Refused::Unbound | Refused::Passes | Refused::Described) => refused,
    }
}

/// Whether the key `vk` is a modifier: Shift, Control, Alt or Windows,
/// either side (`keyboardHandler.py` 477 to 489).
const fn is_modifier_key(vk: u16) -> bool {
    matches!(vk, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
}

/// What a press of `gesture` runs among `commands`, by `map` and `gate`.
pub(crate) fn resolve_in(
    core: &Core,
    gesture: &GestureId,
    commands: &'static [&'static [Command]],
    map: &UserMap,
    gate: Gate,
) -> Resolved {
    let found = find(core, gesture, commands, map, stamp(core));
    let admitted = match &found {
        Some(Found::Command(flags, _)) => may_run(*flags, gate),
        // An emulation is a script of NVDA's with no flag set.
        Some(Found::Emulates(_)) => may_run(Flags::DEFAULT, gate),
        None => match unbound(gate) {
            Refused::Unbound => Ok(()),
            refused @ (Refused::Passes | Refused::Described) => Err(refused),
        },
    };
    if let Err(refused) = admitted {
        return Resolved::Refused(refused);
    }
    // A modifier key runs nothing, after input help has had it
    // (`inputCore.py` 629 to 630).
    if is_modifier(gesture) {
        return Resolved::Refused(Refused::Passes);
    }
    match found {
        Some(Found::Command(_, job)) => Resolved::Runs(job),
        Some(Found::Emulates(emulated)) => Resolved::Runs(Job::Emulate(emulated).into()),
        None => Resolved::Refused(Refused::Unbound),
    }
}

/// Whether `gesture` is a modifier key's own, NVDA's `isModifier`
/// (`keyboardHandler.py` 477 to 489 and 553 to 554): every part of it names a
/// modifier, so its main key is one.
fn is_modifier(gesture: &GestureId) -> bool {
    const MODIFIERS: &[&str] = &[
        "alt",
        "control",
        "leftalt",
        "leftcontrol",
        "leftshift",
        "leftwindows",
        "rightalt",
        "rightcontrol",
        "rightshift",
        "rightwindows",
        "shift",
        "verbatim",
        "windows",
    ];
    match gesture.as_str().split_once(':') {
        Some(("kb", parts)) => parts.split('+').all(|part| MODIFIERS.contains(&part)),
        Some(_) | None => false,
    }
}

/// Whether say-all reads now, by its record: for a key's arrival, the
/// settings' hold and its profile's trigger.
pub(crate) const fn say_all_reads(core: &Core) -> SayAllAtPress {
    core.features.say_all.reads()
}

/// Whether say-all read as a key was pressed, NVDA's `wasInSayAll`
/// (`inputCore.py` 571 to 581): as a modifier pressed with the key found it,
/// whose own cut has stopped it since, or else as its record says.
fn stamp(core: &Core) -> SayAllAtPress {
    match core.keys.carried() {
        Some(mode) => SayAllAtPress::Running(mode),
        None => say_all_reads(core),
    }
}

/// What a press finds: a command, with its flags and job, or an
/// emulation.
enum Found {
    Command(Flags, features::Job),
    Emulates(Emulated),
}

/// One layer of the walk.
#[derive(Clone, Copy)]
enum At<'a> {
    Focus(&'a FocusHandle, &'a Composed),
    Ancestor(&'a AncestorNode, &'a Composed),
    Profiles,
    Global,
}

/// The first command or emulation found for `gesture`, layer by layer
/// (`scriptHandler.py` 161 to 211), each layer's user map entries first,
/// then its own bindings in source order. A press made for a command that
/// does not apply carries `say_all` on to the next.
fn find(
    core: &Core,
    gesture: &GestureId,
    commands: &'static [&'static [Command]],
    map: &UserMap,
    say_all: SayAllAtPress,
) -> Option<Found> {
    // TODO(port): global modules, the program's modules and the document,
    // which come before the focus.
    let line = core.focus().line_behaviours();
    let line = line.iter().map(|(node, composed)| match node {
        LineNode::Focus(focus) => At::Focus(focus, composed),
        LineNode::Ancestor(ancestor) => At::Ancestor(ancestor, composed),
    });
    let mut layers = line.chain([At::Profiles, At::Global]);
    layers.find_map(|at| layer(at, gesture, commands, map, say_all))
}

/// What `at` binds `gesture` to, a command or an emulation; `None` when it
/// binds nothing, or its user map entry unbinds the gesture there. As NVDA's
/// `_getObjScript` (`scriptHandler.py` 53 to 81), the first entry for this
/// layer that the layer holds decides, then the layer's own first command,
/// and at an ancestor a command or emulation that does not propagate leaves
/// the layer binding nothing (147 to 158).
fn layer(
    at: At<'_>,
    gesture: &GestureId,
    commands: &'static [&'static [Command]],
    map: &UserMap,
    say_all: SayAllAtPress,
) -> Option<Found> {
    let entries = map.0.iter().filter(|remap| &remap.gesture == gesture);
    for remap in entries.filter(|remap| at.is(remap.layer)) {
        match &remap.to {
            RemapTo::Unbound => return None,
            RemapTo::Emulates(emulated) => {
                return match at {
                    At::Ancestor(..) => None,
                    At::Focus(..) | At::Profiles | At::Global => {
                        Some(Found::Emulates(emulated.clone()))
                    }
                };
            }
            RemapTo::Command(name) => {
                let mut held = all(commands)
                    .filter(|command| command.name == *name && at.holds(command))
                    .peekable();
                if held.peek().is_some() {
                    return first_bound(at, held, say_all);
                }
            }
        }
    }
    let gesture = gesture.as_str();
    let own = all(commands).filter(|command| command.gestures.contains(&gesture));
    first_bound(at, own.filter(|command| at.holds(command)), say_all)
}

/// The job of the first of `held`, commands `at` holds, that serves there.
/// At an ancestor the first decides, as NVDA takes the object's script and
/// drops it unless it propagates (`scriptHandler.py` 147 to 158).
fn first_bound(
    at: At<'_>,
    held: impl Iterator<Item = &'static Command>,
    say_all: SayAllAtPress,
) -> Option<Found> {
    for command in held {
        if let (At::Ancestor(..), Scope::Focus(..)) = (at, &command.scope) {
            return None;
        }
        if let Some(found) = bind(at, command, say_all) {
            return Some(found);
        }
    }
    None
}

/// Every command, in source order.
fn all(commands: &'static [&'static [Command]]) -> impl Iterator<Item = &'static Command> {
    commands.iter().flat_map(|feature| feature.iter())
}

/// `command`'s job at `at`, `None` when it does not apply there.
fn bind(at: At<'_>, command: &'static Command, say_all: SayAllAtPress) -> Option<Found> {
    let press = Pressed { command, say_all };
    let job = match &command.scope {
        Scope::Global(make) => match at {
            At::Global => make(press),
            At::Focus(..) | At::Ancestor(..) | At::Profiles => return None,
        },
        Scope::Profiles(make) => match at {
            At::Profiles => make(press),
            At::Focus(..) | At::Ancestor(..) | At::Global => return None,
        },
        Scope::Focus(is, make) => match at {
            At::Focus(focus, composed) if composed.has(*is) => {
                let on = OnFocus {
                    focus: focus.clone(),
                    composed,
                };
                make(&on, press)?
            }
            At::Focus(..) | At::Ancestor(..) | At::Profiles | At::Global => return None,
        },
        Scope::FocusOrAncestor(is, make) => match at {
            At::Focus(focus, composed) if composed.has(*is) => {
                let at = LineNode::Focus(focus.clone());
                make(&OnLine { at, composed }, press)?
            }
            At::Ancestor(ancestor, composed) if composed.has(*is) => {
                let at = LineNode::Ancestor(ancestor.clone());
                make(&OnLine { at, composed }, press)?
            }
            At::Focus(..) | At::Ancestor(..) | At::Profiles | At::Global => return None,
        },
    };
    Some(Found::Command(command.flags, job))
}

impl At<'_> {
    /// Whether the control or table here holds `command`, as NVDA's object
    /// has the script, whether or not it propagates.
    const fn holds(self, command: &Command) -> bool {
        match &command.scope {
            Scope::Global(_) => match self {
                Self::Global => true,
                Self::Focus(..) | Self::Ancestor(..) | Self::Profiles => false,
            },
            Scope::Profiles(_) => match self {
                Self::Profiles => true,
                Self::Focus(..) | Self::Ancestor(..) | Self::Global => false,
            },
            Scope::Focus(is, _) | Scope::FocusOrAncestor(is, _) => match self {
                Self::Focus(_, composed) | Self::Ancestor(_, composed) => composed.has(*is),
                Self::Profiles | Self::Global => false,
            },
        }
    }

    /// Whether a user's map entry for `layer` applies here, as NVDA's entry
    /// applies to an object that is an instance of its class.
    const fn is(self, layer: Layer) -> bool {
        match layer {
            Layer::Behaviour(is) => match self {
                Self::Focus(_, composed) | Self::Ancestor(_, composed) => composed.has(is),
                Self::Profiles | Self::Global => false,
            },
            Layer::Profiles => match self {
                Self::Profiles => true,
                Self::Focus(..) | Self::Ancestor(..) | Self::Global => false,
            },
            Layer::Global => match self {
                Self::Global => true,
                Self::Focus(..) | Self::Ancestor(..) | Self::Profiles => false,
            },
        }
    }
}

/// The press count: how many times the last command run was run again,
/// each within the multi-press timeout of the one before
/// (`scriptHandler.py` 283 to 291, 304 to 311). Only the machinery writes
/// it, as a command's entry starts and as a press that ran no command comes
/// to its turn.
#[derive(Debug, Default)]
pub struct Presses {
    tally: Tally,
    _not_send: NotSend,
}

/// The last command run.
#[derive(Debug, Default)]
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

/// The machinery's own jobs for a press.
#[derive(Debug)]
pub enum Job {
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

impl From<Job> for features::Job {
    fn from(job: Job) -> Self {
        Self::Commands(job)
    }
}

impl Entry for Job {
    fn name(&self) -> &'static str {
        match self {
            Self::Forget => "forget",
            Self::Emulate(_) => "emulate",
            Self::Cut => "cut",
        }
    }

    fn run(self, mut cx: Cx) -> Running {
        Box::pin(async move {
            match self {
                Self::Forget => cx.change(|core| core.presses.forget()),
                Self::Emulate(emulated) => cx.emulate(&emulated)?,
                Self::Cut => cx.change(|core| core.features.say_all.stop()),
            }
            Ok::<(), GaveUp>(())
        })
    }
}
