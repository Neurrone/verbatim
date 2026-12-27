//! The synthesizer that runs and its host: starting it, what it owes, its
//! end, and starting it again.

use std::collections::VecDeque;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use verbatim_log::{self as log, Category};
use verbatim_model::{LAST_SYNTH_START_LIMIT, SYNTHS_START_LIMIT};
use verbatim_protocol::peer::{RequestNumber, Time};

use super::messages::{
    Effect, FromHost, HostDescription, HostNumber, ToCore, ToHost, ToHosts, ToPlane,
};
use super::non_empty::NonEmpty;
use super::{OutputGeneration, State, Step, after};
use verbatim_model::synth::{
    SettingDescriptor, SettingId, SettingValue, SynthId, SynthRequest, Unstarted, Values, Wanted,
};

mod changing;

use changing::Held;

/// How long a host may owe a message, with a read of it in flight, before it
/// is judged hung. A synthesizer produces audio many times faster than real
/// time, so this long without a message is never normal.
pub(super) const HANG_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a host given up for time has to finish starting.
const FINISHING_LIMIT: Duration = Duration::from_mins(1);

/// How long a host whose pipe was closed has to exit.
const CLOSING_LIMIT: Duration = Duration::from_secs(1);

/// The synthesizer.
#[derive(Debug, Serialize, Deserialize)]
pub(super) enum Synth {
    /// Core has not said which yet.
    Unasked,
    Starting(Attempt),
    Running(Running),
    /// None started: only Core's end leaves it.
    Failed,
}

/// A start of the first synthesizer of a list that can.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Attempt {
    request: RequestNumber,
    trying: Wanted,
    left: VecDeque<Wanted>,
    tried: Vec<Unstarted>,
    trims: bool,
    /// When the one tried is given up.
    due: Time,
    link: StartingLink,
}

/// The synthesizer that runs.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Running {
    synthesizer: SynthId,
    /// Its settings, as the host that last started told them.
    settings: Vec<SettingDescriptor>,
    values: Held,
    /// Whether the silence its parts start with is left out, as Core asked when
    /// it was started. Its later hosts keep that.
    trims: bool,
    /// Core's newest request, until it is answered. One it replaces is not.
    asked: Option<RequestNumber>,
    pub(super) host: Host,
}

/// The running synthesizer's host.
#[derive(Debug, Serialize, Deserialize)]
pub(super) enum Host {
    Up(Up),
    /// It ended: another is started once there is something for it.
    Gone,
    Restarting {
        due: Time,
        link: StartingLink,
    },
}

/// A host on its way to run.
#[derive(Debug, Serialize, Deserialize)]
pub(super) enum StartingLink {
    /// Core's shell launches it.
    Launching(HostNumber),
    /// It owes its `Ready`.
    Awaiting(Up),
    /// It owes the answer to each setting.
    Applying(Applying),
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Applying {
    up: Up,
    /// Its values as of its last answer.
    description: HostDescription,
}

/// A host with a pipe.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Up {
    host: HostNumber,
    read: Read,
    owes: Owes,
}

/// The read of a host's pipe.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
enum Read {
    InFlight { since: Time },
    HeldBack,
}

/// What a host owes, in the order it answers.
#[derive(Debug, Serialize, Deserialize)]
enum Owes {
    Nothing,
    Since { first: Time, owed: NonEmpty<Owed> },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
enum Owed {
    Ready,
    /// The answer to a setting given this value.
    Setting(SettingId, SettingValue),
    /// A part, to its end.
    Speak {
        generation: OutputGeneration,
        leading: Leading,
    },
    /// The end of a part cancelled, all of which is dropped until then.
    Drain(OutputGeneration),
}

/// The silence a part starts with, which is not played: NVDA trims only
/// that (`nvda/nvdaHelper/local/wasapi.cpp` 343 to 365).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Leading {
    /// Nothing audible has come.
    Silence,
    /// Something has, or silence is not left out.
    Passed,
}

