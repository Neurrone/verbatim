//! Input: the operating-system-free half.
//!
//! The swallow-or-pass decision for every keystroke runs in microseconds
//! against the gesture map the decision machine owns; the hook that
//! feeds it only decides and enqueues, and gesture semantics run outside it,
//! accessibility scripts on the reducer thread and imperative commands in
//! the shell's gesture router.
//!
//! This crate holds the vocabulary ([`KeyEvent`], [`KeyDecision`], and the
//! [`keys`] name table shared with the control plane's key injection), the
//! pure decision [`state`] machine, the one body that steps it for a key
//! live and replayed ([`deciding`]), the [`map`] of the gestures the hook
//! consults, each with its one use, the
//! [`scripts`] tables, and the one gesture table built from them
//! ([`tables`]). It depends on nothing from the operating system, so
//! the whole of Verbatim's keyboard behaviour is testable with scripted key
//! streams. The thin, never-blocking hook thread that installs the real
//! `WH_KEYBOARD_LL` hook and drives the machine is `verbatim-input-windows`.
//!
//! Tier: logic. It has no thread: the decision machine is driven by the hook thread of `verbatim-input-windows`, and the gesture router and the reducer read its tables. Start reading at `deciding`, then `state` and `tables`.
//!
//! - The machine decides each key transition whole, from the key's own inputs and the gesture map it owns, with no I/O, so scripted key streams test all of Verbatim's keyboard behaviour.
//! - Only `deciding` steps the machine, over reads its caller gives, so the hook and the replay cannot decide a key differently.
//! - One gesture table is built from the script and command tables, so a gesture has one binding in one place.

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

pub mod deciding;
pub mod extra;
pub mod harness;
pub mod hooked;
pub mod keys;
pub mod map;
pub mod scripts;
pub mod state;
pub mod tables;
pub mod toggle;

pub use deciding::{AltsDown, Decided, DecidedAs, DecidedKey, KeyDecider, KeyRead, KeyReads};
pub use hooked::{FromHook, HookedKey};
pub use map::GestureMap;
pub use scripts::{
    KeyboardLayout, ScriptAction, bindings_for, caret_bindings, clearing_keys, editing_chords,
    selection_bindings,
};
pub use state::{
    Act, ActName, Decision, DecisionConfig, DecisionMachine, HoldPermit, KeyInput, KeySource,
    KeySpeechEffect, PressReport, RaisedGesture, Verdict,
};
pub use tables::Tables;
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
