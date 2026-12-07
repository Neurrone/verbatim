//! Core's state: one root, whose records only the running job changes, and
//! the driver's own, which the driver changes as things arrive.

use std::marker::PhantomData;
use std::num::NonZeroU64;

use verbatim_model::ReaderSettings;
use verbatim_model::peer::NodeWindow;
use verbatim_model::peer::batch::Verdict;
use verbatim_model::peer::{RequestNumber, Time};

use crate::features::Features;
use crate::machinery::applications::Applications;
use crate::machinery::commands::Presses;
use crate::machinery::focus::Focus;
use crate::machinery::keys::KeyLine;
use crate::machinery::links::{Links, Peers};
use crate::machinery::queue::Queue;
use crate::machinery::settings::{MultiPressTimeout, Settings};
use crate::machinery::speech::Utterances;
use crate::machinery::tickets::Timers;

/// Makes the type that holds it one a job cannot take out of Core's records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NotSend(PhantomData<*const ()>);

/// Core's records.
#[derive(Debug)]
pub struct Core {
    pub(crate) peers: Peers,
    /// The features' records.
    pub features: Features,
    /// The focus's record, the machinery's own.
    pub(crate) focus: Focus,
    /// The applications' records, the machinery's own.
    pub(crate) applications: Applications,
    /// The press count, the machinery's own.
    pub(crate) presses: Presses,
    /// The settings and profiles, read through the stack.
    pub(crate) settings: Settings,
    // The driver's own.
    pub(crate) queue: Queue,
    pub(crate) keys: KeyLine,
    pub(crate) links: Links,
    pub(crate) timers: Timers,
    pub(crate) utterances: Utterances,
    pub(crate) now: Time,
    last_request: NonZeroU64,
    _not_send: NotSend,
}

impl Core {
    pub(crate) fn new(now: Time, timers: Timers, file: &ReaderSettings) -> Self {
        Self {
            peers: Peers::default(),
            features: Features::default(),
            focus: Focus::default(),
            applications: Applications::default(),
            presses: Presses::default(),
            settings: Settings::new(file),
            queue: Queue::default(),
            keys: KeyLine::default(),
            links: Links::default(),
            timers,
            utterances: Utterances::default(),
            now,
            last_request: NonZeroU64::MIN,
            _not_send: NotSend::default(),
        }
    }

    /// A new request's number.
    pub(crate) fn mint(&mut self) -> RequestNumber {
        self.last_request = self.last_request.saturating_add(1);
        RequestNumber(self.last_request)
    }

    /// The time of the step being taken.
    #[must_use]
    pub const fn now(&self) -> Time {
        self.now
    }

    /// The verdicts that stand now on the windows of the process serving
    /// `window`, which a walk about a thing in it is sent as the request is
    /// sent, so that no job holds one across a wait; none for a thing of no
    /// window or no process.
    pub(crate) fn walk_verdicts(&self, window: Option<&NodeWindow>) -> Vec<Verdict> {
        let Some(process) = window.and_then(|window| window.process.key()) else {
            return Vec::new();
        };
        self.applications.all_standing(process, self.now)
    }

    /// Whether a focus waits: one queued, or the focus job paused while the
    /// committed focus's waiting changes run, as NVDA's queue holds the focus
    /// behind them.
    #[must_use]
    pub fn focus_waits(&self) -> bool {
        self.queue.focus_waits()
    }

    /// The press count.
    #[must_use]
    pub const fn presses(&self) -> &Presses {
        &self.presses
    }

    /// How many times the command running was run again before it, each
    /// within the multi-press timeout read now: NVDA's
    /// `getLastScriptRepeatCount` (`scriptHandler.py` 304 to 311).
    #[must_use]
    pub fn press_count(&self) -> u32 {
        let timeout = self.setting::<MultiPressTimeout>();
        self.presses.count(self.now, timeout)
    }

    /// Whether a command waits, NVDA's `isScriptWaiting`.
    #[must_use]
    pub fn command_waits(&self) -> bool {
        self.queue.command_waits()
    }

    /// Which peers Core wants run.
    #[must_use]
    pub const fn peers(&self) -> &Peers {
        &self.peers
    }

    /// What became of the running job's key, `None` if the hook held none. Only
    /// a test or the simulator asks: a job learns it as it sends the key.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn key_state(&self) -> Option<crate::KeyState> {
        Some(self.keys.state(self.queue.key()?))
    }

    /// The keys not yet sent to the program, as [`Core::key_state`].
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub const fn keys(&self) -> &KeyLine {
        &self.keys
    }
}
