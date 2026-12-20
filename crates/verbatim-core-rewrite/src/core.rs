//! Core's state: one root. Its features' and machinery's records only the
//! running job changes; the reducer's own it changes as things arrive. What
//! runs on them, the queue's jobs, is the reducer's `Shared`, not a record.

use std::marker::PhantomData;
use std::num::{NonZeroU32, NonZeroU64};

use verbatim_model::{Backend, Origin, ReaderSettings, WindowHandle};
use verbatim_protocol::peer::batch::Verdict;
use verbatim_protocol::peer::{ProcessRun, RequestNumber, Time};

use crate::features::Features;
use crate::machinery::applications::Applications;
use crate::machinery::commands::Presses;
use crate::machinery::desktop::DesktopReturn;
use crate::machinery::focus::Focus;
use crate::machinery::foreground::Foreground;
use crate::machinery::harness::Harness;
use crate::machinery::keys::UnsentKeys;
use crate::machinery::links::{Integrity, Links, Peers};
use crate::machinery::queue::Queue;
use crate::machinery::reducer::check;
use crate::machinery::reducer::{Lifetime, OwedRecordingMessage, Readiness, Verdicts};
use crate::machinery::settings::{MultiPressTimeout, Settings, Stack};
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
    pub(crate) keys: UnsentKeys,
    pub(crate) links: Links,
    pub(crate) timers: Timers,
    pub(crate) utterances: Utterances,
    /// Each window's API verdict, written as the probes are told.
    pub(crate) verdicts: Verdicts,
    pub(crate) now: Time,
    /// Core's own process, whose outpost runs from Core's start.
    pub(crate) own: ProcessRun,
    /// Core's own integrity level, read by its shell once at its start: no
    /// key is held for a window whose program's level is higher.
    pub(crate) own_integrity: Integrity,
    /// The next check of what waits.
    pub(crate) check: check::Next,
    /// The profile stack the speech root was last told, which it starts
    /// with Core's own.
    pub(crate) told_stack: Stack,
    /// Whether Core has said it is ready, and the facts of its readiness
    /// that only an input gives.
    pub(crate) readiness: Readiness,
    /// The harness's records: its keys, its idle waiters and their round.
    pub(crate) harness: Harness,
    /// Whether Core quits.
    pub(crate) lifetime: Lifetime,
    /// The recording's message, owed until the first focus Core speaks.
    pub(crate) recording: OwedRecordingMessage,
    last_request: NonZeroU64,
    _not_send: NotSend,
}

impl Core {
    pub(crate) fn new(
        now: Time,
        timers: Timers,
        file: &ReaderSettings,
        (own, generation): (ProcessRun, NonZeroU32),
        own_integrity: Integrity,
    ) -> Self {
        let settings = Settings::new(file);
        // The speech root starts with the stack Core starts with: no
        // say-all reads, and no focus is committed.
        let told_stack = settings.stack(false, std::iter::empty());
        Self {
            peers: Peers::default(),
            features: Features::default(),
            focus: Focus::default(),
            foreground: Foreground::default(),
            desktop: DesktopReturn::default(),
            applications: Applications::default(),
            presses: Presses::default(),
            settings,
            queue: Queue::new(Origin::Core(generation)),
            keys: UnsentKeys::default(),
            links: Links::default(),
            timers,
            utterances: Utterances::default(),
            verdicts: Verdicts::default(),
            now,
            own,
            own_integrity,
            check: check::Next::None,
            told_stack,
            readiness: Readiness::Waiting {
                hooked: false,
                registered: false,
            },
            harness: Harness::default(),
            lifetime: Lifetime::Running,
            recording: OwedRecordingMessage::None,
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
    pub(crate) fn verdict_on(&self, window: WindowHandle) -> Option<Backend> {
        self.verdicts.standing(window, self.now)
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

    /// Which peers Core wants run.
    #[must_use]
    pub const fn peers(&self) -> &Peers {
        &self.peers
    }

    /// The keys not yet sent to the program, as [`crate::Cx::key_state`].
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub const fn keys(&self) -> &UnsentKeys {
        &self.keys
    }
}
