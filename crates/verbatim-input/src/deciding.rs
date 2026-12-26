//! The keyboard hook's decision of a key, by one body live and replayed:
//! the order of what it reads, what lets a key be held, the numbering of
//! the presses, and the names its `key` line gives a decision.
//! `verbatim-input-windows`' hook and the replay's stand-in of it both call
//! [`KeyDecider::decide`], and differ only in where its reads come from
//! ([`KeyReads`]).
//!
//! Neither can step the machine otherwise (Claude, 2026-12-22), since what
//! steps it is private to this crate.

use std::num::NonZeroU64;
use std::ops::Deref;

use verbatim_model::{CoreReading, HookForeground, KeySeq, WindowHandle};

use crate::extra::{FAULT_TAG, passed_on_sequence, source_of};
use crate::state::{
    ActName, Decision, DecisionConfig, DecisionMachine, HoldPermit, KeyInput, KeySource,
    KeySpeechEffect, Verdict,
};
use crate::{HookTable, HookedKey, KeyDecision, KeyEvent, TableGeneration};

/// Windows' `LLKHF_EXTENDED` flag of a hooked key.
pub const FLAG_EXTENDED: u32 = 0x01;
/// Its `LLKHF_INJECTED` flag.
pub const FLAG_INJECTED: u32 = 0x10;
/// Windows' `WM_KEYDOWN` message, of a key pressed.
pub const KEY_DOWN: u32 = 0x100;
/// Its `WM_KEYUP`, of one released.
pub const KEY_UP: u32 = 0x101;
/// Its `WM_SYSKEYDOWN`, of one pressed with Alt.
pub const SYSTEM_KEY_DOWN: u32 = 0x104;
/// Its `WM_SYSKEYUP`, of one released with Alt.
pub const SYSTEM_KEY_UP: u32 = 0x105;

/// What the decision of a key reads, each asked once for a key at most, in
/// the order [`KeyDecider::decide`] needs it. Live, each is a local read
/// that neither waits nor allocates.
pub trait KeyReads {
    /// A read that could not be had: none live, and in the replay one the
    /// recording lacks.
    type Missed;

    /// How it gives the table.
    type Table<'a>: Deref<Target = HookTable>
    where
        Self: 'a;

    /// The table in force, by which the whole key is decided.
    ///
    /// # Errors
    ///
    /// The read could not be had.
    fn table(&self) -> Result<Self::Table<'_>, Self::Missed>;

    /// The time, in microseconds on the run's clock.
    ///
    /// # Errors
    ///
    /// The read could not be had, as for every other here.
    fn now(&self) -> Result<u64, Self::Missed>;

    /// Core's view of the window in front.
    ///
    /// # Errors
    ///
    /// The read could not be had.
    fn view(&self) -> Result<Option<HookForeground>, Self::Missed>;

    /// The Alt keys physically down, asked only at the first key after Core
    /// handled a switch away from the user's input desktop.
    ///
    /// # Errors
    ///
    /// The read could not be had.
    fn alts_down(&self) -> Result<AltsDown, Self::Missed>;

    /// The window in front as Windows names it, 0 for none, asked only
    /// where [`HoldPermit::gate`] lets the key be held or deferred.
    ///
    /// # Errors
    ///
    /// The read could not be had.
    fn front(&self) -> Result<isize, Self::Missed>;

    /// Whether an input method or a keyboard text service composes typing
    /// in `front`, which Core's `view` names, asked only of Enter in a text
    /// field.
    ///
    /// # Errors
    ///
    /// The read could not be had.
    fn composes(&self, front: WindowHandle, view: HookForeground) -> Result<bool, Self::Missed>;

    /// Whether Num Lock is on.
    ///
    /// # Errors
    ///
    /// The read could not be had.
    fn num_lock(&self) -> Result<bool, Self::Missed>;

    /// Core's busy stamp, with the counter it is compared with, read only
    /// while the stamp is busy ([`CoreReading::of`]).
    ///
    /// # Errors
    ///
    /// The read could not be had.
    fn core(&self) -> Result<CoreReading, Self::Missed>;

    /// How many counts a second that counter makes.
    fn frequency(&self) -> NonZeroU64;
}

/// Which Alt keys are physically down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AltsDown {
    /// The left one.
    pub left: bool,
    /// The right one.
    pub right: bool,
}

/// What a key's decision read, as its `key` line writes it: null for what
/// was not asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyRead {
    /// [`KeyReads::alts_down`]'s.
    pub alts_down: Option<AltsDown>,
    /// [`KeyReads::composes`]'s.
    pub composes: Option<bool>,
    /// [`KeyReads::core`]'s, from which the replay judges Core's
    /// responsiveness again.
    pub core: CoreReading,
    /// [`KeyReads::num_lock`]'s.
    pub num_lock: bool,
    /// The generation of [`KeyReads::table`]'s.
    pub table: TableGeneration,
    /// [`KeyReads::view`]'s.
    pub view: Option<HookForeground>,
    /// [`KeyReads::front`]'s.
    pub window: Option<isize>,
}

