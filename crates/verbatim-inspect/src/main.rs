//! `verbatim-inspect` — developer tooling over the control plane
//! (decision D8).
//!
//! Live event stream, gesture and key injection, speech capture, and
//! latency timelines against a running Verbatim instance. Deliberately not
//! a child of Core and not in any job object; it attaches through the named
//! pipe like any control-plane client.
//!
//! Output is plain text, one fact per line: no tables, no spinners, no
//! ASCII art, so it reads well piped, redirected, or through a screen
//! reader. These are developer-facing strings, not user-facing Verbatim
//! output, so the workspace's no-hardcoded-strings rule does not
//! apply to them.
//!
//! Tier: tool. It runs in its own process, on its main thread, as a client of `verbatim-control`'s `Client`; it is no child of Core and is in no job object. Its subcommands are those its argument parsing declares.

// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]
// Its Windows calls are made here until the shared safe wrappers take them, which is
// open work in the resilience phase.
#![allow(unsafe_code)]

mod report;
mod timestamp;

use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use verbatim_control::client::{Client, ok_or_error};
use verbatim_control::protocol::JobPlace;
use verbatim_control::protocol::{
    Frame, LatencyRecord, LatencyStage, OutpostState, OutpostStatus, ReplyPayload, Request,
    StatusInfo,
};
use verbatim_model::Tenths;
use verbatim_protocol::peer::recording::{ShortLog, VideoOf};
use verbatim_protocol::peer::{Backwards, ProcessKey, ServedBy, Time};

/// Developer inspection CLI over Verbatim's control plane.
#[derive(Parser)]
#[command(
    name = "verbatim-inspect",
    about = "Developer inspection CLI over the control plane"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
    /// Control-plane address: "tcp:HOST:PORT" for TCP, anything else is a
    /// pipe path, or omit for the well-known local pipe.
    #[arg(long, global = true)]
    connect: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Print pid, version, active synth, and outpost status.
    Status,
    /// Subscribe to and print each entry of Core's queue as it starts
    /// running: its job, its event and the window or program it is about.
    WatchEvents,
    /// Subscribe to and print captured speech.
    WatchSpeech,
    /// Subscribe to both events and speech on one connection, printed
    /// interleaved in arrival order; lines are prefixed `event` or `speech`
    /// and share trace ids for correlation.
    Watch,
    /// Press a keyboard gesture's keys through `SendKeys`, the Verbatim
    /// modifier as Insert, e.g. `kb:verbatim+v` as `insert+v`.
    SendGesture {
        /// The gesture identifier.
        identifier: String,
    },
    /// Synthesize real keyboard input, e.g. `downarrow enter "shift+tab"`.
    SendKeys {
        /// One or more key combinations, each a plus-joined name such as
        /// `shift+tab`.
        keys: Vec<String>,
    },
    /// Print the latency timelines of the recent traces whose first utterance played,
    /// each with one line per stage, its time and any count of asks or calls.
    Latency {
        /// At most this many timelines, newest first.
        #[arg(long, default_value_t = 10)]
        last: u32,
    },
    /// Print Core's committed focus and its ancestors, nearest first, each
    /// with the API Core read it through.
    Focus,
    /// Print Core's queue: each pending job, the request the front awaits
    /// and of whom, and the ids Core holds of each reader.
    Queue,
    /// Dump the focus's top-level window's accessibility tree as Core's
    /// navigation walks it, one node per line with the API Core read it
    /// through, indented two spaces per depth level.
    DumpTree {
        /// Also read and print each node's location and whether it is off
        /// the screen, which costs the application a request to its UI
        /// thread for some elements, a window's title bar among them.
        #[arg(long)]
        locations: bool,
    },
    /// Ask Verbatim to write its trace of inputs to disk and print the path
    /// it wrote to.
    DumpRecorder,
    /// Start recording every process of Verbatim's, and print the recording's
    /// folder.
    StartRecording {
        /// Its folder, absent or empty.
        folder: PathBuf,
        /// Also record a video of the screen and Verbatim's audio, with ffmpeg.
        #[arg(long)]
        video: bool,
    },
    /// Stop the recording that runs, and print the path of the sealed
    /// recording, then each log of it, its video or a sound file of that which is
    /// missing or not whole, with why.
    StopRecording,
    /// Ask Verbatim to exit cleanly.
    Quit,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli.command, cli.connect.as_deref()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// Opens a control-plane connection: `address` of the form `tcp:HOST:PORT`
