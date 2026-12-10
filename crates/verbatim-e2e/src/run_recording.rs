//! A run on the rewrite, recorded by Verbatim itself
//! (`docs/design/recording.md`, sections 3.10, 7.3 and 7.5): the harness
//! asks for a level and a folder on the launch's command line, waits for
//! the recording process's `recorder.jsonl` before it judges the launch's
//! job, copies the folder into the scenario's artifacts, and checks it: the
//! recording process's account, the sealed `recording.jsonl` loaded, and at
//! the `video` level the joined `video.mp4`, decoded whole, with every
//! frame `video.jsonl` counts and reaching the end of the scenario's body
//! on the run's clock.

use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

use serde_json::Value;
use verbatim_recording::load::load_sealed;
use verbatim_recording::video::{VideoEnd, load_video};

use crate::agent_client::AgentClient;
use crate::recording::{RECORD_ENV, check_args, run_ffmpeg, tail, video_frames};

/// The recording process's bound on its finishing at `video`, 250 s, and
/// 5 s for its exit: how long the harness waits for `recorder.jsonl` once
/// the guardian has ended.
pub const FINISH_TIMEOUT: Duration = Duration::from_secs(255);

/// How long decoding the joined video may take.
const CHECK_TIMEOUT: Duration = Duration::from_secs(120);

/// The run's recording level, from [`RECORD_ENV`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// No `--record`: only the measure set runs so.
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

    /// The level's name on Verbatim's command line; none at `off`.
    fn flag(self) -> Option<&'static str> {
        match self {
            Self::Off => None,
            Self::Detailed => Some("detailed"),
            Self::Video => Some("video"),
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

/// One launch's recording folder on the agent's machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunFolder {
    /// The folder.
    pub path: String,
    /// Its level, never [`Level::Off`].
    level: Level,
}

impl RunFolder {
    /// The folder `name` in the run directory `run_dir` at `level`, none
    /// at `off`.
    #[must_use]
    pub fn new(run_dir: &str, name: &str, level: Level) -> Option<Self> {
        level.flag().map(|_| Self {
            path: format!(r"{run_dir}\{name}"),
            level,
        })
    }

    /// The launch's arguments: `--record <level> --record-folder <path>`.
    #[must_use]
    pub fn arguments(&self) -> Vec<String> {
        let level = self.level.flag().unwrap_or("video");
        vec![
            "--record".to_owned(),
            level.to_owned(),
            "--record-folder".to_owned(),
            self.path.clone(),
        ]
    }

    /// Empties the folder before the launch: an earlier run's is deleted,
    /// so the guardian's check finds none.
    ///
    /// # Errors
    ///
    /// The folder could not be deleted.
    pub fn empty(&self, agent: &mut AgentClient) -> io::Result<()> {
        agent.delete_folder(&self.path)
    }

    /// Waits for `recorder.jsonl`, the recording process's last act, within
    /// [`FINISH_TIMEOUT`].
    ///
    /// # Errors
    ///
    /// The wait failed, or the file did not appear in time.
    pub fn await_finished(&self, agent: &mut AgentClient) -> io::Result<()> {
        let done = format!(r"{}\recorder.jsonl", self.path);
        if agent.wait_for_file(&done, FINISH_TIMEOUT)? {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "the recording process did not write {done} within {FINISH_TIMEOUT:?}"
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
        problems.extend(self.check(agent, to, body_end));
        problems
    }

    /// Checks the copied folder `to`.
    fn check(&self, agent: &mut AgentClient, to: &Path, body_end: Option<i64>) -> Vec<String> {
        let mut problems = Vec::new();
        match fs::read(to.join("recorder.jsonl")) {
            Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
                Ok(account) => problems.extend(account_problems(&account, self.level)),
                Err(error) => problems.push(format!("recorder.jsonl is not JSON: {error}")),
            },
            Err(error) => problems.push(format!("recorder.jsonl could not be read: {error}")),
        }
        let header = match fs::read(to.join("recording.jsonl")) {
            Ok(bytes) => match load_sealed(&bytes) {
                Ok(folder) => folder.logs.first().map(|log| log.header.clone()),
                Err(error) => {
                    problems.push(format!("recording.jsonl does not load: {error}"));
                    None
                }
            },
            Err(error) => {
                problems.push(format!("recording.jsonl could not be read: {error}"));
                None
            }
        };
        match self.level {
            Level::Video => {
                if let Err(problem) = self.check_video(agent, to, header.as_ref(), body_end) {
                    problems.push(format!("the recording's video {problem}"));
                }
            }
            Level::Detailed | Level::Off => {}
        }
        problems
    }

