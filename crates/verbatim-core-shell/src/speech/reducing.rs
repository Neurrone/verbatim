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
//! - The delivery thread's post that the port refuses, as only a system out
//!   of memory has it do, is kept and posted ahead of the next.
//! - The port ends once every poster has gone, which only the process's end
//!   and a test do. A read then still in flight leaks its slot.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use verbatim_audio::{NotPushed, PartControl, PartLane, PlaybackEvent, PlaybackListener};
use verbatim_audio::{Played, PlayedListener};
use verbatim_live::core_shell::door::link::{PortQueue, Poster, Received, port_queue};
use verbatim_live::core_shell::door::run::{ThreadPriority, ToldAt, at_us, prioritize_role};
use verbatim_log::{self as log, Category};
use verbatim_model::{UtteranceEnding, UtteranceId};
use verbatim_protocol::peer::Time;
use verbatim_recording::recorder::{Carrier, Hands, Recorder, Stamped};
use verbatim_speech::hosting::Samples;
use verbatim_speech::reducer::{
    Control, Effect, HostNumber, Input, Record, SpeechReducer, ToHosts, ToSpeech,
};

use super::links::{Came, HostEnds, Links};
use super::telling::{Lines, Told};

/// What is posted to speech's port.
#[derive(Debug)]
pub struct ForSpeech(Posted);

impl ForSpeech {
    /// An item of Core's thread, stamped by its `send` line.
    #[must_use]
    pub const fn cores(item: Stamped<ToSpeech>) -> Self {
        Self(Posted::Stamped(item))
    }

    /// `item` again, refused, its line written by `by`; none for what is not
    /// one of Core's thread's.
    pub fn refused(self, by: &impl Hands) -> Option<ToSpeech> {
        match self.0 {
            Posted::Stamped(item) => Some(by.refused(item)),
            Posted::Item(_)
            | Posted::Launched(..)
            | Posted::Sounding(..)
            | Posted::SoundEnded(..)
            | Posted::Quitting(_) => None,
        }
    }

    /// An item for the reducer.
    #[must_use]
    pub const fn item(item: ToSpeech) -> Self {
        Self(Posted::Item(item))
    }

    /// Core's shell launched `host`, whose pipe's ends are `ends`.
    #[must_use]
    pub const fn launched(host: HostNumber, ends: HostEnds) -> Self {
        Self(Posted::Launched(host, ends))
    }

    /// Core's thread is about to have the mixer play the sound `id`, outside any
    /// utterance, of `indication`, which names it if it is not heard.
    #[must_use]
    pub const fn sounding(id: UtteranceId, indication: String) -> Self {
        Self(Posted::Sounding(id, indication))
    }

    /// The sound `id` ended, or was refused, as `ending` says.
    #[must_use]
    pub const fn sound_ended(id: UtteranceId, ending: UtteranceEnding) -> Self {
        Self(Posted::SoundEnded(id, ending))
    }

    /// Core quits. From then on each ending of an utterance that is not
    /// Core's, and of a sound outside one, is sent on `told`.
    #[must_use]
    pub const fn quitting(told: Sender<UtteranceId>) -> Self {
        Self(Posted::Quitting(told))
    }
}

/// The keyboard hook's posts, each stamped by its key.
impl From<Stamped<ToSpeech>> for ForSpeech {
    fn from(item: Stamped<ToSpeech>) -> Self {
        Self::cores(item)
    }
}

