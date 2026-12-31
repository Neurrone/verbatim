//! The eSpeak NG driver against the real synthesizer and its data.
//!
//! eSpeak NG keeps its state in globals, which run on from one utterance
//! to the next and survive a driver being dropped and another made, so an
//! utterance spoken twice in one process need not give the same samples.
//! A new process does: the driver seeds eSpeak NG's noise, so its first
//! utterance depends on nothing but the text and the settings. Tests that
//! compare speech exactly therefore have each utterance spoken by a
//! process of its own: this test binary, run again with
//! `--speak <case>`, which speaks one [`Case`] with a new driver and
//! writes what it heard to its standard output. The other tests run here,
//! one after another, since a process has one driver at a time.
//!
//! The binary has its own `main` (`harness = false` in `Cargo.toml`), which
//! runs its tests with libtest's command line through `libtest-mimic`, one
//! after another on the main thread, so cargo-nextest can list them and run
//! each in a process of its own.

// Test code may panic, index, cast and compute freely.
#![allow(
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
)]

use std::io::{Read, Write};
use std::num::{NonZeroU32, NonZeroU64};
use std::ops::ControlFlow;
use std::process::{Command, Stdio};

use verbatim_audio::PcmFormat;
use verbatim_model::{
    KeySeq, Origin, SegmentContent, SpeechMark, TraceId, UtteranceId, UtteranceSegment,
};
use verbatim_speech::{
    Handed, IndexMark, SettingId, SettingValue, SpeechItem, SpeechSequence, SynthDriver,
    SynthError, SynthSink, quiet_frames,
};

/// The trace of every utterance here: no test reads it.
const TRACE: TraceId = TraceId::new(Origin::Core(NonZeroU32::MIN), NonZeroU64::MIN);
use verbatim_synth_espeak::EspeakSynth;

/// The sentence the tests speak.
const SENTENCE: &str = "The quick brown fox jumps over the lazy dog.";

/// The sentence's first half, up to where a mark is placed within it.
const FIRST_HALF: &str = "The quick brown fox ";

/// The sentence's second half.
const SECOND_HALF: &str = "jumps over the lazy dog.";

/// The first of two sentences, with the space after it.
const FIRST_SENTENCE: &str = "One sentence. ";

/// The second of two sentences.
const SECOND_SENTENCE: &str = "Another.";

/// The samples in one of the driver's 60 millisecond chunks at 22,050 Hz:
/// eSpeak NG sizes its buffer as 60 times 22,050 thousandths of a sample,
/// rounded up to the next whole thousand, which is 1,324 samples.
const CHUNK_SAMPLES: usize = 1_324;

/// The option that makes this binary speak one case and exit.
const SPEAK: &str = "--speak";

/// One utterance a process of its own speaks with a new driver.
#[derive(Clone, Copy, Debug)]
enum Case {
    /// The sentence with the default settings.
    Sentence,
    /// The sentence, stopped by the sink at the first push.
    SentenceStoppedAtTheFirstPush,
    /// The sentence at a rate of 100.
    SentenceAtRate100,
    /// The sentence after the rate was set to 100 and back to 50.
    SentenceAfterTheRateWasSetBack,
    /// The letter B with the default settings.
    B,
    /// The letter B in a sequence with a pitch item that changes nothing,
    /// which is spoken as SSML.
    BAsSsml,
    /// The letter B raised by 30, as a capital is, then the pitch reset.
    RaisedB,
    /// The SSML a raised B is spoken as, given as plain text: what the
    /// markup would sound like read aloud.
    RaisedBMarkupAsText,
    /// The letter B as a character.
    CharacterB,
    /// The letter B as a character, raised by 30.
    RaisedCharacterB,
    /// The SSML of the letter B as a character, given as plain text.
    CharacterBMarkupAsText,
    /// The grinning face emoji under the caret, as Core's renderer hands it to
    /// the synthesizer.
    EmojiUnderTheCaret,
    /// The words of eSpeak NG's name for that emoji.
    EmojiSNameAsWords,
    /// The sentence with a mark before it, one where its second half
    /// starts, as say-all's second line starts within a sentence, and one
    /// after it.
    SentenceWithMarks,
    /// Two sentences.
    TwoSentences,
    /// The two sentences with a mark after the first one's full stop.
    MarkAfterAFullStop,
    /// "One sentence. " and a "B" to be spelled.
    CharacterAfterAFullStop,
    /// The same, with the "B" raised.
    RaisedCharacterAfterAFullStop,
    /// Text with a less-than sign and U+0001 before a V and a voice's
    /// name, which eSpeak NG would read as a command to switch voice.
    ControlAV,
    /// The same text without U+0001.
    PlainV,
    /// [`ControlAV`](Self::ControlAV) with a mark before its V, spoken as
    /// SSML.
    MarkedControlAV,
    /// [`PlainV`](Self::PlainV) with the same mark.
    MarkedPlainV,
    /// "Bravo" with the default settings.
    Bravo,
    /// The same after a break of a second, as a delayed description is said.
    BreakThenBravo,
    /// [`Bravo`](Self::Bravo) at a rate of 100.
    BravoAtRate100,
    /// [`BreakThenBravo`](Self::BreakThenBravo) at a rate of 100.
    BreakThenBravoAtRate100,
}

