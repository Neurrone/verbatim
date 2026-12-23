//! The synthesizer hosts' processes, as Core's thread holds them: launched
//! each on a short-lived thread, let go of and ended as the speech reducer
//! asks, and each exit told to it with its code.
//!
//! A host is held before speech is told that it was launched, so whatever the
//! reducer then asks finds it. Its exit is waited for from the time its pipe
//! is closed, which the reducer asks before every end. What speech cannot be
//! told once Core's exit has ended its thread is no defect.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::json;
use verbatim_live::core_shell::door::hosts::{ChildEnds, ChildSpec, Contained, ExitRead, launch};
use verbatim_live::core_shell::door::launch::{End, Flow, pipe};
use verbatim_live::core_shell::door::link::Poster;
use verbatim_live::core_shell::door::process::{ExitWait, Exiting};
use verbatim_live::core_shell::door::run::ProcessName;
use verbatim_log::{self as log, Category};
use verbatim_model::synth::SynthId;
use verbatim_recording::line::Recorded;
use verbatim_recording::recorder::{Carrier, Observed, Recorder, SpeechLines as _, carrier};
use verbatim_speech::reducer::{HostNumber, ToHosts, ToSpeech};

use super::links::HostEnds;
use super::reducing::ForSpeech;

/// The buffer of the pipe a host writes its audio to, and how much a read of
/// it asks for while a frame's length is unknown: about 90 ms of 22 kHz mono,
/// so a host cannot run far ahead of what is read.
const PIPE_BUFFER: u32 = 4_096;

/// What Core's thread takes about a host, for [`HostChildren::take`].
#[derive(Debug)]
pub struct HostItem(About);

impl HostItem {
    /// What the speech reducer asks.
    #[must_use]
    pub const fn asked(asked: ToHosts) -> Self {
        Self(About::Asked(asked))
    }
}

#[derive(Debug)]
enum About {
    /// The speech reducer asks for this.
    Asked(ToHosts),
    /// A host was launched.
    Launched(HostNumber, LaunchedHost),
    /// A host whose pipe was closed exited.
    Exited(HostNumber),
}

/// A launched host: its process, and its pipe's ends, which go to speech.
struct LaunchedHost {
    synthesizer: SynthId,
    contained: Contained,
    ends: HostEnds,
}

impl std::fmt::Debug for LaunchedHost {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "LaunchedHost({})", self.contained.pid)
    }
}

/// Where an item for Core's thread is posted, from any thread.
pub type HostInbox = Arc<dyn Fn(HostItem) + Send + Sync>;

/// The hosts whose processes Core holds.
pub struct HostChildren {
    /// The host's executable.
    exe: PathBuf,
    inbox: HostInbox,
    speech: Poster<ForSpeech>,
    lines: Carrier<carrier::Speech>,
    by: Carrier<carrier::Inbox>,
    held: BTreeMap<HostNumber, Held>,
}

/// As Core ends, each host still held exits by its pipes' closing, and in every
/// build but one for coverage is ended with it.
impl Drop for HostChildren {
    fn drop(&mut self) {
        for held in std::mem::take(&mut self.held).into_values() {
            held.contained.end_when_pipes_close();
        }
    }
}

/// One host's process.
struct Held {
    synthesizer: SynthId,
    contained: Contained,
    /// Why Core ended it, if it did.
    ended: Option<&'static str>,
    /// Its exit's wait, once its pipe was closed.
    exit: Option<ExitWait>,
}

impl std::fmt::Debug for HostChildren {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_set().entries(self.held.keys()).finish()
    }
}

impl HostChildren {
    /// None held. Each runs `exe`; what Core's thread is to take of them goes
    /// to `inbox`, and what speech is to take to `speech`.
    #[must_use]
    pub fn new(
        exe: PathBuf,
        inbox: HostInbox,
        speech: Poster<ForSpeech>,
        recorder: &'static Recorder,
    ) -> Self {
        Self {
            exe,
            inbox,
            speech,
            lines: Carrier::of(recorder),
            by: Carrier::of(recorder),
            held: BTreeMap::new(),
        }
    }

