//! A scenario file's `fault` step: the fault raised in Verbatim's Core
//! through its control plane, the Core its guardian starts in the faulted
//! one's place waited for and connected to, and the time from the request
//! to the new Core's first speech, reported for each run and never
//! asserted.
//!
//! Every wait ends on evidence within a bound: the control connection's
//! end, which is the fault's one answer (`Request::InjectFault`), within
//! the control reply bound; the new Core in Verbatim's job, and its
//! readiness event, within the ready bound.

use std::fmt::Write as _;
use std::path::Path;
use std::{fs, io};

use verbatim_agent::protocol::EventOutcome;
use verbatim_log::Line;

use verbatim_control::client::Client as ControlClient;
use verbatim_control::protocol::{Frame, InjectedFault, Request};
use verbatim_scenario::scenario::Fault;

use super::images::REWRITE_CORE;
use super::starting::{connect_with, no_verbatim, ready_timeout, require_ready};
use super::{Reader, ScenarioRun, VerbatimState};
use crate::speech::Heard;
use crate::{ENDPOINT_ENV, endpoint};

/// One fault a scenario raised and the restart that answered it.
#[derive(Clone, Debug)]
pub(super) struct Restart {
    /// The fault.
    fault: Fault,
    /// When the request was sent, on the run's clock, in microseconds.
    requested_us: u64,
    /// The faulted Core's process id.
    faulted: u32,
    /// The faulted Core's generation, which names its process in the
    /// logs (`core-1` for the first).
    generation: usize,
    /// What the new Core was heard to say, once its step has taken it
    /// ([`ScenarioRun::restart_spoken`]).
    spoken: Spoken,
}

/// When, on the run's clock in microseconds, the new Core's speech came:
/// `None` for what was not heard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Spoken {
    /// Its first utterance that is not a sound began to play: the
    /// recording's announcement in a recorded run, which the silence
    /// budget does not count, played where the focus utterance would
    /// have.
    first_audio: Option<u64>,
    /// The focus utterance, its first that is neither a sound nor the
    /// recording's announcement, was queued.
    focus_queued: Option<u64>,
    /// The focus utterance began to play.
    focus_audio: Option<u64>,
}

/// The file of a run's artifacts that reports each restart's times.
const RESTARTS_FILE_NAME: &str = "restarts.txt";

/// The line the guardian writes as a Core it did not ask to exit ends.
const CORE_ENDED: &str = "Core exited abnormally";

/// The request for `fault`.
const fn injected(fault: Fault) -> InjectedFault {
    match fault {
        Fault::PanicCore => InjectedFault::PanicCore,
        Fault::PanicThread => InjectedFault::PanicThread,
        Fault::PanicHook => InjectedFault::PanicHook,
        Fault::Crash => InjectedFault::Crash,
        Fault::FastFail => InjectedFault::FastFail,
        Fault::Hang => InjectedFault::Hang,
    }
}

