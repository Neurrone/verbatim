//! `--steps`: a file of steps, run through the end-to-end agent while the
//! recorder records.

use std::io::{self, BufReader};
use std::net::{Shutdown, TcpStream};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use verbatim_agent::protocol::{
    AGENT_PROTOCOL_VERSION, ForegroundOutcome, Frame, KeysTo, ReplyPayload, Request,
    RequestEnvelope, WindowInfo,
};
use verbatim_control_protocol::{MessageReader, write_message};
use verbatim_input::combo::parse_all;

use crate::target::Target;
use crate::writer::{EarlyEnd, Reason};

/// How long a `--steps` run goes on recording after its last step.
const AFTER_THE_LAST_STEP: Duration = Duration::from_secs(2);

/// Bounds each of the agent's replies, as the end-to-end client does.
const AGENT_REPLY_TIMEOUT: Duration = Duration::from_secs(30);

/// One step of a steps file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Press these key combinations in order (`Request::SendKeys`).
    Press(Vec<String>),
    /// Type this text (`Request::TypeText`).
    Type(String),
    /// Wait this many milliseconds, in the recorder.
    Pause(u64),
}

/// Parses a steps file, one step per line: `press <keys>`, `type <text>`,
/// `pause <ms>`; a blank line is skipped.
///
/// # Errors
///
/// Returns a message naming the line for anything else.
pub(crate) fn parse(text: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        if line.trim().is_empty() {
            continue;
        }
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        steps.push(match word {
            "press" => {
                let keys: Vec<String> = rest.split_whitespace().map(str::to_owned).collect();
                parse_all(&keys).map_err(|error| format!("step {number}: {error}"))?;
                if keys.is_empty() {
                    return Err(format!("step {number}: press names no key"));
                }
                Step::Press(keys)
            }
            "type" => Step::Type(rest.to_owned()),
            "pause" => {
                Step::Pause(rest.trim().parse().map_err(|_| {
                    format!("step {number}: pause needs milliseconds, not {rest:?}")
                })?)
            }
            other => return Err(format!("step {number}: unknown step {other:?}")),
        });
    }
    Ok(steps)
}

/// A connection to the end-to-end agent, past its `Hello`.
pub(crate) struct Agent {
    stream: TcpStream,
    reader: MessageReader<BufReader<TcpStream>>,
    next_id: u64,
}

impl Agent {
    /// Connects to `address` and completes the `Hello`.
    ///
    /// # Errors
    ///
    /// Returns a message if the agent cannot be reached or refuses.
    pub(crate) fn connect(address: &str) -> Result<Self, String> {
        let connect = || -> io::Result<Self> {
            let stream = TcpStream::connect(address)?;
            stream.set_read_timeout(Some(AGENT_REPLY_TIMEOUT))?;
            stream.set_write_timeout(Some(AGENT_REPLY_TIMEOUT))?;
            let reader = MessageReader::new(BufReader::new(stream.try_clone()?));
            let mut agent = Self {
                stream,
                reader,
                next_id: 1,
            };
            agent.request(Request::Hello {
                protocol_version: AGENT_PROTOCOL_VERSION,
            })?;
            Ok(agent)
        };
        connect().map_err(|error| format!("--agent {address}: {error}"))
    }

    /// Sends `request` and returns its answer.
    fn request(&mut self, request: Request) -> io::Result<ReplyPayload> {
        let id = self.next_id;
        self.next_id += 1;
        write_message(&mut self.stream, &RequestEnvelope { id, request })?;
        loop {
            match self.reader.read::<Frame>()? {
                Some(Frame::Reply { to, payload }) if to == id => return Ok(payload),
                Some(Frame::Error { to, message }) if to == id => {
                    return Err(io::Error::other(message));
                }
                Some(_) => {}
                None => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "the agent closed the connection",
                    ));
                }
            }
        }
    }

    /// Brings the window `hwnd` to the foreground.
    ///
    /// # Errors
    ///
    /// Returns a message if it does not come to the front.
    pub(crate) fn bring_forward(&mut self, hwnd: isize) -> Result<(), String> {
        let window = u64::from_ne_bytes(hwnd.to_ne_bytes());
        let answer = self
            .request(Request::SetForeground {
                window,
                from_minimized: false,
            })
            .map_err(|error| format!("the agent could not bring the window forward: {error}"))?;
        let ReplyPayload::Foreground(outcome) = answer else {
            return Err(format!("the agent answered SetForeground with {answer:?}"));
        };
        if outcome == ForegroundOutcome::InFront {
            return Ok(());
        }
        Err(format!(
            "the agent could not bring the window forward: {}",
            outcome.describe()
        ))
    }

    /// Runs one step that goes through the agent, sending its keys only while
    /// `target` is in front, as a capture of NVDA's speech does.
    fn run(&mut self, step: &Step, target: Target) -> io::Result<()> {
        let keys_to = |agent: &mut Self| -> io::Result<KeysTo> {
            let ReplyPayload::ForegroundInfo(info) = agent.request(Request::ForegroundInfo)? else {
                return Err(io::Error::other("the agent did not say what is in front"));
            };
            in_front(target, info.foreground.as_ref()).map_err(io::Error::other)
        };
        let request = match step {
            Step::Press(keys) => Request::SendKeys {
                keys: keys.clone(),
                to: keys_to(self)?,
            },
            Step::Type(text) => Request::TypeText {
                text: text.clone(),
                to: keys_to(self)?,
            },
            Step::Pause(_) => return Ok(()),
        };
        self.request(request).map(drop)
    }
}

