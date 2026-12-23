//! The audio passes a recording would lack: those the mixer has made and has
//! had no report to bring to Core's log, which Core's exit and a recording's
//! stop each have written.

use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use verbatim_audio::{
    AudioTap, DeviceFormat, Mixer, MixerBuilder, PassRecorder, PcmFormat, Published, Sound,
};
use verbatim_core_rewrite::Leaving;
use verbatim_core_shell_logic::serve::ExitAsked;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::Kind;
use verbatim_recording::memory::Memory;
use verbatim_test_temp::TempFolder;
use verbatim_windows_calls::utf16::Utf16;

use super::dumping::tests::dumping;
use super::tests::detached;

/// How long a test waits for what must come: less than the sound lasts, whose
/// end is the mixer's first report.
const BOUND: Duration = Duration::from_secs(5);

/// Tells how many frames have played, each time some have.
struct Played(Sender<u64>);

impl AudioTap for Played {
    fn played(&mut self, samples: &[f32], format: DeviceFormat) {
        let frames = samples.len() / usize::from(format.channels.get());
        // Refused once the test has heard enough.
        let _ = self.0.send(frames as u64);
    }
}

/// The frames of the passes in `memory`'s log.
fn logged(memory: &Memory) -> u64 {
    let log = memory.log().expect("the log");
    let frames = log.lines.iter().map(|line| {
        if let Kind::Pass(pass) = &line.line.kind {
            pass.frames
        } else {
            0
        }
    });
    frames.sum()
}

/// A mixer in the midst of a sound of ten seconds, a tenth of a second of which
/// has played that its log lacks: the mixer, what has its passes written, its
/// log, and the frames that had played.
fn amid_a_sound() -> (Mixer, PassRecorder, Memory, u64) {
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .expect("a recorder");
    let (tell, told) = channel();
    let mut builder = MixerBuilder::silent();
    let passes = builder.record(memory.recorder, |_| 7).expect("an event");
    builder.tap(Box::new(Played(tell)));
    let source = builder.source(Arc::new(|_, _| {})).expect("a source");
    #[expect(
        clippy::disallowed_methods,
        reason = "the test's own mixer, whose sound is no event's and is in no recording that is replayed"
    )]
    let mut lane = builder.lane(source);
    let mixer = builder.start().expect("the mixer starts");
    let Published::Open { format, .. } = mixer.format() else {
        panic!("the silent device opens");
    };
    let second = format.sample_rate.get();
    let quiet = vec![1; second as usize * 10];
    let sound = Sound::from_pcm(PcmFormat::mono(format.sample_rate), quiet).expect("a sound");
    lane.play(&sound, 1.0).expect("it plays");
    let mut played = 0;
    while played <= logged(&memory) + u64::from(second / 10) {
        played += told.recv_timeout(BOUND).expect("the sound plays");
    }
    (mixer, passes.expect("it records"), memory, played)
}

/// A Core that is replaced plays no exit sound, whose end would bring the
/// passes to its log: its exit has those of what it was playing written.
#[test]
fn an_exit_with_no_sound_has_the_last_passes_written() {
    let (_mixer, passes, memory, played) = amid_a_sound();
    let mut shell = detached(crate::harness::ReadyEvent::Unnamed);
    shell.devices.passes = Some(passes);
    let asked = ExitAsked {
        leaving: Leaving::Replaced,
        trace: verbatim_protocol::peer::fixtures::TRACE,
    };
    let after = crate::tests::after_turns(shell.recorder);
    shell.wind_down(asked, crate::tests::instant() + BOUND, &after);
    assert!(logged(&memory) >= played, "{played} frames had played");
}

/// A recording's stop has the passes so far written before it saves the rest
/// of Core's log.
#[test]
fn a_recordings_stop_has_the_last_passes_written() {
    let folder = TempFolder::new("passes-at-a-stop");
    let (_mixer, passes, memory, played) = amid_a_sound();
    let mut shell = detached(crate::harness::ReadyEvent::Unnamed);
    shell.devices.passes = Some(passes);
    shell.dumps = dumping(&folder);
    shell.save(&Utf16::of_path(&folder).expect("a path"), None);
    let saved = dumping(&folder);
    let saved = std::mem::replace(&mut shell.dumps, saved);
    let _finished = saved.finish(crate::tests::instant() + BOUND);
    assert!(logged(&memory) >= played, "{played} frames had played");
}
