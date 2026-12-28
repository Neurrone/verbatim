//! Speech's thread, `verbatim-speech`: it takes every fact of speech in one
//! order from one port, steps the speech reducer with each, and carries out
//! what the step gives, in order.
//!
//! - **One wait.** Core's and the hook's items, the audio thread's events and
//!   the hosts' reads and writes come through one port, first in, first out.
//!   The reducer's own time is taken only when nothing waits there, so an
//!   answer that waits is taken before its host is judged hung.
//! - **Nothing here waits for another.** The lane is never full, by the
//!   reducer's count; one that is means a broken count, and a panic.
//! - A read's audio is kept until its step's effects are carried out, which
//!   name it by its place in the read.
//! - **A recording holds every input.** The thread's inputs are opened by its
//!   [`LiveTurns`] alone, one [`Turn`](verbatim_windows_calls::api::Turn) each, so each has its `take` line, whose
//!   time is the step's. What it hands on has its line before it is carried
//!   out, by [`speech::turn`], which the replay runs too: a `send`, or a
//!   `speech` line. Its state is in a checkpoint, at Core's word.
//! - A post that the port refuses, as only a system out of memory has it do,
//!   ends Core by a panic ([`post`]), which the guardian starts again.
//! - The port ends at Core's exit, once its last sound or words were heard
//!   ([`ForSpeech::over`]), or once every poster has gone, which only a test and
//!   the process's end do. A read then still in flight leaks its slot.

use std::collections::{BTreeMap, VecDeque};
use std::convert::Infallible;
use std::fmt;
use std::io;
use std::num::NonZeroU64;
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use verbatim_audio::{NotPushed, PartControl, PartLane, PcmFormat, Played, PlayedListener};
use verbatim_audio::{SoundEnded, SoundListener};
use verbatim_core_shell_logic::speech;
use verbatim_live::System;
use verbatim_live::core_shell::door::link::{PortQueue, Poster, Received, port_queue};
use verbatim_live::core_shell::door::run::{ThreadPriority, ToldAt, at_us, prioritize_role};
use verbatim_log::{self as log, Category};
use verbatim_model::{UtteranceEnding, UtteranceId};
use verbatim_protocol::peer::Time;
use verbatim_recording::line::{PartName, Recorded};
use verbatim_recording::recorder::{Carrier, Hands, Parts as _, Recorder, Stamped, carrier};
use verbatim_recording::threads::SPEECH;
use verbatim_speech::hosting::{Samples, ToHost};
use verbatim_speech::reducer::{
    Control, HostNumber, Record, SpeechReducer, ToHosts, ToPlane, ToSpeech,
};
use verbatim_windows_calls::api::{LiveTurns, Over, Untaken};

use super::dropping::Dropping;
use super::links::{Found, HostEnds, Links};
use super::telling::{Lines, Told, plane};
use crate::shell::{self, Item};

/// What is posted to speech's port.
#[derive(Debug)]
pub struct ForSpeech(Posted);

#[derive(Debug)]
enum Posted {
    /// An item for the reducer, stamped, with what its thread keeps of it.
    Item(Stamped<ToSpeech>, Beside),
    /// A sound outside an utterance is about to be played, of this indication.
    Sounding(UtteranceId, String),
    /// Speech's part of the root part of this number is to be written.
    Checkpoint(NonZeroU64),
    /// Core's exit has nothing more for speech: the thread ends, and drops this
    /// once its `over` line is written.
    Over(Sender<Infallible>),
}

/// What comes beside an item, which only speech's own thread keeps: no input
/// of the reducer's, so its line says nothing of it.
#[derive(Debug)]
enum Beside {
    Nothing,
    /// The ends of the launched host's pipe.
    Ends(HostNumber, HostEnds),
    /// How the sound ended.
    SoundEnded(UtteranceId, UtteranceEnding),
    /// What tells Core's exit.
    Quitting(ToldEnds),
}

