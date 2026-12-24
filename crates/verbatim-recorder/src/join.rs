//! The video's join: each Core generation's sound file placed by its `vbst`
//! start against the video start, mixed without scaling, and muxed with
//! the capture, the video copied, into `video.mp4`.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use verbatim_model::Tenths;
use verbatim_recording::account::{Join, Skipped};
use verbatim_recording::extra::{Extra, sound_file};
use verbatim_recording::ids::LogId;
use verbatim_recording::video::{Video, VideoEnd};
use verbatim_recording_db::{SealedFolder, Unsealed, VideoReadError};

use crate::ffmpeg::Ffmpeg;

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
    // By the file's length: the header counts sound before it is written, which
    // a Core that ended in between never did.
    if bytes.len() == HEADER {
        return Err("it holds no audio".to_owned());
    }
    Ok(Sound {
        path: path.to_owned(),
        start: u64::from_le_bytes(start),
        rate: word(24)?,
    })
}

/// The joined video's name in its folder.
const JOINED: &str = "video.mp4";

/// When a folder's video, whose lines are `video`, started; or, with none
/// to join, the outcome.
fn start_of(video: Result<Option<Video>, VideoReadError>) -> Result<u64, Join> {
    match video {
        Ok(Some(video)) => video.start().ok_or_else(|| {
            Join::NoVideo(match video.end() {
                Some(VideoEnd::NotStarted(why)) => format!("it did not start: {why}"),
                other => format!("it did not start: {other:?}"),
            })
        }),
        Ok(None) => Err(Join::NoVideo(
            "the folder holds no video's lines".to_owned(),
        )),
        Err(error) => Err(Join::Failed {
            why: error.to_string(),
            skipped: Vec::new(),
        }),
    }
}

/// What became of the video of a folder an earlier finisher sealed. It is
/// not joined now: the database lists the capture and the sounds, which a
/// join would delete.
pub fn joined_before(folder: &SealedFolder) -> Join {
    if folder.path().join(JOINED).exists() {
        return Join::JoinedBefore;
    }
    match start_of(folder.video()) {
        Ok(_) => Join::Failed {
            why: "the folder was sealed with its video unjoined".to_owned(),
            skipped: Vec::new(),
        },
        Err(outcome) => outcome,
    }
}

/// Joins the folder's video with its sound files, unless `video.mp4`
/// exists: the outcome, as `recorder.jsonl` holds it. A Core among `cores`, those
/// the recording names, that has no sound file is named with those skipped, since
/// one that crashed cannot say that it could make none.
pub fn join(folder: &Unsealed, cores: BTreeSet<LogId>) -> Join {
    let done = folder.path().join(JOINED);
    if done.exists() {
        return Join::JoinedBefore;
    }
    let start = match start_of(folder.video()) {
        Ok(start) => start,
        Err(outcome) => return outcome,
    };
    let folder = folder.path();
    let mut sounds = Vec::new();
    let mut skipped = Vec::new();
    let mut silent = cores;
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) => {
            return Join::Failed {
                why: format!("the folder could not be read: {error}"),
                skipped: Vec::new(),
            };
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                skipped.push(Skipped {
                    entry: "unread".to_owned(),
                    why: error.to_string(),
                });
                continue;
            }
        };
        let path = entry.path();
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(Extra::Sound(core)) = Extra::parse(name) else {
            continue;
        };
        silent.remove(&core);
        match std::fs::read(&path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| sound(&path, &bytes))
        {
            // Core records its sound once the guardian has read that the video
            // runs; a sound that starts earlier cannot be placed.
            Ok(found) if found.start < start => skipped.push(Skipped {
                entry: name.to_owned(),
                why: starts_before(found.start, start),
            }),
            Ok(found) => sounds.push(found),
            Err(why) => skipped.push(Skipped {
                entry: name.to_owned(),
                why,
            }),
        }
    }
    skipped.extend(silent.into_iter().map(|core| Skipped {
        entry: sound_file(core),
        why: "its Core made no sound file, for which that Core's log file has the reason unless it ended first".to_owned(),
    }));
    sounds.sort_by_key(|sound| sound.start);
    let part = folder.join("video.mp4.part");
    let outcome = run_join(folder, start, &sounds, &part);
    match outcome {
        Ok(()) => {
            if let Err(error) = std::fs::rename(&part, &done) {
                return Join::Failed {
                    why: format!("video.mp4 could not be named: {error}"),
                    skipped,
                };
            }
            let _ = std::fs::remove_file(folder.join("video-capture.mp4"));
            for sound in &sounds {
                let _ = std::fs::remove_file(&sound.path);
            }
            Join::Joined {
                joined: sounds.len(),
                skipped,
            }
        }
        Err(why) => {
            let _ = std::fs::remove_file(&part);
            Join::Failed { why, skipped }
        }
    }
}

