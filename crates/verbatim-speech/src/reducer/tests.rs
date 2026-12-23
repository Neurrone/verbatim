//! The reducer stepped, each input in an order that a host's pipe, the hook,
//! Core or the audio thread's passes can give.
//!
//! [`Bench`] is all three around it: it saves and restores the reducer after
//! every step, so that every case also shows the saved form to be whole, and
//! holds what no case may break: one end for each utterance, one read of a
//! host at a time, each stretch asked back once, and the order of a step's
//! effects ([`Bench::in_order`]).

mod device;
mod hosts;
mod latency;
mod nvda;
mod pieces;
mod queue;

use std::collections::{BTreeSet, VecDeque};
use std::num::{NonZeroU16, NonZeroU32, NonZeroU64};
use std::sync::Arc;

use verbatim_audio::{Sound, SoundId};
use verbatim_model::{
    CallerUtteranceId, KeySeq, Origin, SpeechMark, SpeechPriority, TraceId, Utterance,
    UtteranceEnding, UtteranceId,
};
use verbatim_protocol::peer::{RequestNumber, Time};

use super::*;
use crate::driver::{IndexMark, SoundCue, SpeechItem, SpeechSequence};
use crate::render::Handed;
use crate::{SettingDescriptor, SettingId, SettingValue, SynthId};

const TRACE: TraceId = TraceId::new(Origin::Core(NonZeroU32::MIN), NonZeroU64::MIN);
const SECOND: u64 = 1_000_000;

fn text(text: &str) -> SpeechItem {
    SpeechItem::Text(text.to_owned())
}

fn mark(number: u32) -> SpeechItem {
    SpeechItem::Mark(IndexMark::Speech(SpeechMark(number)))
}

fn sound() -> SoundCue {
    SoundCue {
        indication: "spelling-error".to_owned(),
        sound: Arc::new(Sound::silent(sound_id())),
        gain: 0.5,
    }
}

fn sound_id() -> SoundId {
    Sound::tone(440, 10).expect("a tone").id()
}

fn part(number: u32) -> OutputGeneration {
    OutputGeneration(number)
}

/// A device's stretch: stereo at 48 kHz.
fn opened(epoch: u32) -> Opened {
    Opened {
        sample_rate: NonZeroU32::new(48_000).unwrap(),
        channels: NonZeroU16::new(2).unwrap(),
        epoch: Epoch(epoch),
    }
}

/// `ms` of a host's audio, `quiet` ms of it silence at its start.
fn pcm(generation: u32, ms: u32, quiet: u32) -> FromHost {
    let sample_rate = NonZeroU32::new(22_000).unwrap();
    FromHost::Pcm(
        part(generation),
        Chunk {
            sample_rate,
            frames: ms * 22,
            quiet: quiet * 22,
        },
    )
}

fn done(generation: u32) -> FromHost {
    FromHost::Done(part(generation))
}

fn wanted(id: &str, settings: &[(&str, i32)]) -> Wanted {
    Wanted {
        synthesizer: SynthId::new(id),
        settings: values(settings),
    }
}

fn values(settings: &[(&str, i32)]) -> Values {
    let one = |(id, value): &(&str, i32)| (SettingId::new(*id), SettingValue::Number(*value));
    settings.iter().map(one).collect()
}

/// A host's `Ready`, its synthesizer with a rate and a pitch of 50.
fn ready() -> FromHost {
    FromHost::Ready(HostDescription {
        settings: ["rate", "pitch"]
            .map(|id| SettingDescriptor::standard_numeric(id, "setting-rate"))
            .to_vec(),
        values: values(&[("rate", 50), ("pitch", 50)]),
    })
}

fn applied(settings: &[(&str, i32)]) -> FromHost {
    FromHost::SettingApplied {
        refused: None,
        values: values(settings),
    }
}

struct Bench {
    reducer: SpeechReducer,
    now: Time,
    /// Every effect so far.
    all: Vec<Effect>,
    /// The hosts a read is in flight on.
    reading: BTreeSet<HostNumber>,
    /// The stretches asked back and not given back.
    rooms: VecDeque<RoomNumber>,
    ended: Vec<(u64, UtteranceEnding)>,
    /// The controls as the audio thread has them.
    lowest: OutputGeneration,
    dropped: std::ops::Range<OutputGeneration>,
}

impl Bench {
    fn new() -> Self {
        Self {
            reducer: SpeechReducer::new(),
            now: Time(SECOND),
            all: Vec::new(),
            reading: BTreeSet::new(),
            rooms: VecDeque::new(),
            ended: Vec::new(),
            lowest: part(0),
            dropped: part(0)..part(0),
        }
    }

    /// One whose device plays and whose synthesizer runs in the host 1.
    fn speaking() -> Self {
        let mut bench = Self::new();
        bench.device(DeviceState::Playing(opened(1)));
        bench.apply(vec![wanted("espeak", &[])]);
        bench.up(1);
        bench
    }

