//! A run on the rewrite, recorded by Verbatim itself: the harness
//! asks for a level and a folder on the launch's command line, marks each
//! step in the folder before it does it, waits for
//! the recording process's `recorder.jsonl` before it judges the launch's
//! job, copies the folder into the scenario's artifacts, and checks it: the
//! recording process's account, the sealed `recording.sqlite` loaded, and
//! at the `video` level the video's lines started and closed, its frames reaching
//! the end of the scenario's body on the run's clock.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use verbatim_recording::account::Account;
use verbatim_recording::line::Header;
use verbatim_recording::load::{Folder, Log};
use verbatim_recording::markers::{Did, MARKERS, Marker};
use verbatim_recording::video::VideoEnd;
use verbatim_recording_db::{DATABASE, Files, LoadDbError, files, load, video_of};
use verbatim_scenario::held::Level as Recorded;
use verbatim_scenario::scenario::{Action, Step};

use crate::agent_client::AgentClient;
use crate::scenario::run_token;

/// The run's recording level: unset or `video`, `detailed`, or `off`
/// ([`level`]).
pub const RECORD_ENV: &str = "VERBATIM_E2E_RECORD";

/// The recording process's finishing has no bound of its own, so the harness's wait for `recorder.jsonl` is derived from
/// the run's length: the join ran at 23.8 to 32.8 times real time over the
/// five recorded scenarios (their `video-join.log`'s `speed=`), so a
/// twentieth of the run, plus this margin for the video's stop, the
/// processes' end, finalizing and sealing.
const FINISH_MARGIN: Duration = Duration::from_secs(120);

/// The join's time for each second of the run, as a divisor: a twentieth.
const JOIN_RATE: u32 = 20;

/// The recording folder's name in the run directory.
pub const RECORDING: &str = "recording";

/// How long the harness waits for `recorder.jsonl` after a run of `run`.
#[must_use]
pub fn finish_timeout(run: Duration) -> Duration {
    (run / JOIN_RATE).saturating_add(FINISH_MARGIN)
}

/// The run's recording level, from [`RECORD_ENV`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// No `--record`: when [`RECORD_ENV`] asks it, and for every `check dump`
    /// scenario ([`crate::scenario`]'s `Keeping::SmallTrace`).
    Off,
    /// `--record detailed`.
    Detailed,
    /// `--record video`, the default.
    Video,
}

impl Level {
    /// Parses [`RECORD_ENV`]'s value: unset or `video`, `detailed`, `off`.
    ///
    /// # Errors
    ///
    /// Any other value, naming it.
    pub fn parse(value: Option<&str>) -> Result<Self, String> {
        match value {
            None | Some("video") => Ok(Self::Video),
            Some("detailed") => Ok(Self::Detailed),
            Some("off") => Ok(Self::Off),
            Some(other) => Err(format!(
                "{RECORD_ENV}={other:?} names no level: video, detailed or off"
            )),
        }
    }

    /// What Verbatim records at; none at `off`.
    pub(crate) fn recorded(self) -> Option<Recorded> {
        match self {
            Self::Off => None,
            Self::Detailed => Some(Recorded::Detailed),
            Self::Video => Some(Recorded::Video),
        }
    }
}

/// The run's level.
///
/// # Panics
///
/// When [`RECORD_ENV`] names no level, which fails the run.
#[must_use]
pub fn level() -> Level {
    let value = match std::env::var(RECORD_ENV) {
        Ok(value) => Some(value),
        Err(std::env::VarError::NotPresent) => None,
        Err(std::env::VarError::NotUnicode(value)) => {
            panic!("{RECORD_ENV}={} names no level", value.display())
        }
    };
    Level::parse(value.as_deref()).unwrap_or_else(|why| panic!("{why}"))
}

/// What a runner marks in its recording.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Mark<'a> {
    /// A step about to be done.
    Step(&'a Step),
    /// The last step's end.
    End,
}

/// One launch's recording folder on the agent's machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunFolder {
    /// The folder.
    pub path: String,
    /// Its level.
    level: Recorded,
    /// When the launch that records into it was made: the run's start.
    launched: Instant,
    /// The performance counter of the agent's machine before that launch.
    counter: i64,
}