    /// Takes `item`, on Core's thread. Nothing in it waits.
    pub fn take(&mut self, item: HostItem) {
        match item.0 {
            About::Asked(ToHosts::Launch { host, synthesizer }) => {
                self.launch(host, synthesizer);
            }
            About::Asked(ToHosts::ClosePipe(host)) => self.await_exit(host),
            About::Asked(ToHosts::EndChild { host, why }) => self.end(host, why),
            About::Launched(host, launched) => self.hold(host, launched),
            About::Exited(host) => self.exited(host),
        }
    }

    fn launch(&self, host: HostNumber, synthesizer: SynthId) {
        let reply = Reply {
            host,
            speech: self.speech.clone(),
            by: self.by,
            unanswered: Some("its launch ended with no answer".to_owned()),
        };
        let (exe, inbox) = (self.exe.clone(), Arc::clone(&self.inbox));
        let spawned = std::thread::Builder::new()
            .name(format!("verbatim-launch-host-{}", host.0))
            .spawn(move || match start(&exe, synthesizer) {
                Ok(launched) => {
                    reply.answered();
                    inbox(HostItem(About::Launched(host, launched)));
                }
                Err(error) => {
                    reply.failed(format!("launch {}: {error}", exe.display()));
                }
            });
        if let Err(error) = spawned {
            // The closure, and its reply, were dropped with it, which answered.
            log::warning!(Category::Processes, ?host, %error, "a host's launch thread could not start");
        }
    }

    fn hold(&mut self, host: HostNumber, launched: LaunchedHost) {
        let LaunchedHost {
            synthesizer,
            contained,
            ends,
        } = launched;
        let line = json!({"synth": synthesizer, "pid": contained.pid, "host": host});
        self.line("host_started", &line);
        self.held.insert(
            host,
            Held {
                synthesizer,
                contained,
                ended: None,
                exit: None,
            },
        );
        let told = ForSpeech::launched(host, ends, &self.by);
        if !told_of(&self.speech, told, "that a host was launched") {
            self.held.remove(&host);
        }
    }

    /// Waits for the exit of `host`, whose pipe speech lets go of.
    fn await_exit(&mut self, host: HostNumber) {
        let Some(held) = self.held.get_mut(&host) else {
            // Given up before its launch ended: it is asked again then.
            return;
        };
        if held.exit.is_some() {
            return;
        }
        let inbox = Arc::clone(&self.inbox);
        let waited = held.contained.process.try_clone().and_then(|process| {
            ExitWait::start(Exiting::from(process), move || {
                inbox(HostItem(About::Exited(host)));
            })
        });
        match waited {
            Ok(wait) => held.exit = Some(wait),
            Err(error) => {
                log::warning!(Category::Processes, ?host, %error, "a host's exit cannot be awaited; it is ended");
                self.let_go(host, None);
            }
        }
    }

    fn end(&mut self, host: HostNumber, why: &'static str) {
        let Some(held) = self.held.get_mut(&host) else {
            return;
        };
        log::warning!(Category::Processes, ?host, why, "ending a synthesizer host");
        held.ended = Some(why);
        if let Err(error) = held.contained.terminate() {
            log::defect!(Category::Processes, ?host, %error, "a host could not be ended");
        }
    }

    fn exited(&mut self, host: HostNumber) {
        let Some(held) = self.held.get(&host) else {
            return;
        };
        let code = match held.contained.exit() {
            ExitRead::Exited(code) => Some(code),
            other @ (ExitRead::Running | ExitRead::Unread(_) | ExitRead::WaitFailed(_)) => {
                log::defect!(
                    Category::Processes,
                    ?host,
                    ?other,
                    "a host's exit code could not be read"
                );
                None
            }
        };
        self.let_go(host, code);
    }

