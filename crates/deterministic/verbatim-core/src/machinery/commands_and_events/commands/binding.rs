//! Which command a press is bound to: the user's map, the layers of commands,
//! and the focus's ancestry.

use verbatim_model::GestureId;
use verbatim_model::stroke::Modifier;
use verbatim_settings::Settings as SettingsFile;

use super::{
    AncestryNode, Command, Flags, Gate, Job, OnAncestry, OnFocus, Pressed, Refused, Resolved,
    SayAllAtPress, Scope, Unbound, may_run, say_all_reads, unbound,
};
use crate::control_behaviours::behaviours::{Composed, Is};
use crate::core::Core;
use crate::features::{self, CommandName};
use crate::machinery::focus::{AncestorNode, FocusHandle};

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
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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

/// A key with its modifiers, which Core sends the program after the keys held
/// ahead of it: behind its job's own key
/// ([`Cx::press`](crate::machinery::cx::Cx::press)), or in that key's place, for
/// a user's map entry's emulation.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
// holds one (`docs/roadmap/input-help.md`); until then no gesture is remapped.
pub fn resolve(core: &Core, gesture: &GestureId) -> Resolved {
    resolve_in(
        core,
        gesture,
        features::COMMANDS,
        &UserMap::default(),
        Gate::NOW,
    )
}

/// What becomes of a press that the hook names no gesture for, of a key with no
/// command anywhere: a `modifier`, by the hook's word, passes, as NVDA's
/// `isModifier` (`keyboardHandler.py` 477 to 489, 553 to 554;
/// `inputCore.py` 629 to 630), after input help has had it.
#[must_use]
pub const fn unmapped(modifier: bool) -> Refused {
    match unbound(Gate::NOW) {
        Refused::Unbound if modifier => Refused::Passes,
        refused @ (Refused::Unbound | Refused::Passes | Refused::Described) => refused,
    }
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
    let ancestry = core.focus().ancestry_behaviours();
    let ancestry = ancestry.iter().map(|(node, composed)| match node {
        AncestryNode::Focus(focus) => At::Focus(focus, composed),
        AncestryNode::Ancestor(ancestor) => At::Ancestor(ancestor, composed),
    });
    let mut layers = ancestry.chain([At::Profiles, At::Global]);
    let settings = core.settings.file();
    layers.find_map(|at| layer(at, gesture, (commands, settings), map, say_all))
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
    (commands, settings): (&'static [&'static [Command]], &SettingsFile),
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
    let own = all(commands).filter(|command| command.gestures(settings).any(|its| its == gesture));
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
        Scope::Global(..) => match at {
            At::Global => Job::Runs(Unbound::of(press)?).into(),
            At::Focus(..) | At::Ancestor(..) | At::Profiles => return None,
        },
        Scope::Profiles(..) => match at {
            At::Profiles => Job::Runs(Unbound::of(press)?).into(),
            At::Focus(..) | At::Ancestor(..) | At::Global => return None,
        },
        Scope::Focus(is, _, make) => match at {
            At::Focus(focus, composed) if composed.has(*is) => {
                let on = OnFocus {
                    focus: focus.clone(),
                    composed,
                };
                make(&on, press)?
            }
            At::Focus(..) | At::Ancestor(..) | At::Profiles | At::Global => return None,
        },
        Scope::FocusOrAncestor(is, _, make) => match at {
            At::Focus(focus, composed) if composed.has(*is) => {
                let at = AncestryNode::Focus(focus.clone());
                make(&OnAncestry { at, composed }, press)?
            }
            At::Ancestor(ancestor, composed) if composed.has(*is) => {
                let at = AncestryNode::Ancestor(ancestor.clone());
                make(&OnAncestry { at, composed }, press)?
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
            Scope::Global(..) => match self {
                Self::Global => true,
                Self::Focus(..) | Self::Ancestor(..) | Self::Profiles => false,
            },
            Scope::Profiles(..) => match self {
                Self::Profiles => true,
                Self::Focus(..) | Self::Ancestor(..) | Self::Global => false,
            },
            Scope::Focus(is, ..) | Scope::FocusOrAncestor(is, ..) => match self {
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