impl RunFolder {
    /// The folder [`RECORDING`] in the run directory `run_dir`, for a launch
    /// about to be made at `level`. An earlier run's is deleted, so the guardian's
    /// check finds none. At `off` there is none, and the agent is asked
    /// nothing.
    ///
    /// # Errors
    ///
    /// The folder could not be deleted, or the counter not read.
    pub fn before_launch(
        agent: &mut AgentClient,
        run_dir: &str,
        level: Level,
    ) -> io::Result<Option<Self>> {
        let Some(level) = level.recorded() else {
            return Ok(None);
        };
        let path = format!(r"{run_dir}\{RECORDING}");
        agent.delete_folder(&path)?;
        Ok(Some(Self {
            path,
            level,
            launched: Instant::now(),
            counter: agent.read_counter()?,
        }))
    }

    /// Adds `mark`'s marker to the folder's `markers.jsonl`: called before
    /// the step's input is sent. The step that starts the reader is marked
    /// once it has started, with the counter read before the launch, since
    /// the guardian refuses a folder that is not empty (Claude,
    /// 2026-12-22).
    pub(crate) fn mark(&self, agent: &mut AgentClient, mark: Mark<'_>) -> io::Result<()> {
        let (counter, did) = match mark {
            Mark::Step(step) => {
                let counter = if step.action == Action::StartReader {
                    self.counter
                } else {
                    agent.read_counter()?
                };
                let did = Did::Step {
                    name: step.name(),
                    act: step.words(),
                };
                (counter, did)
            }
            Mark::End => (agent.read_counter()?, Did::End),
        };
        let marker = Marker {
            counter,
            run: run_token().to_owned(),
            did,
        };
        let path = format!(r"{}\{MARKERS}", self.path);
        agent.append_file(&path, marker.text()?.as_bytes())
    }

    /// Its part of Verbatim's launch arguments: `--record <level>
    /// --record-folder <path>`, which only
    /// [`AgentClient::launch_verbatim`](crate::agent_client::AgentClient::launch_verbatim)
    /// adds.
    pub(crate) fn arguments(&self) -> [String; 4] {
        [
            "--record".to_owned(),
            self.level.name().to_owned(),
            "--record-folder".to_owned(),
            self.path.clone(),
        ]
    }

    /// How long the recording process has to finish the folder from now:
    /// [`finish_timeout`] of the run so far.
    pub(crate) fn finishes_within(&self) -> Duration {
        finish_timeout(self.launched.elapsed())
    }

