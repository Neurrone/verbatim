//! The reducer stepped, each input in an order that a host's pipe, the hook,
//! Core or the audio thread's passes can give.
//!
//! [`Bench`] is all three around it: it saves and restores the reducer after
//! every step, so that every case also shows the saved form to be whole, and
//! holds what no case may break: one end for each utterance, one read of a
//! host at a time, each stretch asked back once, and the order of a step's
//! effects ([`Bench::in_order`]).

mod changing;
mod descriptions;
mod device;
mod hosts;
mod latency;
mod nvda;
mod pieces;
mod queue;
mod switching;

use std::collections::{BTreeSet, VecDeque};
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use verbatim_audio::{Sound, SoundId};
use verbatim_model::{
    CallerUtteranceId, KeySeq, Origin, SpeechMark, SpeechPriority, TraceId, Utterance,
    UtteranceEnding, UtteranceId,
};
use verbatim_protocol::peer::{RequestNumber, Time};
use verbatim_protocol::speech::{FromSpeech, SpeechAnswer, SpeechAsk, SpeechProgress};
use verbatim_settings::SpeechConfig;

use super::*;
use crate::driver::{IndexMark, SoundCue, SpeechItem, SpeechSequence};
use crate::render::Handed;
use crate::{Setting, SettingId, SettingValue, SynthId};
use verbatim_model::synth::{SynthRequest, Values, Wanted, values_of};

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
    let setting = |id| Setting::standard_number(id, "setting-rate", 50);
    FromHost::Ready(["rate", "pitch"].map(setting).to_vec())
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
        }
    }

    /// One whose synthesizer runs in the host 1.
    fn speaking() -> Self {
        let mut bench = Self::new();
        bench.apply(vec![wanted("espeak", &[])]);
        bench.up(1);
        bench
    }

    fn step(&mut self, input: Input) -> Vec<Effect> {
        let effects = self.reducer.step(input, self.now);
        Self::in_order(&effects);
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
        self.reducer = SpeechReducer::restore(saved.text()).expect("restored");
        assert_eq!(self.reducer.save().expect("saved"), saved);
        self.all.extend(effects.iter().cloned());
        effects
    }

    /// What is let go is dropped before anything new is handed on: no control
    /// comes after a part's `Register` or a `Speak`. And a part is registered
    /// before its `Speak`.
    fn in_order(effects: &[Effect]) {
        let mut registered = Vec::new();
        for effect in effects {
            match effect {
                Effect::Control(control) => {
                    assert_eq!(registered, [], "handed on before {control:?}");
                }
                Effect::Lane(Record::Register { generation, .. }) => registered.push(*generation),
                Effect::Host(_, message @ ToHost::Speak { generation, .. }) => {
                    assert!(registered.contains(generation), "{message:?} unregistered");
                }
                _ => {}
            }
        }
    }

    fn item(&mut self, item: ToSpeech) -> Vec<Effect> {
        self.step(Input::Item(item))
    }

    fn asked(&mut self, ask: SpeechAsk) -> Vec<Effect> {
        self.item(ToSpeech::Core(FromCore::Asked(ask)))
    }

    fn output_lost(&mut self, through: u32) -> Vec<Effect> {
        let through = part(through);
        self.item(ToSpeech::Played(Played::Lost { through }))
    }

    fn apply(&mut self, synthesizers: Vec<Wanted>) -> Vec<Effect> {
        self.apply_trimming(synthesizers, true)
    }

    fn apply_trimming(&mut self, synthesizers: Vec<Wanted>, trims: bool) -> Vec<Effect> {
        self.ask(1, synthesizers, trims)
    }

    /// Core's request `number`, for the first of `synthesizers`.
    fn ask(&mut self, number: u64, synthesizers: Vec<Wanted>, trims: bool) -> Vec<Effect> {
        let mut synthesizers = synthesizers.into_iter();
        let mut whole = SpeechConfig::default().whole();
        whole.trim_leading_silence = trims;
        self.asked(SpeechAsk::ApplySpeech {
            request: RequestNumber(NonZeroU64::new(number).expect("a number")),
            asked: SynthRequest {
                first: synthesizers.next().expect("a synthesizer"),
                fallbacks: synthesizers.collect(),
                whole,
            },
        })
    }

    /// The host is launched and starts, taking every setting it is given.
    fn up(&mut self, host: u64) -> Vec<Effect> {
        let mut effects = self.begins(host);
        let given = effects.iter().filter_map(|effect| match effect {
            Effect::Host(_, ToHost::SetSetting { id, value }) => Some((id.clone(), value.clone())),
            _ => None,
        });
        let mut values = values(&[("rate", 50), ("pitch", 50)]);
        for (id, value) in given.collect::<Values>() {
            if let Some((_, runs)) = values.iter_mut().find(|(of, _)| *of == id) {
                *runs = value;
            }
            effects = self.read(
                host,
                vec![FromHost::SettingApplied {
                    refused: None,
                    values: values.clone(),
                }],
            );
        }
        effects
    }

    /// The host is launched and tells its settings, and is given its values.
    fn begins(&mut self, host: u64) -> Vec<Effect> {
        self.item(ToSpeech::Launched(HostNumber(host)));
        self.read(host, vec![ready()])
    }

    fn launch_fails(&mut self, host: u64) -> Vec<Effect> {
        let (host, why) = (HostNumber(host), "no such file".to_owned());
        self.item(ToSpeech::LaunchFailed { host, why })
    }

    /// The read in flight on `host` brings `frames`.
    fn read(&mut self, host: u64, frames: Vec<FromHost>) -> Vec<Effect> {
        let host = HostNumber(host);
        assert!(self.reading.remove(&host), "no read of {host:?}");
        self.step(Input::Item(ToSpeech::Read { host, frames }))
    }

    fn lost(&mut self, host: u64) -> Vec<Effect> {
        let host = HostNumber(host);
        self.reading.remove(&host);
        let why = "its pipe closed".to_owned();
        self.step(Input::Item(ToSpeech::Lost { host, why }))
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
        let sequence = SpeechSequence {
            utterance: UtteranceId(id),
            trace_id: TRACE,
            language: None,
            items,
        };
        self.say_sequence(key, sequence, measured)
    }

    fn say_sequence(
        &mut self,
        key: Option<u64>,
        sequence: SpeechSequence,
        measured: Option<Measured>,
    ) -> Vec<Effect> {
        let handed = Handed {
            utterance: Utterance {
                trace_id: sequence.trace_id,
                priority: SpeechPriority::Queued,
                segments: Vec::new(),
                source: None,
                say_all: false,
            },
            key: key.map(KeySeq::new),
            sequence,
        };
        let said = Box::new(Say { handed, measured });
        self.item(ToSpeech::Core(FromCore::Say(said)))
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
        self.asked(SpeechAsk::DropStaleSpeech(ids))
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

/// The settings hosts are given in `effects`, each with its host.
fn given(effects: &[Effect]) -> Vec<(u64, String, SettingValue)> {
    let given = effects.iter().filter_map(|effect| match effect {
        Effect::Host(host, ToHost::SetSetting { id, value }) => {
            Some((host.0, id.0.clone(), value.clone()))
        }
        _ => None,
    });
    given.collect()
}

fn set(host: u64, id: &str, value: i32) -> (u64, String, SettingValue) {
    (host, id.to_owned(), SettingValue::Number(value))
}

/// The settings the plane is told were refused.
fn refused(effects: &[Effect]) -> Vec<String> {
    let refused = effects.iter().filter_map(|effect| match effect {
        Effect::Plane(ToPlane::SettingRefused { setting, .. }) => Some(setting.0.clone()),
        _ => None,
    });
    refused.collect()
}

fn controls(effects: &[Effect]) -> Vec<Control> {
    let controls = effects.iter().filter_map(|effect| match effect {
        Effect::Control(control) => Some(control.clone()),
        _ => None,
    });
    controls.collect()
}

fn to_core(effects: &[Effect]) -> Vec<FromSpeech> {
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

fn reached(id: u64, mark: u32, at: Time) -> FromSpeech {
    let utterance = cores(id);
    let mark = SpeechMark(mark);
    FromSpeech::Answer(SpeechAnswer::Spoke(SpeechProgress::Mark {
        utterance,
        mark,
        reached: at,
    }))
}

fn ended(id: u64) -> FromSpeech {
    let utterance = cores(id);
    FromSpeech::Answer(SpeechAnswer::Spoke(SpeechProgress::Ended { utterance }))
}

fn dropped(range: std::ops::Range<u32>) -> Control {
    Control::Dropped(part(range.start)..part(range.end))
}

fn lowest(generation: u32) -> Control {
    Control::Lowest(part(generation))
}
