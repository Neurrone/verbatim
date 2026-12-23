//! `HostedSynth`: a synthesizer running in a synthesizer host process
//! (decision D18), seen by the speech manager as an ordinary
//! [`SynthDriver`].
//!
//! Each `HostedSynth` owns one `verbatim-synth-host.exe`, launched contained
//! in a kill-on-close job over two overlapped pipes, and talks to it with
//! the protocol in [`verbatim_speech::hosting`], each message a frame of
//! the transport ([`verbatim_process::transport`]). The host lives exactly
//! as long as the driver: dropping the driver ends the process.
//!
//! The synth thread reads the host's pipe itself.
//! While it waits
//! for the host it waits on the pipe's read and on its utterance's cancel
//! together, so a cancel is written to the host at once. Having written
//! it, the driver returns: it does not wait for the host to end the
//! utterance. It remembers the utterance as draining, and whenever it next
//! reads from the host, for the next utterance or for a setting's answer,
//! it drops every frame of a draining utterance, its `Done` or `Failed`
//! included, unread by anyone. So the next utterance's `Speak` goes right
//! behind the `Cancel`, and the host reads both at its next chunk.
//!
//! Recovery. A host that exits, or answers out of turn, fails the request
//! in flight and is ended; so does a hung one, which has owed the driver a
//! message for [`HANG_TIMEOUT`] and sent nothing. It owes one from the
//! moment a request is written to it while it owes nothing until it has
//! ended that request and every utterance draining. The time counts from
//! the latest of that moment, the last frame read from it, and the sink
//! handing back the last message relayed, so time the sink spends blocked
//! while playback is behind never counts, but the time an utterance
//! drains does: a host frozen while its utterances keep being cancelled,
//! each before the limit, is still found, at the next request or in the
//! next wait, and never by a timer of its own. The next request starts a
//! new host and gives it the settings the old one had; one it refuses keeps
//! the new host's own value. A synthesis error
//! the host reports in turn fails only that utterance, and the host
//! carries on. A host that dies while an utterance drains is found at the
//! next request.
//!
//! Starting. As Core starts, the speech manager gives a driver a time to
//! give up at, which bounds the wait for the host's `Ready` and for each
//! saved setting's answer in place of [`HANG_TIMEOUT`]; a host lost by then
//! is ended, and no new one is started for the settings left.
//!
//! Commands are written whole before the driver goes on: the host keeps a
//! read of its command pipe in flight at all times, even while it waits
//! to write audio, so a write waits only on a host that is frozen outright,
//! and then only until the host is judged hung. That write is never
//! cancelled: the host is ended with the write still in flight, and the
//! write ends as the pipe closes.
//!
//! Backpressure crosses the process boundary unchanged: the driver reads a
//! frame only once the sink has taken the one before, and the pipe the
//! host writes to has a small buffer, so the host's synthesizer waits when
//! the audio device is behind.
//!
//! Tier: Windows-specific. `HostedSynth` runs on the speech manager's synth thread, which reads the host's pipe itself. Start reading at `HostedSynth`'s `speak`; the host's side is `verbatim-synth-host`.
//!
//! - A crashing, hanging or leaking synthesizer takes down only its host, and the next utterance starts a new one.
//! - A cancel is written to the host at once and the driver does not wait for the host to end the utterance: it drops the draining utterance's frames the next time it reads, so the next utterance's `Speak` goes right behind the `Cancel`.

// Unit tests may panic, index, cast and compute freely.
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
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used
    )
)]
#![forbid(unsafe_code)]

use serde_json::json;
use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use verbatim_log::{self as log, Category};
use verbatim_recording::hash::fnv1a;
use verbatim_recording::line::{Json, Recorded, Synth};
use verbatim_recording::recorder::{Carrier, Observed, Recorder, SpeechLines as _, carrier};

use verbatim_audio::OutputGeneration;
use verbatim_process::clock::now_us;
use verbatim_process::event::{Event, wait_any};
use verbatim_process::log::ProcessName;
use verbatim_process::overlapped::{End, Flow, pipe};
use verbatim_process::transport::{EventReader, EventWriter, Taken, put_frame};
use verbatim_process::{ChildEnds, ChildSpec, Contained};
use verbatim_speech::hosting::{
    FromHost, HostDescription, HostTiming, Samples, ToHost, decode_from_host, encode_to_host,
};
use verbatim_speech::{
    SettingDescriptor, SettingId, SettingValue, SpeechSequence, SynthDriver, SynthError,
    SynthFactory, SynthId, SynthSink, SynthTiming, quiet_frames,
};

