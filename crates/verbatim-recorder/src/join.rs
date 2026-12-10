//! The video's join (`docs/design/recording.md`, section 7.5, "Stopping
//! and joining"): each Core generation's sound file placed by its `vbst`
//! start against the video start, mixed without scaling, and muxed with
//! the capture, the video copied, into `video.mp4`.

use std::fmt::Write as _;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use verbatim_process::KillOnClose;
use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_recording::video::load_video;

/// The join's own bound; the recording process gives it less when its
/// bound has less left.
pub const JOIN_LIMIT: Duration = Duration::from_secs(120);

/// The sound file's header: `RIFF`, `WAVE`, `fmt ` of 16 bytes, `vbst` of
/// 8 and `data`.
const HEADER: usize = 60;

/// A sound file, read.
#[derive(Debug, PartialEq, Eq)]
struct Sound {
    path: PathBuf,
    /// Its start on the shared clock, in microseconds.
    start: u64,
    /// Its sample rate.
    rate: u32,
}

/// Why a sound file is skipped.
fn sound(path: &Path, bytes: &[u8]) -> Result<Sound, String> {
    let header = bytes.get(..HEADER).ok_or("it is shorter than its header")?;
    let field = |at: usize, len: usize| {
        header
            .get(at..at.saturating_add(len))
            .ok_or("its header is short")
    };
    let word = |at: usize| -> Result<u32, String> {
        let bytes: [u8; 4] = field(at, 4)?.try_into().map_err(|_short| "a short field")?;
        Ok(u32::from_le_bytes(bytes))
    };
    if field(0, 4)? != b"RIFF"
        || field(8, 4)? != b"WAVE"
        || field(12, 4)? != b"fmt "
        || word(16)? != 16
    {
        return Err("its header is not a sound file's".to_owned());
    }
    if field(36, 4)? != b"vbst" || word(40)? != 8 || field(52, 4)? != b"data" {
        return Err("its header holds no start".to_owned());
    }
    let start: [u8; 8] = field(44, 8)?.try_into().map_err(|_short| "a short start")?;
    if word(56)? == 0 {
        return Err("it holds no audio".to_owned());
    }
    Ok(Sound {
        path: path.to_owned(),
        start: u64::from_le_bytes(start),
        rate: word(24)?,
    })
}

/// Joins the folder's video with its sound files, unless `video.mp4`
/// exists: the outcome, as `recorder.jsonl` holds it.
pub fn join(folder: &Path, limit: Duration) -> Value {
    let done = folder.join("video.mp4");
    if done.exists() {
        return json!("joined before");
    }
    let start = match std::fs::read(folder.join("video.jsonl")) {
        Ok(bytes) => match load_video(&bytes) {
            Ok(video) => match video.start() {
                Some(at) => at,
                None => {
                    return json!({"none": format!("the video never started: {:?}", video.end())});
                }
            },
            Err(error) => {
                return json!({"failed": format!("video.jsonl: {} at line {}", error.why, error.place)});
            }
        },
        Err(error) => return json!({"none": format!("no video.jsonl: {error}")}),
    };
    let mut sounds = Vec::new();
    let mut skipped = Vec::new();
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) => return json!({"failed": format!("the folder could not be read: {error}")}),
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                skipped.push(json!({"entry": "unread", "skipped": error.to_string()}));
                continue;
            }
        };
        let path = entry.path();
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        // Core names its sound files in lower case (`speech-core-<pid>-<generation>.wav`).
        if !(name.starts_with("speech-core-") && path.extension().is_some_and(|ext| ext == "wav")) {
            continue;
        }
        match std::fs::read(&path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| sound(&path, &bytes))
        {
            // Core's mixer opens after the video's start, which comes
            // before `ready`; a sound that starts earlier cannot be placed.
            Ok(found) if found.start < start => skipped.push(json!({
                "file": name,
                "skipped": format!("it starts at {} µs, before the video's {start}", found.start),
            })),
            Ok(found) => sounds.push(found),
            Err(why) => skipped.push(json!({"file": name, "skipped": why})),
        }
    }
    sounds.sort_by_key(|sound| sound.start);
    let part = folder.join("video.mp4.part");
    let outcome = run_join(folder, start, &sounds, &part, limit);
    match outcome {
        Ok(()) => {
            if let Err(error) = std::fs::rename(&part, &done) {
                return json!({"failed": format!("video.mp4 could not be named: {error}"), "skipped": skipped});
            }
            let _ = std::fs::remove_file(folder.join("video-capture.mp4"));
            for sound in &sounds {
                let _ = std::fs::remove_file(&sound.path);
            }
            json!({"joined": sounds.len(), "skipped": skipped})
        }
        Err(why) => {
            let _ = std::fs::remove_file(&part);
            json!({"failed": why, "skipped": skipped})
        }
    }
}