/// Tells Core's exit of the end of each utterance that is not Core's, and of
/// each sound outside one.
struct ToldEnds(Box<dyn Fn(UtteranceId) + Send>);

impl fmt::Debug for ToldEnds {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ToldEnds")
    }
}

impl ForSpeech {
    /// An item of Core's thread, stamped by its `send` line.
    #[must_use]
    pub const fn cores(item: Stamped<ToSpeech>) -> Self {
        Self(Posted::Item(item, Beside::Nothing))
    }

    /// An item from outside Core's turns, its line written by `by`.
    #[must_use]
    pub fn outside(item: ToSpeech, by: &Carrier<carrier::Inbox>) -> Self {
        Self(Posted::Item(by.send(item), Beside::Nothing))
    }

    /// Core's shell launched `host`, whose pipe's ends are `ends`.
    #[must_use]
    pub fn launched(host: HostNumber, ends: HostEnds, by: &Carrier<carrier::Inbox>) -> Self {
        let item = by.send(ToSpeech::Launched(host));
        Self(Posted::Item(item, Beside::Ends(host, ends)))
    }

    /// Core's thread is about to have the mixer play the sound `id`, outside any
    /// utterance, of `indication`, which names it if it is not heard. The
    /// reducer never learns of it, so no line says that it came: the `unplayed`
    /// line of a sound not heard names it.
    #[must_use]
    pub const fn sounding(id: UtteranceId, indication: String) -> Self {
        Self(Posted::Sounding(id, indication))
    }

    /// The sound `id` ended, or was refused, as `ending` says.
    #[must_use]
    pub fn sound_ended(
        id: UtteranceId,
        ending: UtteranceEnding,
        by: &Carrier<carrier::Inbox>,
    ) -> Self {
        let item = by.send(ToSpeech::Played(Played::SoundEnded(id)));
        Self(Posted::Item(item, Beside::SoundEnded(id, ending)))
    }

    /// Core quits. From then on each ending of an utterance that is not
    /// Core's, and of a sound outside one, is given to `told`, on speech's
    /// thread.
    #[must_use]
    pub fn quitting(
        told: impl Fn(UtteranceId) + Send + 'static,
        by: &Carrier<carrier::Inbox>,
    ) -> Self {
        let item = by.send(ToSpeech::Quitting);
        let told = ToldEnds(Box::new(told));
        Self(Posted::Item(item, Beside::Quitting(told)))
    }

    /// Speech's part of the root part numbered `root` is to be written.
    #[must_use]
    pub const fn checkpoint(root: NonZeroU64) -> Self {
        Self(Posted::Checkpoint(root))
    }

    /// Core's exit has nothing more for speech, whose thread ends, dropping
    /// `written` once its `over` line is written.
    #[must_use]
    pub const fn over(written: Sender<Infallible>) -> Self {
        Self(Posted::Over(written))
    }
}

/// The keyboard hook's posts, each stamped by its key.
impl From<Stamped<ToSpeech>> for ForSpeech {
    fn from(item: Stamped<ToSpeech>) -> Self {
        Self::cores(item)
    }
}

/// Makes speech's port: where every thread posts, and the end speech's thread
/// takes from.
///
/// # Errors
///
/// The error of making the port.
pub fn port() -> io::Result<(Poster<ForSpeech>, PortQueue<ForSpeech>)> {
    port_queue()
}

/// Posts `item` to `speech`, as [`Poster::post`] does: its thread gone means
/// that Core is ending.
pub fn post(speech: &Poster<ForSpeech>, item: ForSpeech) {
    drop(speech.post(item));
}