/// A host let go of whose process has not exited, but for the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Ending {
    /// Given up for time: its pipe is closed once it has started.
    Finishing { due: Time },
    /// Its pipe was closed, and it is to exit.
    Closing { due: Time },
    /// Core's shell was told to end it.
    Ended,
}

/// How a host that was starting is let go of.
#[derive(Clone, Copy, Debug)]
enum LetGo {
    /// It was never launched.
    Unlaunched,
    /// Its time passed.
    Late,
    /// It can be used no longer.
    Lost,
}

impl Up {
    /// The part it owes.
    pub(super) fn speaking(&self) -> Option<OutputGeneration> {
        self.owed().find_map(|owed| match owed {
            Owed::Speak { generation, .. } => Some(*generation),
            Owed::Ready | Owed::Setting(..) | Owed::Drain(_) => None,
        })
    }

    fn owed(&self) -> impl Iterator<Item = &Owed> {
        match &self.owes {
            Owes::Nothing => None,
            Owes::Since { owed, .. } => Some(owed.iter()),
        }
        .into_iter()
        .flatten()
    }

    fn owe(&mut self, item: Owed, now: Time) {
        match &mut self.owes {
            Owes::Nothing => {
                self.owes = Owes::Since {
                    first: now,
                    owed: NonEmpty::of(item),
                }
            }
            Owes::Since { owed, .. } => owed.push(item),
        }
    }

    /// The setting it owes first, with the value it was given.
    fn first_setting(&self) -> Option<(SettingId, SettingValue)> {
        match self.owed().next()? {
            Owed::Setting(id, value) => Some((id.clone(), value.clone())),
            Owed::Ready | Owed::Speak { .. } | Owed::Drain(_) => None,
        }
    }

    /// It answered the first it owed.
    fn answered(&mut self) {
        self.owes = match std::mem::replace(&mut self.owes, Owes::Nothing) {
            Owes::Nothing => Owes::Nothing,
            Owes::Since { first, owed } => match owed.without_first() {
                Some(owed) => Owes::Since { first, owed },
                None => Owes::Nothing,
            },
        };
    }

    /// When it is judged hung, having owed for `hang_timeout`.
    fn hung_at(&self, hang_timeout: Duration) -> Option<Time> {
        match (&self.owes, self.read) {
            (Owes::Since { first, .. }, Read::InFlight { since }) => {
                Some(after(since.max(*first), hang_timeout))
            }
            (Owes::Nothing, _) | (Owes::Since { .. }, Read::HeldBack) => None,
        }
    }
}

impl StartingLink {
    fn host(&self) -> HostNumber {
        match self {
            Self::Launching(host) => *host,
            Self::Awaiting(up) | Self::Applying(Applying { up, .. }) => up.host,
        }
    }

    fn up_mut(&mut self) -> Option<&mut Up> {
        match self {
            Self::Launching(_) => None,
            Self::Awaiting(up) | Self::Applying(Applying { up, .. }) => Some(up),
        }
    }

    /// The settings it was given and has not answered, each with its value.
    fn unanswered(&self) -> Values {
        let Self::Applying(applying) = self else {
            return Vec::new();
        };
        let owed = applying.up.owed().filter_map(|owed| match owed {
            Owed::Setting(id, value) => Some((id.clone(), value.clone())),
            Owed::Ready | Owed::Speak { .. } | Owed::Drain(_) => None,
        });
        owed.collect()
    }
}

impl Synth {
    fn link_mut(&mut self) -> Option<&mut StartingLink> {
        match self {
            Self::Starting(attempt) => Some(&mut attempt.link),
            Self::Running(Running {
                host: Host::Restarting { link, .. },
                ..
            }) => Some(link),
            Self::Running(_) | Self::Unasked | Self::Failed => None,
        }
    }

    fn up_mut(&mut self) -> Option<&mut Up> {
        match self {
            Self::Running(Running {
                host: Host::Up(up), ..
            }) => Some(up),
            Self::Running(_) | Self::Starting(_) | Self::Unasked | Self::Failed => {
                self.link_mut()?.up_mut()
            }
        }
    }

