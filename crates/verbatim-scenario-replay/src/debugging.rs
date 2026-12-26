//! What a recording holds for whoever debugs by it and no replay compares, in plain
//! words, as `cargo xtask recording open` lists it: what code that the replay does not
//! run did or met (`books/dev/src/explanation/design/recording.md`, "What is compared,
//! and what is not").

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use verbatim_core_shell_logic::not_ended::{Child, NotEnded};
use verbatim_core_shell_logic::speech::{AUDIO_DROPPED, DroppedAudio, UNPLAYED};
use verbatim_model::UtteranceId;
use verbatim_protocol::peer::end::{CoreEnd, CoreExit};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{
    ExitLine, GenerationLine, Got, KeysUnrecorded, Kind, Recorded, Returned, Sent, Typed,
};
use verbatim_recording::load::Log;
use verbatim_speech::reducer::HostNumber;
use verbatim_windows_calls::api::{Call, Injected, ShellCall, route::Route};

/// What `logs`, one recording's, hold for debugging: a heading and a line for each
/// thing, by time, those alike gathered into one with their count; or one sentence
/// where they hold nothing.
pub fn told<'a>(logs: impl Iterator<Item = &'a Log>) -> Vec<String> {
    let logs: Vec<&Log> = logs.collect();
    let start = logs.iter().flat_map(|log| &log.lines);
    let start = start.map(|line| line.line.t).min().unwrap_or(0);
    let gathered = gathered(logs.into_iter().flat_map(happened).collect());
    if gathered.is_empty() {
        return vec!["For debugging, not compared: nothing to list.".to_owned()];
    }
    let heading = format!(
        "For debugging, not compared, in milliseconds from the recording's first line, at {start} microseconds since 1970:"
    );
    let lines = gathered.iter().map(|each| each.told(start));
    std::iter::once(heading).chain(lines).collect()
}

/// Those that say the same, together.
#[derive(Debug)]
struct Gathered {
    /// The first of them, with how often in all.
    first: Told,
    /// When the first was, and the last, on the run's clock.
    at: (u64, u64),
}

impl Gathered {
    /// Its line.
    fn told(&self, start: u64) -> String {
        let after = |at: u64| at.saturating_sub(start) / 1_000;
        let Told {
            times,
            what,
            detail,
        } = &self.first;
        let from = after(self.at.0);
        let when = match (*times, after(self.at.1)) {
            (1, _) => format!("At {from} ms"),
            (times, to) if to == from => format!("At {from} ms, {times} times"),
            (times, to) => format!("From {from} to {to} ms, {times} times"),
        };
        let which = if *times == 1 { "" } else { "The first: " };
        let detail = detail
            .as_ref()
            .map_or_else(String::new, |detail| format!(" {which}{detail}."));
        format!("{when}: {what}.{detail}")
    }
}

/// `all`, each with its time, those of one text gathered, by time.
fn gathered(mut all: Vec<(u64, Told)>) -> Vec<Gathered> {
    all.sort_by_key(|(at, _)| *at);
    let mut places: BTreeMap<String, usize> = BTreeMap::new();
    let mut gathered: Vec<Gathered> = Vec::new();
    for (at, told) in all {
        let place = places.get(&told.what).copied();
        if let Some(same) = place.and_then(|place| gathered.get_mut(place)) {
            same.at.1 = at;
            same.first.times = same.first.times.saturating_add(told.times);
        } else {
            places.insert(told.what.clone(), gathered.len());
            gathered.push(Gathered {
                first: told,
                at: (at, at),
            });
        }
    }
    gathered
}

/// What the lines of `log` tell, each with its line's time.
fn happened(log: &Log) -> Vec<(u64, Told)> {
    let mut cores: BTreeMap<NonZeroU32, NonZeroU32> = BTreeMap::new();
    let mut calls: BTreeMap<NonZeroU64, Sending> = BTreeMap::new();
    let mut all = Vec::new();
    for numbered in &log.lines {
        let line = &numbered.line;
        let found = match &line.kind {
            Kind::Speech(speech) => of_speech(speech, core_of(log.id)),
            Kind::Send(Sent::Hand { route, item }) => of_hand(*route, item.text()),
            Kind::Pass(pass) if pass.underrun => Ok(vec![Told::once(
                "The audio device ran dry with sound waiting",
                None,
            )]),
            Kind::Typed(Typed(Call::Shell(call))) => {
                if let Some(sending) = Sending::of(call) {
                    calls.insert(numbered.n, sending);
                }
                continue;
            }
            Kind::Returned(Returned { call, answer }) => match calls.remove(call) {
                Some(sending) => sending.answered(answer.text()),
                None => continue,
            },
            Kind::Generation(GenerationLine::Start { n, pid, .. }) => {
                cores.insert(*pid, *n);
                continue;
            }
            // Its line is written at each read of its code: the first is told.
            Kind::Exit(exit) => match cores.remove(&exit.pid) {
                Some(core) => Ok(vec![of_exit(core, exit)]),
                None => continue,
            },
            _ => continue,
        };
        let found = found.unwrap_or_else(|error| {
            let what = format!("Line {} of {} cannot be read: {error}", numbered.n, log.id);
            vec![Told::once(what, None)]
        });
        all.extend(found.into_iter().map(|told| (line.t, told)));
    }
    all
}