    /// Decodes `video.mp4` on the agent's machine and checks it against
    /// `video.jsonl` and the body's end.
    fn check_video(
        &self,
        agent: &mut AgentClient,
        to: &Path,
        header: Option<&verbatim_recording::line::Header>,
        body_end: Option<i64>,
    ) -> Result<(), String> {
        let video = fs::read(to.join("video.jsonl"))
            .map_err(|error| format!("has no video.jsonl: {error}"))?;
        let video = load_video(&video)
            .map_err(|error| format!("video.jsonl: {} at {}", error.why, error.place))?;
        let start = video
            .start()
            .ok_or_else(|| format!("never started: {:?}", video.end()))?;
        let (frames, rate) = match (video.end(), video.lines.first()) {
            (
                Some(VideoEnd::Closed),
                Some(verbatim_recording::video::VideoLine::VideoStart { rate, .. }),
            ) => (
                video.lines.iter().find_map(|line| match line {
                    verbatim_recording::video::VideoLine::VideoEnd { frames, .. } => Some(*frames),
                    verbatim_recording::video::VideoLine::VideoStart { .. }
                    | verbatim_recording::video::VideoLine::VideoLate { .. } => None,
                }),
                *rate,
            ),
            (end, _) => return Err(format!("did not end closed: {end:?}")),
        };
        let mp4 = format!(r"{}\video.mp4", self.path);
        let log = format!(r"{}\video-check.log", self.path);
        let listed = format!(r"{}\video-check-frames.txt", self.path);
        let ffmpeg =
            std::env::var(crate::recording::FFMPEG_ENV).unwrap_or_else(|_| "ffmpeg".to_owned());
        run_ffmpeg(
            agent,
            &ffmpeg,
            "checking the video",
            &check_args(&mp4, &listed),
            &log,
            CHECK_TIMEOUT,
        )
        .map_err(|error| error.to_string())?;
        let read = |agent: &mut AgentClient, path: &str| {
            agent
                .read_file(path)
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .map_err(|error| format!("{path} could not be read: {error}"))
        };
        let decoded = read(agent, &log)?;
        if !decoded.trim().is_empty() {
            return Err(format!("does not decode cleanly: {}", tail(&decoded)));
        }
        let (last, count) =
            video_frames(&read(agent, &listed)?).ok_or("lists no video frames that can be read")?;
        if Some(u64::try_from(count).unwrap_or(u64::MAX)) != frames {
            return Err(format!(
                "has {count} frames, but video.jsonl counts {frames:?}"
            ));
        }
        if let (Some(header), Some(body_end)) = (header, body_end) {
            let body_end = shared_clock(body_end, header.frequency, header.offset)
                .ok_or_else(|| format!("the body's end, {body_end}, is no counter reading"))?;
            let frame = 1_000_000
                / std::num::NonZeroU64::new(u64::from(rate))
                    .ok_or("video.jsonl gives a rate of 0")?;
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a video's length in microseconds, positive and far below 2^63"
            )]
            let end = start + (last * 1_000_000.0) as u64 + frame;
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

/// A performance counter reading on the run's clock, in microseconds; none
/// for a negative reading, which no counter gives.
fn shared_clock(counter: i64, frequency: std::num::NonZeroU64, offset: u64) -> Option<u64> {
    let count = u128::try_from(counter).ok()?;
    let us = count.saturating_mul(1_000_000) / u128::from(frequency.get());
    Some(offset.saturating_add(u64::try_from(us).ok()?))
}

/// What the recording process's account says went wrong: a log left
/// unfinalized, a seal that failed, and at `video` a join that failed or
/// joined no sound.
fn account_problems(account: &Value, level: Level) -> Vec<String> {
    let mut problems = Vec::new();
    let logs = &account["logs"];
    if let Some(failed) = logs.get("failed") {
        problems.push(format!("the recording's logs were not finalized: {failed}"));
    }
    for log in logs["logs"].as_array().into_iter().flatten() {
        if let Some(left) = log.get("left") {
            problems.push(format!(
                "the recording left {} unfinalized: {left}",
                log["log"]
            ));
        }
    }
    if let Some(failed) = logs["seal"].get("failed") {
        problems.push(format!("the recording was not sealed: {failed}"));
    }
    match level {
        Level::Video => match account["video"].get("joined").and_then(Value::as_u64) {
            Some(0) => problems.push("the recording's video joined no speech".to_owned()),
            Some(_) => {}
            None => problems.push(format!(
                "the recording's video was not joined: {}",
                account["video"]
            )),
        },
        Level::Detailed | Level::Off => {}
    }
    problems
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_level_is_video_detailed_or_off() {
        assert_eq!(Level::parse(None), Ok(Level::Video));
        assert_eq!(Level::parse(Some("video")), Ok(Level::Video));
        assert_eq!(Level::parse(Some("detailed")), Ok(Level::Detailed));
        assert_eq!(Level::parse(Some("off")), Ok(Level::Off));
        assert!(Level::parse(Some("0")).is_err());
        assert_eq!(RunFolder::new(r"C:\run", "recording", Level::Off), None);
        assert_eq!(
            RunFolder::new(r"C:\run", "recording", Level::Detailed)
                .map(|folder| folder.arguments()),
            Some(vec![
                "--record".to_owned(),
                "detailed".to_owned(),
                "--record-folder".to_owned(),
                r"C:\run\recording".to_owned(),
            ])
        );
    }

    /// A clean account has no problem; a log left, a failed seal, a failed
    /// join and a join of no speech each are one.
    #[test]
    fn the_account_names_what_went_wrong() {
        let clean = json!({"logs": {"logs": [{"log": "core-1-1", "finalized": "Finalized"}], "seal": {"sealed": "x"}}, "video": {"joined": 1, "skipped": []}});
        assert_eq!(account_problems(&clean, Level::Video), Vec::<String>::new());
        let broken = json!({"logs": {"logs": [{"log": "core-1-1", "left": "still ran"}], "seal": {"failed": "a log was left unfinalized"}}, "video": {"joined": 0}});
        assert_eq!(account_problems(&broken, Level::Video).len(), 3);
        assert_eq!(account_problems(&broken, Level::Detailed).len(), 2);
        let unjoined =
            json!({"logs": {"logs": [], "seal": {"sealed": "x"}}, "video": {"failed": "ffmpeg"}});
        assert_eq!(account_problems(&unjoined, Level::Video).len(), 1);
    }

    #[test]
    fn a_counter_reading_is_placed_on_the_run_clock() {
        let ten = std::num::NonZeroU64::new(10).unwrap();
        assert_eq!(shared_clock(30, ten, 1_000), Some(3_001_000));
        assert_eq!(shared_clock(-1, ten, 1_000), None);
    }
}
