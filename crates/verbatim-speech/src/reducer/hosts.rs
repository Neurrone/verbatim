//! The synthesizer that runs and its host: what it owes and its end. Starting
//! it is in `starting`, and changing its settings in `changing`.

use std::collections::VecDeque;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::{RequestNumber, Time};

use super::messages::{Effect, FromHost, HostNumber, ToHost, ToHosts};
use super::non_empty::NonEmpty;
use super::{OutputGeneration, State, Step, after};
use verbatim_model::synth::{
    Setting, SettingId, SettingValue, SynthId, Unstarted, Values, Wanted, WholeSpeech,
};

mod changing;
mod starting;

use changing::Held;
pub(super) use changing::LeftOut;
use starting::LetGo;

/// How long a host may owe a message, with a read of it in flight, before it
/// is judged hung. A synthesizer produces audio many times faster than real
/// time, so this long without a message is never normal.
pub(super) const HANG_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a host whose pipe was closed has to exit.
const CLOSING_LIMIT: Duration = Duration::from_secs(1);

/// The synthesizer.
#[derive(Debug, Serialize, Deserialize)]
pub(super) enum Synth {
    /// Core has not said which yet.
    Unasked,
    Starting(Attempt),
    Running(Running),
    /// None started: only Core's end leaves it, and all that is said until then
    /// ends as failed.
    Failed,
}

/// A start of the first synthesizer of a list that can.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Attempt {
    request: RequestNumber,
    trying: Wanted,
    left: VecDeque<Wanted>,
    tried: Vec<Unstarted>,
    whole: WholeSpeech,
    /// When the one tried is given up.
    due: Time,
    link: StartingLink,
}

/// The synthesizer that runs.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Running {
    synthesizer: SynthId,
    /// Its settings, as the host that last started told them before it was given
    /// any: each at the synthesizer's own value, which one Core does not name is
    /// to have.
    own: Vec<Setting>,
    values: Held,
    whole: WholeSpeech,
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
    /// Speech's shell launches it.
    Launching(HostNumber),
    /// It owes its `Ready`.
    Awaiting(Up),
    /// It owes the answer to each setting.
    Applying(Applying),
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Applying {
    up: Up,
    /// The synthesizer's settings, told before it was given any.
    own: Vec<Setting>,
    /// Its values as of its last answer.
    values: Values,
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
    /// Speech's shell was told to end it.
    Ended,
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

/// The value of `id` among `values`.
fn value_of(id: &SettingId, values: &Values) -> Option<SettingValue> {
    let found = values.iter().find(|(of, _)| of == id);
    found.map(|(_, value)| value.clone())
}

impl Step<'_> {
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
        match (up.owed().next(), up.speaking()) {
            (Some(Owed::Speak { generation, .. }), _) => {
                let why = format!("the synthesizer host ended: {why}");
                self.synthesis_failed(*generation, &why);
            }
            // It had not come to the part, so the next host says it.
            (_, Some(generation)) => self.drop_from(generation),
            (_, None) => {}
        }
    }

    /// Lets go of the pipe of `host`, which exits by it.
    fn close_pipe(&mut self, host: HostNumber) {
        self.give(Effect::Hosts(ToHosts::ClosePipe(host)));
        let due = after(self.now, CLOSING_LIMIT);
        self.state.ending.insert(host, Ending::Closing { due });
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
            (Owed::Ready, FromHost::Ready(own)) => self.ready(own),
            (Owed::Ready, FromHost::Unavailable(why)) => return Err(why),
            (Owed::Setting(id, value), FromHost::SettingApplied { refused, values }) => {
                self.applied(&id, &value, refused, values);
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
            let leading = if running.whole.trim_leading_silence && !sequence.begins_with_break() {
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

    /// The host answered the setting `id` given `value`, and runs `values`.
    /// Where it has another value than that, the last that ran is put back.
    fn applied(
        &mut self,
        id: &SettingId,
        value: &SettingValue,
        refused: Option<String>,
        values: Values,
    ) {
        self.answered();
        let told = value_of(id, &values);
        let last = if refused.is_none() && told.as_ref() == Some(value) {
            if let Synth::Running(running) = &mut self.state.synth {
                running.values.ran(id, value);
            }
            None
        } else {
            self.leave_out(id, value)
        };
        if let Some(why) = refused {
            let runs = last.as_ref().or(told.as_ref());
            self.refused(id.clone(), why, runs);
        }
        if let Some(last) = last
            && Some(&last) != told.as_ref()
        {
            self.give_setting(id, &last);
        }
        if let Some(StartingLink::Applying(applying)) = self.state.synth.link_mut() {
            applying.values = values;
            return self.run_if_applied();
        }
        if let Synth::Running(running) = &mut self.state.synth
            && !running.owes_a_setting()
        {
            running.values = Held::told(values);
        }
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