    /// Its host, launched or being launched.
    fn host(&self) -> Option<HostNumber> {
        match self {
            Self::Starting(attempt) => Some(attempt.link.host()),
            Self::Running(running) => match &running.host {
                Host::Up(up) => Some(up.host),
                Host::Restarting { link, .. } => Some(link.host()),
                Host::Gone => None,
            },
            Self::Unasked | Self::Failed => None,
        }
    }

    /// The host whose next read is due, which is issued at `now`.
    pub(super) fn read_on(&mut self, now: Time) -> Option<HostNumber> {
        let up = self.up_mut()?;
        match up.read {
            Read::InFlight { .. } => None,
            Read::HeldBack => {
                up.read = Read::InFlight { since: now };
                Some(up.host)
            }
        }
    }

    /// Whether what its host sends next is no part's: read whatever is still
    /// to play.
    pub(super) fn starts(&self) -> bool {
        match self {
            Self::Starting(_) => true,
            Self::Running(running) => matches!(running.host, Host::Restarting { .. }),
            Self::Unasked | Self::Failed => false,
        }
    }

    /// The part the host owes, if it owes one, is cancelled: its host, to
    /// tell.
    pub(super) fn cancel(&mut self) -> Option<(HostNumber, OutputGeneration)> {
        let up = self.up_mut()?;
        let Owes::Since { owed, .. } = &mut up.owes else {
            return None;
        };
        owed.iter_mut().find_map(|owed| match owed {
            Owed::Speak { generation, .. } => {
                let generation = *generation;
                *owed = Owed::Drain(generation);
                Some((up.host, generation))
            }
            Owed::Ready | Owed::Setting(..) | Owed::Drain(_) => None,
        })
    }
}

fn out_of_turn(frame: &FromHost) -> String {
    format!("it sent {frame:?} out of turn")
}

impl State {
    /// The first time at which a host is late, one that has owed for
    /// `hang_timeout` being hung.
    pub(super) fn hosts_due(&self, hang_timeout: Duration) -> Option<Time> {
        let synth = match &self.synth {
            Synth::Starting(attempt) => Some(attempt.due),
            Synth::Running(running) => match &running.host {
                Host::Up(up) => up.hung_at(hang_timeout),
                Host::Restarting { due, .. } => Some(*due),
                Host::Gone => None,
            },
            Synth::Unasked | Synth::Failed => None,
        };
        let ending = self.ending.values().filter_map(|ending| match ending {
            Ending::Finishing { due } | Ending::Closing { due } => Some(*due),
            Ending::Ended => None,
        });
        synth.into_iter().chain(ending).min()
    }
}

/// Logs which settings the next start of `synthesizer` goes without.
fn left_out(synthesizer: &SynthId, lost: &[(SettingId, SettingValue)]) {
    let dropped: Vec<_> = lost.iter().map(|(id, _)| id).collect();
    log::warning!(
        Category::Synthesizers,
        synth = %synthesizer,
        ?dropped,
        "the synthesizer's next start goes without these settings"
    );
}

/// The value of `id` among `values`.
fn value_of(id: &SettingId, values: &Values) -> Option<SettingValue> {
    let found = values.iter().find(|(of, _)| of == id);
    found.map(|(_, value)| value.clone())
}