/// connects over TCP, anything else is treated as a pipe path, and `None`
/// connects to the well-known local pipe.
fn connect_client(address: Option<&str>) -> io::Result<Client> {
    match address {
        None => Client::connect_pipe(),
        Some(address) => match address.strip_prefix("tcp:") {
            Some(host_port) => Client::connect_tcp(host_port),
            None => Client::connect_pipe_named(address),
        },
    }
}

fn run(command: Command, connect: Option<&str>) -> io::Result<()> {
    let mut client = connect_client(connect)?;
    match command {
        Command::Status => status(&mut client),
        Command::WatchEvents => watch_events(&mut client),
        Command::WatchSpeech => watch_speech(&mut client),
        Command::Watch => watch_both(&mut client),
        Command::SendGesture { identifier } => send_gesture(&mut client, &identifier),
        Command::SendKeys { keys } => send_keys(&mut client, keys),
        Command::Latency { last } => latency(&mut client, last),
        Command::Focus => focus(&mut client),
        Command::Queue => queue(&mut client),
        Command::DumpTree { locations } => dump_tree(&mut client, locations),
        Command::DumpRecorder => dump_recorder(&mut client),
        Command::StartRecording { folder, video } => start_recording(&mut client, &folder, video),
        Command::StopRecording => stop_recording(&mut client),
        Command::Quit => quit(&mut client),
    }
}

fn status(client: &mut Client) -> io::Result<()> {
    let frame = ok_or_error(client.request(Request::Status)?)?;
    let Frame::Reply {
        payload: ReplyPayload::Status(status),
        ..
    } = frame
    else {
        return Err(io::Error::other(format!(
            "unexpected reply to Status: {frame:?}"
        )));
    };
    print_status(&status);
    Ok(())
}

fn print_status(status: &StatusInfo) {
    println!("pid: {}", status.pid);
    println!("version: {}", status.version);
    match &status.active_synth {
        Some(synth) => println!("active synth: {synth}"),
        None => println!("active synth: none"),
    }
    if status.outposts.is_empty() {
        println!("outposts: none");
        return;
    }
    for outpost in &status.outposts {
        println!("{}", outpost_line(outpost));
    }
}

/// One outpost as a line: the program it reads, with its creation time as
/// Windows counts it, the number the protocol carries, and its state.
fn outpost_line(outpost: &OutpostStatus) -> String {
    let state = match outpost.state {
        OutpostState::Starting { outpost: None } => "starting, not yet running".to_owned(),
        OutpostState::Starting { outpost: Some(pid) } => format!("starting, outpost pid {pid}"),
        OutpostState::Ready { outpost } => format!("ready, outpost pid {outpost}"),
        OutpostState::Restarting => "restarting".to_owned(),
    };
    let program = outpost.program;
    format!(
        "outpost: program pid {} created at {} (100 ns units since 1601), {state}",
        program.pid, program.created
    )
}

fn watch_events(client: &mut Client) -> io::Result<()> {
    ok_or_error(client.request(Request::SubscribeEvents)?)?;
    loop {
        if let Some(line) = event_line(&client.next_frame()?) {
            println!("{line}");
        }
    }
}