/// The Core whose log is `id`, in words.
fn core_of(id: LogId) -> String {
    id.generation()
        .map_or_else(|| "Core".to_owned(), |core| format!("Core {core}"))
}

/// One thing that a line tells happened, or a count of the same.
#[derive(Debug)]
struct Told {
    /// How often.
    times: u64,
    /// What, as a sentence without its full stop. Those of one text are gathered.
    what: String,
    /// More of this one, which may differ among those gathered, as a sentence
    /// without its full stop.
    detail: Option<String>,
}

impl Told {
    /// What happened once.
    fn once(what: impl Into<String>, detail: Option<String>) -> Self {
        Self {
            times: 1,
            what: what.into(),
            detail,
        }
    }
}

/// What a line tells, or why its content cannot be read.
type Read = Result<Vec<Told>, serde_json::Error>;

/// The content of a line of a sound that was not played.
#[derive(Deserialize)]
struct Unplayed {
    /// The utterance that held it, or its own number.
    utterance: UtteranceId,
    /// Its indication.
    indication: String,
    /// Why.
    why: String,
}

/// The content of a line of a synthesizer's host.
#[derive(Deserialize)]
struct Host {
    /// Its synthesizer.
    synth: String,
    /// Its process.
    pid: u32,
    /// Its number.
    host: HostNumber,
}

/// What the line of a host that ended holds beside [`Host`].
#[derive(Deserialize)]
struct HostEnd {
    /// Its exit code, where it was read.
    code: Option<u32>,
    /// Why it ended.
    why: String,
}

/// What a `speech` line of Core's, `core`, tells.
fn of_speech(speech: &Recorded, core: String) -> Read {
    fn read<T: DeserializeOwned>(speech: &Recorded) -> serde_json::Result<T> {
        serde_json::from_str(speech.item.text())
    }
    Ok(vec![match speech.what.as_str() {
        UNPLAYED => {
            let Unplayed {
                utterance,
                indication,
                why,
            } = read(speech)?;
            Told::once(
                format!("The sound for {indication} was not played: {why}"),
                Some(format!("Utterance {}", utterance.0)),
            )
        }
        AUDIO_DROPPED => {
            let DroppedAudio {
                utterance,
                why,
                pieces,
                audio_us,
            } = read(speech)?;
            let of = utterance.map_or_else(
                || "An utterance already let go of".to_owned(),
                |utterance| format!("Utterance {}", utterance.0),
            );
            let long = audio_us.map_or_else(
                || "its length not known".to_owned(),
                |long| format!("{} ms long", long / 1_000),
            );
            Told::once(
                format!("A synthesizer's audio was dropped: {why}"),
                Some(format!("{of}, {}, {long}", counted(pieces, "piece"))),
            )
        }
        "host_started" => {
            let Host { synth, pid, host } = read(speech)?;
            let what = format!("{core} started synthesizer host {}, for {synth}", host.0);
            Told::once(what, Some(format!("Process {pid}")))
        }
        "host_ended" => {
            let Host { synth, pid, host } = read(speech)?;
            let HostEnd { code, why } = read(speech)?;
            let code = code.map_or_else(
                || "its exit code not known".to_owned(),
                |code| format!("exit code {}", coded(code)),
            );
            let what = format!(
                "Synthesizer host {} of {core}, for {synth}, ended: {why}",
                host.0
            );
            Told::once(what, Some(format!("Process {pid}, {code}")))
        }
        _ => return Ok(Vec::new()),
    }])
}