/// Where a step's keys go while `front` is in front: to it, when it responds and
/// is the recorded window, a dialog of that, or, where a process is recorded, any
/// window of it. Why no key is sent, otherwise: one sent to another window acts
/// on whatever that is, and one sent to a window that does not respond waits
/// unread and goes to whichever is in front when it is read.
fn in_front(target: Target, front: Option<&WindowInfo>) -> Result<KeysTo, String> {
    let Some(front) = front else {
        return Err("no window is in front, so no key was sent".to_owned());
    };
    let recorded = match target {
        Target::Process(pid) => front.pid == pid,
        Target::Window { hwnd, .. } => {
            let window = u64::from_ne_bytes(hwnd.to_ne_bytes());
            front.window == window || front.root_owner == window
        }
    };
    if !recorded {
        return Err(format!(
            "the window in front is {:?} of {} (window {:#x}), not what is recorded, so no key was sent",
            front.title, front.image, front.window
        ));
    }
    if front.hung {
        return Err(format!(
            "the window in front, {:?} of {}, is not responding, so no key was sent",
            front.title, front.image
        ));
    }
    Ok(KeysTo::Window(front.window))
}

/// The running Steps thread, as main ends it.
pub(crate) struct StepsThread {
    ended: Sender<()>,
    socket: TcpStream,
    join: JoinHandle<()>,
}

impl StepsThread {
    /// Ends the thread: no further step is sent, a pause ends at once, and
    /// a read of the agent's answer is woken by the socket's shutdown.
    pub(crate) fn end(self) {
        drop(self.ended);
        let _ = self.socket.shutdown(Shutdown::Both);
        let _ = self.join.join();
    }
}

/// Starts the Steps thread: `steps` run in order on `agent`, each while `target`
/// is in front, and two
/// seconds after the last the recording ends early with
/// [`Reason::StepsFinished`], unless main has ended the thread first.
///
/// # Errors
///
/// Returns a message if the thread cannot start.
pub(crate) fn spawn(
    agent: Agent,
    steps: Vec<Step>,
    target: Target,
    early: Arc<EarlyEnd>,
) -> Result<StepsThread, String> {
    let socket = agent
        .stream
        .try_clone()
        .map_err(|error| format!("could not copy the agent's socket: {error}"))?;
    let (ended, end_received) = mpsc::channel();
    let join = thread::Builder::new()
        .name("verbatim-event-record-steps".to_owned())
        .spawn(move || run_steps(agent, &steps, target, &end_received, &early))
        .map_err(|error| format!("could not start the steps thread: {error}"))?;
    Ok(StepsThread {
        ended,
        socket,
        join,
    })
}

/// Whether main has ended the Steps thread.
fn has_ended(end_received: &Receiver<()>) -> bool {
    !matches!(end_received.try_recv(), Err(TryRecvError::Empty))
}

/// Waits `wait`, returning whether main has ended the thread.
fn ended_within(end_received: &Receiver<()>, wait: Duration) -> bool {
    !matches!(
        end_received.recv_timeout(wait),
        Err(RecvTimeoutError::Timeout)
    )
}