/// Both subscriptions on one connection; frames print interleaved in
/// arrival order, so each entry reads above the speech it caused.
fn watch_both(client: &mut Client) -> io::Result<()> {
    ok_or_error(client.request(Request::SubscribeEvents)?)?;
    ok_or_error(client.request(Request::SubscribeSpeech)?)?;
    loop {
        let frame = client.next_frame()?;
        if let Some(line) = event_line(&frame) {
            println!("event {line}");
        } else if let Some(line) = speech_line(&frame) {
            println!("speech {line}");
        }
    }
}

/// Formats an event frame as one line, or `None` for other frame kinds.
fn event_line(frame: &Frame) -> Option<String> {
    let Frame::JobStarted {
        trace_id,
        at,
        job,
        event,
        place,
    } = frame
    else {
        return None;
    };
    let event = event
        .as_deref()
        .map_or_else(|| "no event".to_owned(), |event| format!("event {event}"));
    Some(format!(
        "job {job} (trace {trace_id}) started {}: {event}, {}",
        timestamp::local(*at),
        place_text(place)
    ))
}

/// What an entry is about, in words: an unread window apart from none.
fn place_text(place: &JobPlace) -> String {
    match place {
        JobPlace::Window { served_by, window } => {
            let served = match served_by {
                ServedBy::Process(key) => program_text(*key),
                ServedBy::Unreadable => "a program that could not be read".to_owned(),
                ServedBy::Plain => "no program".to_owned(),
            };
            format!("window {} of {served}", window.get())
        }
        JobPlace::Program(key) => format!("{}, no window", program_text(*key)),
        JobPlace::WindowUnread { program, why } => {
            format!("{}, window unread: {why:?}", program_text(*program))
        }
        JobPlace::Nowhere => "no program or window".to_owned(),
    }
}

/// A program, its creation time as Windows counts it, the number the
/// protocol carries.
pub(crate) fn program_text(key: ProcessKey) -> String {
    match key {
        ProcessKey::Run(run) => format!("program pid {} created at {}", run.pid, run.created),
        ProcessKey::Unopenable(pid) => format!("program pid {pid}, which Windows lets no one open"),
    }
}

fn watch_speech(client: &mut Client) -> io::Result<()> {
    ok_or_error(client.request(Request::SubscribeSpeech)?)?;
    loop {
        if let Some(line) = speech_line(&client.next_frame()?) {
            println!("{line}");
        }
    }
}

/// Formats a speech frame as one line, or `None` for other frame kinds.
fn speech_line(frame: &Frame) -> Option<String> {
    match frame {
        Frame::SpeechQueued {
            utterance,
            trace_id,
            text,
            event_observed_at,
            queued_at,
        } => {
            let delta = event_observed_at.map_or_else(String::new, |observed| {
                format!(" ({} ms after event)", delta_tenths(*queued_at, observed))
            });
            Some(format!(
                "{utterance} (trace {trace_id}) queued {}{delta}: {text}",
                timestamp::local(*queued_at)
            ))
        }
        // The first frame played: the true end of the event-to-audio
        // timeline, which `latency` reports per trace.
        Frame::SpeechStarted { utterance, at } => Some(format!(
            "{utterance} audio started {}",
            timestamp::local(*at)
        )),
        Frame::SpeechEnded { utterance, ending } => Some(format!("{utterance} ended: {ending:?}")),
        Frame::Sound { indication, at } => Some(format!(
            "sound: {indication} played {}",
            timestamp::local(*at)
        )),
        Frame::SpeechPaused { paused, at } => Some(format!(
            "speech {} {}",
            if *paused { "paused" } else { "resumed" },
            timestamp::local(*at)
        )),
        Frame::Reply { .. }
        | Frame::Error { .. }
        | Frame::JobStarted { .. }
        | Frame::OutpostEnded { .. } => None,
    }
}

fn send_gesture(client: &mut Client, identifier: &str) -> io::Result<()> {
    let keys = verbatim_control::send_keys::gesture_keys(identifier).map_err(io::Error::other)?;
    ok_or_error(client.request(Request::SendKeys { keys: vec![keys] })?)?;
    println!("gesture sent");
    Ok(())
}