/// Runs ffmpeg's join into `part` within its bound.
fn run_join(
    folder: &Path,
    video_start: u64,
    sounds: &[Sound],
    part: &Path,
    limit: Duration,
) -> Result<(), String> {
    let log = File::create(folder.join("video-join.log"))
        .map_err(|error| format!("video-join.log: {error}"))?;
    let mut command = Command::new("ffmpeg");
    command
        .args([
            "-hide_banner",
            "-nostats",
            "-loglevel",
            "level+info",
            "-y",
            "-i",
        ])
        .arg(folder.join("video-capture.mp4"));
    for sound in sounds {
        command.arg("-i").arg(&sound.path);
    }
    let mut filters = Vec::new();
    for (index, sound) in sounds.iter().enumerate() {
        // `join` skips a sound that starts before the video.
        let after = sound.start.saturating_sub(video_start);
        let samples = u128::from(after).saturating_mul(u128::from(sound.rate)) / 1_000_000;
        let input = index.saturating_add(1);
        filters.push(format!(
            "[{input}:a]adelay=delays={samples}S:all=1[a{index}]"
        ));
    }
    command.args(["-map", "0:v"]);
    match sounds.len() {
        0 => {}
        1 => {
            command.args(["-filter_complex", &filters.join(";"), "-map", "[a0]"]);
        }
        count => {
            let inputs: String = (0..count).fold(String::new(), |mut inputs, index| {
                let _ = write!(inputs, "[a{index}]");
                inputs
            });
            filters.push(format!(
                "{inputs}amix=inputs={count}:normalize=0:duration=longest[mixed]"
            ));
            command.args(["-filter_complex", &filters.join(";"), "-map", "[mixed]"]);
        }
    }
    if !sounds.is_empty() {
        command.args(["-c:a", "aac", "-b:a", "128k"]);
    }
    command
        .args(["-c:v", "copy", "-movflags", "+faststart", "-f", "mp4"])
        .arg(part)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    let job = KillOnClose::new().map_err(|error| format!("the join's job: {error}"))?;
    let mut child = command
        .spawn()
        .map_err(|error| format!("ffmpeg could not be started: {error}"))?;
    if let Err(error) = job.assign(&child) {
        let _ = child.kill();
        return Err(format!("ffmpeg could not be put in its job: {error}"));
    }
    let process =
        ProcessHandle::open(child.id(), Access::WatchAndEnd).map_err(|error| error.to_string())?;
    if !process
        .wait_exit(limit.min(JOIN_LIMIT))
        .map_err(|error| error.to_string())?
    {
        let _ = child.kill();
        return Err(format!(
            "the join passed its bound of {:?}",
            limit.min(JOIN_LIMIT)
        ));
    }
    match child.wait() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!(
            "ffmpeg's join exited with {status}; video-join.log holds why"
        )),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A header with a start reads; a short one, one with no start and one
    /// with no audio are each skipped with why.
    #[test]
    fn a_sound_files_header_gives_its_start() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&56_u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16_u32.to_le_bytes());
        bytes.extend_from_slice(&1_u16.to_le_bytes());
        bytes.extend_from_slice(&2_u16.to_le_bytes());
        bytes.extend_from_slice(&48_000_u32.to_le_bytes());
        bytes.extend_from_slice(&192_000_u32.to_le_bytes());
        bytes.extend_from_slice(&4_u16.to_le_bytes());
        bytes.extend_from_slice(&16_u16.to_le_bytes());
        bytes.extend_from_slice(b"vbst");
        bytes.extend_from_slice(&8_u32.to_le_bytes());
        bytes.extend_from_slice(&1_234_567_u64.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&4_u32.to_le_bytes());
        bytes.extend_from_slice(&[0; 4]);
        let path = Path::new("speech-core-1-1.wav");
        assert_eq!(
            sound(path, &bytes),
            Ok(Sound {
                path: path.to_owned(),
                start: 1_234_567,
                rate: 48_000
            })
        );
        assert!(sound(path, &bytes[..40]).is_err());
        let mut silent = bytes.clone();
        silent[56..60].copy_from_slice(&0_u32.to_le_bytes());
        assert_eq!(sound(path, &silent), Err("it holds no audio".to_owned()));
        let mut startless = bytes;
        startless[36..40].copy_from_slice(b"LIST");
        assert_eq!(
            sound(path, &startless),
            Err("its header holds no start".to_owned())
        );
    }
}