    /// Waits for `recorder.jsonl`, the recording process's last act, for as
    /// long as it has ([`RunFolder::finishes_within`]).
    ///
    /// # Errors
    ///
    /// The wait failed, or the file did not appear in time.
    pub fn await_finished(&self, agent: &mut AgentClient) -> io::Result<()> {
        let done = format!(r"{}\recorder.jsonl", self.path);
        let limit = self.finishes_within();
        if agent.wait_for_file(&done, limit)? {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "the recording process did not write {done} within {limit:?}"
            )))
        }
    }

    /// Copies the folder into `to`, then checks it: the problems found.
    /// `body_end` is the performance counter when the scenario's body
    /// ended, or none for a folder whose run's body was not its own.
    pub fn collect(
        &self,
        agent: &mut AgentClient,
        to: &Path,
        body_end: Option<i64>,
    ) -> Vec<String> {
        let mut problems = Vec::new();
        if let Err(error) = self.await_finished(agent) {
            problems.push(error.to_string());
        }
        if let Err(error) = fs::create_dir_all(to) {
            return vec![format!("could not create {}: {error}", to.display())];
        }
        match agent.list_files(&self.path) {
            Ok(names) => {
                for name in names {
                    let from = format!(r"{}\{name}", self.path);
                    if let Err(error) = agent.copy_file(&from, &to.join(&name)) {
                        problems.push(format!("could not copy {from}: {error}"));
                    }
                }
            }
            Err(error) => problems.push(format!("could not list {}: {error}", self.path)),
        }
        problems.extend(self.check(to, body_end));
        problems
    }

    /// Checks the copied folder `to`.
    fn check(&self, to: &Path, body_end: Option<i64>) -> Vec<String> {
        let mut problems = Vec::new();
        match fs::read(to.join("recorder.jsonl")) {
            Ok(bytes) => match serde_json::from_slice::<Account>(&bytes) {
                Ok(account) => {
                    problems.extend(account.problems(matches!(self.level, Recorded::Video)));
                }
                Err(error) => problems.push(format!("recorder.jsonl is not an account: {error}")),
            },
            Err(error) => problems.push(format!("recorder.jsonl could not be read: {error}")),
        }
        let database = to.join(DATABASE);
        let header = check_database(load(&database), || files(&database), &mut problems);
        match self.level {
            Recorded::Video => {
                if let Err(problem) = Self::check_video(to, header.as_ref(), body_end) {
                    problems.push(format!("the recording's video {problem}"));
                }
            }
            Recorded::Detailed => {}
        }
        problems
    }

    /// Checks the video's lines: the video started, closed, and covered the
    /// scenario's body by its frame count. Its frames are counted by the
    /// recording process as it writes them, so the video is not decoded
    /// here.
    fn check_video(
        to: &Path,
        header: Option<&(Header, Option<u64>)>,
        body_end: Option<i64>,
    ) -> Result<(), String> {
        use verbatim_recording::video::VideoLine;
        let video = video_of(to)
            .map_err(|error| format!("cannot be read: {error}"))?
            .ok_or("has no lines")?;
        let start = video
            .start()
            .ok_or_else(|| format!("never started: {:?}", video.end()))?;
        let (Some(VideoEnd::Closed), Some(VideoLine::VideoStart { rate, .. })) =
            (video.end(), video.lines.first())
        else {
            return Err(format!("did not end closed: {:?}", video.end()));
        };
        let frames = video
            .lines
            .iter()
            .find_map(|line| match line {
                VideoLine::VideoEnd { frames, .. } => Some(*frames),
                VideoLine::VideoStart { .. } | VideoLine::VideoLate { .. } => None,
            })
            .ok_or("has no end line")?;
        if let (Some((header, guardian_last)), Some(body_end)) = (header, body_end) {
            let body_end =
                verbatim_process::clock::placed(body_end, header.frequency, header.offset)
                    .ok_or_else(|| format!("the body's end, {body_end}, is no counter reading"))?;
            // A body that ends with Verbatim's own exit ends after the
            // guardian's last line, and the video stops only after the
            // guardian's end, so it is held to that line instead.
            let body_end = guardian_last.map_or(body_end, |last| body_end.min(last));
            let rate =
                std::num::NonZeroU64::new(u64::from(*rate)).ok_or("the video gives a rate of 0")?;
            let end = start.saturating_add(frames.saturating_mul(1_000_000) / rate);
            if end < body_end {
                return Err(format!(
                    "ends {} ms before the scenario's body did",
                    (body_end - end) / 1_000
                ));
            }
        }
        Ok(())
    }
}

/// Checks the sealed recording as `loaded` and, once it has loaded, its `extra`
/// files, adding to `problems`. Gives the header its logs share and the time of
/// the guardian's last line ([`guardian_last`]), which the video's length is
/// checked by: none is a problem already said.
fn check_database(
    loaded: Result<Folder, LoadDbError>,
    extra: impl FnOnce() -> Result<Files, LoadDbError>,
    problems: &mut Vec<String>,
) -> Option<(Header, Option<u64>)> {
    let folder = match loaded {
        Ok(folder) => folder,
        Err(error) => {
            problems.push(format!("{DATABASE} does not load: {error}"));
            return None;
        }
    };
    match extra() {
        Ok(files) => problems.extend(files.wrong()),
        Err(error) => problems.push(format!("{DATABASE}'s extra files cannot be read: {error}")),
    }
    let Some(first) = folder.logs.first() else {
        problems.push(format!("{DATABASE} holds no logs"));
        return None;
    };
    Some((first.header.clone(), guardian_last(&folder.logs)))
}