fn send_keys(client: &mut Client, keys: Vec<String>) -> io::Result<()> {
    ok_or_error(client.request(Request::SendKeys { keys })?)?;
    println!("keys sent");
    Ok(())
}

fn latency(client: &mut Client, last: u32) -> io::Result<()> {
    let frame = ok_or_error(client.request(Request::Latency { last_n: last })?)?;
    let Frame::Reply {
        payload: ReplyPayload::Latency(records),
        ..
    } = frame
    else {
        return Err(io::Error::other(format!(
            "unexpected reply to Latency: {frame:?}"
        )));
    };
    if records.is_empty() {
        println!("no latency timelines to show");
        return Ok(());
    }
    for line in records.iter().flat_map(latency_lines) {
        println!("{line}");
    }
    Ok(())
}

/// A latency timeline's lines: its moments, then each stage, indented.
fn latency_lines(record: &LatencyRecord) -> Vec<String> {
    let began = record.began_at;
    let waited = record.waited_us.map_or_else(
        || "its wait behind earlier speech unknown".to_owned(),
        |waited| format!("{} ms of it waiting behind earlier speech", Tenths(waited)),
    );
    let moments = format!(
        "trace {}: began {}, speech queued {} ms, audio started {} ms, {waited}",
        record.trace_id,
        timestamp::local(began),
        delta_tenths(record.speech_queued_at, began),
        delta_tenths(record.audio_started_at, began),
    );
    let stages = record
        .stages
        .iter()
        .map(|stage| format!("  {}", stage_line(stage)));
    std::iter::once(moments).chain(stages).collect()
}

/// The milliseconds from `earlier` to `later`, to a tenth as the log's
/// latency line shows them, signed.
fn delta_tenths(later: Time, earlier: Time) -> String {
    let (sign, us) = delta(later, earlier);
    format!("{sign}{}", Tenths(us))
}

/// The microseconds between `earlier` and `later`, with their sign:
/// negative only when the two were stamped out of order.
fn delta(later: Time, earlier: Time) -> (char, u64) {
    match later.since(earlier) {
        Ok(us) => ('+', us),
        Err(Backwards { earlier, later }) => ('-', earlier.0.saturating_sub(later.0)),
    }
}

/// One stage of a latency timeline as a line: its name, its time, and its
/// count if it has one.
fn stage_line(stage: &LatencyStage) -> String {
    let time = Tenths(stage.duration_us);
    let label = stage.kind.label();
    match stage.kind.count() {
        Some((count, unit)) => format!("{label}: {time} ms, {count} {unit}"),
        None => format!("{label}: {time} ms"),
    }
}

fn focus(client: &mut Client) -> io::Result<()> {
    let frame = ok_or_error(client.request(Request::DumpFocus)?)?;
    let Frame::Reply {
        payload: ReplyPayload::Focus(focus),
        ..
    } = frame
    else {
        return Err(io::Error::other(format!(
            "unexpected reply to DumpFocus: {frame:?}"
        )));
    };
    for line in report::focus_lines(&focus) {
        println!("{line}");
    }
    Ok(())
}

fn queue(client: &mut Client) -> io::Result<()> {
    let frame = ok_or_error(client.request(Request::DumpQueue)?)?;
    let Frame::Reply {
        payload: ReplyPayload::Queue(queue),
        ..
    } = frame
    else {
        return Err(io::Error::other(format!(
            "unexpected reply to DumpQueue: {frame:?}"
        )));
    };
    for line in report::queue_lines(&queue) {
        println!("{line}");
    }
    Ok(())
}