impl Case {
    const ALL: [Self; 26] = [
        Self::Sentence,
        Self::SentenceStoppedAtTheFirstPush,
        Self::SentenceAtRate100,
        Self::SentenceAfterTheRateWasSetBack,
        Self::B,
        Self::BAsSsml,
        Self::RaisedB,
        Self::RaisedBMarkupAsText,
        Self::CharacterB,
        Self::RaisedCharacterB,
        Self::CharacterBMarkupAsText,
        Self::EmojiUnderTheCaret,
        Self::EmojiSNameAsWords,
        Self::SentenceWithMarks,
        Self::TwoSentences,
        Self::MarkAfterAFullStop,
        Self::CharacterAfterAFullStop,
        Self::RaisedCharacterAfterAFullStop,
        Self::ControlAV,
        Self::PlainV,
        Self::MarkedControlAV,
        Self::MarkedPlainV,
        Self::Bravo,
        Self::BreakThenBravo,
        Self::BravoAtRate100,
        Self::BreakThenBravoAtRate100,
    ];

    fn name(self) -> String {
        format!("{self:?}")
    }

    /// Speaks the case with `synth`, a new driver.
    fn speak(self, synth: &mut EspeakSynth) -> Record {
        let text = |text: &str| vec![SpeechItem::Text(text.to_owned())];
        let raised_b = || {
            vec![
                SpeechItem::Pitch(30),
                SpeechItem::Text("B".to_owned()),
                SpeechItem::Pitch(0),
            ]
        };
        match self {
            Self::Bravo => speak(synth, text("Bravo")),
            Self::BreakThenBravo => speak(synth, described_b()),
            Self::BravoAtRate100 => {
                set(synth, "rate", 100);
                speak(synth, text("Bravo"))
            }
            Self::BreakThenBravoAtRate100 => {
                set(synth, "rate", 100);
                speak(synth, described_b())
            }
            Self::Sentence => speak(synth, text(SENTENCE)),
            Self::SentenceStoppedAtTheFirstPush => {
                let mut record = Record::stopping_after(1);
                synth
                    .speak(&sequence(text(SENTENCE)), &mut record)
                    .expect("a stopped utterance is not a failure");
                record
            }
            Self::SentenceAtRate100 => {
                set(synth, "rate", 100);
                speak(synth, text(SENTENCE))
            }
            Self::SentenceAfterTheRateWasSetBack => {
                set(synth, "rate", 100);
                set(synth, "rate", 50);
                speak(synth, text(SENTENCE))
            }
            Self::B => speak(synth, text("B")),
            Self::BAsSsml => speak(
                synth,
                vec![SpeechItem::Pitch(0), SpeechItem::Text("B".to_owned())],
            ),
            Self::RaisedB => speak(synth, raised_b()),
            Self::RaisedBMarkupAsText => speak(synth, text("<prosody pitch=\"160%\">B</prosody>")),
            Self::CharacterB => speak(synth, vec![SpeechItem::Character('B')]),
            Self::RaisedCharacterB => speak(
                synth,
                vec![
                    SpeechItem::Pitch(30),
                    SpeechItem::Character('B'),
                    SpeechItem::Pitch(0),
                ],
            ),
            Self::CharacterBMarkupAsText => speak(
                synth,
                text("<say-as interpret-as=\"characters\">B</say-as>"),
            ),
            Self::EmojiUnderTheCaret => speak(synth, under_the_caret("😀")),
            Self::EmojiSNameAsWords => speak(synth, text("grinning face")),
            Self::SentenceWithMarks => speak(
                synth,
                vec![
                    SpeechItem::Mark(IndexMark::Speech(SpeechMark(1))),
                    SpeechItem::Text(FIRST_HALF.to_owned()),
                    SpeechItem::Mark(IndexMark::Speech(SpeechMark(2))),
                    SpeechItem::Text(SECOND_HALF.to_owned()),
                    SpeechItem::Mark(IndexMark::Speech(SpeechMark(3))),
                ],
            ),
            Self::TwoSentences => speak(synth, text(&format!("{FIRST_SENTENCE}{SECOND_SENTENCE}"))),
            Self::MarkAfterAFullStop => speak(
                synth,
                vec![
                    SpeechItem::Text(FIRST_SENTENCE.to_owned()),
                    SpeechItem::Mark(IndexMark::Speech(SpeechMark(7))),
                    SpeechItem::Text(SECOND_SENTENCE.to_owned()),
                ],
            ),
            Self::CharacterAfterAFullStop => speak(
                synth,
                vec![
                    SpeechItem::Text(FIRST_SENTENCE.to_owned()),
                    SpeechItem::Character('B'),
                ],
            ),
            Self::RaisedCharacterAfterAFullStop => speak(
                synth,
                vec![
                    SpeechItem::Text(FIRST_SENTENCE.to_owned()),
                    SpeechItem::Pitch(30),
                    SpeechItem::Character('B'),
                    SpeechItem::Pitch(0),
                ],
            ),
            Self::ControlAV => speak(synth, text(&format!("{LESS_THAN}\u{1}{V_WHISPER}"))),
            Self::PlainV => speak(synth, text(&format!("{LESS_THAN}{V_WHISPER}"))),
            Self::MarkedControlAV => speak(synth, marked_v(&format!("\u{1}{V_WHISPER}"))),
            Self::MarkedPlainV => speak(synth, marked_v(V_WHISPER)),
        }
    }
}