    /// Lets go of `host`, whose process is ending or has exited with `code`,
    /// where that is known, and tells speech.
    fn let_go(&mut self, host: HostNumber, code: Option<u32>) {
        let Some(held) = self.held.remove(&host) else {
            return;
        };
        let why = held.ended.unwrap_or("its pipe was closed");
        let pid = held.contained.pid;
        let line =
            json!({"synth": held.synthesizer, "pid": pid, "host": host, "code": code, "why": why});
        self.line("host_ended", &line);
        self.tell(ToSpeech::Exited { host, code });
    }

    fn tell(&self, item: ToSpeech) {
        let item = ForSpeech::outside(item, &self.by);
        told_of(&self.speech, item, "that a host exited");
    }

    fn line(&self, what: &str, item: &serde_json::Value) {
        self.lines
            .observe(|| Recorded::of(what, item).map(Observed::Speech));
    }
}

/// Tells `speech` `item`, which says `what`; whether it was told. Its thread
/// gone means that Core is ending, and is no defect.
fn told_of(speech: &Poster<ForSpeech>, item: ForSpeech, what: &'static str) -> bool {
    let told = speech.send(item).is_ok();
    if !told && speech.is_open() {
        log::defect!(
            Category::Processes,
            what,
            "speech's port refused what came of a host"
        );
    }
    told
}

/// A launch's failure, told to speech once where the launch gave no host.
struct Reply {
    host: HostNumber,
    speech: Poster<ForSpeech>,
    by: Carrier<carrier::Inbox>,
    /// What is told as it is dropped, unless it was answered.
    unanswered: Option<String>,
}

impl Reply {
    fn answered(mut self) {
        self.unanswered = None;
    }

    fn failed(mut self, why: String) {
        self.unanswered = Some(why);
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        let Some(why) = self.unanswered.take() else {
            return;
        };
        let host = self.host;
        let failed = ForSpeech::outside(ToSpeech::LaunchFailed { host, why }, &self.by);
        told_of(&self.speech, failed, "that a launch failed");
    }
}

/// Makes a host's two pipes and starts `exe` for `synthesizer`, in a job that
/// ends it with Core.
fn start(exe: &Path, synthesizer: SynthId) -> io::Result<LaunchedHost> {
    let (commands, commands_end) = pipe(Flow::Outbound, 0, End::Overlapped)?;
    let (messages, messages_end) = pipe(Flow::Inbound, PIPE_BUFFER, End::Overlapped)?;
    let arguments = |pipe_in: usize, pipe_out: usize| {
        OsString::from(format!(
            "--pipe-in {pipe_in} --pipe-out {pipe_out} --synth {synthesizer}"
        ))
    };
    let contained = launch(
        &ChildSpec {
            exe,
            arguments: &arguments,
            log_name: &ProcessName::synth(&synthesizer.0),
        },
        ChildEnds {
            commands: commands_end,
            messages: messages_end,
        },
    )?;
    Ok(LaunchedHost {
        contained,
        ends: HostEnds::new(commands, messages),
        synthesizer,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A launch that fails, and a host that exits, once Core's exit has ended
    /// speech's thread log nothing, since a defect plays the error sound.
    #[test]
    fn what_comes_of_a_host_after_speechs_end_is_no_defect() {
        let recorder = verbatim_recording::recorder::unrecorded();
        let (speech, queue) = crate::speech::reducing::port().unwrap();
        let hosts = HostChildren::new(PathBuf::new(), Arc::new(|_| {}), speech.clone(), recorder);
        let host = HostNumber(1);
        let reply = Reply {
            host,
            speech,
            by: Carrier::of(recorder),
            unanswered: None,
        };
        drop(queue);
        let ((), lines) = verbatim_test_log::logged(|| {
            reply.failed("on purpose".to_owned());
            hosts.tell(ToSpeech::Exited { host, code: None });
        });
        assert!(lines.is_empty(), "{lines:?}");
    }
}
