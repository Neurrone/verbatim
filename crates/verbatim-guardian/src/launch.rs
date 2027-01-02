//! A launch's steps (ADR 0010, "The guardian"): create the
//! instance pipe, or open it, check its holder, and ask it to hand over.
//! Each step's result names every outcome, and the launch exits or starts
//! again from creating the pipe.
//!
//! A launch has no log until it is the guardian: only then is its folder
//! made and an older launch's removed (ADR 0011, "Logging and latency"). What it meets on the way goes to the standard error it was
//! given as it happens, and is kept as [`Met`], which the guardian logs. One
//! that fails says why there and in a message box, both from its
//! [`Failure`], since a launch from a shortcut or at sign-in has no console
//! to read.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use verbatim_guardian_live::before::{
    self, Child, Client, Created, InstanceWait, Opened, Reply, children, show_message,
};
use verbatim_guardian_live::instance::InstancePipe;
use verbatim_guardian_live::process::{Access, ProcessHandle, system_time};
use verbatim_log::report_error;
use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::end::{ENDED_BY_GUARDIAN, TERMINATED_BOUND};

/// A launch's request: replace the running Verbatim.
pub const REPLACE: u8 = 1;
/// The guardian's answer that it could not check the launch that asked,
/// so it does not hand over.
pub const DECLINED: u8 = 2;
/// The guardian's answer that it hands over.
pub const REPLACING: u8 = 3;

/// The old guardian's longest path after it answers `Replacing`: the
/// exiting limit, Core's termination bound, the clean wait and the
/// generation's bound, plus a margin of 5 seconds.
pub const REPLACING_LIMIT: Duration = Duration::from_secs(45);

/// What a launch came to.
#[derive(Debug)]
pub enum Launch {
    /// It holds the instance: it is the guardian, whose log begins with what
    /// the launch met.
    Guardian(InstancePipe, Met),
    /// It failed, and has told the user why ([`Failure::tell`]).
    Failed,
}

/// One thing a launch met, as the line the guardian's log has for it.
#[derive(Debug)]
enum Line {
    Info(String),
    Warning(String),
    Error(String),
    Defect(String),
}

/// What a launch met before it had a log, in order, each written to the
/// standard error it was given as it happened.
#[derive(Debug, Default)]
#[must_use]
pub struct Met(Vec<Line>);

impl Met {
    /// Writes it to the log, once the launch is the guardian.
    pub fn log(self) {
        for line in self.0 {
            match line {
                Line::Info(text) => log::info!(Category::Processes, "{text}"),
                Line::Warning(text) => log::warning!(Category::Processes, "{text}"),
                Line::Error(text) => log::error!(Category::Processes, "{text}"),
                Line::Defect(text) => log::defect!(Category::Processes, "{text}"),
            }
        }
    }

    /// Writes `line` to the standard error and keeps it for the log.
    fn add(&mut self, line: Line) {
        let (Line::Info(text) | Line::Warning(text) | Line::Error(text) | Line::Defect(text)) =
            &line;
        report_error!("{text}");
        self.0.push(line);
    }

    fn info(&mut self, text: impl Into<String>) {
        self.add(Line::Info(text.into()));
    }

    /// Adds a warning, such as one of the process's before it launches.
    pub fn warning(&mut self, text: impl Into<String>) {
        self.add(Line::Warning(text.into()));
    }

    fn error(&mut self, text: impl Into<String>) {
        self.add(Line::Error(text.into()));
    }

    fn defect(&mut self, text: impl Into<String>) {
        self.add(Line::Defect(text.into()));
    }
}

/// Why a launch failed: the one value its line on the standard error and its
/// message box are written from. Its `Display` is the detail, in English,
/// with the system's code where a call gave one.
#[derive(Debug)]
pub enum Failure {
    /// The instance pipe's name could not be read.
    Unnamed(io::Error),
    /// The instance pipe could not be created.
    Uncreated { name: String, error: io::Error },
    /// The running Verbatim refused the open.
    HeldHigher(io::Error),
    /// Another launch's request held the running Verbatim past the limit.
    Busy,
    /// The wait for the instance pipe failed.
    PipeUnwaited(io::Error),
    /// The instance pipe could not be opened.
    Unopened(io::Error),
    /// The running Verbatim could not be asked.
    Unasked(io::Error),
    /// The running Verbatim could not check this launch, so it declined it
    /// and runs on.
    Declined,
    /// The wait for the exit of the Verbatim that hands over failed.
    ExitUnwaited(io::Error),
    /// The pipe's holder could not be checked.
    Unchecked(HolderMiss),
    /// The holder had to be ended, for `cause`, and could not be.
    Unended { cause: Cause, miss: EndMiss },
}