/// How long a host may stay silent while it owes the driver a message (its
/// `Ready`, a request's answer, or a cancelled utterance's end) before it
/// is judged hung and ended. A synthesizer produces audio many times
/// faster than real time, so ten seconds without a message is never
/// normal. A driver started with a time to give up at is bounded by that
/// until its saved settings are applied.
pub const HANG_TIMEOUT: Duration = Duration::from_secs(10);

/// The buffer of the pipe the host writes PCM to, and how much a read of
/// it asks for while a frame's length is unknown: about 90 ms of 22 kHz
/// mono each, so the host cannot run far ahead of playback.
const PIPE_BUFFER: u32 = 4_096;

/// A synthesizer in a host process.
pub struct HostedSynth {
    exe: PathBuf,
    synth: SynthId,
    /// The process's recorder, which each host's commands and answers are
    /// written to.
    recorder: &'static Recorder,
    description: HostDescription,
    host: Option<Host>,
}

/// One running host process.
struct Host {
    commands: EventWriter,
    replies: EventReader,
    /// Messages read and not yet handled, in order.
    read: VecDeque<FromHost>,
    /// Why the reading of the host's pipe ended, once it has.
    ended: Option<String>,
    /// Utterances cancelled whose `Done` or `Failed` has not been read:
    /// every frame of theirs is dropped as it is read.
    draining: VecDeque<OutputGeneration>,
    /// The number of the next utterance asked of it.
    next: OutputGeneration,
    /// Since when the host has owed a message and sent none: the latest of
    /// the last frame read from it, the sink handing back after the last
    /// message relayed, and the request written while it owed nothing. It
    /// is judged hung [`HANG_TIMEOUT`] after this.
    silent_since: Instant,
    /// Ends the process when dropped.
    contained: Contained,
    /// What writes its commands and answers to the process's recording.
    lines: Carrier<carrier::Speech>,
    life: Life,
}

/// A host's launch and end in the process's recording, the end's line written
/// as this is dropped with it.
struct Life {
    lines: Carrier<carrier::Speech>,
    synth: SynthId,
    pid: u32,
    /// Why it ended: its driver was let go, where nothing went wrong.
    why: String,
}

impl Life {
    fn begins(recorder: &'static Recorder, synth: &SynthId, pid: u32) -> Self {
        let life = Self {
            lines: Carrier::of(recorder),
            synth: synth.clone(),
            pid,
            why: "its driver was let go".to_owned(),
        };
        life.line("host_started", &json!({"synth": synth, "pid": pid}));
        life
    }

    fn line(&self, what: &str, item: &serde_json::Value) {
        self.lines
            .observe(|| Recorded::of(what, item).map(Observed::Speech));
    }

    /// Notes `error` as why it ends.
    fn fails(&mut self, error: SynthError) -> SynthError {
        self.why = error.to_string();
        error
    }
}

impl Drop for Life {
    fn drop(&mut self) {
        let Self {
            synth, pid, why, ..
        } = self;
        let ended = json!({"synth": synth, "pid": pid, "why": why});
        self.line("host_ended", &ended);
    }
}

/// What a wait for the host brought.
enum Next {
    /// A message, not of a draining utterance.
    Message(FromHost),
    /// The utterance's cancel woke the wait.
    Cancelled,
}

/// Why a host can no longer be used.
enum Lost {
    /// Its pipe ended or failed: the process ended, or was ending.
    Ended(String),
    /// It owed a message for [`HANG_TIMEOUT`] and sent nothing.
    Hung,
    /// It owed a message at the time its start was given up.
    Late,
    /// It sent something out of turn.
    OutOfTurn(String),
}

impl Lost {
    /// A host silent until its start was given up, or until it was judged
    /// hung.
    fn silent(give_up_at: Option<Instant>) -> Self {
        give_up_at.map_or(Self::Hung, |_| Self::Late)
    }

    /// The host hung or misbehaved, rather than ended.
    fn misbehaved(&self) -> bool {
        !matches!(self, Self::Ended(_))
    }