fn dump_tree(client: &mut Client, locations: bool) -> io::Result<()> {
    let frame = ok_or_error(client.request(Request::DumpTree { locations })?)?;
    if let Frame::Reply {
        payload: ReplyPayload::TreeNotDumped(why),
        ..
    } = &frame
    {
        return Err(io::Error::other(report::not_dumped_text(*why)));
    }
    let Frame::Reply {
        payload: ReplyPayload::DumpTree(dump),
        ..
    } = frame
    else {
        return Err(io::Error::other(format!(
            "unexpected reply to DumpTree: {frame:?}"
        )));
    };
    if !locations {
        println!("(locations and off-screen states not read; --locations reads them)");
    }
    for line in report::tree_lines(&dump) {
        println!("{line}");
    }
    Ok(())
}

fn dump_recorder(client: &mut Client) -> io::Result<()> {
    let frame = ok_or_error(client.request(Request::DumpRecorder)?)?;
    let Frame::Reply {
        payload: ReplyPayload::DumpRecorder { path },
        ..
    } = frame
    else {
        return Err(io::Error::other(format!(
            "unexpected reply to DumpRecorder: {frame:?}"
        )));
    };
    println!("{path}");
    Ok(())
}

fn start_recording(client: &mut Client, folder: &Path, video: bool) -> io::Result<()> {
    // Verbatim's own working folder is another.
    let folder = std::path::absolute(folder)?;
    let folder = folder
        .to_str()
        .ok_or_else(|| io::Error::other("the folder's name is not Unicode"))?
        .to_owned();
    let frame = ok_or_error(client.request(Request::StartRecording { folder, video })?)?;
    let Frame::Reply {
        payload: ReplyPayload::RecordingStarted { folder, video },
        ..
    } = frame
    else {
        return Err(io::Error::other(format!(
            "unexpected reply to StartRecording: {frame:?}"
        )));
    };
    println!("{folder}");
    if video == VideoOf::Failed {
        println!("the video did not start; recording without it");
    }
    Ok(())
}

fn stop_recording(client: &mut Client) -> io::Result<()> {
    let frame = ok_or_error(client.request(Request::StopRecording)?)?;
    let Frame::Reply {
        payload: ReplyPayload::RecordingStopped { path, short },
        ..
    } = frame
    else {
        return Err(io::Error::other(format!(
            "unexpected reply to StopRecording: {frame:?}"
        )));
    };
    println!("{path}");
    for ShortLog { log, why } in short {
        println!("{log}: {why}");
    }
    Ok(())
}