/// Why a launch ends the instance pipe's holder.
#[derive(Debug)]
pub enum Cause {
    /// It agreed to hand over and did not exit within the replacing limit.
    Staying,
    /// It did not answer within the replacing limit.
    Unanswering,
    /// It is not Verbatim: its image, where it could be read again.
    Squatter(Option<PathBuf>),
}

/// Why a holder could not be ended.
#[derive(Debug)]
pub enum EndMiss {
    Unended(io::Error),
    /// It did not exit within [`TERMINATED_BOUND`].
    Running,
    Unwaited(io::Error),
}

impl Failure {
    /// The message that says it in plain words.
    const fn plain(&self) -> &'static str {
        match self {
            Self::Unnamed(_) | Self::Uncreated { .. } => "start-failed",
            Self::HeldHigher(_) => "replace-refused",
            Self::Busy | Self::PipeUnwaited(_) | Self::Unopened(_) | Self::Unasked(_) => {
                "replace-unreached"
            }
            Self::Declined => "replace-declined",
            Self::ExitUnwaited(_) | Self::Unchecked(_) | Self::Unended { .. } => "replace-failed",
        }
    }

    /// Says it on the standard error the launch was given, then in NVDA's
    /// message box for a running copy it could not end (`nvda.pyw` 158 to
    /// 166), with the detail where NVDA has the exception's text. Returns
    /// once the box is dismissed.
    pub fn tell(&self) {
        let plain = text(self.plain());
        report_error!("{plain} {self}");
        show_message(&format!("{plain}\n{self}"), &text("replace-failed-title"));
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unnamed(error) => {
                write!(
                    formatter,
                    "The instance pipe's name could not be read: {error}"
                )
            }
            Self::Uncreated { name, error } => {
                write!(
                    formatter,
                    "The instance pipe {name} could not be created: {error}"
                )
            }
            Self::HeldHigher(error) => {
                write!(formatter, "The instance pipe refused this launch: {error}")
            }
            Self::Busy => write!(
                formatter,
                "It was busy with another launch for {} seconds.",
                REPLACING_LIMIT.as_secs()
            ),
            Self::PipeUnwaited(error) => {
                write!(formatter, "The wait for the instance pipe failed: {error}")
            }
            Self::Unopened(error) => {
                write!(formatter, "The instance pipe could not be opened: {error}")
            }
            Self::Unasked(error) => write!(formatter, "It could not be asked to exit: {error}"),
            Self::Declined => {
                formatter.write_str("It could not check the process that asked it to exit.")
            }
            Self::ExitUnwaited(error) => {
                write!(formatter, "The wait for it to exit failed: {error}")
            }
            Self::Unchecked(miss) => write!(
                formatter,
                "The process that holds the instance pipe could not be checked: {miss}"
            ),
            Self::Unended { cause, miss } => write!(formatter, "{cause} {miss}"),
        }
    }
}

impl fmt::Display for Cause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let limit = REPLACING_LIMIT.as_secs();
        match self {
            Self::Staying => write!(formatter, "It did not exit within {limit} seconds."),
            Self::Unanswering => write!(formatter, "It did not answer within {limit} seconds."),
            Self::Squatter(Some(image)) => write!(
                formatter,
                "A program that is not Verbatim holds the instance pipe: {}.",
                image.display()
            ),
            Self::Squatter(None) => {
                formatter.write_str("A program that is not Verbatim holds the instance pipe.")
            }
        }
    }
}

impl fmt::Display for EndMiss {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unended(error) => write!(formatter, "Ending the process failed: {error}"),
            Self::Running => write!(
                formatter,
                "Once ended, the process did not exit within {} seconds.",
                TERMINATED_BOUND.as_secs()
            ),
            Self::Unwaited(error) => {
                write!(formatter, "The wait for the ended process failed: {error}")
            }
        }
    }
}

/// The holder of the instance pipe, checked before any answer from it is
/// trusted.
#[derive(Debug)]
enum Holder {
    /// A Verbatim: its image is the launch's own.
    Verbatim(ProcessHandle),
    /// Anything else.
    Squatter(ProcessHandle),
    /// It could not be checked.
    Unknown(HolderMiss),
}