    fn error(&self) -> SynthError {
        SynthError::Synthesis(match self {
            Self::Ended(why) => format!("the synthesizer host ended: {why}"),
            Self::Hung => format!("the synthesizer host sent nothing for {HANG_TIMEOUT:?}"),
            Self::Late => {
                "the synthesizer host had not answered in the time its start has".to_owned()
            }
            Self::OutOfTurn(what) => format!("the synthesizer host sent {what} out of turn"),
        })
    }
}

impl HostedSynth {
    /// Starts a host for synthesizer `synth` from the host executable at
    /// `exe`, and waits for it to describe the synthesizer, until
    /// `give_up_at` or, without one, until it is judged hung.
    ///
    /// # Errors
    ///
    /// Returns [`SynthError::Unavailable`] when the host cannot be started
    /// or its synthesizer cannot.
    pub fn start(
        exe: PathBuf,
        synth: SynthId,
        recorder: &'static Recorder,
        give_up_at: Option<Instant>,
    ) -> Result<Self, SynthError> {
        let (host, description) = Host::start(&exe, &synth, recorder, give_up_at)?;
        Ok(Self {
            exe,
            synth,
            recorder,
            description,
            host: Some(host),
        })
    }

    /// The host process's id, or `None` while no host is running (after one
    /// ended, until the next request starts another).
    #[must_use]
    pub fn process_id(&self) -> Option<u32> {
        self.host.as_ref().map(|host| host.contained.pid)
    }

    /// The running host, starting a new one with the current settings if
    /// the last one ended. A new host that fails while its settings are
    /// restored is ended again, so no reply of its can reach a later
    /// request. A setting it refuses (a voice since uninstalled) is logged
    /// and keeps the value the new host described itself with, so the
    /// values [`setting`](SynthDriver::setting) answers are always those
    /// the running host has: what it started with, and what it accepted.
    fn host(&mut self) -> Result<&mut Host, SynthError> {
        // Between requests a host sends only the last frames of utterances
        // that drain, so anything else already read from it is its end or
        // a message out of turn: either way it is replaced now, before the
        // next request is lost to it. A host whose process has exited is
        // replaced too, whether or not its pipe's end has been read yet.
        // One whose pipe ends only as the request is made fails the
        // request before anything is relayed, which `speak` sends again.
        if let Some(host) = &mut self.host
            && let Err(lost) = host.between_requests()
        {
            self.lose_host(&lost.error());
        } else if self
            .host
            .as_ref()
            .is_some_and(|host| host.contained.has_exited())
        {
            self.lose_host(&SynthError::Synthesis(
                "the synthesizer host ended while idle".to_owned(),
            ));
        }
        let host = if let Some(host) = self.host.take() {
            host
        } else {
            log::warning!(
                Category::Synthesizers,
                synth = %self.synth, "starting the synthesizer host again"
            );
            let (mut host, started) = Host::start(&self.exe, &self.synth, self.recorder, None)?;
            // A host lost part way leaves the values as they were, to give
            // the next one.
            let mut values = started.values;
            for (id, value) in self.description.values.clone() {
                match host.set_setting(&id, value.clone(), None) {
                    Ok(()) => set_value(&mut values, id, value),
                    Err(SynthError::Setting(refusal)) => {
                        log::warning!(
                            Category::Synthesizers,
                            %id, %refusal, "the new synthesizer host refused a setting; it keeps its own value"
                        );
                    }
                    Err(error) => return Err(host.life.fails(error)),
                }
            }
            self.description.values = values;
            host
        };
        Ok(self.host.insert(host))
    }

    /// Notes `result`, the host's answer to setting `id` to `value`: the
    /// value it took, or its loss.
    fn keep(
        &mut self,
        id: &SettingId,
        value: SettingValue,
        result: Result<(), SynthError>,
    ) -> Result<(), SynthError> {
        match &result {
            Ok(()) => set_value(&mut self.description.values, id.clone(), value),
            Err(SynthError::Setting(_)) => {}
            Err(error) => self.lose_host(error),
        }
        result
    }

    /// Ends the host after `error`, so the next request starts a new one.
    fn lose_host(&mut self, error: &SynthError) {
        log::warning!(
            Category::Synthesizers,
            synth = %self.synth, %error, "ending the synthesizer host"
        );
        if let Some(mut host) = self.host.take() {
            host.life.why = error.to_string();
        }
    }
}

