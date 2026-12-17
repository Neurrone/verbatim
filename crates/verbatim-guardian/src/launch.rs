//! A launch's steps (`docs/design/guardian.md`, section 3.3): create the
//! instance pipe, or open it, check its holder, and ask it to hand over.
//! Each step's result names every outcome, and the launch exits or starts
//! again from creating the pipe.
//!
//! A launch has no log until it is the guardian: only then is its folder
//! made and an older launch's removed (`docs/design/logging-latency.md`,
//! section 3.3). What it meets on the way is kept as [`Met`], which the
//! guardian logs and a launch that exits writes to the standard error it
//! was given.

use std::path::Path;
use std::time::{Duration, Instant};

use verbatim_log::{self as log, Category};
use verbatim_process::guardian::job::{Access, Child, ProcessHandle, children, system_time};
use verbatim_process::guardian::pipe::{
    self, Client, Created, InstancePipe, InstanceWait, Opened, Reply,
};
use verbatim_process::guardian::window::show_message;
use verbatim_process::report_error;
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
/// generation's bound, plus a margin of 5 seconds (section 12).
pub const REPLACING_LIMIT: Duration = Duration::from_secs(45);

/// How a launch ends when it does not become the guardian.
#[derive(Debug)]
pub enum LaunchEnd {
    /// The running guardian could not check this launch, so declined it.
    Declined,
    /// Nothing could be started; the message box is shown where NVDA shows
    /// it.
    Failed,
}

/// What a launch came to.
#[derive(Debug)]
pub enum Launch {
    /// It holds the instance: it is the guardian, whose log begins with what
    /// the launch met.
    Guardian(InstancePipe, Met),
    /// It exits, having said why on its standard error.
    Exit(LaunchEnd),
}

/// One thing a launch met, as the line the guardian's log has for it.
#[derive(Debug)]
enum Line {
    Info(String),
    Warning(String),
    Error(String),
    Defect(String),
}