impl ScenarioRun {
    /// Raises `fault` in Verbatim's Core and waits for the Core its
    /// guardian starts in its place: sends `InjectFault` and reads the
    /// control connection to its end, the request's one answer; takes the
    /// faulted Core's speech connection to its end, which must hold
    /// nothing more; waits for a new Core in Verbatim's job, and for its
    /// readiness event; then connects to it, subscribes to its speech, and
    /// goes on with it. The faulted generation's processes, ended by the
    /// fault, are expected exits from then on.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no Core or no command connection, the
    /// request is answered or the connection does not end within its
    /// bound, the faulted Core said more, or no new Core becomes ready
    /// within the ready bound.
    pub(crate) fn inject_fault(&mut self, fault: Fault) -> io::Result<()> {
        let pid = self.pid("raise a fault in (fault)")?;
        let agent_addr =
            endpoint().ok_or_else(|| io::Error::other(format!("{ENDPOINT_ENV} is not set")))?;
        let faulted = self.core("raise a fault in (fault)")?;
        let ready_event = match &self.reader {
            Reader::Verbatim(run) => run.ready_event.clone(),
            Reader::Nvda => return Err(no_verbatim("raise a fault in (fault)")),
        };
        let folder = self.run_folders.last().map(|(_, folder)| folder.clone());
        // Made before the fault, so the new Core finds it whenever it is
        // ready. It is a new event, not yet set: the launch's wait closed
        // the agent's handle of the first, and each Core closes its own as
        // soon as it has set it once, at its start, so only the new Core
        // sets this one.
        self.agent.create_event(&ready_event)?;
        let Reader::Verbatim(run) = &mut self.reader else {
            return Err(no_verbatim("raise a fault in (fault)"));
        };
        let mut control = match std::mem::replace(&mut run.state, VerbatimState::Unconnected) {
            VerbatimState::Connected(control) => control,
            state @ (VerbatimState::Unconnected
            | VerbatimState::Quit
            | VerbatimState::Exited { .. }) => {
                run.state = state;
                return Err(io::Error::other(format!(
                    "Verbatim (pid {pid}) has no command connection to raise a fault through"
                )));
            }
        };
        self.timeline.push_action("fault", fault.word());
        let requested_us = verbatim_process::clock::now_us();
        faulted_end(&mut control, injected(fault), faulted)?;
        drop(control);
        let late = self.speech.take_to_the_end().map_err(io::Error::other)?;
        if !late.is_empty() {
            let texts: Vec<&str> = late.iter().map(|heard| heard.text.as_str()).collect();
            return Err(io::Error::other(format!(
                "the faulted Core (pid {faulted}) said {texts:?} after the fault"
            )));
        }
        let waited = ready_timeout(folder.as_ref());
        let (started, before) =
            self.agent
                .wait_for_job_process(pid, REWRITE_CORE, &[faulted], waited)?;
        // The guardian starts a Core only once the faulted generation's
        // processes have all exited, so every process that joined the job
        // before the new Core, but the guardian and its living children,
        // such as its recording process, is that generation's or its
        // snapshot's clone, which the guardian ends once Core's dump is
        // written: each ended by the fault.
        let living: Vec<u32> = self
            .verbatim_children()?
            .iter()
            .map(|child| child.pid)
            .chain([pid])
            .collect();
        self.expected_exits
            .extend(before.into_iter().filter(|joined| !living.contains(joined)));
        match self.agent.wait_for_event(&ready_event, started, waited)? {
            EventOutcome::Signalled => {}
            outcome @ (EventOutcome::Exited { .. }
            | EventOutcome::JobProcessFailed(_)
            | EventOutcome::TimedOut) => {
                return Err(io::Error::other(format!(
                    "the Core started after the fault (pid {started}) was not ready within {waited:?}: {outcome:?}"
                )));
            }
        }
        let (mut control, mut speech) =
            connect_with(&agent_addr, self.timeline.clone(), self.images.bound)?;
        require_ready(&mut control)?;
        // As the scenario file's run set the faulted Core's
        // (`scenario_file::Live::set_up`).
        speech.collect_only();
        self.speech = speech;
        if let Reader::Verbatim(run) = &mut self.reader {
            run.state = VerbatimState::Connected(control);
        }
        // The new Core has seen none of the inputs numbered before.
        self.last_input = None;
        self.restarts.push(Restart {
            fault,
            requested_us,
            faulted,
            generation: self.restarts.len() + 1,
            spoken: Spoken::default(),
        });
        Ok(())
    }

    /// Notes when `heard`, the speech of a `fault` step, came: its first
    /// utterance that is not a sound, and its focus utterance, which ends
    /// the restart's silence (ADR 0010, "Decisions", the silence budget).
    pub(crate) fn restart_spoken(&mut self, heard: &[Heard]) {
        let announcement = self.recording_announcement();
        let mut said = heard
            .iter()
            .filter(|heard| !heard.text.starts_with("sound: "));
        let first = said.clone().next();
        let focus = said.find(|heard| Some(heard.text.trim()) != announcement);
        let spoken = Spoken {
            first_audio: first
                .and_then(|heard| self.speech.audio_started_at(heard))
                .map(|at| at.0),
            focus_queued: focus
                .and_then(|heard| self.speech.queued_at(heard))
                .map(|at| at.0),
            focus_audio: focus
                .and_then(|heard| self.speech.audio_started_at(heard))
                .map(|at| at.0),
        };
        if let Some(restart) = self.restarts.last_mut() {
            restart.spoken = spoken;
        }
    }

    /// The running Core's process id.
    fn core(&mut self, what: &str) -> io::Result<u32> {
        let children = self.verbatim_children()?;
        children
            .iter()
            .find(|child| child.image.eq_ignore_ascii_case(REWRITE_CORE))
            .map(|child| child.pid)
            .ok_or_else(|| io::Error::other(format!("Verbatim has no Core to {what}")))
    }
}