/// In a build instrumented for coverage, a driver dropped while Verbatim
/// runs closes its host's pipes and leaves the host to exit by itself on
/// its closed command pipe, as Verbatim's exit does, so it writes its
/// profile; a host lost to a failure is still ended
/// ([`HostedSynth::lose_host`]). Every other build ends it by dropping its
/// [`Contained`].
#[cfg(coverage)]
impl Drop for HostedSynth {
    fn drop(&mut self) {
        if let Some(Host {
            commands,
            replies,
            contained,
            ..
        }) = self.host.take()
        {
            drop(commands);
            drop(replies);
            contained.end_when_pipes_close();
        }
    }
}

impl Host {
    fn start(
        exe: &std::path::Path,
        synth: &SynthId,
        recorder: &'static Recorder,
        give_up_at: Option<Instant>,
    ) -> Result<(Self, HostDescription), SynthError> {
        let unavailable = |error: io::Error| {
            SynthError::Unavailable(format!(
                "start the synthesizer host {}: {error}",
                exe.display()
            ))
        };
        let (to_host, commands_end) =
            pipe(Flow::Outbound, 0, End::Overlapped).map_err(unavailable)?;
        let (from_host, messages_end) =
            pipe(Flow::Inbound, PIPE_BUFFER, End::Overlapped).map_err(unavailable)?;
        let synth_name = synth.0.clone();
        let arguments = move |pipe_in: usize, pipe_out: usize| {
            std::ffi::OsString::from(format!(
                "--pipe-in {pipe_in} --pipe-out {pipe_out} --synth {synth_name}"
            ))
        };
        let contained = verbatim_process::launch_with_ends(
            &ChildSpec {
                exe,
                arguments: &arguments,
                log_name: &ProcessName::synth(&synth.0),
            },
            ChildEnds {
                commands: commands_end,
                messages: messages_end,
            },
        )
        .map_err(unavailable)?;
        let life = Life::begins(recorder, synth, contained.pid);
        let mut host = Self {
            commands: EventWriter::new(to_host).map_err(unavailable)?,
            replies: EventReader::new(
                from_host,
                usize::try_from(PIPE_BUFFER)
                    .map_err(|error| unavailable(io::Error::other(error)))?,
            )
            .map_err(unavailable)?,
            read: VecDeque::new(),
            ended: None,
            draining: VecDeque::new(),
            next: OutputGeneration(1),
            silent_since: Instant::now(),
            contained,
            lines: Carrier::of(recorder),
            life,
        };
        let failed = match host.next(None, give_up_at) {
            Ok(Next::Message(FromHost::Ready(description))) => return Ok((host, description)),
            Ok(Next::Message(FromHost::Unavailable(reason))) => reason,
            Ok(Next::Message(message)) => {
                format!("the synthesizer host began with {message:?}")
            }
            #[expect(
                clippy::unreachable,
                reason = "`next` with no cancel watches no cancel, so it never answers `Cancelled`"
            )]
            Ok(Next::Cancelled) => unreachable!("no cancel is watched"),
            Err(lost) => lost.error().to_string(),
        };
        Err(host.life.fails(SynthError::Unavailable(failed)))
    }

    /// Writes `message` to the host, whole, returning the shared clock's
    /// stamp taken as the write began. A write the host has not taken by
    /// the time it is judged hung is left in flight, never cancelled, and
    /// the host is lost; so is one not taken by `give_up_at`, if given.
    fn send(&mut self, message: &ToHost, give_up_at: Option<Instant>) -> Result<u64, Lost> {
        // A request written to a host that owes nothing starts its time; a
        // cancel is written only while its utterance is owed.
        if self.draining.is_empty() && !matches!(message, ToHost::Cancel(_)) {
            self.silent_since = Instant::now();
        }
        let deadline = give_up_at.unwrap_or_else(|| self.hung_at());
        let commands = &mut self.commands;
        self.lines
            .observe(|| Json::of(message).map(|command| Observed::Synth(Synth::Command(command))));
        stamped(now_us, || {
            write_by(commands, deadline, |buffer| {
                put_frame(buffer, |body| encode_to_host(message, body))
            })
        })
        .map_err(|error| {
            if error.kind() == io::ErrorKind::TimedOut {
                Lost::silent(give_up_at)
            } else {
                Lost::Ended(error.to_string())
            }
        })
    }

    /// When the host is judged hung if it sends nothing before then.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "rewritten by the native synthesizer host; a clock reading plus seconds stays in the clock's range"
    )]
    fn hung_at(&self) -> Instant {
        self.silent_since + HANG_TIMEOUT
    }

    /// The sink has handed back after taking a message: the time it took,
    /// blocked while playback is behind, is never counted against the
    /// host.
    fn handed_back(&mut self) {
        self.silent_since = Instant::now();
    }

    /// Cancels `utterance`, whose `Speak` was written, and notes it as
    /// draining.
    fn cancel(&mut self, utterance: OutputGeneration) -> Result<(), Lost> {
        self.send(&ToHost::Cancel(utterance), None)?;
        self.draining.push_back(utterance);
        Ok(())
    }

    /// Reads once without waiting, if the reading has not ended: whether a
    /// read is now in flight with nothing more to hand out.
    fn fill(&mut self) -> bool {
        if self.ended.is_some() {
            return false;
        }
        let Self {
            replies,
            read,
            lines,
            ..
        } = self;
        let taken = replies.take(|parts| {
            let message = decode_from_host(parts.body, parts.raw)?;
            lines.observe(|| {
                Json::of(&answer(&message)).map(|answer| Observed::Synth(Synth::Answer(answer)))
            });
            read.push_back(message);
            Ok(())
        });
        match taken {
            Taken::Frames => {
                self.silent_since = Instant::now();
                false
            }
            Taken::Waiting => true,
            Taken::Ended(Ok(())) => {
                self.ended = Some("its pipe closed".to_owned());
                false
            }
            Taken::Ended(Err(error)) => {
                self.ended = Some(error.to_string());
                false
            }
        }
    }

    /// The next message read that is not of a draining utterance, dropping
    /// those, waiting for one until `give_up_at` or, without one, until the
    /// host is judged hung; or, when `cancel` is given, its being set, the
    /// utterance's cancel.
    fn next(&mut self, cancel: Option<&Event>, give_up_at: Option<Instant>) -> Result<Next, Lost> {
        loop {
            while let Some(message) = self.read.pop_front() {
                if let Some(utterance) = message.part()
                    && let Some(at) = self.draining.iter().position(|d| *d == utterance)
                {
                    if message.ends_part() {
                        self.draining.remove(at);
                    }
                    continue;
                }
                return Ok(Next::Message(message));
            }
            if let Some(why) = &self.ended {
                return Err(Lost::Ended(why.clone()));
            }
            if !self.fill() {
                continue;
            }
            let deadline = give_up_at.unwrap_or_else(|| self.hung_at());
            let left = deadline.saturating_duration_since(Instant::now());
            let signalled = match cancel {
                Some(cancel) => wait_any(&[self.replies.event(), cancel], Some(left)),
                None => wait_any(&[self.replies.event()], Some(left)),
            };
            match signalled {
                Ok(Some(0)) => {}
                Ok(Some(_)) => return Ok(Next::Cancelled),
                Ok(None) => return Err(Lost::silent(give_up_at)),
                Err(error) => return Err(Lost::Ended(error.to_string())),
            }
        }
    }

    /// Looks over what the host has sent and not yet been handled, as a
    /// request is about to be made, reading what has come without waiting:
    /// only draining utterances' frames may be among it, and those are
    /// dropped. Nothing is read between requests, which leaves a host
    /// blocked in a paced write of a cancelled utterance waiting, at no
    /// cost, until the next one. A host still owing a draining utterance's
    /// end that has sent nothing for [`HANG_TIMEOUT`] is hung, though no
    /// wait for it ran that long: its utterances were cancelled, each
    /// before the limit.
    fn between_requests(&mut self) -> Result<(), Lost> {
        loop {
            if let Some(message) = self.read.front() {
                let draining = message
                    .part()
                    .and_then(|utterance| self.draining.iter().position(|d| *d == utterance));
                let Some(at) = draining else {
                    return Err(Lost::OutOfTurn(format!("{message:?}")));
                };
                if message.ends_part() {
                    self.draining.remove(at);
                }
                self.read.pop_front();
                continue;
            }
            if let Some(why) = &self.ended {
                return Err(Lost::Ended(why.clone()));
            }
            if self.fill() {
                break;
            }
        }
        if !self.draining.is_empty() && Instant::now() >= self.hung_at() {
            return Err(Lost::Hung);
        }
        Ok(())
    }

    fn set_setting(
        &mut self,
        id: &SettingId,
        value: SettingValue,
        give_up_at: Option<Instant>,
    ) -> Result<(), SynthError> {
        let change = ToHost::SetSetting {
            id: id.clone(),
            value,
        };
        let answer = self
            .send(&change, give_up_at)
            .and_then(|_| self.next(None, give_up_at));
        match answer {
            Ok(Next::Message(FromHost::SettingApplied { refused: None, .. })) => Ok(()),
            Ok(Next::Message(FromHost::SettingApplied {
                refused: Some(refusal),
                ..
            })) => Err(SynthError::Setting(refusal)),
            Ok(Next::Message(message)) => Err(SynthError::Synthesis(format!(
                "the synthesizer host answered a setting with {message:?}"
            ))),
            #[expect(
                clippy::unreachable,
                reason = "`next` with no cancel watches no cancel, so it never answers `Cancelled`"
            )]
            Ok(Next::Cancelled) => unreachable!("no cancel is watched"),
            Err(lost) => Err(lost.error()),
        }
    }
}

