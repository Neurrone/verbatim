//! Core's state: one root. Its features' and machinery's records only the
//! running job changes; the reducer's own it changes as things arrive. What
//! runs on them, the queue's jobs, is the reducer's `Shared`, not a record.

use std::marker::PhantomData;
use std::num::NonZeroU64;

use verbatim_model::{Backend, Origin, SegmentContent, WindowHandle};
use verbatim_protocol::peer::batch::Verdict;
use verbatim_protocol::peer::{ProcessRun, RequestNumber, Time};

use crate::features::Features;
use crate::machinery::commands_and_events::commands::{Presses, SayAllAtPress, say_all_reads};
use crate::machinery::commands_and_events::keys::UnsentKeys;
use crate::machinery::commands_and_events::speech::Utterances;
use crate::machinery::focus::Focus;
use crate::machinery::focus::desktop::DesktopReturn;
use crate::machinery::focus::foreground_object::Foreground;
use crate::machinery::jobs::queue::Queue;
use crate::machinery::jobs::tickets::Timers;
use crate::machinery::processes::links::{Links, Peers};
use crate::machinery::processes::verdicts::Verdicts;
use crate::machinery::reducer::harness::Harness;
use crate::machinery::reducer::{ReducerFacts, ReducerStart};
use crate::machinery::settings_apps_and_rules::applications::Applications;
use crate::machinery::settings_apps_and_rules::rules::Generations;
use crate::machinery::settings_apps_and_rules::settings::{AppName, Settings};

/// Makes the type that holds it one a job cannot take out of Core's records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NotSend(PhantomData<*const ()>);

/// Core's records. They are saved and restored by their derives through
/// [`saved`](crate::machinery::saved), whose scope Core's own entry
/// requires: `remote = "Self"` gives Core no `Serialize` of its own, so
/// [`Core::save`], which takes the reducer's quiet token, is the one way to
/// save it.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(remote = "Self")]
pub struct Core {
    /// First, so a save or a restore outside its scope is refused before
    /// any other record is written or read.
    #[serde(with = "crate::machinery::saved::scope")]
    _not_send: NotSend,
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
    /// The rules of extensions, by generation.
    pub(crate) rules: Generations,
    // The reducer's own.
    pub(crate) queue: Queue,
    pub(crate) keys: UnsentKeys,
    pub(crate) links: Links,
    pub(crate) timers: Timers,
    pub(crate) utterances: Utterances,
    /// Each window's API verdict, written as the probes are told.
    pub(crate) verdicts: Verdicts,
    /// The time of the step, which the first input after a restore sets.
    #[serde(skip)]
    pub(crate) now: Time,
    /// Core's own process, whose outpost runs from Core's start.
    pub(crate) own: ProcessRun,
    /// The reducer's own facts of Core's life: its integrity level, its
    /// readiness, speech's answer, whether it quits, the check and the messages
    /// of its start owed.
    pub(crate) reducer: ReducerFacts,
    /// The harness's records: its keys, its idle waiters and their round.
    pub(crate) harness: Harness,
    pub(crate) numbers: Numbers,
}

/// What beside the settings decides the profile stack, both parts of one moment:
/// Core makes one in [`Core::stacked_by`] alone. It is read anew for each setting,
/// and kept only as the settings' hold.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct StackedBy {
    /// The program names of the committed focus's ancestry, the focus's first.
    names: Vec<AppName>,
    /// Whether say-all reads, for its trigger.
    say_all: bool,
}

impl StackedBy {
    pub(crate) fn names(&self) -> &[AppName] {
        &self.names
    }

    pub(crate) const fn say_all(&self) -> bool {
        self.say_all
    }

    /// One that no Core gives, for a test of the settings alone.
    #[cfg(test)]
    pub(crate) const fn fixture(names: Vec<AppName>, say_all: bool) -> Self {
        Self { names, say_all }
    }
}

/// The number of Core's first request, the one Core starts with: the
/// synthesizers speech is to run. Every later one is minted after it.
pub(crate) const SPEECH_REQUEST: RequestNumber = RequestNumber(NonZeroU64::MIN);

/// What numbers requests.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Numbers {
    last: RequestNumber,
    _not_send: NotSend,
}

impl Numbers {
    /// A new request's number.
    pub(crate) fn mint(&mut self) -> RequestNumber {
        self.last = RequestNumber(self.last.0.saturating_add(1));
        self.last
    }
}

impl Core {
    pub(crate) fn new(now: Time, timers: Timers, start: ReducerStart) -> Self {
        let ReducerStart {
            settings,
            own,
            own_integrity,
            windows,
            generation,
            announcement,
            modules,
            notice,
        } = start;
        let (modules, failed) = modules.into_parts();
        let message = announcement.map(SegmentContent::Message);
        let failed = failed.into_iter().map(SegmentContent::Phrase);
        let owed = message.into_iter().chain(failed).collect();
        Self {
            _not_send: NotSend::default(),
            peers: Peers::default(),
            features: Features::default(),
            focus: Focus::default(),
            foreground: Foreground::default(),
            desktop: DesktopReturn::default(),
            applications: Applications::default(),
            presses: Presses::default(),
            settings: Settings::new(settings),
            rules: Generations::of(modules, windows),
            queue: Queue::new(Origin::Core(generation)),
            keys: UnsentKeys::default(),
            links: Links::default(),
            timers,
            utterances: Utterances::default(),
            verdicts: Verdicts::default(),
            now,
            own,
            reducer: ReducerFacts::new(own_integrity, owed, notice),
            harness: Harness::default(),
            numbers: Numbers {
                last: SPEECH_REQUEST,
                _not_send: NotSend::default(),
            },
        }
    }

    /// The last number minted.
    pub(crate) const fn last_minted(&self) -> RequestNumber {
        self.numbers.last
    }

    /// A new request's number.
    pub(crate) fn mint(&mut self) -> RequestNumber {
        self.numbers.mint()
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

    /// What decides the profile stack now.
    pub(crate) fn stacked_by(&self) -> StackedBy {
        StackedBy {
            names: self.focus.app_names().cloned().collect(),
            say_all: matches!(say_all_reads(self), SayAllAtPress::Running(_)),
        }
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
        let timeout = self.settings.multi_press_timeout();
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