/// Runs the steps. Ended only by main, the steps' end, or a failure.
fn run_steps(
    mut agent: Agent,
    steps: &[Step],
    target: Target,
    end_received: &Receiver<()>,
    early: &EarlyEnd,
) {
    for step in steps {
        if has_ended(end_received) {
            return;
        }
        if let Step::Pause(ms) = step {
            if ended_within(end_received, Duration::from_millis(*ms)) {
                return;
            }
            continue;
        }
        if let Err(error) = agent.run(step, target) {
            if !has_ended(end_received) {
                early.end(Reason::StepFailed(error.to_string()));
            }
            return;
        }
    }
    if !ended_within(end_received, AFTER_THE_LAST_STEP) {
        early.end(Reason::StepsFinished);
    }
}

#[cfg(test)]
mod tests {
    use verbatim_agent::protocol::ForegroundInfo;

    use super::*;

    #[test]
    fn the_three_steps_parse_and_a_blank_line_is_skipped() {
        assert_eq!(
            parse("press control+l tab\n\ntype hello there\npause 250\n"),
            Ok(vec![
                Step::Press(vec!["control+l".to_owned(), "tab".to_owned()]),
                Step::Type("hello there".to_owned()),
                Step::Pause(250),
            ])
        );
    }

    #[test]
    fn an_unknown_step_is_refused_by_its_line() {
        assert_eq!(
            parse("press tab\nwait 5\n"),
            Err("step 2: unknown step \"wait\"".to_owned())
        );
    }

    #[test]
    fn an_unknown_key_is_refused_before_any_step_runs() {
        let refused = parse("press ctrl+l\n").unwrap_err();
        assert!(
            refused.starts_with("step 1: ") && refused.contains("ctrl"),
            "{refused}"
        );
    }

    /// Keys go to what is recorded and nowhere else: the window or a dialog of it,
    /// or any window of the recorded process, and only while it responds.
    #[test]
    fn a_step_s_keys_go_only_to_what_is_recorded() {
        let front = |window, root_owner, pid, hung| WindowInfo {
            window,
            pid,
            title: "a window".to_owned(),
            class: "Test".to_owned(),
            image: "test.exe".to_owned(),
            cloaked: false,
            minimized: false,
            hung,
            no_activate: false,
            hidden: false,
            root_owner,
        };
        let recorded = Target::Window { hwnd: 7, pid: 1 };
        let goes = |target, front: &WindowInfo| in_front(target, Some(front)).ok();
        assert_eq!(
            goes(recorded, &front(7, 7, 1, false)),
            Some(KeysTo::Window(7))
        );
        let dialog = front(8, 7, 1, false);
        assert_eq!(goes(recorded, &dialog), Some(KeysTo::Window(8)));
        // Another window of the same process, as a folder's of the person's is.
        let another = front(9, 9, 1, false);
        assert_eq!(goes(recorded, &another), None);
        assert_eq!(goes(Target::Process(1), &another), Some(KeysTo::Window(9)));
        assert_eq!(goes(Target::Process(2), &another), None);
        assert_eq!(goes(recorded, &front(7, 7, 1, true)), None);
        assert_eq!(in_front(recorded, None).ok(), None);
    }

    /// A step sends no key once another window is in front: the agent, here the
    /// test's end of the connection, is asked what is and for nothing more.
    #[test]
    fn a_step_sends_nothing_while_another_window_is_in_front() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds");
        let address = listener.local_addr().expect("an address").to_string();
        let asked = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accepts");
            let reading = stream.try_clone().expect("clones");
            let mut reader = MessageReader::new(BufReader::new(reading));
            let mut asked = Vec::new();
            while let Ok(Some(RequestEnvelope { id, request })) = reader.read() {
                let payload = match &request {
                    Request::Hello { protocol_version } => ReplyPayload::Hello {
                        protocol_version: *protocol_version,
                    },
                    Request::ForegroundInfo => ReplyPayload::ForegroundInfo(ForegroundInfo {
                        foreground: None,
                        windows: Vec::new(),
                    }),
                    _ => ReplyPayload::Done,
                };
                asked.push(request);
                write_message(&mut stream, &Frame::Reply { to: id, payload }).expect("answers");
            }
            asked
        });
        let mut agent = Agent::connect(&address).expect("connects");
        let target = Target::Window { hwnd: 7, pid: 1 };
        for step in [
            Step::Press(vec!["delete".to_owned()]),
            Step::Type("a".to_owned()),
        ] {
            agent.run(&step, target).expect_err("nothing is in front");
        }
        drop(agent);
        let asked = asked.join().expect("the agent's end");
        let sent = asked
            .iter()
            .any(|request| !matches!(request, Request::Hello { .. } | Request::ForegroundInfo));
        assert!(!sent, "{asked:?}");
    }
}