/// The listeners by which the mixer's delivery thread tells speech what the audio
/// thread did: of the speech source's parts, and of the sounds outside an
/// utterance.
pub fn listeners(
    speech: &Poster<ForSpeech>,
    recorder: &'static Recorder,
) -> (PlayedListener, SoundListener) {
    let by = Carrier::of(recorder);
    let (parts, sounds) = (speech.clone(), speech.clone());
    (
        Box::new(move |played| {
            let played = ToSpeech::Played(on_the_runs_clock(played));
            post(&parts, ForSpeech::outside(played, &by));
        }),
        Box::new(move |SoundEnded { sound, ending }| {
            post(&sounds, ForSpeech::sound_ended(sound, ending, &by));
        }),
    )
}

/// `played` with its time on the run's clock. A first frame heard at a time
/// that cannot be placed there has none.
fn on_the_runs_clock(played: Played<Instant>) -> Played<Time> {
    let on_clock = |at: Instant| super::placed(at, "what the audio thread did");
    match played {
        Played::Started {
            generation,
            at,
            clocked,
        } => Played::Started {
            generation,
            at: on_clock(at),
            clocked,
        },
        Played::Heard { generation, at } => Played::Heard {
            generation,
            at: at.and_then(|at| at_us(at).ok()).map(Time),
        },
        Played::Mark {
            generation,
            mark,
            at,
        } => Played::Mark {
            generation,
            mark,
            at: on_clock(at),
        },
        Played::Finished { generation, at } => Played::Finished {
            generation,
            at: on_clock(at),
        },
        Played::Room(room) => Played::Room(room),
        Played::SoundEnded(sound) => Played::SoundEnded(sound),
        Played::Lost { through } => Played::Lost { through },
    }
}

/// Starts speech's thread, which takes from `queue`, plays through `lane` and
/// its `control`, and tells the rest through `told`. The thread steps the reducer
/// that `reducer` makes there. It ends as Core's exit says
/// ([`ForSpeech::over`]), or once every poster has gone.
///
/// # Errors
///
/// The error of starting the thread.
pub fn start(
    queue: PortQueue<ForSpeech>,
    (lane, control): (PartLane, PartControl),
    told: Box<dyn Told>,
    recorder: &'static Recorder,
    reducer: fn() -> SpeechReducer,
) -> io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name(SPEECH.to_owned())
        .spawn(move || {
            prioritize_role("speech", ThreadPriority::Highest);
            let shell = SpeechShell {
                links: Links::new(recorder),
                lines: Lines(Carrier::of(recorder)),
                queue,
                lane,
                control,
                told,
                part: Carrier::of(recorder),
                quitting: None,
                over: None,
                sounding: BTreeMap::new(),
                found: VecDeque::new(),
                audio: Vec::new(),
                dropping: Dropping::default(),
            };
            // A new thread's turns are opened once, here.
            let Ok(turns) = LiveTurns::of_thread(System, Carrier::of(recorder)) else {
                log::defect!(Category::Speech, "speech's turns are open already");
                return;
            };
            shell.run(reducer(), turns);
        })
}

/// All that the reducer's step reaches, and what wakes it.
struct SpeechShell {
    links: Links,
    lines: Lines,
    queue: PortQueue<ForSpeech>,
    lane: PartLane,
    control: PartControl,
    told: Box<dyn Told>,
    part: Carrier<carrier::Part>,
    /// What Core's exit is told by, once Core quits.
    quitting: Option<ToldEnds>,
    /// What Core's exit waits on once it ended the thread.
    over: Option<Sender<Infallible>>,
    /// The indication of each sound outside an utterance whose end is to come,
    /// posted before it was given to the mixer.
    sounding: BTreeMap<UtteranceId, String>,
    /// What this thread handed itself, to be taken before the port's next.
    found: VecDeque<Found>,
    /// The audio of the read being taken, by the index of its message.
    audio: Vec<Option<Samples>>,
    /// What of it could not be played.
    dropping: Dropping,
}

/// Why audio that a read's message was to hold is dropped.
const UNFOUND: &str = "no message of the read holds audio there";

/// How long `samples` samples in `format` play, in microseconds.
fn plays_us(format: PcmFormat, samples: usize) -> u64 {
    let samples = u64::try_from(samples).unwrap_or(u64::MAX);
    let frames = samples / NonZeroU64::from(format.channels);
    frames.saturating_mul(1_000_000) / NonZeroU64::from(format.sample_rate)
}