/// Text with a less-than sign, which the SSML path must escape and the
/// plain path must not.
const LESS_THAN: &str = "a < b ";

/// A V and a voice's name, which after U+0001 is eSpeak NG's command to
/// switch to that voice.
const V_WHISPER: &str = "Vwhisper echo";

/// [`LESS_THAN`], a mark, then `rest`.
fn marked_v(rest: &str) -> Vec<SpeechItem> {
    vec![
        SpeechItem::Text(LESS_THAN.to_owned()),
        SpeechItem::Mark(IndexMark::Speech(SpeechMark(5))),
        SpeechItem::Text(rest.to_owned()),
    ]
}

/// Keeps every push of audio and every mark, and stops after `stop_after`
/// pushes.
struct Record {
    pushes: Vec<Vec<i16>>,
    /// Each mark reported, with the number of samples pushed before it.
    marks: Vec<(usize, IndexMark)>,
    format: Option<PcmFormat>,
    stop_after: usize,
}

impl Record {
    fn stopping_after(stop_after: usize) -> Self {
        Self {
            pushes: Vec::new(),
            marks: Vec::new(),
            format: None,
            stop_after,
        }
    }

    fn samples(&self) -> Vec<i16> {
        self.pushes.concat()
    }

    /// Writes the format, the pushes, and the marks: the sample rate, the
    /// channels, and the number of pushes, then each push's length and
    /// samples, then the number of marks and each one's position and
    /// number, all as little-endian 32-bit counts, 16-bit samples, and
    /// 64-bit mark numbers.
    fn write(&self, out: &mut impl Write) {
        let format = self.format.expect("speech was produced");
        let count = |n: usize| u32::try_from(n).expect("fits").to_le_bytes();
        let mut bytes = Vec::new();
        bytes.extend(format.sample_rate.get().to_le_bytes());
        bytes.extend(u32::from(format.channels.get()).to_le_bytes());
        bytes.extend(count(self.pushes.len()));
        for push in &self.pushes {
            bytes.extend(count(push.len()));
            bytes.extend(push.iter().flat_map(|sample| sample.to_le_bytes()));
        }
        bytes.extend(count(self.marks.len()));
        for (position, mark) in &self.marks {
            bytes.extend(count(*position));
            bytes.extend(mark.number().to_le_bytes());
        }
        out.write_all(&bytes).expect("writes the speech");
    }