/// Why a holder could not be checked.
#[derive(Debug)]
pub enum HolderMiss {
    PidUnread(io::Error),
    Unopenable(io::Error),
    MadeLater,
    CreationUnread(io::Error),
    ImageUnread(io::Error),
}

impl fmt::Display for HolderMiss {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PidUnread(error) => write!(formatter, "its pid could not be read: {error}"),
            Self::Unopenable(error) => write!(formatter, "it could not be opened: {error}"),
            Self::MadeLater => formatter.write_str("its pid names a process made after the open"),
            Self::CreationUnread(error) => {
                write!(formatter, "its creation time could not be read: {error}")
            }
            Self::ImageUnread(error) => write!(formatter, "its image could not be read: {error}"),
        }
    }
}

/// What asking a Verbatim holder came to.
#[derive(Debug)]
enum Answer {
    /// The holder could not check this launch.
    Declined,
    /// The holder hands over; its process is waited on.
    Replacing,
    /// The connection closed with no answer.
    Closed,
    /// No answer within the replacing limit.
    TimedOut,
    Failed(io::Error),
}

/// Runs a launch on instance pipe `name`, whose own image is `own`, after
/// what its process has `met`, before that starts a thread or has a log.
#[must_use]
pub fn launch(name: &str, own: &Path, met: Met) -> Launch {
    // The steps' handles are closed before the box, which stays until it is
    // dismissed: a kept pipe handle would keep a Verbatim that ends later
    // from being replaced.
    take_instance(name, own, met).unwrap_or_else(|failure| {
        failure.tell();
        Launch::Failed
    })
}

/// The launch's steps, until one ends it.
fn take_instance(name: &str, own: &Path, mut met: Met) -> Result<Launch, Failure> {
    loop {
        match before::create(name) {
            Created::Instance(instance) => return Ok(Launch::Guardian(instance, met)),
            Created::Failed(error) => {
                let name = name.to_owned();
                return Err(Failure::Uncreated { name, error });
            }
            Created::Held => {}
        }
        let opened_at = system_time();
        let client = match before::open(name) {
            Opened::Connected(client) => client,
            Opened::HeldHigher(error) => return Err(Failure::HeldHigher(error)),
            Opened::Busy => match before::wait_free(name, REPLACING_LIMIT) {
                InstanceWait::Free | InstanceWait::Gone => continue,
                InstanceWait::TimedOut => return Err(Failure::Busy),
                InstanceWait::Failed(error) => return Err(Failure::PipeUnwaited(error)),
            },
            Opened::Gone => continue,
            Opened::Failed(error) => return Err(Failure::Unopened(error)),
        };
        match check(&client, opened_at, own) {
            // One replacing limit bounds both the answer and the holder's
            // exit after it.
            Holder::Verbatim(holder) => match ask(client, Instant::now()) {
                (_, Answer::Declined) => return Err(Failure::Declined),
                (left, Answer::Replacing) => match holder.wait_exit(left) {
                    Ok(true) => met.info("the running Verbatim handed over and exited"),
                    Ok(false) => {
                        met.warning("the running Verbatim did not exit within the replacing limit");
                        end(&holder, Cause::Staying, &mut met)?;
                    }
                    Err(error) => return Err(Failure::ExitUnwaited(error)),
                },
                (_, Answer::Closed) => {}
                (_, Answer::TimedOut) => {
                    met.warning("the running Verbatim did not answer within the replacing limit");
                    end(&holder, Cause::Unanswering, &mut met)?;
                }
                (_, Answer::Failed(error)) => return Err(Failure::Unasked(error)),
            },
            Holder::Squatter(squatter) => {
                let image = squatter.image().ok();
                met.defect(format!(
                    "a process that is not Verbatim holds the instance pipe; it is ended image={image:?}"
                ));
                drop(client);
                end(&squatter, Cause::Squatter(image), &mut met)?;
            }
            Holder::Unknown(miss) => return Err(Failure::Unchecked(miss)),
        }
    }
}