impl Step<'_> {
    /// Does what Core asks: a start once, before all else, and then changes of
    /// the synthesizer that runs.
    // TODO(port): another synthesizer than the one that runs, with the
    // settings dialog (docs/design/settings-owner.md).
    pub(super) fn apply(&mut self, request: RequestNumber, asked: SynthRequest) {
        match (&self.state.synth, asked) {
            (
                Synth::Unasked,
                SynthRequest::Start {
                    first,
                    fallbacks,
                    trim_leading_silence,
                },
            ) => {
                let shared = after(self.now, SYNTHS_START_LIMIT);
                let left = std::iter::once(first).chain(fallbacks).collect();
                self.try_next(request, left, Vec::new(), trim_leading_silence, shared);
            }
            (Synth::Running(running), SynthRequest::Change(only))
                if only.synthesizer == running.synthesizer =>
            {
                self.change(request, &only.settings);
            }
            (Synth::Unasked | Synth::Starting(_) | Synth::Running(_) | Synth::Failed, asked) => {
                log::defect!(
                    Category::Synthesizers,
                    ?asked,
                    "speech was asked for a synthesizer it cannot change to"
                );
            }
        }
    }

    /// Tries the next of `left`. All but the last share the time until
    /// `shared`; the last has a limit of its own, from now. With none left,
    /// there is no speech.
    fn try_next(
        &mut self,
        request: RequestNumber,
        mut left: VecDeque<Wanted>,
        mut tried: Vec<Unstarted>,
        trims: bool,
        shared: Time,
    ) {
        while let Some(trying) = left.pop_front() {
            let due = if left.is_empty() {
                after(self.now, LAST_SYNTH_START_LIMIT)
            } else {
                shared
            };
            if due > self.now {
                let link = StartingLink::Launching(self.launch(trying.synthesizer.clone()));
                self.state.synth = Synth::Starting(Attempt {
                    request,
                    trying,
                    left,
                    tried,
                    trims,
                    due,
                    link,
                });
                return;
            }
            tried.push(Unstarted {
                synthesizer: trying.synthesizer,
                step: "starting".to_owned(),
                why: "the time all but the last share had passed".to_owned(),
            });
        }
        self.state.synth = Synth::Failed;
        self.give(Effect::Core(ToCore::NoSpeech(tried)));
    }

    fn launch(&mut self, synthesizer: SynthId) -> HostNumber {
        let host = self.state.next_host;
        self.state.next_host = HostNumber(host.0.saturating_add(1));
        self.give(Effect::Hosts(ToHosts::Launch { host, synthesizer }));
        host
    }

    /// Starts the running synthesizer's host again, for something to say. It is
    /// given the values held once it is ready.
    pub(super) fn start_again(&mut self) {
        let Synth::Running(running) = &self.state.synth else {
            return;
        };
        let synthesizer = running.synthesizer.clone();
        log::warning!(
            Category::Synthesizers,
            synth = %synthesizer, "starting the synthesizer host again"
        );
        let link = StartingLink::Launching(self.launch(synthesizer));
        let due = after(self.now, LAST_SYNTH_START_LIMIT);
        if let Synth::Running(running) = &mut self.state.synth {
            running.host = Host::Restarting { due, link };
        }
    }

    /// Core's shell launched `host`: it owes its `Ready`. One given up
    /// meanwhile is read until it has started, and then let go of.
    pub(super) fn launched(&mut self, host: HostNumber) {
        match self.state.ending.get(&host) {
            Some(Ending::Finishing { .. }) => return self.give(Effect::ReadOn(host)),
            Some(Ending::Closing { .. } | Ending::Ended) => {
                self.give(Effect::Hosts(ToHosts::ClosePipe(host)));
                let why = "it was launched after it was given up";
                return self.give(Effect::Hosts(ToHosts::EndChild { host, why }));
            }
            None => {}
        }
        let now = self.now;
        if let Some(link) = self.state.synth.link_mut()
            && matches!(link, StartingLink::Launching(launching) if *launching == host)
        {
            *link = StartingLink::Awaiting(Up {
                host,
                read: Read::HeldBack,
                owes: Owes::Since {
                    first: now,
                    owed: NonEmpty::of(Owed::Ready),
                },
            });
        }
    }

    pub(super) fn launch_failed(&mut self, host: HostNumber, why: &str) {
        if self.state.ending.remove(&host).is_none() && self.state.synth.host() == Some(host) {
            self.start_failed(why, LetGo::Unlaunched);
        }
    }

    /// The process of `host`, whose pipe was closed, exited with `code`, where it
    /// could be read. Its exit is waited for from [`ToHosts::ClosePipe`] on, so
    /// none comes of a host still used.
    pub(super) fn exited(&mut self, host: HostNumber, code: Option<u32>) {
        log::debug!(
            Category::Synthesizers,
            ?host,
            ?code,
            "a synthesizer host exited"
        );
        self.state.ending.remove(&host);
    }

    /// `host` can be used no longer, for `why`.
    pub(super) fn lose(&mut self, host: HostNumber, why: &str) {
        match self.state.ending.get(&host) {
            Some(Ending::Finishing { .. }) => return self.close_pipe(host),
            Some(Ending::Closing { .. } | Ending::Ended) => return,
            None => {}
        }
        if self.state.synth.host() != Some(host) {
            return;
        }
        log::warning!(
            Category::Synthesizers,
            ?host,
            why,
            "a synthesizer host is lost"
        );
        if self.state.synth.starts() {
            return self.start_failed(why, LetGo::Lost);
        }
        let Synth::Running(running) = &mut self.state.synth else {
            return;
        };
        let Host::Up(up) = std::mem::replace(&mut running.host, Host::Gone) else {
            return;
        };
        self.close_pipe(host);
        self.failed_at(up.first_setting(), None, why);
        if let Some(generation) = up.speaking() {
            self.hand_back(generation, &format!("the synthesizer host ended: {why}"));
        }
    }

    /// Lets go of the pipe of `host`, which exits by it.
    fn close_pipe(&mut self, host: HostNumber) {
        self.give(Effect::Hosts(ToHosts::ClosePipe(host)));
        let due = after(self.now, CLOSING_LIMIT);
        self.state.ending.insert(host, Ending::Closing { due });
    }

    fn let_go(&mut self, link: &StartingLink, how: LetGo) {
        let host = link.host();
        match (link, how) {
            (_, LetGo::Unlaunched) => {}
            (StartingLink::Launching(_) | StartingLink::Awaiting(_), LetGo::Late) => {
                let due = after(self.now, FINISHING_LIMIT);
                self.state.ending.insert(host, Ending::Finishing { due });
            }
            (_, LetGo::Late | LetGo::Lost) => self.close_pipe(host),
        }
    }

    /// The host that was starting will not run.
    fn start_failed(&mut self, why: &str, how: LetGo) {
        match std::mem::replace(&mut self.state.synth, Synth::Failed) {
            Synth::Starting(attempt) => self.give_up(attempt, why, how),
            Synth::Running(mut running) => {
                log::warning!(
                    Category::Synthesizers,
                    synth = %running.synthesizer,
                    why,
                    "the synthesizer's host did not start again"
                );
                let host = std::mem::replace(&mut running.host, Host::Gone);
                self.state.synth = Synth::Running(running);
                if let Host::Restarting { mut link, .. } = host {
                    let at = link.up_mut().and_then(|up| up.first_setting());
                    self.failed_at(at, Some(how), why);
                    self.let_go(&link, how);
                }
                // What it was started for ends, and the next utterance tries
                // again.
                let why = format!("the synthesizer host did not start again: {why}");
                match self.state.handed.back() {
                    Some(on) if on.rest.is_some() => {
                        self.fail(self.state.handed.len().saturating_sub(1), &why);
                    }
                    Some(_) | None => self.fail_front(&why),
                }
            }
            other @ (Synth::Unasked | Synth::Failed) => self.state.synth = other,
        }
    }

    /// Logs a start of `synthesizer` that failed for `why`, `at` a setting or
    /// before any, and tells the plane.
    fn unstarted(&mut self, synthesizer: &SynthId, at: Option<&SettingId>, why: &str) -> Unstarted {
        let step = match at {
            Some(setting) => format!("applying the setting {setting}"),
            None => "starting".to_owned(),
        };
        let unstarted = Unstarted {
            synthesizer: synthesizer.clone(),
            step,
            why: why.to_owned(),
        };
        log::warning!(
            Category::Synthesizers,
            ?unstarted,
            "a synthesizer's start failed"
        );
        self.give(Effect::Plane(ToPlane::Unstarted(unstarted.clone())));
        unstarted
    }

    /// Gives up the synthesizer tried for the next. The last left, lost or
    /// too slow at a setting, is started again without that one and those after
    /// it: speech with default settings is better than none.
    fn give_up(&mut self, attempt: Attempt, why: &str, how: LetGo) {
        let Attempt {
            request,
            mut trying,
            left,
            mut tried,
            trims,
            due,
            link,
        } = attempt;
        let unanswered = link.unanswered();
        let at = unanswered.first().map(|(id, _)| id);
        tried.push(self.unstarted(&trying.synthesizer, at, why));
        self.let_go(&link, how);
        if !left.is_empty() || unanswered.is_empty() {
            return self.try_next(request, left, tried, trims, due);
        }
        trying.settings.retain(|held| !unanswered.contains(held));
        left_out(&trying.synthesizer, &unanswered);
        self.try_next(request, VecDeque::from([trying]), tried, trims, due);
    }

    /// Takes a completed read of `host`, whose next is not issued yet.
    pub(super) fn take_read(&mut self, host: HostNumber, frames: Vec<FromHost>) {
        match self.state.ending.get(&host) {
            // It has started, or could not.
            Some(Ending::Finishing { .. }) if !frames.is_empty() => return self.close_pipe(host),
            Some(Ending::Finishing { .. }) => return self.give(Effect::ReadOn(host)),
            Some(Ending::Closing { .. } | Ending::Ended) => return,
            None => {}
        }
        if self.state.synth.host() != Some(host) {
            return;
        }
        if let Some(up) = self.state.synth.up_mut() {
            up.read = Read::HeldBack;
        }
        for (message, frame) in frames.into_iter().enumerate() {
            if let Err(why) = self.take_frame(message, frame) {
                return self.lose(host, &why);
            }
        }
    }

    /// Takes one message of the host's, which is of the first it owes, or
    /// says why the host is to be let go of.
    fn take_frame(&mut self, message: usize, frame: FromHost) -> Result<(), String> {
        let up = self.state.synth.up_mut();
        let Some(owed) = up.and_then(|up| up.owed().next().cloned()) else {
            return Err(out_of_turn(&frame));
        };
        match (owed, frame) {
            (Owed::Ready, FromHost::Ready(description)) => self.ready(description),
            (Owed::Ready, FromHost::Unavailable(why)) => return Err(why),
            (Owed::Setting(id, value), FromHost::SettingApplied { refused, values }) => {
                self.applied(id, &value, refused, values);
            }
            (Owed::Drain(drained), frame) if frame.part() == Some(drained) => {
                if matches!(frame, FromHost::Done(_) | FromHost::Failed(..)) {
                    self.answered();
                }
            }
            (
                Owed::Speak {
                    generation,
                    leading,
                },
                frame,
            ) if frame.part() == Some(generation) => {
                self.feed(generation, leading, message, frame);
            }
            (_, frame) => return Err(out_of_turn(&frame)),
        }
        Ok(())
    }

    fn answered(&mut self) {
        if let Some(up) = self.state.synth.up_mut() {
            up.answered();
        }
    }

    /// Takes a message of the part `generation`, which the host speaks.
    fn feed(
        &mut self,
        generation: OutputGeneration,
        leading: Leading,
        message: usize,
        frame: FromHost,
    ) {
        let on = self.state.holds(generation);
        let on = on.and_then(|at| self.state.handed.get(at));
        let utterance = on.map(|on| on.utterance.id());
        match frame {
            FromHost::FirstAudio(_, timing) => {
                if let Some(utterance) = utterance {
                    self.state.latency.timing(utterance, timing, self.now);
                }
            }
            FromHost::Pcm(_, chunk) => {
                let skip = match leading {
                    Leading::Silence => chunk.quiet.min(chunk.frames),
                    Leading::Passed => 0,
                };
                let audible = skip < chunk.frames;
                if let Some(utterance) = utterance {
                    self.state.latency.audio(utterance, audible, self.now);
                }
                if audible {
                    self.heard_first();
                    self.push_audio((generation, utterance), message, chunk, skip);
                }
            }
            FromHost::Mark(_, mark) => self.place(generation, mark),
            FromHost::Done(_) => {
                self.answered();
                self.finish_part(generation);
            }
            FromHost::Failed(_, why) => {
                self.answered();
                self.synthesis_failed(generation, &why);
            }
            // Of no part.
            FromHost::Ready(_) | FromHost::Unavailable(_) | FromHost::SettingApplied { .. } => {}
        }
    }

    /// The part the host speaks has begun to be heard.
    fn heard_first(&mut self) {
        if let Some(up) = self.state.synth.up_mut()
            && let Owes::Since { owed, .. } = &mut up.owes
            && let Owed::Speak { leading, .. } = owed.first_mut()
        {
            *leading = Leading::Passed;
        }
    }

    /// Asks the host for the part `generation`.
    pub(super) fn ask(
        &mut self,
        generation: OutputGeneration,
        sequence: crate::driver::SpeechSequence,
    ) {
        let now = self.now;
        if let Synth::Running(running) = &mut self.state.synth
            && let Host::Up(up) = &mut running.host
        {
            let leading = if running.trims && !sequence.begins_with_break() {
                Leading::Silence
            } else {
                Leading::Passed
            };
            up.owe(
                Owed::Speak {
                    generation,
                    leading,
                },
                now,
            );
            let host = up.host;
            let message = ToHost::Speak {
                generation,
                sequence,
            };
            self.give(Effect::Host(host, message));
        }
    }

    /// The host started: it is given each setting wanted that it has, in its
    /// own order, which puts the voice first. A value out of a setting's
    /// range is left out, and the host keeps its own.
    fn ready(&mut self, description: HostDescription) {
        self.answered();
        let wanted = match &self.state.synth {
            Synth::Starting(attempt) => attempt.trying.settings.clone(),
            Synth::Running(running) => running.values.values(),
            Synth::Unasked | Synth::Failed => return,
        };
        let mut given = Vec::new();
        for descriptor in &description.settings {
            let id = descriptor.id();
            let Some((id, value)) = wanted.iter().find(|(wanted, _)| wanted == id) else {
                continue;
            };
            match crate::host::validate(std::iter::once(descriptor), id, value) {
                Ok(()) => given.push((id.clone(), value.clone())),
                Err(why) => {
                    let runs = value_of(id, &description.values);
                    self.refused(id.clone(), why.to_string(), runs.as_ref());
                }
            }
        }
        let now = self.now;
        let Some(link) = self.state.synth.link_mut() else {
            return;
        };
        let host = link.host();
        let StartingLink::Awaiting(mut up) = std::mem::replace(link, StartingLink::Launching(host))
        else {
            return;
        };
        for (id, value) in &given {
            up.owe(Owed::Setting(id.clone(), value.clone()), now);
        }
        *link = StartingLink::Applying(Applying { up, description });
        for (id, value) in given {
            self.give(Effect::Host(host, ToHost::SetSetting { id, value }));
        }
        self.run_if_applied();
    }

    /// The synthesizer keeps its own value of `setting`, `runs`, for `why`.
    fn refused(&mut self, setting: SettingId, why: String, runs: Option<&SettingValue>) {
        let synthesizer = match &self.state.synth {
            Synth::Starting(attempt) => attempt.trying.synthesizer.clone(),
            Synth::Running(running) => running.synthesizer.clone(),
            Synth::Unasked | Synth::Failed => return,
        };
        log::warning!(
            Category::Synthesizers,
            synth = %synthesizer,
            %setting,
            why,
            ?runs,
            "setting refused; keeping the synthesizer's own value"
        );
        self.give(Effect::Plane(ToPlane::SettingRefused {
            synthesizer,
            setting,
            why,
        }));
    }

    /// The host answered the setting `id` given `value`, and runs `values`.
    fn applied(
        &mut self,
        id: SettingId,
        value: &SettingValue,
        refused: Option<String>,
        values: Values,
    ) {
        self.answered();
        if let Synth::Running(running) = &mut self.state.synth {
            running.values.answered(&id, value);
        }
        if let Some(why) = refused {
            let runs = value_of(&id, &values);
            self.refused(id, why, runs.as_ref());
        }
        if let Some(StartingLink::Applying(applying)) = self.state.synth.link_mut() {
            applying.description.values = values;
            return self.run_if_applied();
        }
        if let Synth::Running(running) = &mut self.state.synth
            && !running.owes_a_setting()
        {
            running.values = Held::told(values);
        }
        self.answer();
    }

    /// The host runs once it has answered every setting. It answers Core's
    /// request, that of the start or of a change since; a host started again
    /// with none to answer tells no one.
    fn run_if_applied(&mut self) {
        let applied = matches!(
            self.state.synth.link_mut(),
            Some(StartingLink::Applying(Applying {
                up: Up {
                    owes: Owes::Nothing,
                    ..
                },
                ..
            }))
        );
        if !applied {
            return;
        }
        let (synthesizer, asked, trims, link, first) =
            match std::mem::replace(&mut self.state.synth, Synth::Failed) {
                Synth::Starting(attempt) => (
                    attempt.trying.synthesizer,
                    Some(attempt.request),
                    attempt.trims,
                    attempt.link,
                    true,
                ),
                Synth::Running(Running {
                    synthesizer,
                    asked,
                    trims,
                    host: Host::Restarting { link, .. },
                    ..
                }) => (synthesizer, asked, trims, link, false),
                other @ (Synth::Running(_) | Synth::Unasked | Synth::Failed) => {
                    self.state.synth = other;
                    return;
                }
            };
        let StartingLink::Applying(Applying { up, description }) = link else {
            return;
        };
        let HostDescription { settings, values } = description;
        log::info!(Category::Synthesizers, synth = %synthesizer, "synthesizer started");
        if first {
            // Before Core: a client may ask the plane once Core is ready.
            self.give(Effect::Plane(ToPlane::Synthesizer(synthesizer.clone())));
        }
        self.state.synth = Synth::Running(Running {
            synthesizer,
            settings,
            values: Held::told(values),
            trims,
            asked,
            host: Host::Up(up),
        });
        self.answer();
    }

    /// Acts on each host that is late.
    pub(super) fn hosts_timer(&mut self) {
        let (now, hang_timeout) = (self.now, self.hang_timeout);
        let due = |due: Time| due <= now;
        match &self.state.synth {
            Synth::Starting(Attempt { due: at, .. })
            | Synth::Running(Running {
                host: Host::Restarting { due: at, .. },
                ..
            }) if due(*at) => {
                self.start_failed("it had not answered in the time its start has", LetGo::Late);
            }
            Synth::Running(Running {
                host: Host::Up(up), ..
            }) if up.hung_at(hang_timeout).is_some_and(due) => {
                self.lose(up.host, &format!("it sent nothing for {hang_timeout:?}"));
            }
            Synth::Running(_) | Synth::Starting(_) | Synth::Unasked | Synth::Failed => {}
        }
        for (host, ending) in &mut self.state.ending {
            let host = *host;
            let why = match ending {
                Ending::Finishing { due: at } if due(*at) => {
                    let close = ToHosts::ClosePipe(host);
                    self.effects.push(Effect::Hosts(close));
                    "it was given up and did not start"
                }
                Ending::Closing { due: at } if due(*at) => {
                    "its pipe was closed and it did not exit"
                }
                Ending::Finishing { .. } | Ending::Closing { .. } | Ending::Ended => continue,
            };
            let end = ToHosts::EndChild { host, why };
            self.effects.push(Effect::Hosts(end));
            *ending = Ending::Ended;
        }
    }
}