impl SynthDriver for HostedSynth {
    fn id(&self) -> SynthId {
        self.synth.clone()
    }

    fn supported_settings(&self) -> Vec<SettingDescriptor> {
        self.description.settings.clone()
    }

    fn setting(&self, id: &SettingId) -> Option<SettingValue> {
        self.description
            .values
            .iter()
            .find(|(setting, _)| setting == id)
            .map(|(_, value)| value.clone())
    }

    fn set_setting(&mut self, id: &SettingId, value: SettingValue) -> Result<(), SynthError> {
        let result = self.host()?.set_setting(id, value.clone(), None);
        self.keep(id, value, result)
    }

    fn set_saved_setting(
        &mut self,
        id: &SettingId,
        value: SettingValue,
        give_up_at: Option<Instant>,
    ) -> Result<(), SynthError> {
        let Some(host) = &mut self.host else {
            return Err(SynthError::Unavailable(
                "the synthesizer host has ended".to_owned(),
            ));
        };
        let result = host.set_setting(id, value.clone(), give_up_at);
        self.keep(id, value, result)
    }

    fn places_marks(&self) -> bool {
        true
    }

    fn changes_pitch(&self) -> bool {
        true
    }

    fn speak(
        &mut self,
        sequence: &SpeechSequence,
        sink: &mut dyn SynthSink,
    ) -> Result<(), SynthError> {
        // A host can die at any moment, and ending a process is not
        // immediate, so a request can reach a host that is already dying.
        // If its pipe ended before any of the utterance was relayed,
        // nothing was heard, so it is sent once more to a fresh host. An
        // utterance cut off part-way fails, and so does one whose host hung
        // or answered out of turn, which a second host would likely repeat.
        let mut relayed = false;
        let host = self.host()?;
        match speak_with(host, sequence, sink, &mut relayed) {
            Ok(outcome) => return outcome,
            Err(lost) => {
                let error = lost.error();
                self.lose_host(&error);
                if relayed || lost.misbehaved() || sink.is_cancelled() {
                    return Err(error);
                }
            }
        }
        let host = self.host()?;
        speak_with(host, sequence, sink, &mut relayed).unwrap_or_else(|lost| {
            let error = lost.error();
            self.lose_host(&error);
            Err(error)
        })
    }
}

