//! Core's state: one root, whose records only the running job changes, and
//! the reducer's own, which the reducer changes as things arrive.

use std::marker::PhantomData;
use std::num::NonZeroU64;

use verbatim_model::{Backend, ReaderSettings, WindowHandle};
use verbatim_protocol::peer::batch::Verdict;
use verbatim_protocol::peer::{ProcessRun, RequestNumber, Time};

use crate::features::Features;
use crate::machinery::applications::Applications;
use crate::machinery::commands::Presses;
use crate::machinery::desktop::DesktopReturn;
use crate::machinery::focus::Focus;
use crate::machinery::foreground::Foreground;
use crate::machinery::keys::KeyLine;
use crate::machinery::links::{Links, Peers};
use crate::machinery::queue::Queue;
use crate::machinery::reducer::Verdicts;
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
    /// The foreground object, the machinery's own.
    pub(crate) foreground: Foreground,
    /// The input desktop's record: the return to the user's desktop.
    pub(crate) desktop: DesktopReturn,
    /// The applications' records, the machinery's own.
    pub(crate) applications: Applications,
    /// The press count, the machinery's own.
    pub(crate) presses: Presses,
    /// The settings and profiles, read through the stack.
    pub(crate) settings: Settings,
    // The reducer's own.
    pub(crate) queue: Queue,
    pub(crate) keys: KeyLine,
    pub(crate) links: Links,
    pub(crate) timers: Timers,
    pub(crate) utterances: Utterances,
    /// Each window's API verdict, written as the probes are told.
    pub(crate) verdicts: Verdicts,
    pub(crate) now: Time,
    /// Core's own process, whose outpost runs from Core's start.
    pub(crate) own: ProcessRun,
    last_request: NonZeroU64,
    _not_send: NotSend,
}

impl Core {
    pub(crate) fn new(now: Time, timers: Timers, file: &ReaderSettings, own: ProcessRun) -> Self {
        Self {
            peers: Peers::default(),
            features: Features::default(),
            focus: Focus::default(),
            foreground: Foreground::default(),
            desktop: DesktopReturn::default(),
            applications: Applications::default(),
            presses: Presses::default(),
            settings: Settings::new(file),
            queue: Queue::default(),
            keys: KeyLine::default(),
            links: Links::default(),
            timers,
            utterances: Utterances::default(),
            verdicts: Verdicts::default(),
            now,
            own,
            last_request: NonZeroU64::MIN,
            _not_send: NotSend::default(),
        }
    }

    /// The last number minted.
    pub(crate) const fn last_minted(&self) -> RequestNumber {
        RequestNumber(self.last_request)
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

    /// Every verdict that stands now, which a walk is sent as the request
    /// is sent, so that no job holds one across a wait.
    pub(crate) fn walk_verdicts(&self) -> Vec<Verdict> {
        self.verdicts.all_standing(self.now)
    }

    /// The verdict on `window` that stands now, which only the MSAA focus
    /// job reads, once, at its first turn (`Cx::decide`).
    /// The id of the last queued focus's element, by its listener's
    /// generation, which Core holds beside the focus record's
    /// ([`Focus::held_ids`](crate::Focus::held_ids)).
    #[cfg(feature = "sim")]
    #[must_use]
    pub fn queued_focus_id(
        &self,
    ) -> Option<(
        verbatim_protocol::peer::PeerGeneration,
        verbatim_protocol::peer::Id,
    )> {
        let token = self.queue.last_focus().token()?;
        Some((token.object()?.of(), token.id()))
    }

    pub(crate) fn verdict_on(&self, window: WindowHandle) -> Option<Backend> {
        self.verdicts.standing(window, self.now)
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

    /// The keys not yet sent to the program, as [`crate::Cx::key_state`].
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub const fn keys(&self) -> &KeyLine {
        &self.keys
    }
}
