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
//!   [`LiveTurns`] alone, one [`Turn`] each, so each has its `take` line, whose
//!   time is the step's. What it hands on has its line before it is carried
//!   out: a `send` ([`Effect::carried`], or Core's own item), or a `speech`
//!   line ([`Lines::plane`]). Its state is in a checkpoint, at Core's word.
//! - The delivery thread's post that the port refuses, as only a system out
//!   of memory has it do, is kept and posted ahead of the next.
//! - The port ends once every poster has gone, which only the process's end
//!   and a test do. A read then still in flight leaks its slot.

use std::collections::{BTreeMap, VecDeque};
use std::convert::Infallible;
use std::io;
use std::num::NonZeroU64;
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use verbatim_audio::{NotPushed, PartControl, PartLane, Played, PlayedListener};
use verbatim_audio::{SoundEnded, SoundListener};
use verbatim_live::System;
use verbatim_live::core_shell::door::link::{PortQueue, Poster, Received, port_queue};
use verbatim_live::core_shell::door::run::{ThreadPriority, ToldAt, at_us, prioritize_role};
use verbatim_log::{self as log, Category};
use verbatim_model::{UtteranceEnding, UtteranceId};
use verbatim_protocol::peer::Time;
use verbatim_recording::line::{Json, PartName};
use verbatim_recording::recorder::{Carrier, Hands, Parts as _, Recorder, Stamped, carrier};
use verbatim_recording::threads::SPEECH;
use verbatim_speech::hosting::Samples;
use verbatim_speech::reducer::{
    Control, Effect, HostNumber, Input, Record, SpeechReducer, ToHosts, ToSpeech,
};
use verbatim_windows_calls::api::{LiveTurns, Opened, Over, Turn, Turns, Untaken};

use super::links::{Found, HostEnds, Links};
use super::telling::{Lines, Told};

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
    /// Where Core's exit waits.
    Quitting(Sender<UtteranceId>),
}

impl ForSpeech {
    /// An item of Core's thread, stamped by its `send` line.
    #[must_use]
    pub const fn cores(item: Stamped<ToSpeech>) -> Self {
        Self(Posted::Item(item, Beside::Nothing))
    }