    /// Reads what [`Record::write`] wrote.
    fn read(bytes: &[u8]) -> Self {
        let mut rest = bytes;
        let mut take = |n: usize| -> Vec<u8> {
            let mut taken = vec![0; n];
            rest.read_exact(&mut taken).expect("as much as was written");
            taken
        };
        let word = |take: &mut dyn FnMut(usize) -> Vec<u8>| {
            u32::from_le_bytes(take(4).try_into().expect("four bytes"))
        };
        let sample_rate = word(&mut take);
        let channels = u16::try_from(word(&mut take)).expect("a channel count");
        let pushes = (0..word(&mut take))
            .map(|_| {
                let length = usize::try_from(word(&mut take)).expect("fits");
                take(length * 2)
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| i16::from_le_bytes(*pair))
                    .collect()
            })
            .collect();
        let marks = (0..word(&mut take))
            .map(|_| {
                let position = usize::try_from(word(&mut take)).expect("fits");
                let number = u64::from_le_bytes(take(8).try_into().expect("eight bytes"));
                (
                    position,
                    IndexMark::from_number(number).expect("a mark's number"),
                )
            })
            .collect();
        assert!(rest.is_empty(), "nothing follows the last mark");
        Self {
            pushes,
            marks,
            format: Some(PcmFormat::parse(sample_rate, channels).expect("a usable format")),
            stop_after: usize::MAX,
        }
    }
}