fn now() -> Time {
    Time(ToldAt::now().micros())
}

impl SpeechShell {
    fn run(mut self, mut reducer: SpeechReducer, mut turns: LiveTurns<System>) {
        while let Some(woken) = self.wait(&reducer, now) {
            let Ok(()) = speech::turn(&mut reducer, &mut self, &mut turns, woken);
        }
        self.lines.dropped(self.dropping.over());
        let _after = turns.over(&Over::Ended);
        drop(self.over);
    }

    /// What wakes `reducer` next, what this thread found first, its own time by
    /// `now` last; none once the thread is to end.
    fn wait(
        &mut self,
        reducer: &SpeechReducer,
        now: impl Fn() -> Time,
    ) -> Option<Untaken<ToSpeech>> {
        loop {
            if let Some((item, audio)) = self.found.pop_front() {
                self.audio = audio;
                return Some(Untaken::items([item]));
            }
            let due = reducer.wake();
            let left = due.map_or(Duration::MAX, |due| {
                Duration::from_micros(due.0.saturating_sub(now().0))
            });
            match self.queue.recv_timeout(left) {
                Received::Item(ForSpeech(Posted::Checkpoint(root))) => {
                    self.checkpoint(reducer, root);
                }
                Received::Item(ForSpeech(Posted::Over(written))) => {
                    self.over = Some(written);
                    return None;
                }
                Received::Item(ForSpeech(Posted::Sounding(sound, indication))) => {
                    self.sounding.insert(sound, indication);
                }
                Received::Item(ForSpeech(Posted::Item(item, beside))) => {
                    self.keep(beside);
                    return Some(Untaken::items([item]));
                }
                Received::Io(completion) => self.found.extend(self.links.complete(&completion)),
                // A wait may end up to a clock tick early, and is then no turn.
                Received::TimedOut => {
                    if let Some(due) = due {
                        return Some(Untaken::due(due.0));
                    }
                }
                Received::Closed => return None,
            }
        }
    }

    /// Keeps or does what came beside an item, which the reducer never sees.
    fn keep(&mut self, beside: Beside) {
        match beside {
            Beside::Nothing => {}
            Beside::Ends(host, ends) => {
                self.found
                    .extend(self.links.open(host, ends, &mut self.queue));
            }
            Beside::SoundEnded(sound, ending) => {
                let indication = self.sounding.remove(&sound);
                if let UtteranceEnding::Failed(why) = ending {
                    let indication = indication.as_deref().unwrap_or("not told");
                    self.lines.unplayed(sound, indication, &why);
                }
            }
            Beside::Quitting(told) => self.quitting = Some(told),
        }
    }

    /// Writes speech's part of the root part numbered `root`. One lost leaves
    /// the checkpoint not whole, which the loader tells.
    fn checkpoint(&self, reducer: &SpeechReducer, root: NonZeroU64) {
        match reducer.save() {
            Ok(state) => {
                let _written = self.part.part(PartName::Speech, root, state);
            }
            Err(why) => log::defect!(Category::Speech, %why, "speech's part was not written"),
        }
    }

    /// Audio of `utterance` that plays for `plays_us` microseconds was `pushed`, or
    /// was not: what is dropped is told, a run at a time.
    fn given(
        &mut self,
        utterance: Option<UtteranceId>,
        plays_us: u64,
        pushed: &Result<(), NotPushed>,
    ) {
        let over = match pushed {
            Err(NotPushed::Unconvertible(why)) => {
                self.dropping.piece(utterance, why, Some(plays_us))
            }
            Ok(()) | Err(NotPushed::Full | NotPushed::Stopped) => self.dropping.over(),
        };
        self.lines.dropped(over);
    }