/// Sends `fault` on `control` and reads the connection to its end, the
/// request's one answer as the faulted Core's process ends, within the
/// connection's read bound.
fn faulted_end(control: &mut ControlClient, fault: InjectedFault, faulted: u32) -> io::Result<()> {
    let id = control.send(Request::InjectFault { fault })?;
    loop {
        match control.next_frame() {
            Ok(frame @ (Frame::Reply { to, .. } | Frame::Error { to, .. })) if to == id => {
                return Err(io::Error::other(format!(
                    "Core (pid {faulted}) answered {fault:?}, which only its end answers: {frame:?}"
                )));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                return Err(io::Error::other(format!(
                    "Core (pid {faulted}) did not end after {fault:?}: its control connection was still open when the wait for its end ran out ({error})"
                )));
            }
            Err(error) => return Err(error),
        }
    }
}

impl ScenarioRun {
    /// Writes the report of each restart into `dir`, against `log`, the
    /// text of Verbatim's log, and prints it: how long after the request
    /// the guardian saw the faulted Core end, and how long after that, and
    /// after the request, the new Core's first speech began to play. The
    /// times are reported, never asserted. Returns the problem when the
    /// report cannot be written.
    pub(super) fn report_restarts(&self, dir: &Path, log: &str) -> Option<String> {
        if self.restarts.is_empty() {
            return None;
        }
        let mut report = String::new();
        for restart in &self.restarts {
            let line = restart.report(ended_us(log, restart.faulted));
            println!("{line}");
            let _ = writeln!(report, "{line}");
        }
        fs::write(dir.join(RESTARTS_FILE_NAME), report)
            .err()
            .map(|error| format!("could not write {RESTARTS_FILE_NAME}: {error}"))
    }
}

impl Restart {
    /// Its report, given when the guardian logged the faulted Core's end,
    /// `ended_us`, if it did: the times in milliseconds, which the run's
    /// one clock and the log's system time place within a millisecond of
    /// each other, beside the roadmap's goal.
    fn report(&self, ended_us: Option<u64>) -> String {
        let ms = |from: u64, to: u64| {
            let us = i128::from(to) - i128::from(from);
            let sign = if us < 0 { "-" } else { "" };
            let us = us.unsigned_abs();
            format!("{sign}{}.{} ms", us / 1000, us % 1000 / 100)
        };
        let fault = self.fault.word();
        let ended = ended_us.map_or_else(
            || format!("the guardian logged no {CORE_ENDED:?} for it"),
            |ended| {
                format!(
                    "it ended {} after the request",
                    ms(self.requested_us, ended)
                )
            },
        );
        // From Core's end where the guardian logged it, else from the
        // request.
        let (from, since) = ended_us.map_or((self.requested_us, "the request"), |ended| {
            (ended, "Core's end")
        });
        let at = |what: &str, us: Option<u64>| {
            us.map_or_else(
                || format!("{what}: not heard"),
                |us| format!("{what} {} after {since}", ms(from, us)),
            )
        };
        let Spoken {
            first_audio,
            focus_queued,
            focus_audio,
        } = self.spoken;
        format!(
            "restart after fault {fault} (Core pid {}): {ended}; {}; {}; {} (goal: at most 1 second from Core's end to the first audio, the recording's announcement not counted)",
            self.faulted,
            at("the new Core's first speech played", first_audio),
            at("the focus utterance queued", focus_queued),
            at("the focus utterance played", focus_audio),
        )
    }
}

impl ScenarioRun {
    /// `text`, a log of Verbatim's, without the lines each fault the
    /// scenario raised caused, which are expected: the guardian's lines
    /// naming the faulted Core's process id, the faulted Core's own lines
    /// from the request on, and the panic line whose message, on the next
    /// line, is the fault's own. Any other defect still fails the run.
    pub(super) fn without_fault_lines(&self, text: &str) -> String {
        if self.restarts.is_empty() {
            return text.to_owned();
        }
        let lines: Vec<&str> = text.lines().collect();
        let mut kept = String::new();
        for (index, line) in lines.iter().enumerate() {
            let next = lines.get(index + 1).copied();
            if !self
                .restarts
                .iter()
                .any(|restart| restart.caused(line, next))
            {
                kept.push_str(line);
                kept.push('\n');
            }
        }
        kept
    }
}