    /// `item` again, refused, its line written by `by`; none for what is not
    /// one of Core's thread's.
    pub fn refused(self, by: &impl Hands) -> Option<ToSpeech> {
        match self.0 {
            Posted::Item(item, Beside::Nothing) => Some(by.refused(item)),
            Posted::Item(..) | Posted::Sounding(..) | Posted::Checkpoint(_) => None,
        }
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
    /// reducer never learns of it, so no line says that it came: the `fault`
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
    /// Core's, and of a sound outside one, is sent on `told`.
    #[must_use]
    pub fn quitting(told: Sender<UtteranceId>, by: &Carrier<carrier::Inbox>) -> Self {
        let item = by.send(ToSpeech::Quitting);
        Self(Posted::Item(item, Beside::Quitting(told)))
    }

    /// Speech's part of the root part numbered `root` is to be written.
    #[must_use]
    pub const fn checkpoint(root: NonZeroU64) -> Self {
        Self(Posted::Checkpoint(root))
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

/// Where the mixer's delivery thread posts what the audio thread did.
#[derive(Debug)]
struct Delivered {
    speech: Poster<ForSpeech>,
    by: Carrier<carrier::Inbox>,
    /// What the port refused, oldest first.
    refused: VecDeque<ForSpeech>,
}

impl Delivered {
    fn post(&mut self, played: Played<Time>) {
        let refused = &mut self.refused;
        let first = refused.is_empty();
        refused.push_back(ForSpeech::outside(ToSpeech::Played(played), &self.by));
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
pub fn listeners(
    speech: &Poster<ForSpeech>,
    recorder: &'static Recorder,
) -> (PlayedListener, SoundListener) {
    let by = Carrier::of(recorder);
    let mut to = Delivered {
        speech: speech.clone(),
        by,
        refused: VecDeque::new(),
    };
    let sounds = speech.clone();
    (
        Box::new(move |played| to.post(on_the_runs_clock(played))),
        Box::new(move |SoundEnded { sound, ending }| {
            let ended = ForSpeech::sound_ended(sound, ending, &by);
            if sounds.send(ended).is_err() && sounds.is_open() {
                log::defect!(Category::Speech, "speech's port refused a sound's end");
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
        .name(SPEECH.to_owned())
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
                part: Carrier::of(recorder),
                quitting: None,
                sounding: BTreeMap::new(),
                found: VecDeque::new(),
                audio: Vec::new(),
            };
            // A new thread's turns are opened once, here.
            let Ok(turns) = LiveTurns::of_thread(System, Carrier::of(recorder)) else {
                log::defect!(Category::Speech, "speech's turns are open already");
                return;
            };
            shell.run(turns);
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
    part: Carrier<carrier::Part>,
    quitting: Option<Sender<UtteranceId>>,
    /// The indication of each sound outside an utterance whose end is to come,
    /// posted before it was given to the mixer.
    sounding: BTreeMap<UtteranceId, String>,
    /// What this thread handed itself, to be taken before the port's next.
    found: VecDeque<Found>,
    /// The audio of the read being taken, by the index of its message.
    audio: Vec<Option<Samples>>,
}

fn now() -> Time {
    Time(ToldAt::now().micros())
}

impl SpeechShell {
    fn run(mut self, mut turns: LiveTurns<System>) {
        while let Some(mut woken) = self.wait() {
            loop {
                let Ok(opened) = woken.open(&mut turns);
                match opened {
                    Some(Opened::Item(item, turn)) => self.step(Input::Item(item), turn),
                    Some(Opened::Timer(turn)) => self.step(Input::Timer, turn),
                    None => break,
                }
            }
        }
        let _after = turns.over(&Over::Ended);
    }

    /// What wakes the reducer next, what this thread found first; none once
    /// every poster has gone.
    fn wait(&mut self) -> Option<Untaken<ToSpeech>> {
        loop {
            if let Some((item, audio)) = self.found.pop_front() {
                self.audio = audio;
                return Some(Untaken::items([item]));
            }
            let due = self.reducer.wake();
            let left = due.map_or(Duration::MAX, |due| {
                Duration::from_micros(due.0.saturating_sub(now().0))
            });
            match self.queue.recv_timeout(left) {
                Received::Item(item) => {
                    if let Some(item) = self.given(item) {
                        return Some(Untaken::items([item]));
                    }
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

    /// The item of `posted`, what came beside it kept or done here, since the
    /// reducer never sees it.
    fn given(&mut self, posted: ForSpeech) -> Option<Stamped<ToSpeech>> {
        let (item, beside) = match posted.0 {
            Posted::Item(item, beside) => (item, beside),
            Posted::Sounding(sound, indication) => {
                self.sounding.insert(sound, indication);
                return None;
            }
            Posted::Checkpoint(root) => {
                self.checkpoint(root);
                return None;
            }
        };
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
                    self.lines.unplayed(sound, indication, why);
                }
            }
            Beside::Quitting(told) => self.quitting = Some(told),
        }
        Some(item)
    }

    /// Writes speech's part of the root part numbered `root`. One lost leaves
    /// the checkpoint not whole, which the loader tells.
    fn checkpoint(&self, root: NonZeroU64) {
        let saved = self.reducer.save().map_err(|unsaved| unsaved.to_string());
        let state = saved
            .and_then(|saved| Json::parse(saved.as_bytes()).map_err(|error| error.to_string()));
        match state {
            Ok(state) => {
                let _written = self.part.part(PartName::Speech, root, state);
            }
            Err(why) => log::defect!(Category::Speech, why, "speech's part was not written"),
        }
    }

    /// Steps the reducer with `input` at its turn's time, and carries out what
    /// the step gives.
    fn step<S: Turns<Miss = Infallible>>(&mut self, input: Input, mut turn: Turn<'_, S>) {
        let Ok(now) = turn.next_time();
        for effect in self.reducer.step(input, Time(now)) {
            if let Some(carried) = effect.carried() {
                let _ = turn.send(carried);
            }
            let found = self.carry_out(effect, &turn);
            self.found.extend(found);
        }
        self.audio.clear();
    }

    /// Carries out `effect`, of the turn `by`: the loss of a host it found.
    fn carry_out(&mut self, effect: Effect, by: &impl Hands) -> Option<Found> {
        match effect {
            Effect::Host(host, message) => return self.links.send(host, &message),
            Effect::ReadOn(host) => return self.links.read_on(host, &self.queue),
            Effect::Core(told) => self.lines.core(told, by, &*self.told),
            Effect::Hosts(asked) => {
                if let ToHosts::ClosePipe(host) = asked {
                    self.links.close(host);
                }
                self.told.hosts(asked);
            }
            Effect::Lane(record) => self.push(record),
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
    fn push(&mut self, record: Record) {
        let pushed = match record {
            Record::Register { generation } => self.lane.register(generation),
            Record::Frames {
                generation,
                message,
                skip,
            } => {
                let Some(Some(Samples { format, samples })) = self.audio.get(message) else {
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
    use verbatim_windows_calls::api::At;

    use super::*;
    use crate::shell::Item;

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
        let mut mixer = MixerBuilder::silent();
        let (lane, control) = mixer.parts(played);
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
            part: Carrier::of(recorder),
            quitting: None,
            sounding: BTreeMap::new(),
            found: VecDeque::new(),
            audio: Vec::new(),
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
            assert!(
                shell
                    .carry_out(Effect::Control(Control::Pause(true)), &by())
                    .is_none()
            );
            let generation = part(1);
            shell.push(Record::Register { generation });
            shell.push(Record::Finish { generation });
            shell.push(Record::Room(RoomNumber(1)));
            assert!(given.recv_timeout(Duration::from_millis(100)).is_err());
            assert!(shell.carry_out(Effect::Control(cut), &by()).is_none());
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
        let _ = shell.given(ForSpeech::quitting(told, &by()));
        let id = |number| UtteranceId(UtteranceId::PIPELINE_FIRST.0 + number);
        for (number, ending) in [
            (1, UtteranceEnding::Failed("there is no device".to_owned())),
            (2, UtteranceEnding::Completed),
        ] {
            let warns = matches!(ending, UtteranceEnding::Failed(_));
            let _ = shell.given(ForSpeech::sounding(id(number), "focus".to_owned()));
            let ((), lines) = verbatim_test_log::logged(|| {
                let ended = shell.given(ForSpeech::sound_ended(id(number), ending, &by()));
                let mut turns = At(1);
                let Ok(opened) = Untaken::items(ended).open(&mut turns);
                let Some(Opened::Item(item, turn)) = opened else {
                    panic!("an end is an item");
                };
                shell.step(Input::Item(item), turn);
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
        shell.push(Record::Room(RoomNumber(1)));
    }
}