/// Runs one utterance on `host`, relaying its audio and marks to `sink`,
/// until the host ends it, or until it is cancelled, which is written to
/// the host and returns at once. The outer error means the host is no
/// longer usable; the inner result is the utterance's own outcome, which
/// the host reported in turn. `relayed` records whether anything was
/// passed to the sink.
fn speak_with(
    host: &mut Host,
    sequence: &SpeechSequence,
    sink: &mut dyn SynthSink,
    relayed: &mut bool,
) -> Result<Result<(), SynthError>, Lost> {
    let utterance = host.next;
    host.next = utterance.next();
    let asked_at_us = now_us();
    let speak = ToHost::Speak {
        generation: utterance,
        sequence: sequence.clone(),
    };
    let sent_at_us = host.send(&speak, None)?;
    // The cancel sets this utterance's own event, which the wait below
    // watches with the pipe, so the host is told at once, even before it
    // has sent any audio, and nothing wakes at intervals to look. A waker
    // of an earlier utterance, called late, sets that utterance's event.
    // It is registered once the request is written.
    let cancelled =
        Arc::new(Event::new().map_err(|error| Lost::Ended(format!("create an event: {error}")))?);
    let wake = Arc::clone(&cancelled);
    sink.on_cancel(Box::new(move || wake.set()));
    loop {
        // Checked at each wake, which is the cancel's own or a reply's, so a
        // sink that keeps no waker is still heard at its next reply.
        if sink.is_cancelled() {
            host.cancel(utterance)?;
            return Ok(Ok(()));
        }
        let message = match host.next(Some(&cancelled), None)? {
            Next::Message(message) => message,
            Next::Cancelled => continue,
        };
        if message.part() != Some(utterance) {
            return Err(Lost::OutOfTurn(format!("{message:?}")));
        }
        match message {
            FromHost::FirstAudio(_, timing) => {
                let taken_at_us = now_us();
                sink.synth_timing(split_synthesis(
                    &DriverStamps {
                        asked: asked_at_us,
                        sent: sent_at_us,
                        taken: taken_at_us,
                    },
                    timing,
                ));
            }
            FromHost::Pcm(_, Samples { format, samples }) => {
                *relayed = true;
                if sink.push_pcm(format, &samples).is_break() {
                    host.cancel(utterance)?;
                    return Ok(Ok(()));
                }
            }
            FromHost::Mark(_, mark) => {
                *relayed = true;
                sink.index_reached(mark);
            }
            FromHost::Done(_) => return Ok(Ok(())),
            FromHost::Failed(_, reason) => return Ok(Err(SynthError::Synthesis(reason))),
            other @ (FromHost::Ready(_)
            | FromHost::Unavailable(_)
            | FromHost::SettingApplied { .. }) => {
                return Err(Lost::OutOfTurn(format!("{other:?}")));
            }
        }
        host.handed_back();
    }
}