impl Restart {
    /// Whether the fault caused `line`, followed by `next`.
    fn caused(&self, line: &str, next: Option<&str>) -> bool {
        match Line::parse(line) {
            Some(read) if read.head.process == "guardian" => {
                crate::artifacts::field(read.said, "pid") == Some(self.faulted.to_string().as_str())
            }
            Some(read) => {
                read.head.process == format!("core-{}", self.generation)
                    && crate::artifacts::parse_utc_us(read.head.time)
                        .is_some_and(|at| at >= self.requested_us)
            }
            None => {
                line.contains("' panicked at ")
                    && next.is_some_and(|next| Some(next) == panic_message(self.fault))
            }
        }
    }
}

/// The message a fault's panic carries, for those that panic
/// (`verbatim-live`'s `ShellApi::fault` and `verbatim-input-windows`'s hook
/// procedure).
const fn panic_message(fault: Fault) -> Option<&'static str> {
    match fault {
        Fault::PanicCore => Some("the injected fault PanicCore"),
        Fault::PanicThread => Some("the injected fault PanicThread"),
        Fault::PanicHook => Some("the keyboard hook's fault: a panic on purpose"),
        Fault::Crash | Fault::FastFail | Fault::Hang => None,
    }
}

/// When the guardian logged, in `log`, that the Core `faulted` ended,
/// on the system's clock, in microseconds since the Unix epoch.
fn ended_us(log: &str, faulted: u32) -> Option<u64> {
    let pid = faulted.to_string();
    log.lines().filter_map(Line::parse).find_map(|line| {
        let fields = line.said.strip_prefix(CORE_ENDED)?;
        (crate::artifacts::field(fields, "pid") == Some(pid.as_str()))
            .then(|| crate::artifacts::parse_utc_us(line.head.time))
            .flatten()
    })
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    use verbatim_control::protocol::{PROTOCOL_VERSION, ReplyPayload, write_message};

    use super::*;

    /// How a stand-in control plane answers the fault.
    enum Answer {
        /// Its connection ends, as a faulted Core's does.
        End,
        /// It answers the request with an error.
        Refuse,
        /// It says nothing and stays connected, as a Core the fault did not
        /// end does.
        Silence,
    }

    /// A client connected to a stand-in control plane that greets it,
    /// reads one request and answers it as `answer` says, the client's
    /// reads bounded by `bound`; and the sender whose drop ends a silent
    /// stand-in's connection.
    fn connected(answer: Answer, bound: Duration) -> (ControlClient, mpsc::Sender<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("binds");
        let address = listener.local_addr().expect("has an address");
        let (release, released) = mpsc::channel::<()>();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accepts");
            let mut reader = BufReader::new(stream.try_clone().expect("clones"));
            let mut line = String::new();
            reader.read_line(&mut line).expect("reads the greeting");
            let hello = Frame::Reply {
                to: 1,
                payload: ReplyPayload::Hello {
                    protocol_version: PROTOCOL_VERSION,
                },
            };
            write_message(&mut stream, &hello).expect("greets");
            line.clear();
            reader.read_line(&mut line).expect("reads the fault");
            match answer {
                Answer::End => {}
                Answer::Refuse => {
                    let refused = Frame::Error {
                        to: 2,
                        message: "refused".to_owned(),
                    };
                    write_message(&mut stream, &refused).expect("refuses");
                    let _ = released.recv();
                }
                Answer::Silence => {
                    let _ = released.recv();
                }
            }
        });
        let control =
            ControlClient::from_tcp_stream(TcpStream::connect(address).expect("connects"))
                .expect("is greeted");
        control
            .set_read_timeout(Some(bound))
            .expect("bounds its reads");
        (control, release)
    }

    /// The connection's end answers a fault; an answer, which only the
    /// end may give, fails the step; and a Core the fault does not end
    /// fails it within the read's bound, saying so, rather than waiting on.
    #[test]
    fn a_fault_is_answered_by_the_connections_end_alone_within_a_bound() {
        let bound = Duration::from_millis(200);
        let (mut control, _hold) = connected(Answer::End, bound);
        faulted_end(&mut control, InjectedFault::Crash, 7).expect("ends");

        let (mut control, _hold) = connected(Answer::Refuse, bound);
        let answered = faulted_end(&mut control, InjectedFault::Crash, 7).unwrap_err();
        assert!(
            answered
                .to_string()
                .starts_with("Core (pid 7) answered Crash"),
            "{answered}"
        );

        let (mut control, _hold) = connected(Answer::Silence, bound);
        let began = Instant::now();
        let silent = faulted_end(&mut control, InjectedFault::Hang, 7).unwrap_err();
        assert!(began.elapsed() < bound * 10, "{:?}", began.elapsed());
        assert!(
            silent
                .to_string()
                .starts_with("Core (pid 7) did not end after Hang"),
            "{silent}"
        );
    }

    /// The guardian's lines naming the faulted Core and the panic line
    /// carrying the fault's own message are taken out; another Core's,
    /// another panic and the rest are kept.
    #[test]
    fn only_the_lines_the_fault_caused_are_taken_out() {
        let restart = Restart {
            fault: Fault::PanicCore,
            requested_us: crate::artifacts::parse_utc_us("2026-12-20T10:00:00.000000Z")
                .expect("parses"),
            faulted: 9,
            generation: 1,
            spoken: Spoken::default(),
        };
        let caused = [
            "2026-12-20T10:00:00.000000Z guardian defect processes [-] Core crashed; it is snapshotted pid=9 record=Ok(CrashRecord { thread: ThreadId(14960), reason: Panicked })",
            "2026-12-20T10:00:00.000000Z guardian defect processes [-] Core exited abnormally pid=9 exit=Ended(Panicked) then=Restart",
            "2026-12-20T10:00:00.000000Z core-1 defect processes [-] another thread of Core's panicked; the process ends thread=verbatim-input-hook",
        ];
        let panic = "2026-12-20T10:00:00.000000Z thread 'verbatim-core' panicked at crates\\verbatim-live\\src\\core_shell\\mod.rs:68:37:";
        let kept = [
            "2026-12-20T10:00:00.000000Z guardian defect processes [-] Core exited abnormally pid=10 exit=Ended(Panicked) then=Restart",
            "2026-12-20T10:00:00.000000Z core-2 defect processes [-] Core found a defect pid=9",
            "2026-12-20T09:59:59.999999Z core-1 defect processes [-] Core found a defect before the fault",
            "2026-12-20T10:00:00.000000Z thread 'verbatim-core' panicked at crates\\a.rs:1:1:",
            "a defect's own message",
        ];
        assert!(caused.iter().all(|line| restart.caused(line, None)));
        assert!(restart.caused(panic, Some("the injected fault PanicCore")));
        assert!(!restart.caused(panic, Some("the injected fault PanicThread")));
        assert!(
            !kept
                .iter()
                .enumerate()
                .any(|(index, line)| { restart.caused(line, kept.get(index + 1).copied()) })
        );
    }

    /// The faulted Core's end is read from the guardian's line naming its
    /// process id alone, and the report gives each time in milliseconds,
    /// or says what is missing.
    #[test]
    fn a_restart_is_reported_from_the_guardians_line_for_the_faulted_core() {
        let log = "\
2026-12-20T10:00:00.000000Z guardian defect processes [-] Core exited abnormally pid=8 exit=Ended(Panicked) then=Restart
2026-12-20T10:00:01.000000Z guardian defect processes [-] Core exited abnormally pid=9 exit=Ended(Panicked) then=Restart
";
        let ended = crate::artifacts::parse_utc_us("2026-12-20T10:00:01.000000Z").expect("parses");
        assert_eq!(ended_us(log, 9), Some(ended));
        assert_eq!(ended_us(log, 10), None);
        let restart = Restart {
            fault: Fault::PanicCore,
            requested_us: ended - 2_500,
            faulted: 9,
            generation: 1,
            spoken: Spoken {
                first_audio: Some(ended + 812_345),
                focus_queued: Some(ended + 300_000),
                focus_audio: Some(ended + 2_000_000),
            },
        };
        assert_eq!(
            restart.report(Some(ended)),
            "restart after fault panic-core (Core pid 9): it ended 2.5 ms after the request; the new Core's first speech played 812.3 ms after Core's end; the focus utterance queued 300.0 ms after Core's end; the focus utterance played 2000.0 ms after Core's end (goal: at most 1 second from Core's end to the first audio, the recording's announcement not counted)"
        );
        let unheard = Restart {
            spoken: Spoken::default(),
            ..restart
        };
        assert_eq!(
            unheard.report(None),
            "restart after fault panic-core (Core pid 9): the guardian logged no \"Core exited abnormally\" for it; the new Core's first speech played: not heard; the focus utterance queued: not heard; the focus utterance played: not heard (goal: at most 1 second from Core's end to the first audio, the recording's announcement not counted)"
        );
    }
}