#[derive(Debug)]
enum Posted {
    /// Core's thread's or the hook's, whose take is written.
    Stamped(Stamped<ToSpeech>),
    Item(ToSpeech),
    Launched(HostNumber, HostEnds),
    Sounding(UtteranceId, String),
    SoundEnded(UtteranceId, UtteranceEnding),
    Quitting(Sender<UtteranceId>),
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

/// Where the mixer's delivery thread posts what the audio thread did.
#[derive(Debug)]
struct Delivered {
    speech: Poster<ForSpeech>,
    /// What the port refused, oldest first.
    refused: VecDeque<ForSpeech>,
}

impl Delivered {
    fn post(&mut self, played: Played<Time>) {
        let refused = &mut self.refused;
        let first = refused.is_empty();
        refused.push_back(ForSpeech::item(ToSpeech::Played(played)));
        while let Some(item) = refused.pop_front() {
            if let Err(item) = self.speech.send(item) {
                // The thread gone means the process is ending.
                if self.speech.is_open() {
                    if first {
                        log::defect!(
                            Category::Speech,
                            "speech's port refused what the audio thread did"
                        );
                    }
                    refused.push_front(item);
                }
                return;
            }
        }
    }
}

/// The listeners by which the mixer tells speech what the audio thread did:
/// of the speech source's parts, and of the sounds outside an utterance. A
/// sound's end the port refuses is not told, and who waits for it goes on at its
/// bound.
pub fn listeners(speech: &Poster<ForSpeech>) -> (PlayedListener, PlaybackListener) {
    let mut to = Delivered {
        speech: speech.clone(),
        refused: VecDeque::new(),
    };
    let sounds = speech.clone();
    (
        Box::new(move |played| to.post(on_the_runs_clock(played))),
        Arc::new(move |event, _| {
            if let PlaybackEvent::Ended {
                utterance, ending, ..
            } = event
            {
                let ended = ForSpeech::sound_ended(utterance, ending);
                if sounds.send(ended).is_err() && sounds.is_open() {
                    log::defect!(Category::Speech, "speech's port refused a sound's end");
                }
            }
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
/// its `control`, and tells the rest through `told`. It ends once every poster
/// has gone.
///
/// # Errors
///
/// The error of starting the thread.
pub fn start(
    queue: PortQueue<ForSpeech>,
    (lane, control): (PartLane, PartControl),
    told: Box<dyn Told>,
    recorder: &'static Recorder,
) -> io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("verbatim-speech".to_owned())
        .spawn(move || {
            prioritize_role("speech", ThreadPriority::Highest);
            let shell = SpeechShell {
                reducer: SpeechReducer::new(),
                links: Links::new(recorder),
                lines: Lines(Carrier::of(recorder)),
                queue,
                lane,
                control,
                told,
                quitting: None,
                sounding: BTreeMap::new(),
            };
            shell.run();
        })
}

/// The reducer and all it acts on.
struct SpeechShell {
    reducer: SpeechReducer,
    links: Links,
    lines: Lines,
    queue: PortQueue<ForSpeech>,
    lane: PartLane,
    control: PartControl,
    told: Box<dyn Told>,
    quitting: Option<Sender<UtteranceId>>,
    /// The indication of each sound outside an utterance whose end is to come,
    /// posted before it was given to the mixer.
    sounding: BTreeMap<UtteranceId, String>,
}

fn now() -> Time {
    Time(ToldAt::now().micros())
}

impl SpeechShell {
    fn run(mut self) {
        loop {
            let due = self.reducer.wake();
            let left = due.map_or(Duration::MAX, |due| {
                Duration::from_micros(due.0.saturating_sub(now().0))
            });
            let came = match self.queue.recv_timeout(left) {
                Received::Item(item) => self.taken(item),
                Received::Io(completion) => self.links.complete(&completion),
                // A wait may end up to a clock tick early.
                Received::TimedOut if due.is_some_and(|due| due <= now()) => Came::of(Input::Timer),
                Received::TimedOut => Came::default(),
                Received::Closed => return,
            };
            self.step(came);
        }
    }

    /// What `item` has the reducer step.
    fn taken(&mut self, item: ForSpeech) -> Came {
        match item.0 {
            Posted::Stamped(item) => Came::of(Input::Item(self.lines.0.take(item))),
            Posted::Item(item) => Came::of(Input::Item(item)),
            Posted::Sounding(sound, indication) => {
                self.sounding.insert(sound, indication);
                Came::default()
            }
            Posted::SoundEnded(sound, ending) => {
                let indication = self.sounding.remove(&sound);
                if let UtteranceEnding::Failed(why) = ending {
                    let indication = indication.as_deref().unwrap_or("not told");
                    self.lines.unplayed(sound, indication, why);
                }
                let ended = Played::SoundEnded(sound);
                Came::of(Input::Item(ToSpeech::Played(ended)))
            }
            Posted::Launched(host, ends) => {
                let mut came = Came::of(Input::Item(ToSpeech::Launched(host)));
                if let Err(error) = self.links.open(host, ends, &mut self.queue) {
                    let why = format!("its pipe could not join speech's port: {error}");
                    came.push(Input::Lost { host, why });
                }
                came
            }
            Posted::Quitting(told) => {
                self.quitting = Some(told);
                Came::of(Input::Item(ToSpeech::Quitting))
            }
        }
    }

    /// Steps the reducer with each of what `came`, and with what carrying a
    /// step out found lost, each after the one before.
    fn step(&mut self, came: Came) {
        let (inputs, audio) = came.into_parts();
        let mut inputs = VecDeque::from(inputs);
        while let Some(input) = inputs.pop_front() {
            for effect in self.reducer.step(input, now()) {
                inputs.extend(self.carry_out(effect, &audio));
            }
        }
    }

    /// Carries out `effect`, of a step on a read with `audio`: the loss of a
    /// host it found.
    fn carry_out(&mut self, effect: Effect, audio: &[Option<Samples>]) -> Option<Input> {
        match effect {
            Effect::Host(host, message) => return self.links.send(host, &message),
            Effect::ReadOn(host) => return self.links.read_on(host, &self.queue),
            Effect::Core(told) => self.lines.core(told, &*self.told),
            Effect::Hosts(asked) => {
                if let ToHosts::ClosePipe(host) = asked {
                    self.links.close(host);
                }
                self.told.hosts(asked);
            }
            Effect::Lane(record) => self.push(record, audio),
            Effect::Control(Control::Lowest(lowest)) => self.control.lowest(lowest),
            Effect::Control(Control::Dropped(range)) => self.control.dropped(&range),
            Effect::Control(Control::Pause(paused)) => self.control.pause(paused),
            Effect::Plane(told) => self.lines.plane(told, &*self.told),
            Effect::Told(ended) => {
                if let Some(quitting) = &self.quitting {
                    // Core's thread waits no more only as the process ends.
                    let _ = quitting.send(ended);
                }
            }
        }
        None
    }

    #[expect(
        clippy::panic,
        reason = "a full ring means that what is out was miscounted: Core is started again"
    )]
    fn push(&mut self, record: Record, audio: &[Option<Samples>]) {
        let pushed = match record {
            Record::Register { generation } => self.lane.register(generation),
            Record::Frames {
                generation,
                message,
                skip,
            } => {
                let Some(Some(Samples { format, samples })) = audio.get(message) else {
                    log::defect!(
                        Category::Speech,
                        message,
                        "no message of the read holds audio there"
                    );
                    return;
                };
                let skip = usize::try_from(skip).unwrap_or(usize::MAX);
                let skip = skip.saturating_mul(usize::from(format.channels.get()));
                let samples = samples.get(skip..).unwrap_or_default();
                self.lane.frames(generation, *format, samples)
            }
            Record::Mark { generation, mark } => self.lane.mark(generation, mark),
            Record::Sound {
                generation,
                utterance,
                cue,
            } => {
                let pushed = self.lane.sound(generation, &cue.sound, cue.gain);
                if let Err(NotPushed::Unconvertible(why)) = pushed {
                    self.lines.unplayed(utterance, &cue.indication, why);
                    return;
                }
                pushed
            }
            Record::Finish { generation } => self.lane.finish(generation),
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

#[cfg(test)]
mod tests {
    use verbatim_audio::{Mixer, MixerBuilder, OutputGeneration, RoomNumber};
    use verbatim_control::plane::Broadcast;
    use verbatim_control::protocol::LatencyRecord;
    use verbatim_speech::reducer::ToCore;

    use super::*;

    /// Notes each frame for the plane.
    struct Noted(Sender<String>);

    impl Told for Noted {
        fn core(&self, _: ToCore) {}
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
        let mut mixer = MixerBuilder::silent();
        let (lane, control) = mixer.parts(played).unwrap();
        let (told, noted) = std::sync::mpsc::channel();
        let recorder = verbatim_recording::recorder::unrecorded();
        let shell = SpeechShell {
            reducer: SpeechReducer::new(),
            links: Links::new(recorder),
            lines: Lines(Carrier::of(recorder)),
            queue,
            lane,
            control,
            told: Box::new(Noted(told)),
            quitting: None,
            sounding: BTreeMap::new(),
        };
        (shell, mixer, noted)
    }

    #[test]
    #[should_panic(expected = "the audio lane is full")]
    fn a_full_lane_panics() {
        let (mut shell, _mixer, _noted) = shell();
        for room in 0..=u64::from(verbatim_audio::RING) {
            shell.push(Record::Room(RoomNumber(room)), &[]);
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
            assert!(
                shell
                    .carry_out(Effect::Control(Control::Pause(true)), &[])
                    .is_none()
            );
            let generation = part(1);
            shell.push(Record::Register { generation }, &[]);
            shell.push(Record::Finish { generation }, &[]);
            shell.push(Record::Room(RoomNumber(1)), &[]);
            assert!(given.recv_timeout(Duration::from_millis(100)).is_err());
            assert!(shell.carry_out(Effect::Control(cut), &[]).is_none());
            let given = given.recv_timeout(Duration::from_secs(10));
            assert_eq!(given, Ok(Played::Room(RoomNumber(1))));
        }
    }

    /// A sound outside an utterance that ended unheard is told with its
    /// indication, one heard is not, and each ends for who waits to quit.
    #[test]
    fn an_events_sound_that_was_lost_is_told_with_its_indication() {
        let (mut shell, _mixer, _noted) = shell();
        let (told, waits) = std::sync::mpsc::channel();
        let _ = shell.taken(ForSpeech::quitting(told));
        let id = |number| UtteranceId(UtteranceId::PIPELINE_FIRST.0 + number);
        for (number, ending) in [
            (1, UtteranceEnding::Failed("there is no device".to_owned())),
            (2, UtteranceEnding::Completed),
        ] {
            let warns = matches!(ending, UtteranceEnding::Failed(_));
            let _ = shell.taken(ForSpeech::sounding(id(number), "focus".to_owned()));
            let ((), lines) = verbatim_test_log::logged(|| {
                let came = shell.taken(ForSpeech::sound_ended(id(number), ending));
                shell.step(came);
            });
            let told = lines
                .iter()
                .any(|line| format!("{line:?}").contains("focus"));
            assert_eq!(told, warns, "{lines:?}");
            assert_eq!(waits.try_recv(), Ok(id(number)));
        }
        assert!(shell.sounding.is_empty());
    }

    /// The mixer stopped, which is the process ending, stops nothing here.
    #[test]
    fn a_stopped_mixer_is_no_panic() {
        let (mut shell, mixer, _noted) = shell();
        drop::<Mixer>(mixer.start().unwrap());
        shell.push(Record::Room(RoomNumber(1)), &[]);
    }
}