/// What a launch met before it had a log, in order.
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

    /// Writes it to the standard error the launch was given, and gives the
    /// launch's exit.
    fn exit(self, end: LaunchEnd) -> Launch {
        for line in self.0 {
            let (Line::Info(text) | Line::Warning(text) | Line::Error(text) | Line::Defect(text)) =
                line;
            report_error!("{text}");
        }
        Launch::Exit(end)
    }

    /// [`Self::exit`] of a launch that failed at `text`.
    fn failed(mut self, text: String) -> Launch {
        self.error(text);
        self.exit(LaunchEnd::Failed)
    }

    /// [`Self::exit`], then NVDA's message box that the running copy could
    /// not be ended.
    fn refused(self) -> Launch {
        let exit = self.exit(LaunchEnd::Failed);
        show_message(&text("replace-failed"), &text("replace-failed-title"));
        exit
    }

    fn info(&mut self, text: impl Into<String>) {
        self.0.push(Line::Info(text.into()));
    }

    fn warning(&mut self, text: impl Into<String>) {
        self.0.push(Line::Warning(text.into()));
    }

    fn error(&mut self, text: impl Into<String>) {
        self.0.push(Line::Error(text.into()));
    }

    fn defect(&mut self, text: impl Into<String>) {
        self.0.push(Line::Defect(text.into()));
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
enum HolderMiss {
    PidUnread(std::io::Error),
    Unopenable(std::io::Error),
    MadeLater,
    CreationUnread(std::io::Error),
    ImageUnread(std::io::Error),
}

impl std::fmt::Display for HolderMiss {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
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
    Failed(std::io::Error),
}

/// Runs a launch on instance pipe `name`, whose own image is `own`, before
/// its process starts a thread or has a log.
#[must_use]
pub fn launch(name: &str, own: &Path) -> Launch {
    let mut met = Met::default();
    loop {
        match pipe::create(name) {
            Created::Instance(instance) => return Launch::Guardian(instance, met),
            Created::Failed(error) => {
                return met.failed(format!(
                    "the instance pipe could not be created error={error} name={name}"
                ));
            }
            Created::Held => {}
        }
        let opened_at = system_time();
        let client = match pipe::open(name) {
            Opened::Connected(client) => client,
            Opened::HeldHigher => {
                return met.failed(
                    "a Verbatim runs at a higher integrity level, or under another account; this launch cannot replace it"
                        .to_owned(),
                );
            }
            Opened::Busy => match pipe::wait_free(name, REPLACING_LIMIT) {
                InstanceWait::Free | InstanceWait::Gone => continue,
                InstanceWait::TimedOut => {
                    return met.failed(
                        "the running Verbatim stayed busy past the replacing limit".to_owned(),
                    );
                }
                InstanceWait::Failed(error) => {
                    return met.failed(format!(
                        "the wait for the instance pipe failed error={error}"
                    ));
                }
            },
            Opened::Gone => continue,
            Opened::Failed(error) => {
                return met.failed(format!(
                    "the instance pipe could not be opened error={error}"
                ));
            }
        };
        match check(&client, opened_at, own) {
            // One replacing limit bounds both the answer and the holder's
            // exit after it (section 3.3, step 5).
            Holder::Verbatim(holder) => match ask(client, Instant::now()) {
                (_, Answer::Declined) => {
                    met.info("the running Verbatim declined this launch; it exits");
                    return met.exit(LaunchEnd::Declined);
                }
                (left, Answer::Replacing) => match holder.wait_exit(left) {
                    Ok(true) => met.info("the running Verbatim handed over and exited"),
                    Ok(false) => {
                        met.warning("the running Verbatim did not exit within the replacing limit");
                        if !end(&holder, &mut met) {
                            return met.refused();
                        }
                    }
                    Err(error) => {
                        return met.failed(format!(
                            "the wait for the running Verbatim failed error={error}"
                        ));
                    }
                },
                (_, Answer::Closed) => {}
                (_, Answer::TimedOut) => {
                    met.warning("the running Verbatim did not answer within the replacing limit");
                    if !end(&holder, &mut met) {
                        return met.refused();
                    }
                }
                (_, Answer::Failed(error)) => {
                    return met.failed(format!(
                        "the running Verbatim could not be asked error={error}"
                    ));
                }
            },
            Holder::Squatter(squatter) => {
                met.defect(format!(
                    "a process that is not Verbatim holds the instance pipe; it is ended image={:?}",
                    squatter.image().ok()
                ));
                drop(client);
                if !end(&squatter, &mut met) {
                    return met.refused();
                }
            }
            Holder::Unknown(miss) => {
                met.error(format!(
                    "the instance pipe's holder could not be checked miss={miss}"
                ));
                return met.refused();
            }
        }
    }
}

/// Checks the holder: the pipe's server, created before the open, and
/// whether its image is the launch's own.
fn check(client: &Client, opened_at: u64, own: &Path) -> Holder {
    let pid = match client.server_pid() {
        Ok(pid) => pid,
        Err(error) => return Holder::Unknown(HolderMiss::PidUnread(error)),
    };
    let process = match ProcessHandle::open(pid, Access::WatchAndEnd) {
        Ok(process) => process,
        Err(error) => return Holder::Unknown(HolderMiss::Unopenable(error)),
    };
    match process.created() {
        Ok(created) if created < opened_at => {}
        Ok(_) => return Holder::Unknown(HolderMiss::MadeLater),
        Err(error) => return Holder::Unknown(HolderMiss::CreationUnread(error)),
    }
    match process.image() {
        Ok(image) if same_file(&image, own) => Holder::Verbatim(process),
        Ok(_) => Holder::Squatter(process),
        Err(error) => Holder::Unknown(HolderMiss::ImageUnread(error)),
    }
}

/// Whether two images' paths name one file, compared as Windows compares
/// paths: without regard to case.
fn same_file(image: &Path, own: &Path) -> bool {
    image
        .as_os_str()
        .to_string_lossy()
        .eq_ignore_ascii_case(&own.as_os_str().to_string_lossy())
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
        Reply::Answered(other) => Answer::Failed(std::io::Error::other(format!(
            "the answer {other}, which no answer is"
        ))),
        Reply::Closed => Answer::Closed,
        Reply::TimedOut => Answer::TimedOut,
        Reply::Failed(error) => Answer::Failed(error),
    };
    (left(), answer)
}

/// Ends a holder and waits up to 2 seconds for its exit and then for the
/// processes it started, which its kill-on-close job ends as its handles
/// close and which exit after it: whether it was ended. So the old Core is
/// gone, and with it the control pipe it served, before a new Core starts
/// (`docs/design/guardian.md`, section 3.3). What it meets is added to `met`.
fn end(holder: &ProcessHandle, met: &mut Met) -> bool {
    if let Err(error) = holder.terminate(ENDED_BY_GUARDIAN) {
        met.error(format!(
            "the holder of the instance pipe could not be ended error={error}"
        ));
        return false;
    }
    let ended = Instant::now();
    match holder.wait_exit(TERMINATED_BOUND) {
        Ok(true) => {}
        Ok(false) => {
            met.error("the holder of the instance pipe did not exit once ended");
            return false;
        }
        Err(error) => {
            met.error(format!(
                "the wait for the ended holder failed error={error}"
            ));
            return false;
        }
    }
    let started = match children(holder) {
        Ok(started) => started,
        Err(error) => {
            met.error(format!(
                "the ended holder's processes could not be listed error={error}"
            ));
            return true;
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
    true
}

/// A message of Verbatim's embedded English; one missing is a defect,
/// told on standard error and shown by its id.
fn text(id: &str) -> String {
    verbatim_i18n::message(id).unwrap_or_else(|| {
        report_error!("a defect: the message {id} is missing");
        id.to_owned()
    })
}