    #[expect(
        clippy::panic,
        reason = "a full ring means that what is out was miscounted: Core is started again"
    )]
    fn push(&mut self, record: Record) {
        let pushed = match record {
            Record::Register { generation } => self.lane.register(generation),
            Record::Frames {
                generation,
                message,
                skip,
                utterance,
            } => {
                let Some(Some(Samples { format, samples })) = self.audio.get(message) else {
                    log::defect!(Category::Speech, message, "{UNFOUND}");
                    self.lines
                        .dropped(self.dropping.piece(utterance, UNFOUND, None));
                    return;
                };
                let skip = usize::try_from(skip).unwrap_or(usize::MAX);
                let skip = skip.saturating_mul(usize::from(format.channels.get()));
                let samples = samples.get(skip..).unwrap_or_default();
                let plays_us = plays_us(*format, samples.len());
                let pushed = self.lane.frames(generation, *format, samples);
                self.given(utterance, plays_us, &pushed);
                pushed
            }
            Record::Mark { generation, mark } => self.lane.mark(generation, mark),
            Record::Sound {
                generation,
                utterance,
                cue,
            } => {
                let pushed = self.lane.sound(generation, &cue.sound, cue.gain);
                if let Err(NotPushed::Unconvertible(why)) = pushed {
                    self.lines.unplayed(utterance, &cue.indication, &why);
                    return;
                }
                pushed
            }
            Record::Finish { generation } => {
                self.lines.dropped(self.dropping.over());
                self.lane.finish(generation)
            }
            Record::Room(room) => self.lane.room(room),
        };
        match pushed {
            Ok(()) => {}
            Err(NotPushed::Full) => panic!("the audio lane is full, so what is out was miscounted"),
            // The mixer stops only as the process ends.
            Err(NotPushed::Stopped) => log::debug!(Category::Speech, "the mixer has stopped"),
            Err(NotPushed::Unconvertible(why)) => {
                log::defect!(
                    Category::Speech,
                    why,
                    "a synthesizer's audio could not be played"
                );
            }
        }
    }
}

impl speech::Outside for SpeechShell {
    type Parts = shell::Live;

    fn observe(&mut self, line: impl FnOnce() -> Result<Recorded, serde_json::Error>) {
        self.lines.observe(line);
    }

    fn core(&mut self, told: Stamped<Item>) {
        self.told.core(told);
    }

    fn plane(&mut self, told: ToPlane) {
        plane(told, &*self.told);
    }

    fn host(&mut self, host: HostNumber, message: &ToHost) {
        self.found.extend(self.links.send(host, message));
    }

    fn read_on(&mut self, host: HostNumber) {
        self.found.extend(self.links.read_on(host, &self.queue));
    }

    fn hosts(&mut self, asked: ToHosts) {
        if let ToHosts::ClosePipe(host) = asked {
            self.links.close(host);
        }
        self.told.hosts(asked);
    }

    fn lane(&mut self, record: Record) {
        self.push(record);
    }

    fn control(&mut self, control: Control) {
        if !matches!(control, Control::Pause(_)) {
            self.lines.dropped(self.dropping.over());
        }
        match control {
            Control::Lowest(lowest) => self.control.lowest(lowest),
            Control::Dropped(range) => self.control.dropped(&range),
            Control::Pause(paused) => self.control.pause(paused),
        }
    }

    fn ended(&mut self, ended: UtteranceId) {
        if let Some(ToldEnds(tell)) = &self.quitting {
            tell(ended);
        }
    }