/// Checks the holder, the pipe's server: whether its image is the launch's own,
/// and that a stranger, which is ended unasked, was created before the open.
/// The server lived at the open, so a process given its pid after its end was
/// created later and is never taken for the stranger.
fn check(client: &Client, opened_at: u64, own: &Path) -> Holder {
    let pid = match client.server_pid() {
        Ok(pid) => pid,
        Err(error) => return Holder::Unknown(HolderMiss::PidUnread(error)),
    };
    let process = match ProcessHandle::open(pid, Access::WatchAndEnd) {
        Ok(process) => process,
        Err(error) => return Holder::Unknown(HolderMiss::Unopenable(error)),
    };
    match process.image() {
        // Its creation time is not asked, since a clock set back would put it
        // after the open. It is ended only once it has answered, or left the
        // pipe open and unanswered to the limit, and either shows that the pipe's
        // server outlived the opening of this process, so that the pid was still
        // the server's own.
        Ok(image) if before::same_file(&image, own) => return Holder::Verbatim(process),
        Ok(_) => {}
        Err(error) => return Holder::Unknown(HolderMiss::ImageUnread(error)),
    }
    match process.created() {
        Ok(created) if created < opened_at => Holder::Squatter(process),
        Ok(_) => Holder::Unknown(HolderMiss::MadeLater),
        Err(error) => Holder::Unknown(HolderMiss::CreationUnread(error)),
    }
}

/// Asks a Verbatim holder to hand over within the replacing limit from
/// `asked`, giving what is left of it with the answer. `Replacing` consumes the client, so the launch holds
/// only the holder's process handle while it waits.
fn ask(client: Client, asked: Instant) -> (Duration, Answer) {
    let left = || REPLACING_LIMIT.saturating_sub(asked.elapsed());
    let answer = match client.ask(REPLACE, left()) {
        Reply::Answered(DECLINED) => Answer::Declined,
        Reply::Answered(REPLACING) => {
            drop(client);
            Answer::Replacing
        }
        Reply::Answered(other) => Answer::Failed(io::Error::other(format!(
            "the answer {other}, which no answer is"
        ))),
        Reply::Closed => Answer::Closed,
        Reply::TimedOut => Answer::TimedOut,
        Reply::Failed(error) => Answer::Failed(error),
    };
    (left(), answer)
}

/// Ends a holder, for `cause`, and waits up to 2 seconds for its exit and
/// then for the processes it started, which its kill-on-close job ends as its
/// handles close and which exit after it. So the old Core is gone, and with it
/// the control pipe it served, before a new Core starts
/// (ADR 0010, "The guardian"). What it meets is added to `met`.
fn end(holder: &ProcessHandle, cause: Cause, met: &mut Met) -> Result<(), Failure> {
    let ended = Instant::now();
    let exited = match holder.terminate(ENDED_BY_GUARDIAN) {
        Ok(()) => match holder.wait_exit(TERMINATED_BOUND) {
            Ok(true) => Ok(()),
            Ok(false) => Err(EndMiss::Running),
            Err(error) => Err(EndMiss::Unwaited(error)),
        },
        Err(error) => Err(EndMiss::Unended(error)),
    };
    exited.map_err(|miss| Failure::Unended { cause, miss })?;
    let started = match children(holder) {
        Ok(started) => started,
        Err(error) => {
            met.error(format!(
                "the ended holder's processes could not be listed error={error}"
            ));
            return Ok(());
        }
    };
    let mut exited = Vec::new();
    for child in started {
        match child {
            Child::Watched { pid, process } => {
                match process.wait_exit(TERMINATED_BOUND.saturating_sub(ended.elapsed())) {
                    Ok(true) => exited.push(pid),
                    Ok(false) => met.warning(format!(
                        "a process the ended holder started did not exit within the bound; it is left pid={pid}"
                    )),
                    Err(error) => met.error(format!(
                        "the wait for a process the ended holder started failed error={error} pid={pid}"
                    )),
                }
            }
            Child::Unopened { pid, error } => met.info(format!(
                "a process the ended holder started was not opened error={error} pid={pid}"
            )),
        }
    }
    met.info(format!(
        "the processes the ended holder started have exited pids={exited:?}"
    ));
    Ok(())
}

/// A message of Verbatim's embedded English; one missing is a defect,
/// told on standard error and shown by its id.
fn text(id: &str) -> String {
    verbatim_i18n::message(id).unwrap_or_else(|| {
        report_error!("a defect: the message {id} is missing");
        id.to_owned()
    })
}

#[cfg(test)]
#[path = "launch_tests.rs"]
mod tests;