/// Writes the frames `put` appends with `writer`, waiting for the write to
/// finish until `deadline` at the latest. A write still in flight then is
/// left so, never cancelled, and [`io::ErrorKind::TimedOut`] returned: the
/// caller ends the host, whose pipe closes and ends the write with it.
fn write_by(
    writer: &mut EventWriter,
    deadline: Instant,
    put: impl FnOnce(&mut Vec<u8>) -> io::Result<()>,
) -> io::Result<()> {
    if writer.start(put)? {
        return Ok(());
    }
    loop {
        if let Some(done) = writer.poll() {
            return done;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if wait_any(&[writer.event()], Some(left))?.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the synthesizer host took no command",
            ));
        }
    }
}

/// What the recording keeps of a host's answer: an audio chunk's sample count, format, how many quiet frames
/// it begins with and a hash of its samples, never its audio, and every other answer whole.
fn answer(message: &FromHost) -> serde_json::Value {
    match message {
        FromHost::Ready(description) => json!({"ready": description}),
        FromHost::Unavailable(why) => json!({"unavailable": why}),
        FromHost::FirstAudio(utterance, timing) => {
            json!({"first_audio": {"generation": utterance, "timing": timing}})
        }
        FromHost::Pcm(utterance, Samples { format, samples }) => json!({"pcm": {
            "generation": utterance,
            "rate": format.sample_rate,
            "channels": format.channels,
            "samples": samples.len(),
            "quiet": quiet_frames(*format, samples),
            "hash": fnv1a(samples.iter().flat_map(|sample| sample.to_le_bytes())),
        }}),
        FromHost::Mark(utterance, mark) => json!({"mark": {"generation": utterance, "mark": mark}}),
        FromHost::Done(utterance) => json!({"done": utterance}),
        FromHost::Failed(utterance, why) => {
            json!({"failed": {"generation": utterance, "why": why}})
        }
        FromHost::SettingApplied { refused, values } => {
            json!({"setting_applied": {"refused": refused, "values": values}})
        }
    }
}