/// Sends `Quit`, which has no reply: its one answer is the connection's
/// end, after every frame Verbatim sent before it.
fn quit(client: &mut Client) -> io::Result<()> {
    let id = client.send(Request::Quit)?;
    println!("quitting");
    loop {
        match client.next_frame() {
            Ok(frame @ (Frame::Reply { to, .. } | Frame::Error { to, .. })) if to == id => {
                return Err(io::Error::other(format!(
                    "Verbatim answered Quit, which only its end answers: {frame:?}"
                )));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use verbatim_control::protocol::LatencyStageKind;

    /// A timeline prints its moments on one line, then a line for each
    /// stage, with its count if it has one.
    #[test]
    fn a_timeline_prints_its_moments_then_each_stage() {
        let began = Time(1_000_000);
        let stage = |kind, duration_us| LatencyStage { kind, duration_us };
        let lines = latency_lines(&LatencyRecord {
            trace_id: "listener-1.1:17".parse().expect("a trace id"),
            began_at: began,
            speech_queued_at: Time(1_008_900),
            audio_started_at: Time(1_011_750),
            waited_us: Some(1_250),
            stages: vec![
                stage(LatencyStageKind::ListenerQueue, 150),
                stage(LatencyStageKind::Reads { calls: 36 }, 8_000),
                stage(LatencyStageKind::Reducer, 500),
            ],
        });
        let began = timestamp::local(began);
        let moments = format!(
            "trace listener-1.1:17: began {began}, speech queued +8.9 ms, audio started +11.8 ms, 1.3 ms of it waiting behind earlier speech"
        );
        assert_eq!(
            lines,
            [
                moments.as_str(),
                "  waiting in the listener's queue: 0.2 ms",
                "  reads: 8.0 ms, 36 calls",
                "  reducer: 0.5 ms",
            ]
        );
    }

    /// A timeline whose synthesis never started says its wait is unknown,
    /// not that it waited none.
    #[test]
    fn a_timeline_with_no_known_wait_says_so() {
        let began = Time(1_000_000);
        let lines = latency_lines(&LatencyRecord {
            trace_id: "listener-1.1:17".parse().expect("a trace id"),
            began_at: began,
            speech_queued_at: Time(1_008_900),
            audio_started_at: Time(1_011_750),
            waited_us: None,
            stages: Vec::new(),
        });
        assert!(
            lines[0].ends_with("audio started +11.8 ms, its wait behind earlier speech unknown"),
            "{}",
            lines[0]
        );
    }

    /// A program's creation time prints whole, as the reply carries it, so
    /// two runs that differ only in it can be told apart.
    #[test]
    fn an_outposts_line_gives_its_programs_creation_time_as_windows_counts_it() {
        let line = outpost_line(&OutpostStatus {
            program: verbatim_protocol::peer::ProcessRun {
                pid: verbatim_model::Pid::of::<40>(),
                created: 133_000_000_000_000_001,
            },
            state: OutpostState::Restarting,
        });
        assert_eq!(
            line,
            "outpost: program pid 40 created at 133000000000000001 (100 ns units since 1601), restarting"
        );
    }

    /// Each entry prints as one line, and a window that could not be read
    /// apart from none.
    #[test]
    fn an_entry_prints_as_one_line_with_its_event_and_place() {
        use verbatim_protocol::peer::{NoAnswer, ProcessRun};
        let program = ProcessKey::Run(ProcessRun {
            pid: verbatim_model::Pid::of::<40>(),
            created: 133_000_000_000_000_001,
        });
        let line = |event: Option<&str>, place| {
            let line = event_line(&Frame::JobStarted {
                trace_id: "core-1:1".parse().expect("a trace id"),
                at: Time(1_000_000),
                job: "focus".to_owned(),
                event: event.map(str::to_owned),
                place,
            })
            .expect("an event line");
            let start = format!(
                "job focus (trace core-1:1) started {}: ",
                timestamp::local(Time(1_000_000))
            );
            line.strip_prefix(&start).expect(&line).to_owned()
        };
        let window = |served_by| JobPlace::Window {
            served_by,
            window: verbatim_model::WindowHandle::of::<9>(),
        };
        assert_eq!(
            line(Some("name change"), window(ServedBy::Process(program))),
            "event name change, window 9 of program pid 40 created at 133000000000000001"
        );
        assert_eq!(
            line(None, window(ServedBy::Plain)),
            "no event, window 9 of no program"
        );
        assert_eq!(
            line(None, JobPlace::Program(program)),
            "no event, program pid 40 created at 133000000000000001, no window"
        );
        let why = NoAnswer::Gone;
        assert_eq!(
            line(None, JobPlace::WindowUnread { program, why }),
            "no event, program pid 40 created at 133000000000000001, window unread: Gone"
        );
        assert_eq!(
            line(None, JobPlace::Nowhere),
            "no event, no program or window"
        );
    }

    /// A queued utterance prints its time from its event in milliseconds to
    /// a tenth, though the frame's times are in microseconds.
    #[test]
    fn a_queued_utterance_prints_its_milliseconds_after_its_event() {
        let line = speech_line(&Frame::SpeechQueued {
            utterance: verbatim_model::UtteranceId(3),
            trace_id: "core-1:1".parse().expect("a trace id"),
            text: "OK".to_owned(),
            event_observed_at: Some(Time(1_000_000)),
            queued_at: Time(1_005_900),
        })
        .expect("a speech line");
        assert!(line.ends_with(" (+5.9 ms after event): OK"), "{line}");
        assert_eq!(delta_tenths(Time(1_000), Time(4_000)), "-3.0");
    }
}