    fn stepped(&mut self) {
        self.audio.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use speech::Outside as _;
    use verbatim_audio::{Mixer, MixerBuilder, OutputGeneration, RoomNumber};
    use verbatim_config::Settings;
    use verbatim_control::plane::Broadcast;
    use verbatim_control::protocol::LatencyRecord;
    use verbatim_live::core_shell::door::hosts::put_frame;
    use verbatim_model::synth::{SynthId, SynthRequest, Values, Wanted};
    use verbatim_model::{KeySeq, UtteranceSegment};
    use verbatim_process::overlapped::{End, Flow, pipe};
    use verbatim_protocol::peer::RequestNumber;
    use verbatim_protocol::speech::SpeechAsk;
    use verbatim_speech::hosting::{FromHost, HostDescription};
    use verbatim_speech::reducer::{FromCore, Say};
    use verbatim_windows_calls::api::{At, Opened};

    use super::*;

    fn by() -> Carrier<carrier::Inbox> {
        Carrier::of(verbatim_recording::recorder::unrecorded())
    }

    /// Notes each frame for the plane.
    struct Noted(Sender<String>);

    impl Told for Noted {
        fn core(&self, _: Stamped<Item>) {}
        fn hosts(&self, _: ToHosts) {}
        fn broadcast(&self, broadcast: Broadcast) {
            let _ = self.0.send(format!("{broadcast:?}"));
        }
        fn latency(&self, _: LatencyRecord) {}
        fn synthesizer(&self, _: String) {}
    }

    /// A shell on this thread, its mixer not started, and what it tells.
    fn shell() -> (SpeechShell, MixerBuilder, std::sync::mpsc::Receiver<String>) {
        shell_with(Box::new(|_| {}))
    }

    fn shell_with(
        played: PlayedListener,
    ) -> (SpeechShell, MixerBuilder, std::sync::mpsc::Receiver<String>) {
        let (_, queue) = port().unwrap();
        shell_on(queue, played)
    }

    fn shell_on(
        queue: PortQueue<ForSpeech>,
        played: PlayedListener,
    ) -> (SpeechShell, MixerBuilder, std::sync::mpsc::Receiver<String>) {
        shell_of(queue, played, verbatim_recording::recorder::unrecorded())
    }

    fn shell_of(
        queue: PortQueue<ForSpeech>,
        played: PlayedListener,
        recorder: &'static Recorder,
    ) -> (SpeechShell, MixerBuilder, std::sync::mpsc::Receiver<String>) {
        let mut mixer = MixerBuilder::silent(&Settings::default().audio.player);
        let (lane, control) = mixer.parts(played);
        let (told, noted) = std::sync::mpsc::channel();
        let shell = SpeechShell {
            links: Links::new(recorder),
            lines: Lines(Carrier::of(recorder)),
            queue,
            lane,
            control,
            told: Box::new(Noted(told)),
            part: Carrier::of(recorder),
            quitting: None,
            over: None,
            sounding: BTreeMap::new(),
            found: VecDeque::new(),
            audio: Vec::new(),
            dropping: Dropping::default(),
        };
        (shell, mixer, noted)
    }

    #[test]
    #[should_panic(expected = "the audio lane is full")]
    fn a_full_lane_panics() {
        let (mut shell, _mixer, _noted) = shell();
        for room in 0..=u64::from(verbatim_audio::RING) {
            shell.push(Record::Room(RoomNumber(room)));
        }
    }

    /// Each control reaches the audio thread: a paused part is kept, and is let
    /// go of, its room given back, by the lowest live generation and by the range.
    #[test]
    fn a_paused_part_is_let_go_of_by_either_control() {
        let part = OutputGeneration;
        for cut in [Control::Lowest(part(2)), Control::Dropped(part(1)..part(2))] {
            let (played, given) = std::sync::mpsc::channel();
            let listener = move |what| {
                let _ = played.send(what);
            };
            let (mut shell, mixer, _noted) = shell_with(Box::new(listener));
            let _mixer = mixer.start().unwrap();
            shell.control(Control::Pause(true));
            let generation = part(1);
            shell.push(Record::Register { generation });
            shell.push(Record::Finish { generation });
            shell.push(Record::Room(RoomNumber(1)));
            assert!(given.recv_timeout(Duration::from_millis(100)).is_err());
            shell.control(cut);
            let given = given.recv_timeout(Duration::from_secs(10));
            assert_eq!(given, Ok(Played::Room(RoomNumber(1))));
        }
    }

    /// A host's answer that waits at the port once the time it had has passed is
    /// taken first; its time is taken only when nothing waits. The host's part
    /// is played here over its pipes, and the times are the test's.
    #[test]
    fn an_answer_that_waits_is_taken_before_its_host_is_judged_hung() {
        const START: u64 = 1;
        let (speech, queue) = port().unwrap();
        // With its last poster gone the port ends a wait that nothing else would.
        let (_running, over) = std::sync::mpsc::channel::<Infallible>();
        std::thread::spawn(move || {
            let _ = over.recv_timeout(Duration::from_secs(10));
            drop(speech);
        });
        let (mut shell, _mixer, _noted) = shell_on(queue, Box::new(|_| {}));
        let mut reducer = SpeechReducer::new();
        let step = |shell: &mut SpeechShell, reducer: &mut SpeechReducer, woken| {
            let Ok(()) = speech::turn(reducer, shell, &mut At(START), woken);
        };
        let given = |item| Untaken::items([by().send(item)]);
        let synthesizer = SynthId::new("scripted");
        let apply = SpeechAsk::ApplySpeech {
            request: RequestNumber(NonZeroU64::MIN),
            asked: SynthRequest {
                first: Wanted {
                    synthesizer,
                    settings: Vec::new(),
                },
                fallbacks: Vec::new(),
                whole: Settings::default().speech.whole(),
            },
        };
        step(
            &mut shell,
            &mut reducer,
            given(ToSpeech::Core(FromCore::Asked(apply))),
        );

        let host = HostNumber(1);
        let (commands, _host_reads) = pipe(Flow::Outbound, 0, End::Synchronous).unwrap();
        let (messages, host_writes) = pipe(Flow::Inbound, 0, End::Synchronous).unwrap();
        let mut host_writes = std::fs::File::from(host_writes);
        let mut answer = |message: FromHost| {
            let mut frame = Vec::new();
            put_frame(&mut frame, |body| {
                serde_json::to_writer(body, &message).map_err(io::Error::other)
            })
            .unwrap();
            host_writes.write_all(&frame).unwrap();
        };
        shell.keep(Beside::Ends(host, HostEnds::new(commands, messages)));
        step(&mut shell, &mut reducer, given(ToSpeech::Launched(host)));
        answer(FromHost::Ready(HostDescription {
            settings: Vec::new(),
            values: Values::default(),
        }));
        let ready = shell
            .wait(&reducer, || Time(START))
            .expect("the host is ready");
        step(&mut shell, &mut reducer, ready);
        let handed = verbatim_speech::Handed::fixture(
            UtteranceId(1).caller().unwrap(),
            vec![UtteranceSegment::text("one")],
            (KeySeq::new(1), "core-1:1".parse().unwrap()),
        );
        let say = FromCore::Say(Box::new(Say {
            handed,
            measured: None,
        }));
        step(&mut shell, &mut reducer, given(ToSpeech::Core(say)));

        let hung = reducer.wake().expect("the host owes the words");
        answer(FromHost::Failed(OutputGeneration(1), "why".to_owned()));
        let mut late = At(hung.0);
        let mut taken = shell.wait(&reducer, || hung).unwrap();
        let opened = taken.open(&mut late).unwrap();
        assert!(
            matches!(opened, Some(Opened::Item(ToSpeech::Read { .. }, _))),
            "the answer first"
        );
        let mut taken = shell.wait(&reducer, || hung).unwrap();
        let opened = taken.open(&mut late).unwrap();
        assert!(
            matches!(opened, Some(Opened::Timer(_))),
            "its time, as nothing waits"
        );
    }

    /// A sound outside an utterance that ended unheard is told with its
    /// indication, one heard is not, and each ends for who waits to quit.
    #[test]
    fn an_events_sound_that_was_lost_is_told_with_its_indication() {
        let (mut shell, _mixer, _noted) = shell();
        let (told, waits) = std::sync::mpsc::channel();
        let mut reducer = SpeechReducer::new();
        let mut given = |shell: &mut SpeechShell, ForSpeech(posted)| {
            let Posted::Item(item, beside) = posted else {
                panic!("no item: {posted:?}");
            };
            shell.keep(beside);
            let Ok(()) = speech::turn(&mut reducer, shell, &mut At(1), Untaken::items([item]));
        };
        let tell = move |ended| told.send(ended).unwrap();
        given(&mut shell, ForSpeech::quitting(tell, &by()));
        let id = |number| UtteranceId(UtteranceId::PIPELINE_FIRST.0 + number);
        for (number, ending) in [
            (1, UtteranceEnding::Failed("there is no device".to_owned())),
            (2, UtteranceEnding::Completed),
        ] {
            let warns = matches!(ending, UtteranceEnding::Failed(_));
            shell.sounding.insert(id(number), "focus".to_owned());
            let ((), lines) = verbatim_test_log::logged(|| {
                given(
                    &mut shell,
                    ForSpeech::sound_ended(id(number), ending, &by()),
                );
            });
            let told = lines
                .iter()
                .any(|line| format!("{line:?}").contains("focus"));
            assert_eq!(told, warns, "{lines:?}");
            assert_eq!(waits.try_recv(), Ok(id(number)));
        }
        assert!(shell.sounding.is_empty());
    }

    /// Audio the shell cannot find or convert is told in the recording, a line for
    /// each run of it: another reason, audio that plays, the part's end and a cut
    /// each end one, and a mark within one does not.
    #[test]
    fn dropped_audio_is_told_a_run_at_a_time() {
        let core = verbatim_recording::ids::LogId::Core {
            pid: std::num::NonZeroU32::MIN,
            generation: std::num::NonZeroU32::MIN,
        };
        let memory = verbatim_recording::memory::Memory::start(core).unwrap();
        let (_, queue) = port().unwrap();
        let (mut shell, _mixer, _noted) = shell_of(queue, Box::new(|_| {}), memory.recorder);
        let generation = OutputGeneration(1);
        let of = Some(UtteranceId(7));
        let unfound = || Record::Frames {
            generation,
            message: 3,
            skip: 0,
            utterance: of,
        };
        let refused = || Err(NotPushed::Unconvertible("no such rate".to_owned()));
        shell.push(Record::Register { generation });
        shell.push(unfound());
        shell.push(Record::Mark {
            generation,
            mark: verbatim_model::SpeechMark(0),
        });
        shell.push(unfound());
        shell.given(of, 60_000, &refused());
        shell.given(of, 40_000, &refused());
        shell.given(of, 60_000, &Ok(()));
        shell.push(unfound());
        shell.push(Record::Finish { generation });
        shell.given(None, 60_000, &refused());
        shell.control(Control::Lowest(OutputGeneration(2)));
        shell.control(Control::Pause(true));
        let line = |run: &str| {
            (
                "speech",
                format!(r#"{{"what":"audio_dropped","item":{run}}}"#),
            )
        };
        let unfound = |pieces| {
            line(&format!(
                r#"{{"utterance":7,"why":"{UNFOUND}","pieces":{pieces},"audio_us":null}}"#
            ))
        };
        assert_eq!(
            memory.written().unwrap(),
            [
                unfound(2),
                line(r#"{"utterance":7,"why":"no such rate","pieces":2,"audio_us":100000}"#),
                unfound(1),
                line(r#"{"utterance":null,"why":"no such rate","pieces":1,"audio_us":60000}"#),
            ]
        );
    }

    /// The mixer stopped, which is the process ending, stops nothing here.
    #[test]
    fn a_stopped_mixer_is_no_panic() {
        let (mut shell, mixer, _noted) = shell();
        drop::<Mixer>(mixer.start().unwrap());
        shell.push(Record::Room(RoomNumber(1)));
    }
}