/// Sets `id` to `value` among `values`, adding it when it is not there.
fn set_value(values: &mut Vec<(SettingId, SettingValue)>, id: SettingId, value: SettingValue) {
    match values.iter_mut().find(|(setting, _)| *setting == id) {
        Some(entry) => entry.1 = value,
        None => values.push((id, value)),
    }
}

/// Runs `write`, returning `now`'s stamp taken just before it begins, so
/// the write's own time falls in the hop to the host.
fn stamped(now: impl FnOnce() -> u64, write: impl FnOnce() -> io::Result<()>) -> io::Result<u64> {
    let sent_at_us = now();
    write()?;
    Ok(sent_at_us)
}

/// The driver's stamps on an utterance's start, in microseconds on the
/// clock every process shares.
struct DriverStamps {
    /// The synth thread asked to speak.
    asked: u64,
    /// The `Speak` request's write began.
    sent: u64,
    /// The synth thread handled the host's first audio.
    taken: u64,
}

/// Splits a hosted synthesizer's start into its stages from the driver's
/// stamps and the host's.
fn split_synthesis(driver: &DriverStamps, host: HostTiming) -> SynthTiming {
    SynthTiming {
        request_us: driver.sent.saturating_sub(driver.asked),
        to_host_us: host.received_at_us.saturating_sub(driver.sent),
        first_chunk_us: host.first_chunk_us,
        return_us: driver.taken.saturating_sub(host.sent_at_us),
    }
}

/// A [`SynthFactory`] that starts a host for `synth` from `exe`, its
/// commands and answers written to `recorder`.
pub fn factory(exe: PathBuf, synth: SynthId, recorder: &'static Recorder) -> SynthFactory {
    Box::new(move |give_up_at| {
        let synth: Box<dyn SynthDriver> = Box::new(HostedSynth::start(
            exe.clone(),
            synth.clone(),
            recorder,
            give_up_at,
        )?);
        Ok(synth)
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// An audio chunk is recorded by its sample count, format and hash,
    /// never its samples; a mark and an end whole.
    #[test]
    fn an_answer_keeps_a_chunks_length_and_hash_not_its_audio() {
        let format = verbatim_audio::PcmFormat::mono(std::num::NonZeroU32::new(22_050).unwrap());
        assert_eq!(
            answer(&FromHost::Pcm(
                OutputGeneration(4),
                Samples {
                    format,
                    samples: vec![1, -100, 0]
                }
            )),
            json!({"pcm": {
                "generation": 4,
                "rate": 22_050,
                "channels": 1,
                "samples": 3,
                "quiet": 1,
                "hash": fnv1a([1, 0, 0x9c, 0xff, 0, 0]),
            }})
        );
        assert_eq!(
            answer(&FromHost::Mark(
                OutputGeneration(4),
                verbatim_speech::IndexMark::Speech(verbatim_model::SpeechMark(2))
            )),
            json!({"mark": {"generation": 4, "mark": {"Speech": 2}}})
        );
        assert_eq!(
            answer(&FromHost::Done(OutputGeneration(4))),
            json!({"done": 4})
        );
    }

    /// The split of a start asked for at 900, whose request's write began
    /// at 1,000 and took 300 microseconds, was read by the host at 1,450,
    /// and whose first audio the host wrote at 5,500 and the synth thread
    /// handled at 6,050.
    fn split() -> SynthTiming {
        let clock = Cell::new(1_000);
        let sent = stamped(
            || clock.get(),
            || {
                clock.set(clock.get() + 300);
                Ok(())
            },
        )
        .expect("the pipe takes every write");
        split_synthesis(
            &DriverStamps {
                asked: 900,
                sent,
                taken: 6_050,
            },
            HostTiming {
                received_at_us: 1_450,
                first_chunk_us: 4_000,
                sent_at_us: 5_500,
            },
        )
    }

    /// The request runs from the ask to the write beginning, the trip to
    /// the host from the write beginning to the host's read, the first
    /// chunk is the host's own figure, and the trip back runs from the
    /// host's write to the synth thread's handling.
    #[test]
    fn a_synthesis_is_split_at_each_hand_over() {
        assert_eq!(
            split(),
            SynthTiming {
                request_us: 100,
                to_host_us: 450,
                first_chunk_us: 4_000,
                return_us: 550,
            }
        );
    }
}