    fn step(&mut self, input: Input) -> Vec<Effect> {
        let effects = self.reducer.step(input, self.now);
        self.in_order(&effects);
        for effect in &effects {
            match effect {
                Effect::ReadOn(host) => {
                    assert!(self.reading.insert(*host), "two reads of {host:?}");
                }
                Effect::Lane(Record::Room(number)) => self.rooms.push_back(*number),
                Effect::Plane(ToPlane::Ended {
                    utterance, ending, ..
                }) => {
                    let ended = self.ended.iter().any(|(id, _)| *id == utterance.0);
                    assert!(!ended, "{utterance} ended twice");
                    self.ended.push((utterance.0, ending.clone()));
                }
                _ => {}
            }
        }
        let saved = self.reducer.save().expect("saved");
        self.reducer = SpeechReducer::restore(&saved).expect("restored");
        assert_eq!(self.reducer.save().expect("saved"), saved);
        self.all.extend(effects.iter().cloned());
        effects
    }

    /// What is let go is dropped before anything new plays: no control comes
    /// after a record of a part, or a message to a host about one, which is
    /// live once the control is stored. A part let go may come before: a host
    /// can fail in the read that brought its audio. And a part is registered
    /// before its `Speak`.
    fn in_order(&mut self, effects: &[Effect]) {
        let mut given: Vec<OutputGeneration> = Vec::new();
        let mut registered = Vec::new();
        for effect in effects {
            match effect {
                Effect::Control(control) => {
                    match control {
                        Control::Lowest(lowest) => self.lowest = *lowest,
                        Control::Dropped(range) => self.dropped = range.clone(),
                        Control::Pause(_) => {}
                    }
                    let live = |part: &&OutputGeneration| {
                        **part >= self.lowest && !self.dropped.contains(part)
                    };
                    let live = given.iter().find(live);
                    assert_eq!(live, None, "{control:?} comes after a live part's");
                }
                Effect::Lane(record) => {
                    if let Record::Register { generation, .. } = record {
                        registered.push(*generation);
                    }
                    given.extend(match record {
                        Record::Register { generation, .. }
                        | Record::Frames { generation, .. }
                        | Record::Mark { generation, .. }
                        | Record::Sound { generation, .. }
                        | Record::Finish { generation } => Some(*generation),
                        Record::Room(_) => None,
                    });
                }
                Effect::Host(_, message) => {
                    if let ToHost::Speak { generation, .. } = message {
                        assert!(registered.contains(generation), "{message:?} unregistered");
                    }
                    given.extend(match message {
                        ToHost::Speak { generation, .. } | ToHost::Cancel(generation) => {
                            Some(*generation)
                        }
                        ToHost::SetSetting { .. } => None,
                    });
                }
                _ => {}
            }
        }
    }

    fn item(&mut self, item: ToSpeech) -> Vec<Effect> {
        self.step(Input::Item(item))
    }

    fn device(&mut self, state: DeviceState) -> Vec<Effect> {
        self.item(ToSpeech::Played(Played::Device(state)))
    }

    fn apply(&mut self, synthesizers: Vec<Wanted>) -> Vec<Effect> {
        let request = RequestNumber(NonZeroU64::MIN);
        self.item(ToSpeech::ApplySpeech {
            request,
            synthesizers,
        })
    }

    /// The host is launched and starts, taking every setting it is given.
    fn up(&mut self, host: u64) -> Vec<Effect> {
        self.item(ToSpeech::Launched(HostNumber(host)));
        let mut effects = self.read(host, vec![ready()]);
        let given = |effect: &Effect| matches!(effect, Effect::Host(_, ToHost::SetSetting { .. }));
        let count = effects.iter().filter(|effect| given(effect)).count();
        for _ in 0..count {
            effects = self.read(host, vec![applied(&[("rate", 70), ("pitch", 40)])]);
        }
        effects
    }

    /// The read in flight on `host` brings `frames`.
    fn read(&mut self, host: u64, frames: Vec<FromHost>) -> Vec<Effect> {
        let host = HostNumber(host);
        assert!(self.reading.remove(&host), "no read of {host:?}");
        self.step(Input::Read { host, frames })
    }

    fn lost(&mut self, host: u64) -> Vec<Effect> {
        let host = HostNumber(host);
        self.reading.remove(&host);
        let why = "its pipe closed".to_owned();
        self.step(Input::Lost { host, why })
    }

    fn say_items(&mut self, id: u64, key: Option<u64>, items: Vec<SpeechItem>) -> Vec<Effect> {
        self.say_measured(id, key, items, None)
    }

    fn say_measured(
        &mut self,
        id: u64,
        key: Option<u64>,
        items: Vec<SpeechItem>,
        measured: Option<Measured>,
    ) -> Vec<Effect> {
        let handed = Handed {
            utterance: Utterance {
                trace_id: TRACE,
                priority: SpeechPriority::Queued,
                segments: Vec::new(),
                source: None,
                say_all: false,
            },
            key: key.map(KeySeq::new),
            sequence: SpeechSequence {
                utterance: UtteranceId(id),
                trace_id: TRACE,
                language: None,
                items,
            },
        };
        self.item(ToSpeech::Say(Box::new(Say { handed, measured })))
    }