/// What a hand-off on `route` of the content `item` tells.
fn of_hand(route: Route, item: &str) -> Read {
    match route {
        Route::ChildNotEnded => {
            let NotEnded {
                child,
                pid,
                os_error,
            } = serde_json::from_str(item)?;
            let child = match child {
                Child::Reader(generation) => format!("reader {}", generation.0.0),
                Child::Host(host) => format!("synthesizer host {}", host.0),
            };
            let what = format!("Windows would not end {child}: {}", refused(os_error));
            Ok(vec![Told::once(what, Some(format!("Process {pid}")))])
        }
        Route::KeysUnrecorded => {
            let KeysUnrecorded {
                during_another,
                with_no_state,
                panicked_passed,
                panicked_swallowed,
            } = serde_json::from_str(item)?;
            let each = [
                (
                    during_another,
                    "The keyboard hook passed a key on while still handling another",
                ),
                (
                    with_no_state,
                    "The keyboard hook passed a key on, having no state",
                ),
                (
                    panicked_passed,
                    "The keyboard hook panicked, and passed the key on",
                ),
                (
                    panicked_swallowed,
                    "The keyboard hook panicked, and swallowed the key, which Core was to send",
                ),
            ];
            let told = each.into_iter().filter(|(times, _)| *times != 0);
            Ok(told
                .map(|(times, what)| Told {
                    times,
                    what: what.to_owned(),
                    detail: None,
                })
                .collect())
        }
        Route::CoreInbox => {
            let Some(asked) = asked(item)? else {
                return Ok(Vec::new());
            };
            Ok(vec![Told::once(asked, None)])
        }
        _ => Ok(Vec::new()),
    }
}

/// What a client asked of a recording, where the item of Core's inbox is such.
fn asked(item: &str) -> serde_json::Result<Option<String>> {
    /// A client's request to start one.
    #[derive(Deserialize)]
    struct Start {
        /// The recording's folder.
        folder: String,
        /// Whether it has a video.
        video: bool,
    }
    let item: serde_json::Value = serde_json::from_str(item)?;
    let Some(asked) = item.get("Control") else {
        return Ok(None);
    };
    if asked == "StopRecording" {
        return Ok(Some("A client asked for the recording to stop".to_owned()));
    }
    let Some(start) = asked.get("StartRecording") else {
        return Ok(None);
    };
    let Start { folder, video } = Start::deserialize(start)?;
    let video = if video { "with" } else { "without" };
    Ok(Some(format!(
        "A client asked for a recording {video} a video, in {folder}"
    )))
}

/// An act that sends keys, whose answer is awaited.
#[derive(Clone, Copy, Debug)]
enum Sending {
    /// Of keys held back or a command's.
    Keys,
    /// Of the releases at Core's exit.
    Releases,
}

impl Sending {
    /// The one `call` is, if any.
    const fn of(call: &ShellCall) -> Option<Self> {
        match call {
            ShellCall::SendKeys { .. } => Some(Self::Keys),
            ShellCall::ReleaseAtExit { .. } => Some(Self::Releases),
            _ => None,
        }
    }

    /// What its `answer` tells: nothing where Windows took them all.
    fn answered(self, answer: &str) -> Read {
        let Injected::Short { taken, of, code } = serde_json::from_str(answer)? else {
            return Ok(Vec::new());
        };
        let sent = match self {
            Self::Keys => "Core sent",
            Self::Releases => "Core sent at its exit",
        };
        let what = format!(
            "Windows took only {taken} of the {of} key presses and releases {sent}: {}",
            refused((code != 0).then_some(code))
        );
        Ok(vec![Told::once(what, None)])
    }
}

/// What the exit of Core `core` tells.
fn of_exit(core: NonZeroU32, exit: &ExitLine) -> Told {
    let code = match exit.code {
        Got::Read(code) => code,
        Got::Failed { os_error } => {
            let what = format!(
                "Core {core} ended, and its exit code could not be read: {}",
                refused(os_error)
            );
            return Told::once(what, None);
        }
    };
    let why = match CoreExit::parse(code) {
        CoreExit::Ended(CoreEnd::Stopped) => "it stopped as it was asked to",
        CoreExit::Ended(CoreEnd::Defect) => "it met a defect it could not go on after",
        CoreExit::Ended(CoreEnd::Panicked) => "one of its threads panicked",
        CoreExit::Ended(CoreEnd::StartFailed) => "it could not start",
        CoreExit::Ended(CoreEnd::NoSpeech) => "no synthesizer could speak",
        CoreExit::EndedByGuardian => "the guardian ended it as hung",
        CoreExit::Crashed(_) => "it crashed",
        CoreExit::Unknown(_) | CoreExit::Unread => "not a code of Verbatim's",
    };
    let what = format!("Core {core} ended with exit code {}: {why}", coded(code));
    Told::once(what, None)
}

/// An exit code: one of Windows' own, whose top bits are set, as it is looked up.
fn coded(code: u32) -> String {
    if code > 0xFFFF {
        format!("0x{code:08X}")
    } else {
        code.to_string()
    }
}

/// Windows' error `code`, if it gave one, in words.
fn refused(code: Option<i32>) -> String {
    code.map_or_else(
        || "it gave no code".to_owned(),
        |code| format!("Windows' error code {code}"),
    )
}

/// `count` of `what`, in the plural but for one.
fn counted(count: u64, what: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {what}{plural}")
}