/// How a key's `key` line names its decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "decision", deny_unknown_fields)]
pub enum DecidedAs {
    /// A transition the hook passes on without deciding it.
    #[serde(rename = "undecided")]
    Undecided,
    /// A key Verbatim passes on itself.
    #[serde(rename = "passed on")]
    PassedOn,
    /// Passed to the application.
    #[serde(rename = "pass")]
    Pass {
        /// What it did.
        act: ActName,
    },
    /// Swallowed, for good or to be sent again.
    #[serde(rename = "swallow")]
    Swallow {
        /// What it did.
        act: ActName,
    },
}

/// What a key had the hook tell speech, as its `key` line writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToldSpeech {
    /// What was decided, which the replay decides again.
    pub effect: KeySpeechEffect,
    /// What became of its post, as the key was handled.
    pub post: SpeechPost,
}

/// What became of the hook's post to speech.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SpeechPost {
    /// It is on speech's port.
    Made,
    /// The port refused it, with the system's error: the hook keeps it for its
    /// next post, and speech's `take` says when it came.
    Refused {
        /// The system's code.
        os_error: Option<i32>,
    },
    /// Kept, untried, behind an earlier one the port refused again.
    KeptBack,
    /// The port has closed: dropped, since the process is ending.
    Gone,
}

/// What [`KeyDecider::decide`] made of a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decided {
    /// A key Verbatim passes on itself, which goes to the application: it
    /// was decided and reported when it was pressed, so it reads nothing.
    PassedOn,
    /// A key the machine decided.
    Key(DecidedKey),
}

/// A key the machine decided, with all it was decided by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecidedKey {
    /// Its number: a press's own, a release its press's.
    pub key: KeySeq,
    /// When it was decided, in microseconds on the run's clock.
    pub at_us: u64,
    /// The transition.
    pub event: KeyEvent,
    /// Who sent it.
    pub source: KeySource,
    /// What the machine decided.
    pub decision: Decision,
    /// What the decision read.
    pub read: KeyRead,
}

impl DecidedKey {
    /// What Core is told of it, if anything ([`HookedKey::for_core`]).
    #[must_use]
    pub fn for_core(&self) -> Option<HookedKey> {
        let decision = self.decision.clone();
        HookedKey::for_core(self.key, self.at_us, self.event, self.source, decision)
    }

    /// What Windows is told of it.
    #[must_use]
    pub fn told(&self) -> KeyDecision {
        match self.decision.verdict() {
            Verdict::Pass => KeyDecision::Pass,
            Verdict::Swallow | Verdict::Hold(_) | Verdict::Defer(_) => KeyDecision::Swallow,
        }
    }

    /// How its `key` line names it.
    #[must_use]
    pub fn named(&self) -> DecidedAs {
        let act = self.decision.act.name();
        match self.told() {
            KeyDecision::Pass => DecidedAs::Pass { act },
            KeyDecision::Swallow => DecidedAs::Swallow { act },
        }
    }
}

/// What the hook makes of a transition Windows gave it, before it decides
/// anything, live and replayed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Received {
    /// A key pressed or released, which is decided.
    Key(KeyEvent),
    /// A message or a virtual-key code Windows does not document, which passes
    /// on undecided.
    Undocumented,
    /// The key a debug build's hook panics at before it decides it
    /// ([`FAULT_TAG`]).
    Fault,
}

impl Received {
    /// The transition whose window message is `message` and whose
    /// `KBDLLHOOKSTRUCT` holds the virtual key `vk`, the scan code, the
    /// flags and the extra information `extra`, in the hook of a debug build or a
    /// release one, which reads no [`FAULT_TAG`].
    #[must_use]
    pub fn of(
        message: usize,
        (vk, scan_code, flags): (u32, u32, u32),
        extra: usize,
        debug_build: bool,
    ) -> Self {
        if debug_build && extra == FAULT_TAG {
            return Self::Fault;
        }
        let pressed = match u32::try_from(message).ok() {
            Some(KEY_DOWN | SYSTEM_KEY_DOWN) => true,
            Some(KEY_UP | SYSTEM_KEY_UP) => false,
            Some(_) | None => return Self::Undocumented,
        };
        // No documented code is beyond 16 bits.
        let Ok(vk) = u16::try_from(vk) else {
            return Self::Undocumented;
        };
        Self::Key(KeyEvent {
            vk,
            scan_code,
            extended: flags & FLAG_EXTENDED != 0,
            injected: flags & FLAG_INJECTED != 0,
            pressed,
        })
    }
}