/// Runs ffmpeg's join into `part`, however long it takes.
fn run_join(folder: &Path, video_start: u64, sounds: &[Sound], part: &Path) -> Result<(), String> {
    let args = join_arguments(&folder.join("video-capture.mp4"), video_start, sounds, part);
    let mut ffmpeg = Ffmpeg::start(args, &folder.join("video-join.log"), Stdio::null())?;
    let status = ffmpeg.wait()?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "ffmpeg's join exited with {status}; video-join.log holds why"
        ))
    }
}

/// Why a sound that starts at `start` on the shared clock, before the
/// video's `video_start`, is skipped.
fn starts_before(start: u64, video_start: u64) -> String {
    format!(
        "it starts at {} ms, before the video's start at {} ms",
        Tenths(start),
        Tenths(video_start)
    )
}

/// ffmpeg's arguments for the join of the video `capture`, which started
/// at `video_start`, with `sounds`, each delayed to its start, mixed when
/// there are several, into `part`; the video alone when there are none.
fn join_arguments(
    capture: &Path,
    video_start: u64,
    sounds: &[Sound],
    part: &Path,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "-hide_banner",
        "-nostats",
        "-loglevel",
        "level+info",
        "-y",
        "-i",
    ]
    .into_iter()
    .map(OsString::from)
    .collect();
    args.push(capture.into());
    for sound in sounds {
        args.push("-i".into());
        args.push(sound.path.clone().into());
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
    let mut push = |items: &[&str]| args.extend(items.iter().map(OsString::from));
    push(&["-map", "0:v"]);
    match sounds.len() {
        0 => {}
        1 => push(&["-filter_complex", &filters.join(";"), "-map", "[a0]"]),
        count => {
            let inputs: String = (0..count).fold(String::new(), |mut inputs, index| {
                let _ = write!(inputs, "[a{index}]");
                inputs
            });
            filters.push(format!(
                "{inputs}amix=inputs={count}:normalize=0:duration=longest[mixed]"
            ));
            push(&["-filter_complex", &filters.join(";"), "-map", "[mixed]"]);
        }
    }
    if !sounds.is_empty() {
        push(&["-c:a", "aac", "-b:a", "128k"]);
    }
    push(&["-c:v", "copy", "-movflags", "+faststart", "-f", "mp4"]);
    args.push(part.into());
    args
}

#[cfg(test)]
mod tests {
    /// A sound skipped for starting before the video says both starts in
    /// milliseconds to a tenth.
    #[test]
    fn a_sound_before_the_video_says_both_starts_in_milliseconds() {
        assert_eq!(
            super::starts_before(1_204_049, 1_250_350),
            "it starts at 1204.0 ms, before the video's start at 1250.4 ms"
        );
    }

    /// The join's arguments: the video alone with no sound, one sound
    /// delayed to its start and mapped, and several mixed after their delays.
    #[test]
    fn the_joins_arguments_for_none_one_and_several_sounds() {
        use std::path::PathBuf;
        let sound = |name: &str, start: u64| super::Sound {
            path: PathBuf::from(name),
            start,
            rate: 22_050,
        };
        let text = |sounds: &[super::Sound]| {
            super::join_arguments(
                std::path::Path::new("v.mp4"),
                1_000_000,
                sounds,
                std::path::Path::new("out.part"),
            )
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
        };
        let head = "-hide_banner -nostats -loglevel level+info -y -i v.mp4";
        let tail = "-c:v copy -movflags +faststart -f mp4 out.part";
        assert_eq!(text(&[]), format!("{head} -map 0:v {tail}"));
        assert_eq!(
            text(&[sound("a.wav", 1_500_000)]),
            format!(
                "{head} -i a.wav -map 0:v -filter_complex [1:a]adelay=delays=11025S:all=1[a0] -map [a0] -c:a aac -b:a 128k {tail}"
            )
        );
        assert_eq!(
            text(&[sound("a.wav", 1_000_000), sound("b.wav", 3_000_000)]),
            format!(
                "{head} -i a.wav -i b.wav -map 0:v -filter_complex [1:a]adelay=delays=0S:all=1[a0];[2:a]adelay=delays=44100S:all=1[a1];[a0][a1]amix=inputs=2:normalize=0:duration=longest[mixed] -map [mixed] -c:a aac -b:a 128k {tail}"
            )
        );
    }

    use super::*;

    /// A header with a start reads; a short one, one with no start and one
    /// with no audio after it, whatever it counts, are each skipped with why.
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
        assert_eq!(
            sound(path, &bytes[..HEADER]),
            Err("it holds no audio".to_owned())
        );
        let mut startless = bytes;
        startless[36..40].copy_from_slice(b"LIST");
        assert_eq!(
            sound(path, &startless),
            Err("its header holds no start".to_owned())
        );
    }
}