impl SynthSink for Record {
    fn push_pcm(&mut self, format: PcmFormat, samples: &[i16]) -> ControlFlow<()> {
        self.pushes.push(samples.to_vec());
        assert!(
            self.format.is_none_or(|known| known == format),
            "one format for a whole utterance"
        );
        self.format = Some(format);
        if self.pushes.len() >= self.stop_after {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }

    fn index_reached(&mut self, mark: IndexMark) {
        self.marks
            .push((self.pushes.iter().map(Vec::len).sum(), mark));
    }

    fn is_cancelled(&self) -> bool {
        false
    }
}

fn sequence(items: Vec<SpeechItem>) -> SpeechSequence {
    SpeechSequence {
        utterance: UtteranceId(1),
        trace_id: TRACE,
        language: None,
        items,
    }
}

/// Sets `id` to the number `value`.
fn set(synth: &mut EspeakSynth, id: &str, value: i32) {
    synth
        .set_setting(&SettingId::new(id), SettingValue::Number(value))
        .expect("sets the setting");
}

/// Everything `items` is spoken as.
fn speak(synth: &mut EspeakSynth, items: Vec<SpeechItem>) -> Record {
    let mut record = Record::stopping_after(usize::MAX);
    synth.speak(&sequence(items), &mut record).expect("speaks");
    record
}

/// What Core's renderer makes of `character`, read under the caret.
fn under_the_caret(character: &str) -> Vec<SpeechItem> {
    rendered(SegmentContent::Character(character.to_owned()))
}

/// What it makes of `content`.
fn rendered(content: SegmentContent) -> Vec<SpeechItem> {
    let segment = UtteranceSegment::new(content);
    let handed = Handed::fixture(
        UtteranceId(1).caller().expect("an id of Core's"),
        vec![segment],
        (KeySeq::new(1), TRACE),
    );
    handed.into_sequence().items
}

/// What Core's renderer makes of the delayed description of "b".
fn described_b() -> Vec<SpeechItem> {
    rendered(SegmentContent::DelayedDescription("b".to_owned()))
}

fn new_driver() -> EspeakSynth {
    EspeakSynth::new().expect("eSpeak NG starts with its built data")
}

/// `case` as a process of its own speaks it.
fn spoken(case: Case) -> Record {
    let mut child = Command::new(std::env::current_exe().expect("this test binary"))
        .args([SPEAK, &case.name()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .expect("starts a process to speak");
    let mut bytes = Vec::new();
    child
        .stdout
        .take()
        .expect("its output")
        .read_to_end(&mut bytes)
        .expect("reads its speech");
    let status = child.wait().expect("waits for it");
    assert!(status.success(), "{case:?} was spoken: {status}");
    Record::read(&bytes)
}

fn a_process_has_one_driver() {
    let _synth = new_driver();
    let second = EspeakSynth::new();
    assert!(
        matches!(second, Err(SynthError::Unavailable(_))),
        "eSpeak NG keeps global state, so a process has one driver"
    );
}

fn an_unknown_voice_is_refused_and_the_voice_kept() {
    let mut synth = new_driver();
    let voice = SettingId::new("voice");
    let chosen = |synth: &EspeakSynth| {
        let settings = synth.settings();
        let found = settings.iter().find(|setting| *setting.which() == voice);
        found.expect("it has voices").value()
    };
    let before = chosen(&synth);
    let unknown = SettingValue::Choice("no such voice".to_owned());
    let refused = synth.set_setting(&voice, unknown);
    assert!(
        matches!(refused, Err(SynthError::Setting(_))),
        "{refused:?}"
    );
    assert_eq!(chosen(&synth), before);
}

fn speech_comes_at_22050_hz_mono_in_60_millisecond_chunks() {
    let whole = spoken(Case::Sentence);
    assert_eq!(
        whole.format,
        Some(PcmFormat::parse(22_050, 1).expect("a usable format"))
    );
    let (last, full) = whole.pushes.split_last().expect("speech was produced");
    let lengths: Vec<usize> = whole.pushes.iter().map(Vec::len).collect();
    assert!(
        full.iter().all(|push| push.len() == CHUNK_SAMPLES),
        "every chunk but the last is full: {lengths:?}"
    );
    assert!((1..=CHUNK_SAMPLES).contains(&last.len()), "{lengths:?}");
    // About one and three quarter seconds of speech.
    assert!(full.len() > 20, "{lengths:?}");
}

fn synthesis_stops_at_the_push_that_asks_it_to() {
    let whole = spoken(Case::Sentence);
    assert_eq!(
        spoken(Case::SentenceStoppedAtTheFirstPush).pushes,
        whole.pushes[..1],
        "synthesis stops after the first chunk, the push that asked it to"
    );
}

fn the_rate_setting_changes_the_speech_until_it_is_set_back() {
    let usual = spoken(Case::Sentence).samples();
    let fast = spoken(Case::SentenceAtRate100).samples();
    assert!(
        fast.len() < usual.len(),
        "a faster rate gives shorter speech: {} samples against {}",
        fast.len(),
        usual.len()
    );
    assert_eq!(
        spoken(Case::SentenceAfterTheRateWasSetBack).samples(),
        usual
    );
}

/// A capital spoken at a raised pitch within one synthesis: the markup is
/// obeyed, neither ignored nor read aloud. Spoken as SSML, a B with no
/// change of pitch is the B spoken as plain text, sample for sample, so
/// the SSML itself changes nothing; the raised B differs from it, and is
/// shorter than its markup read aloud.
fn a_raised_capital_is_spoken_at_a_raised_pitch_within_one_synthesis() {
    let plain = spoken(Case::B).samples();
    assert_eq!(spoken(Case::BAsSsml).samples(), plain);
    let raised = spoken(Case::RaisedB).samples();
    assert_ne!(raised, plain, "the pitch markup changes the speech");
    let read_aloud = spoken(Case::RaisedBMarkupAsText).samples();
    assert!(
        raised.len() < read_aloud.len(),
        "the markup is not read aloud: {} samples against {}",
        raised.len(),
        read_aloud.len()
    );
}

/// A character is spoken in eSpeak NG's spelling mode, which says one letter
/// otherwise than as text, and a raised one at a raised pitch in that mode; the
/// markup is not read aloud.
fn a_character_is_spoken_in_the_spelling_mode_and_a_raised_one_raised() {
    let character = spoken(Case::CharacterB).samples();
    assert!(character != spoken(Case::B).samples(), "the mode is heard");
    let raised = spoken(Case::RaisedCharacterB).samples();
    assert!(raised != character, "the pitch markup changes the speech");
    assert!(raised != spoken(Case::RaisedB).samples(), "the mode stays");
    let read_aloud = spoken(Case::CharacterBMarkupAsText).samples();
    for spelled in [character, raised] {
        assert!(
            spelled.len() < read_aloud.len(),
            "the markup is not read aloud: {} samples against {}",
            spelled.len(),
            read_aloud.len()
        );
    }
}

/// The break of a delayed description is silence before its words, of the
/// second it asks for at the default rate and at the fastest: 998 and 1,000 ms
/// as measured (2026-12-27). It is not read aloud: what follows is as long as
/// without it.
fn a_break_is_a_silence_before_the_words_at_every_rate() {
    let quiet_ms = |samples: &[i16]| {
        let format = PcmFormat::parse(22_050, 1).expect("a usable format");
        quiet_frames(format, samples) * 1_000 / 22_050
    };
    for (plain, after) in [
        (Case::Bravo, Case::BreakThenBravo),
        (Case::BravoAtRate100, Case::BreakThenBravoAtRate100),
    ] {
        let (plain, after) = (spoken(plain).samples(), spoken(after).samples());
        let pause = quiet_ms(&after) - quiet_ms(&plain);
        assert!((950..=1_050).contains(&pause), "{pause} ms");
        let words = plain.len() - quiet_ms(&plain) * 22_050 / 1_000;
        let left = after.len() - quiet_ms(&after) * 22_050 / 1_000;
        assert!(
            left.abs_diff(words) < 2_205,
            "{left} samples against {words}"
        );
    }
}

/// An emoji under the caret is said by its whole name: in its spelling mode
/// eSpeak NG says only the first word, "grinning".
fn an_emoji_under_the_caret_is_said_by_its_whole_name() {
    let emoji = spoken(Case::EmojiUnderTheCaret).samples();
    let name = spoken(Case::EmojiSNameAsWords).samples();
    assert!(
        emoji == name,
        "the emoji is {} samples and its name {}",
        emoji.len(),
        name.len()
    );
}

/// A sentence with a mark where its second half starts is spoken in one
/// synthesis, as NVDA's driver speaks it: its audio is the unmarked
/// sentence's, sample for sample, which a synthesis divided at the mark is
/// not (the first half ends as a sentence does, longer and falling, and the
/// second starts its intonation again). eSpeak NG reports each mark at its
/// sample: the first before any audio, the second where "jumps" starts,
/// and the last after "dog", before the synthesis's last 110 samples.
fn a_sentence_with_marks_is_one_synthesis_with_each_mark_at_its_sample() {
    let marked = spoken(Case::SentenceWithMarks);
    assert_eq!(
        marked.marks,
        [
            (0, IndexMark::Speech(SpeechMark(1))),
            (16_829, IndexMark::Speech(SpeechMark(2))),
            (37_945, IndexMark::Speech(SpeechMark(3)))
        ]
    );
    assert!(
        marked.samples() == spoken(Case::Sentence).samples(),
        "the marks change nothing that is heard"
    );
}

/// A mark after a full stop and a space, which eSpeak NG drops within one
/// synthesis, is reported where the next sentence starts, after the
/// sentence pause, and the speech is the unmarked two sentences', sample
/// for sample, the pause included.
fn a_mark_after_a_full_stop_is_reported_where_the_next_sentence_starts() {
    let marked = spoken(Case::MarkAfterAFullStop);
    assert_eq!(
        marked.marks,
        [(SECOND_SENTENCE_SAMPLE, IndexMark::Speech(SpeechMark(7)))]
    );
    assert!(
        marked.samples() == spoken(Case::TwoSentences).samples(),
        "the mark changes nothing that is heard"
    );
}

/// U+0001 in the text is deleted, as NVDA's driver deletes it, so a V
/// after it is spoken as a letter of the text and switches no voice, on
/// the plain path and the SSML path alike, and a less-than sign is spoken
/// as one on both: the text with U+0001 is the text without it, sample
/// for sample, the plain path's speech is as long as the unescaped text's,
/// and the mark between is reported at the same sample, the SSML path's
/// escaped text's.
fn a_control_a_and_v_switch_no_voice() {
    let plain_v = spoken(Case::PlainV).samples();
    assert_eq!(
        plain_v.len(),
        PLAIN_V_SAMPLES,
        "the plain path speaks the less-than sign as one"
    );
    assert!(
        spoken(Case::ControlAV).samples() == plain_v,
        "U+0001 changes nothing that is heard on the plain path"
    );
    let marked = spoken(Case::MarkedControlAV);
    let plain = spoken(Case::MarkedPlainV);
    assert_eq!(marked.marks, plain.marks);
    assert_eq!(
        marked.marks,
        [(MARK_SAMPLE, IndexMark::Speech(SpeechMark(5)))]
    );
    assert!(
        marked.samples() == plain.samples(),
        "U+0001 changes nothing that is heard on the SSML path"
    );
}

/// Where the mark after "a < b " is reported.
const MARK_SAMPLE: usize = 4_128;

/// How many samples the plain path speaks "a < b Vwhisper echo" in: the
/// text with the less-than sign escaped would be read as the letters of
/// `&lt;` and give more.
const PLAIN_V_SAMPLES: usize = 16_439;

/// A character to be spelled after a full stop is heard after the first
/// sentence, and raised when it is to be, though eSpeak NG drops both within
/// one synthesis.
fn a_character_after_a_full_stop_is_spoken_and_raised() {
    let plain = spoken(Case::CharacterAfterAFullStop).samples();
    let raised = spoken(Case::RaisedCharacterAfterAFullStop).samples();
    assert!(
        plain.len() > SECOND_SENTENCE_SAMPLE + CHUNK_SAMPLES,
        "the character is spoken: {} samples",
        plain.len()
    );
    assert!(
        plain[..SECOND_SENTENCE_SAMPLE] == raised[..SECOND_SENTENCE_SAMPLE],
        "the first sentence is not raised"
    );
    assert!(plain != raised, "the character is raised");
}

/// Where the sentence after [`FIRST_SENTENCE`] starts.
const SECOND_SENTENCE_SAMPLE: usize = 15_259;

/// eSpeak NG drops what a tag writes between a full stop and anything but a
/// lower-case letter, so every place a mark can stand is spoken: each mark
/// is reported, in order, whatever ends the text before it and starts the
/// text after it.
fn every_mark_is_reported_wherever_it_stands() {
    let mark = |number| SpeechItem::Mark(IndexMark::Speech(SpeechMark(number)));
    let text = |text: &str| SpeechItem::Text(text.to_owned());
    let mut synth = new_driver();
    let mut lost = Vec::new();
    for before in [
        "",
        ".",
        " . ",
        "Remember me.",
        "Remember me. ",
        "Remember me.\n",
        "Wait..",
        "Wait...",
        "Wait\u{2026}",
        "Item 3.",
        "(Remember me.)",
        "\"Remember me.\"",
        "Remember me?",
        "Remember me!",
        "Remember me:",
        "Remember me;",
        "Remember me,",
        "Remember me",
        "e.g. ",
    ] {
        for after in [
            "",
            "2 of 5",
            "Next",
            "next",
            " Next",
            " next",
            "\u{e9}t\u{e9}",
            "\u{c9}t\u{e9}",
            "\u{aa}",
            "(next)",
            "<next",
            ".",
            ". Next",
            "\u{ad}next",
        ] {
            for items in [
                vec![text(before), mark(1), text(after), mark(2)],
                vec![mark(1), text(before), mark(2), mark(3), text(after)],
                vec![
                    text(before),
                    SpeechItem::Pitch(30),
                    mark(1),
                    text(after),
                    SpeechItem::Pitch(0),
                    mark(2),
                    text("Next"),
                ],
                vec![
                    text(before),
                    mark(1),
                    SpeechItem::Character('B'),
                    mark(2),
                    text(after),
                ],
                vec![
                    text(before),
                    mark(1),
                    SpeechItem::Break { milliseconds: 100 },
                    mark(2),
                    text(after),
                ],
            ] {
                let mut record = Record::stopping_after(usize::MAX);
                if synth.speak(&sequence(items.clone()), &mut record).is_err() {
                    lost.push(format!("{items:?}"));
                }
            }
        }
    }
    assert!(lost.is_empty(), "{} lost: {}", lost.len(), lost.join("\n"));
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [option, name] = args.as_slice()
        && option == SPEAK
    {
        let case = Case::ALL
            .into_iter()
            .find(|case| case.name() == *name)
            .expect("a known case");
        let record = case.speak(&mut new_driver());
        record.write(&mut std::io::stdout().lock());
        return std::process::ExitCode::SUCCESS;
    }
    let tests: [(&str, fn()); 14] = [
        (
            "a_character_after_a_full_stop_is_spoken_and_raised",
            a_character_after_a_full_stop_is_spoken_and_raised,
        ),
        (
            "every_mark_is_reported_wherever_it_stands",
            every_mark_is_reported_wherever_it_stands,
        ),
        (
            "a_control_a_and_v_switch_no_voice",
            a_control_a_and_v_switch_no_voice,
        ),
        ("a_process_has_one_driver", a_process_has_one_driver),
        (
            "an_unknown_voice_is_refused_and_the_voice_kept",
            an_unknown_voice_is_refused_and_the_voice_kept,
        ),
        (
            "speech_comes_at_22050_hz_mono_in_60_millisecond_chunks",
            speech_comes_at_22050_hz_mono_in_60_millisecond_chunks,
        ),
        (
            "synthesis_stops_at_the_push_that_asks_it_to",
            synthesis_stops_at_the_push_that_asks_it_to,
        ),
        (
            "the_rate_setting_changes_the_speech_until_it_is_set_back",
            the_rate_setting_changes_the_speech_until_it_is_set_back,
        ),
        (
            "a_raised_capital_is_spoken_at_a_raised_pitch_within_one_synthesis",
            a_raised_capital_is_spoken_at_a_raised_pitch_within_one_synthesis,
        ),
        (
            "a_character_is_spoken_in_the_spelling_mode_and_a_raised_one_raised",
            a_character_is_spoken_in_the_spelling_mode_and_a_raised_one_raised,
        ),
        (
            "a_break_is_a_silence_before_the_words_at_every_rate",
            a_break_is_a_silence_before_the_words_at_every_rate,
        ),
        (
            "an_emoji_under_the_caret_is_said_by_its_whole_name",
            an_emoji_under_the_caret_is_said_by_its_whole_name,
        ),
        (
            "a_sentence_with_marks_is_one_synthesis_with_each_mark_at_its_sample",
            a_sentence_with_marks_is_one_synthesis_with_each_mark_at_its_sample,
        ),
        (
            "a_mark_after_a_full_stop_is_reported_where_the_next_sentence_starts",
            a_mark_after_a_full_stop_is_reported_where_the_next_sentence_starts,
        ),
    ];
    let mut arguments = libtest_mimic::Arguments::from_args();
    // A process has one driver at a time.
    arguments.test_threads = Some(1);
    let trials = tests
        .into_iter()
        .map(|(name, test)| {
            libtest_mimic::Trial::test(name, move || {
                test();
                Ok(())
            })
        })
        .collect();
    libtest_mimic::run(&arguments, trials).exit_code()
}