/// The decision machine and the numbers of the presses it has decided.
#[derive(Debug)]
pub struct KeyDecider {
    machine: DecisionMachine,
    /// The last number given out, to a press: the hook is the one minter of
    /// key numbers.
    last: KeySeq,
}

impl KeyDecider {
    /// A decider with nothing held and no key numbered, configured by
    /// `config`.
    #[must_use]
    pub fn new(config: DecisionConfig) -> Self {
        Self {
            machine: DecisionMachine::new(config),
            last: KeySeq::NONE_YET,
        }
    }

    /// The machine, as the keys decided left it.
    #[must_use]
    pub const fn machine(&self) -> &DecisionMachine {
        &self.machine
    }

    /// Decides one transition, sent with the extra information `extra`.
    ///
    /// # Errors
    ///
    /// The first of `reads` that could not be had, where the decision
    /// stops.
    pub fn decide<R: KeyReads>(
        &mut self,
        (event, extra): (KeyEvent, usize),
        reads: &R,
    ) -> Result<Decided, R::Missed> {
        // A key Verbatim passes on, with the modifiers sent around it, goes
        // straight to the application. The machine forgets its unsent keys
        // up to that place.
        if let Some(place) = passed_on_sequence(extra) {
            self.machine.passed_on(place);
            return Ok(Decided::PassedOn);
        }
        let source = source_of(extra);
        let table = reads.table()?;
        let at_us = reads.now()?;
        // No release reaches the hook for a key down before a switch away
        // from the user's input desktop: on the first key after Core handled
        // one, as the view's desktop part counts them, the machine forgets
        // its modifiers and its unsent keys, as Core dropped its held keys
        // (NVDA: `winAPI/secureDesktop.py` 43 to 45), all but an Alt still
        // physically down, which NVDA reads from the keyboard's state to
        // judge the task switcher (NVDA: `appModules/explorer.py` 40 to 45).
        let view = reads.view()?;
        let mut alts_down = None;
        if let Some(view) = view {
            self.machine.desktop(view.desktop_switches, || {
                let alts = reads.alts_down()?;
                alts_down = Some(alts);
                Ok(alts)
            })?;
        }
        let (permit, window, composes) = self.permit(view, event.vk, reads)?;
        let num_lock = reads.num_lock()?;
        let core = reads.core()?;
        let input = KeyInput {
            event,
            now: at_us,
            num_lock,
            source,
            permit,
            // From the view alone, reading no window: a mask decided for a
            // window no longer in front is dropped by Windows or sent to the
            // new one, and every transition behind it reads the window in
            // front for its own permit, since a key is then unsent.
            may_mask: view.is_some_and(|view| view.holds_keys),
            core: core.responsiveness(reads.frequency()),
        };
        let decision = self.machine.on_key(input, &table.gestures);
        if event.pressed {
            self.last = KeySeq::after(self.last);
        }
        Ok(Decided::Key(DecidedKey {
            key: self.last,
            at_us,
            event,
            source,
            decision,
            read: KeyRead {
                alts_down,
                composes,
                core,
                num_lock,
                table: table.generation,
                view,
                window,
            },
        }))
    }

    /// What Core's `view` lets the machine do with a key of virtual-key
    /// code `vk`, by [`HoldPermit::gate`] and [`HoldPermit::for_window`],
    /// with the window in front and whether an input method composes there,
    /// each when it was read for that. A window whose process has higher
    /// integrity than Verbatim's is one where keys may not be held, since
    /// Windows would drop a key sent again to it. Enter is held only in a
    /// text field other than a terminal, as NVDA binds its new-line script
    /// only where a new line is announced, never in a terminal (NVDA's
    /// `script_caret_newLine`, `editableText.py` 208 to 238), and not while
    /// an input method or a keyboard text service composes typing in the
    /// window in front, where NVDA's focus is the composition, which has no
    /// new-line script (`NVDAHelper/__init__.py` 419 to 427): there it may
    /// only be deferred.
    fn permit<R: KeyReads>(
        &self,
        view: Option<HookForeground>,
        vk: u16,
        reads: &R,
    ) -> Result<(HoldPermit, Option<isize>, Option<bool>), R::Missed> {
        let Some(view) = HoldPermit::gate(view, self.machine.has_outstanding()) else {
            return Ok((HoldPermit::None, None, None));
        };
        let window = reads.front()?;
        let mut composes = None;
        let permit = match WindowHandle::new(window) {
            None => HoldPermit::None,
            Some(front) => HoldPermit::for_window(view, front, vk, || {
                let composing = reads.composes(front, view)?;
                composes = Some(composing);
                Ok(composing)
            })?,
        };
        Ok((permit, Some(window), composes))
    }
}

#[cfg(test)]
mod tests;