    fn say(&mut self, id: u64, words: &str) -> Vec<Effect> {
        self.say_items(id, None, vec![text(words)])
    }

    /// The host gives the part `generation` whole, 100 ms of audio.
    fn synthesized(&mut self, host: u64, generation: u32) -> Vec<Effect> {
        self.read(host, vec![pcm(generation, 100, 0), done(generation)])
    }

    fn started(&mut self, generation: u32) -> Vec<Effect> {
        self.played(Played::Started {
            generation: part(generation),
            at: self.now,
            clocked: false,
        })
    }

    fn marked(&mut self, generation: u32, number: u32) -> Vec<Effect> {
        self.played(Played::Mark {
            generation: part(generation),
            mark: SpeechMark(number),
            at: self.now,
        })
    }

    fn finished(&mut self, generation: u32) -> Vec<Effect> {
        self.played(Played::Finished {
            generation: part(generation),
            at: self.now,
        })
    }

    fn played(&mut self, played: Played) -> Vec<Effect> {
        self.item(ToSpeech::Played(played))
    }

    /// The audio thread gives back every stretch asked back so far.
    fn all_back(&mut self) {
        while let Some(number) = self.rooms.pop_front() {
            self.played(Played::Room(number));
        }
    }

    fn key(&mut self, number: u64) -> Vec<Effect> {
        self.item(ToSpeech::KeyPressed(KeySeq::new(number)))
    }

    fn stale(&mut self, ids: &[u64]) -> Vec<Effect> {
        let ids = ids.iter().copied().map(UtteranceId).collect();
        self.item(ToSpeech::DropStaleSpeech(ids))
    }

    fn later(&mut self, us: u64) {
        self.now.0 += us;
    }

    /// The timer comes when it was asked for.
    fn timer(&mut self) -> Vec<Effect> {
        self.now = self.now.max(self.reducer.wake().expect("a wake"));
        self.step(Input::Timer)
    }

    /// The endings since the last call, each `true` where it completed.
    fn ends(&mut self) -> Vec<(u64, bool)> {
        let ended = std::mem::take(&mut self.ended).into_iter();
        ended
            .map(|(id, ending)| (id, ending == UtteranceEnding::Completed))
            .collect()
    }
}

/// What hosts are asked to speak in `effects`: each part and its items.
fn spoken(effects: &[Effect]) -> Vec<(u32, Vec<SpeechItem>)> {
    let speaks = effects.iter().filter_map(|effect| match effect {
        Effect::Host(
            _,
            ToHost::Speak {
                generation,
                sequence,
            },
        ) => Some((generation.0, sequence.items.clone())),
        _ => None,
    });
    speaks.collect()
}

/// The same, each part's words alone.
fn words(effects: &[Effect]) -> Vec<(u32, String)> {
    let words = |items: Vec<SpeechItem>| {
        let texts = items.into_iter().filter_map(|item| match item {
            SpeechItem::Text(text) => Some(text),
            _ => None,
        });
        texts.collect::<String>()
    };
    let spoken = spoken(effects).into_iter();
    spoken.map(|(part, items)| (part, words(items))).collect()
}

fn said(generation: u32, words: &str) -> Vec<(u32, String)> {
    vec![(generation, words.to_owned())]
}

fn controls(effects: &[Effect]) -> Vec<Control> {
    let controls = effects.iter().filter_map(|effect| match effect {
        Effect::Control(control) => Some(control.clone()),
        _ => None,
    });
    controls.collect()
}

fn to_core(effects: &[Effect]) -> Vec<ToCore> {
    let core = effects.iter().filter_map(|effect| match effect {
        Effect::Core(core) => Some(core.clone()),
        _ => None,
    });
    core.collect()
}

fn to_hosts(effects: &[Effect]) -> Vec<ToHosts> {
    let hosts = effects.iter().filter_map(|effect| match effect {
        Effect::Hosts(hosts) => Some(hosts.clone()),
        _ => None,
    });
    hosts.collect()
}

fn launch(host: u64, synthesizer: &str) -> ToHosts {
    ToHosts::Launch {
        host: HostNumber(host),
        synthesizer: SynthId::new(synthesizer),
    }
}

/// Core's utterance `id`.
fn cores(id: u64) -> CallerUtteranceId {
    UtteranceId(id).caller().expect("one of Core's")
}

fn reached(id: u64, mark: u32, at: Time) -> ToCore {
    ToCore::Mark {
        utterance: cores(id),
        mark: SpeechMark(mark),
        reached: at,
    }
}

fn dropped(range: std::ops::Range<u32>) -> Control {
    Control::Dropped(part(range.start)..part(range.end))
}

fn lowest(generation: u32) -> Control {
    Control::Lowest(part(generation))
}