/// The time of the guardian's last line of its own, before finalizing's.
fn guardian_last(logs: &[Log]) -> Option<u64> {
    use verbatim_recording::ids::LogId;
    use verbatim_recording::line::Origin;
    let guardian = logs.iter().find(|log| log.id == LogId::Guardian)?;
    guardian
        .lines
        .iter()
        .rev()
        .find_map(|numbered| match numbered.line.th {
            Origin::Thread(_) => Some(numbered.line.t),
            Origin::Finalizer => None,
        })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::net::TcpListener;

    use verbatim_scenario::scenario::Scenario;
    use verbatim_test_temp::TempFolder;

    use super::*;

    /// A client of a real agent serving in this process on a loopback port,
    /// on a thread that ends with the process; it names no control pipe,
    /// since nothing here opens a tunnel.
    pub(crate) fn agent() -> AgentClient {
        let listener = TcpListener::bind("127.0.0.1:0").expect("binds a loopback port");
        let address = listener.local_addr().expect("has an address");
        std::thread::spawn(move || {
            verbatim_agent::server::serve(&listener, r"\\.\pipe\verbatim-e2e-no-such-pipe");
        });
        AgentClient::connect(address).expect("connects")
    }

    /// Each step of a scenario is one line of `markers.jsonl`, at the
    /// counter as it is marked; the reader's own start is at the counter
    /// before its launch, so that its speech comes after its marker.
    #[test]
    fn each_step_is_marked_at_the_agents_counter() {
        let steps = Scenario::parse(
            "marked",
            "reference none a test\nstart body\nfixture text-box text=\"a\"\n\nbody\nstart-reader\n  until handled\npress verbatim+v\n  until handled\npress enter\n  then press enter\n  until handled\n",
        )
        .expect("parses")
        .steps;
        let run = TempFolder::new("e2e-markers");
        let run_dir = run.path().to_str().unwrap();
        let mut agent = agent();
        let folder = RunFolder::before_launch(&mut agent, run_dir, Level::Detailed)
            .unwrap()
            .unwrap();
        assert!(
            !run.path().join(RECORDING).exists(),
            "the guardian's to make"
        );
        let launched = verbatim_process::clock::counter();
        std::fs::create_dir(run.path().join(RECORDING)).unwrap();
        for step in &steps {
            folder.mark(&mut agent, Mark::Step(step)).unwrap();
        }
        folder.mark(&mut agent, Mark::End).unwrap();
        let ended = verbatim_process::clock::counter();

        let text = std::fs::read_to_string(run.path().join(RECORDING).join(MARKERS)).unwrap();
        let markers: Vec<Marker> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let did: Vec<String> = markers
            .iter()
            .map(|marker| marker.did.to_string())
            .collect();
        assert_eq!(
            did,
            [
                "step 1: start-reader",
                "step 2: press verbatim+v",
                "step 3: press enter, then press enter",
                "the end of the steps",
            ]
        );
        assert!(
            markers.iter().all(|marker| marker.run == run_token()),
            "{markers:?}"
        );
        assert!(markers[0].counter <= launched, "{markers:?}");
        assert!(launched <= markers[1].counter, "{markers:?}");
        assert!(markers[1].counter <= markers[2].counter, "{markers:?}");
        assert!(markers[2].counter <= markers[3].counter, "{markers:?}");
        assert!(markers[3].counter <= ended, "{markers:?}");
    }

    /// A launch that is not recorded has no folder, and the one an earlier
    /// run left is not touched; a recorded one's is deleted.
    #[test]
    fn only_a_recorded_launch_has_a_folder() {
        let run = TempFolder::new("e2e-run-folder");
        let run_dir = run.path().to_str().unwrap();
        let earlier = run.path().join(RECORDING);
        std::fs::create_dir(&earlier).unwrap();
        let mut agent = agent();
        let mut folder = |level| RunFolder::before_launch(&mut agent, run_dir, level).unwrap();
        assert_eq!(folder(Level::Off), None);
        assert!(earlier.exists());
        assert!(folder(Level::Video).is_some());
        assert!(!earlier.exists());
    }

    /// A recording that loads and holds no logs is a problem of the run, and
    /// its extra files are checked all the same.
    #[test]
    fn a_recording_with_no_logs_is_a_problem() {
        let mut problems = Vec::new();
        let none = Folder { logs: Vec::new() };
        let header = check_database(Ok(none), || Err(LoadDbError::Foreign), &mut problems);
        assert_eq!(header, None);
        assert_eq!(
            problems,
            [
                format!(
                    "{DATABASE}'s extra files cannot be read: {}",
                    LoadDbError::Foreign
                ),
                format!("{DATABASE} holds no logs"),
            ]
        );
    }

    /// It leaves the video's join its time at the slowest measured
    /// ([`FINISH_MARGIN`]), 23.8 times real time, beside the rest.
    #[test]
    fn the_wait_for_the_recorder_grows_with_the_run() {
        let hour = Duration::from_secs(3600);
        let rest = finish_timeout(Duration::ZERO);
        assert!(!rest.is_zero());
        assert!(finish_timeout(hour) > rest + hour * 10 / 238);
    }

    #[test]
    fn the_level_is_video_detailed_or_off() {
        assert_eq!(Level::parse(None), Ok(Level::Video));
        assert_eq!(Level::parse(Some("video")), Ok(Level::Video));
        assert_eq!(Level::parse(Some("detailed")), Ok(Level::Detailed));
        assert_eq!(Level::parse(Some("off")), Ok(Level::Off));
        assert!(Level::parse(Some("0")).is_err());
    }
}
