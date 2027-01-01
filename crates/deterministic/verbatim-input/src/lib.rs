//! Input: the operating-system-free half.
//!
//! The swallow-or-pass decision for every keystroke runs in microseconds
//! against the table of keys Core made; the hook that
//! feeds it only decides and enqueues, and commands are resolved and
//! run in Core (`verbatim-core`, `machinery/commands_and_events/commands.rs`).
//!
//! This crate holds the vocabulary ([`KeyEvent`], [`KeyDecision`], and the
//! [`keys`] name table shared with the control plane's key injection), the
//! pure decision [`state`] machine, the one body that steps it for a key
//! live and replayed ([`deciding`]), the table of the gestures the hook
//! acts on, each with its one use ([`map`]), and the key combinations a client
//! names to have pressed ([`combo`]). It depends on nothing from the operating system, so
//! the whole of Verbatim's keyboard behaviour is testable with scripted key
//! streams. The thin, never-blocking hook thread that installs the real
//! `WH_KEYBOARD_LL` hook and drives the machine is `verbatim-input-windows`.
//!
//! Tier: logic. It has no thread: the decision machine is driven by the hook thread of `verbatim-input-windows`, and Core makes the table it decides by. Start reading at `deciding`, then `state` and `map`.
//!
//! - The machine decides each key transition whole, from the key's own inputs and the table in force as the key came, with no I/O, so scripted key streams test all of Verbatim's keyboard behaviour.
//! - Only `deciding` steps the machine, over reads its caller gives, so the hook and the replay cannot decide a key differently.
//! - The table is made whole by Core, from its settings and its commands alone, and the machine keeps no part of it, so no press is judged by two tables; and a gesture has one binding in one place, and a gesture with no command is not in it.

#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

pub mod combo;
pub mod deciding;
pub mod extra;
pub mod harness;
pub mod hooked;
pub mod keys;
pub mod map;
pub mod state;
pub mod toggle;

pub use deciding::{
    AltsDown, Decided, DecidedAs, DecidedKey, KeyDecider, KeyRead, KeyReads, SpeechPost, ToldSpeech,
};
pub use hooked::{FromHook, HookedKey};
pub use map::{GestureMap, HookRules, HookTable, KeyUse, TableGeneration, ToHook};
#[cfg(any(test, feature = "fixtures"))]
pub use state::TestMachine;
pub use state::{
    Act, ActName, Decision, DecisionConfig, DecisionMachine, HoldPermit, KeyInput, KeySource,
    KeySpeechEffect, PressReport, RaisedGesture, Verdict,
};
pub use toggle::ToggleKey;

/// One raw key transition as seen by the low-level hook, before any
/// interpretation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyEvent {
    /// Virtual-key code.
    pub vk: u16,
    /// Hardware scan code.
    pub scan_code: u32,
    /// The extended-key flag, which distinguishes navigation-cluster keys
    /// from their numpad twins (insert versus numpad insert).
    pub extended: bool,
    /// Set for injected input (`SendInput`), including Verbatim's own key
    /// injection; the decision logic treats injected keys like physical
    /// ones, NVDA's handle-injected-keys behavior.
    pub injected: bool,
    /// True for key down (and auto-repeat), false for key up.
    pub pressed: bool,
}

#[cfg(any(test, feature = "fixtures"))]
impl KeyEvent {
    /// Key `vk` pressed or released by the user, with scan code 0, which
    /// Windows reports for a key injected with none, and which no rule of
    /// the machine reads.
    #[must_use]
    pub const fn new(vk: u16, extended: bool, pressed: bool) -> Self {
        Self {
            vk,
            scan_code: 0,
            extended,
            injected: false,
            pressed,
        }
    }

    /// The same, with the scan code `scan_code`.
    #[must_use]
    pub const fn scanned(self, scan_code: u32) -> Self {
        Self { scan_code, ..self }
    }

    /// The same, injected (`SendInput`).
    #[must_use]
    pub const fn injected(self) -> Self {
        Self {
            injected: true,
            ..self
        }
    }
}

/// What the hook tells Windows to do with a key transition.
///
/// Swallowed keys never reach the focused application or the rest of the
/// OS — this is what keeps caps lock from toggling while it acts as the
/// Verbatim key, and it applies to the key-up of every consumed key too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyDecision {
    /// Consume the transition; the application never sees it.
    Swallow,
    /// Pass the transition through unchanged.
    Pass,
}
