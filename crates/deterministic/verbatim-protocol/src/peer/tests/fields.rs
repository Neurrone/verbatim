//! The text read with its controls and formatting: what its answer may hold,
//! what its decoding refuses, and what Core holds of it.

use std::marker::PhantomData;

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Format, FormatSet, MAX_CHUNK_BYTES, TextUnit};

use super::{Named, answer_to, encoded, name};
use crate::peer::batch::{
    self, Batch, Done, FormattedText, ListedText, MAX_UNITS, Malformed, Op, PlainText, Point,
    PointOf, StepOutcome, StepPlace, Subject,
};
use crate::peer::fields::{MAX_CONTROLS, MAX_OPENING, MAX_RUNS, ReaderFields};
use crate::peer::fixtures::{focus_subject, node_read, request, result, sent};
use crate::peer::reference::{HeldObjects, IntoCore as _};
use crate::peer::step::{
    ControlStart, EndEdge, FormattedChunks, Inner, Piece, ReadText, ReadTextWithFormatting,
    StartEdge, TextRun,
};
use crate::peer::walk_answers::ReaderNodeAnswer;
use crate::peer::*;

type Sent = Piece<ReaderNodeAnswer<FormattedTextNodeRef>>;

/// The control numbered `number`, of the name "Two".
fn control(number: u64) -> ReaderNodeAnswer<FormattedTextNodeRef> {
    ReaderNodeAnswer {
        node: ReaderFormattedTextNodeRef::Uia(sent(number, 1)),
        values: node_read(number, 1, name("Two")).values,
    }
}

fn start(number: u64, edge: StartEdge, inner: Inner) -> Sent {
    Piece::Start(ControlStart {
        control: control(number),
        edge,
        inner,
    })
}

fn within(number: u64) -> Sent {
    start(number, StartEdge::Here, Inner::Contents)
}

fn leaf(number: u64) -> Sent {
    start(number, StartEdge::Here, Inner::LeafText)
}

const fn to(end: u32) -> TextRun {
    TextRun {
        end,
        format: Err(AppFailure::TimedOut),
    }
}

fn formatted(end: u32) -> Sent {
    Piece::Run(TextRun {
        end,
        format: Ok(Format {
            language: Some("en-GB".to_owned()),
            bold: Some(true),
            ..Format::default()
        }),
    })
}

const fn run(end: u32) -> Sent {
    Piece::Run(to(end))
}

fn stand_in(number: u64, end: u32) -> Sent {
    Piece::StandIn {
        control: control(number),
        run: to(end),
    }
}

const fn ends() -> Sent {
    Piece::End(EndEdge::Here)
}

/// An answer of one chunk, "Read thé news", as JSON, whose `pieces` nothing
/// checked.
fn answer_of(text: &str, pieces: &[Sent], outer_missing: bool) -> String {
    let start = encoded(&sent::<reference::Anchor>(1, 1));
    let (text, pieces) = (encoded(&text), encoded(&pieces));
    format!(
        r#"{{"chunks":[{{"unit":"Line","text":{text},"start":{start},"offset":0,"fields":{{"pieces":{pieces},"outer_missing":{outer_missing}}},"first":true,"last":true,"truncated":false}}],"char_offset":null}}"#
    )
}

fn decoded(
    text: &str,
    pieces: &[Sent],
    outer_missing: bool,
) -> Result<batch::ReaderFormattedChunks, String> {
    let json = answer_of(text, pieces, outer_missing);
    serde_json::from_str(&json).map_err(|error| error.to_string())
}

const TEXT: &str = "Read thé news";
const END: u32 = 14;

fn ask() -> ReadTextWithFormatting<Named> {
    ReadTextWithFormatting {
        subject: focus_subject(),
        at: Point::Start,
        unit: TextUnit::Line,
        count: 1,
        formats: FormatSet::NONE,
        char_offset: false,
        set: PhantomData,
    }
}

fn plain() -> ReadText {
    ReadText {
        subject: focus_subject(),
        at: Point::Start,
        movement: None,
        unit: TextUnit::Line,
        count: 1,
        whole: false,
        trim: false,
        char_offset: false,
    }
}

fn answered(done: Done) -> Result<FormattedChunks<Named>, Malformed> {
    answer_to(ask(), result(request(3), StepOutcome::Done(done))).map(Result::unwrap)
}

/// Each case that `books/dev/src/explanation/design/text-with-formatting.md`,
/// "How each case is represented", lists.
#[test]
fn each_case_of_a_text_decodes() {
    let cases: Vec<(&str, &str, Vec<Sent>, bool)> = vec![
        ("no text at all", "", vec![run(0)], false),
        ("one format", TEXT, vec![formatted(END)], false),
        ("two", TEXT, vec![formatted(5), run(END)], false),
        (
            "a link in it",
            TEXT,
            vec![run(5), within(1), run(9), ends(), run(END)],
            false,
        ),
        (
            "from inside a control to inside another",
            TEXT,
            vec![
                start(1, StartEdge::Earlier, Inner::Contents),
                run(5),
                ends(),
                within(2),
                run(END),
                Piece::End(EndEdge::Later),
            ],
            false,
        ),
        (
            "an end not asked",
            TEXT,
            vec![within(1), run(END), Piece::End(EndEdge::Unread)],
            false,
        ),
        (
            "a leaf of two formats",
            TEXT,
            vec![leaf(1), run(5), run(END), ends()],
            false,
        ),
        (
            "an empty control",
            TEXT,
            vec![run(5), within(1), ends(), run(END)],
            false,
        ),
        (
            "a picture",
            TEXT,
            vec![run(4), stand_in(1, 5), run(END)],
            false,
        ),
        ("a picture alone", " ", vec![stand_in(1, 1)], false),
    ];
    for (what, text, pieces, outer_missing) in cases {
        let refused = decoded(text, &pieces, outer_missing).err();
        assert_eq!(refused, None, "{what}");
    }
}

/// The starts of `count` controls, some text and their ends.
fn deep(count: usize) -> Vec<Sent> {
    let starts = (0..count).map(|_| within(1));
    let ended = (0..count).map(|_| ends());
    starts.chain([run(END)]).chain(ended).collect()
}

/// Each value that decoding refuses, by what it says of it, and beside a
/// limit the most that passes.
#[test]
fn an_invalid_text_does_not_decode() {
    let invalid = |pieces: &[Sent], outer_missing: bool, why: &str| {
        let refused = decoded(TEXT, pieces, outer_missing)
            .err()
            .unwrap_or_default();
        assert!(refused.starts_with(why), "{why}: {refused}");
    };
    let unstarted = "a control ends that did not start";
    invalid(&[run(END), ends()], false, unstarted);
    invalid(&[ends(), within(1), run(END)], false, unstarted);
    invalid(
        &[within(1), run(END)],
        false,
        "a control that started does not end",
    );
    let in_leaf = "a control is inside a leaf";
    invalid(
        &[leaf(1), within(2), run(END), ends(), ends()],
        false,
        in_leaf,
    );
    invalid(&[leaf(1), stand_in(2, END), ends()], false, in_leaf);
    invalid(&[], false, "the text has no run");
    invalid(&[within(1), ends()], false, "the text has no run");

    let runs = |count: usize| -> Vec<Sent> { (0..count).map(|_| run(END)).collect() };
    assert!(decoded(TEXT, &runs(MAX_RUNS), false).is_ok());
    let many = "the text has more controls or runs than the most one carries";
    invalid(&runs(MAX_RUNS + 1), false, many);
    let controls = |count: usize| -> Vec<Sent> {
        let each = (0..count).flat_map(|_| [within(1), ends()]);
        [run(END)].into_iter().chain(each).collect()
    };
    assert!(decoded(TEXT, &controls(MAX_CONTROLS), false).is_ok());
    invalid(&controls(MAX_CONTROLS + 1), false, many);

    assert!(decoded(TEXT, &deep(MAX_OPENING), false).is_ok());
    assert!(decoded(TEXT, &deep(MAX_OPENING), true).is_ok());
    let opens = "the text opens in more controls than the most one carries";
    invalid(&deep(MAX_OPENING + 1), false, opens);
    invalid(&deep(MAX_OPENING + 1), true, opens);
    // One of the innermost that goes during the read is dropped, after the
    // outer ones were left out.
    assert!(decoded(TEXT, &deep(MAX_OPENING - 1), true).is_ok());
    assert!(decoded(TEXT, &[run(END)], true).is_ok());

    let not_text = "a chunk's runs are not its text, in order and by whole characters";
    invalid(&[run(5), run(4), run(END)], false, not_text);
    invalid(&[run(8), run(END)], false, not_text);
    invalid(&[run(5)], false, not_text);
    invalid(&[run(END + 1)], false, not_text);
    let long = |bytes: usize| {
        let end = u32::try_from(bytes).unwrap();
        decoded(&"a".repeat(bytes), &[run(end)], false)
    };
    assert!(long(MAX_CHUNK_BYTES).is_ok());
    let refused = long(MAX_CHUNK_BYTES + 1).unwrap_err();
    assert!(
        refused.starts_with("a chunk is longer than the most one carries"),
        "{refused}"
    );
}

/// The chunk made of `text`, `pieces` and the plain read of the same unit,
/// decoded from its message, and what the list broke.
fn made(
    text: &[u16],
    pieces: Vec<Sent>,
    plain: PlainText<'_>,
) -> (batch::ReaderChunk<ReaderFields>, Option<&'static str>) {
    let listed = ListedText {
        text: String::from_utf16_lossy(text),
        pieces,
        outer_missing: false,
        truncated: false,
    };
    let (text, broken) = FormattedText::of(listed, plain);
    let chunk = batch::ReaderChunk::with_controls(TextUnit::Line, text, sent(1, 1), true);
    let decoded = serde_json::from_str(&encoded(&chunk));
    (decoded.expect("what a reader makes decodes"), broken)
}

/// A place inside a character is moved back to its start, as a provider's
/// formatting may change between the two halves of an emoji; a lone half is a
/// character of its own, a replacement. The point's place past the text's end,
/// which a text that got shorter leaves, is its end.
#[test]
fn a_chunks_places_inside_a_character_are_moved_to_its_start() {
    let made = |text: &[u16], ends: &[u32], offset: u32| {
        let pieces = ends.iter().map(|end| run(*end)).collect();
        let plain = PlainText {
            text: "",
            offset,
            truncated: false,
        };
        let (chunk, broken) = made(text, pieces, plain);
        assert_eq!(broken, None);
        let runs = chunk.fields().pieces().iter().filter_map(Piece::run);
        (chunk.offset(), runs.map(|run| run.end).collect::<Vec<_>>())
    };
    // "a", an emoji of 4 bytes, "b".
    let emoji = [0x61, 0xD83D, 0xDE00, 0x62];
    for inside in 2..5 {
        assert_eq!(made(&emoji, &[inside, 6], inside), (1, vec![1, 6]));
    }
    assert_eq!(made(&emoji, &[5, 6], 6), (6, vec![5, 6]));
    // "a", half an emoji, "b": the half is 3 bytes.
    let half = [0x61, 0xD83D, 0x62];
    assert_eq!(made(&half, &[4, 5], 4), (4, vec![4, 5]));
    assert_eq!(made(&half, &[5], 6), (5, vec![5]));
}

/// A list that breaks any rule leaves the plain text in one run, with the
/// reason, and says what it broke.
#[test]
fn a_list_that_cannot_be_answered_leaves_the_plain_text() {
    let unended = vec![within(1), run(1)];
    let too_deep = deep(MAX_OPENING + 1);
    let past_its_text = vec![run(1), run(2)];
    let short_of_it = vec![];
    let backwards = vec![run(1), run(0), run(1)];
    for pieces in [unended, too_deep, past_its_text, short_of_it, backwards] {
        let plain = PlainText {
            text: "plain é",
            offset: 7,
            truncated: true,
        };
        let (chunk, broken) = made(&[0x61], pieces, plain);
        assert!(broken.is_some());
        assert_eq!((chunk.text(), chunk.offset()), ("plain é", 6));
        assert!(chunk.truncated() && chunk.last());
        let [Piece::Run(run)] = chunk.fields().pieces() else {
            panic!("{chunk:?}")
        };
        assert_eq!((run.end, &run.format), (8, &Err(AppFailure::Unreadable)));
    }
}

/// A list whose text is the longest a chunk carries is kept, as a reader cuts a
/// long unit to exactly that; one over it leaves the plain text, cut to the
/// most by a whole character and said to be cut.
#[test]
fn a_text_over_the_most_a_chunk_carries_leaves_the_plain_text_cut() {
    let of = |bytes: usize| {
        let long = format!("{}é", "b".repeat(MAX_CHUNK_BYTES - 1));
        let plain = PlainText {
            text: &long,
            offset: 0,
            truncated: false,
        };
        let pieces = vec![run(u32::try_from(bytes).unwrap())];
        let (chunk, broken) = made(&vec![0x61; bytes], pieces, plain);
        let first = chunk.text().chars().next();
        (
            first,
            chunk.text().len(),
            chunk.truncated(),
            broken.is_some(),
        )
    };
    assert_eq!(
        of(MAX_CHUNK_BYTES),
        (Some('a'), MAX_CHUNK_BYTES, false, false)
    );
    assert_eq!(
        of(MAX_CHUNK_BYTES + 1),
        (Some('b'), MAX_CHUNK_BYTES - 1, true, true)
    );
}

/// Core holds each control as the set it asked and its references, and the
/// list as it came, with that outer controls were left out.
#[test]
fn a_formatted_text_is_held_as_the_set_it_asked() {
    let pieces = [run(5), within(3), formatted(9), ends(), stand_in(4, END)];
    let read = answered(Done::ReadTextWithFormatting(
        decoded(TEXT, &pieces, true).unwrap(),
    ));
    let read = read.unwrap();
    let [chunk] = read.chunks.iter().collect::<Vec<_>>()[..] else {
        panic!("one chunk")
    };
    assert_eq!(
        (chunk.text.as_str(), chunk.fields.outer_missing()),
        (TEXT, true)
    );
    let controls = chunk.fields.pieces().iter().filter_map(Piece::control);
    let controls: Vec<_> = controls
        .map(|found| {
            (
                found.node.id(),
                found.read.name().map(Option::<&String>::cloned),
            )
        })
        .collect();
    let two = || Ok(Some("Two".to_owned()));
    assert_eq!(controls, [(sent_id(3), two()), (sent_id(4), two())]);
    let ends: Vec<_> = chunk
        .fields
        .pieces()
        .iter()
        .filter_map(Piece::run)
        .collect();
    assert_eq!(
        ends.iter().map(|run| run.end).collect::<Vec<_>>(),
        [5, 9, END]
    );
}

fn sent_id(number: u64) -> Id {
    sent::<UiaNode>(number, 1).id()
}

/// A control whose properties are not those asked is refused, and each of the
/// two text reads refuses the other's answer.
#[test]
fn an_answer_that_is_not_its_asks_is_malformed() {
    let mut unasked = control(3);
    unasked.values.0.push(PropertyRead {
        id: PropertyId::Value,
        value: Ok(Some(PropertyValue::Text("5".to_owned()))),
    });
    let start = Piece::Start(ControlStart {
        control: unasked,
        edge: StartEdge::Here,
        inner: Inner::Contents,
    });
    let read = decoded(TEXT, &[start, run(END), ends()], false).unwrap();
    let refused = answered(Done::ReadTextWithFormatting(read)).unwrap_err();
    assert_eq!(refused, Malformed::Properties);

    let chunks = r#"{"moved":0,"chunks":[CHUNK],"padded":null,"char_offset":null}"#;
    let start = encoded(&sent::<reference::Anchor>(1, 1));
    let chunk = format!(
        r#"{{"unit":"Line","text":"a","start":{start},"offset":0,"fields":null,"first":true,"last":true,"truncated":false}}"#
    );
    let unformatted: batch::ReaderChunks =
        serde_json::from_str(&chunks.replace("CHUNK", &chunk)).unwrap();
    let refused = answered(Done::ReadText(unformatted)).unwrap_err();
    assert_eq!(refused, Malformed::Kind);
    let read = Done::ReadTextWithFormatting(decoded(TEXT, &[run(END)], false).unwrap());
    let refused = answer_to(plain(), result(request(3), StepOutcome::Done(read))).unwrap_err();
    assert_eq!(refused, Malformed::Kind);
}

/// A read of none or of too many units does not travel, and a later step names
/// a chunk of either read, but not a chunk of a step that answers none.
#[test]
fn a_formatted_reads_batch_keeps_its_rules() {
    use crate::peer::step::Step as _;
    let of = |count| {
        let mut ask = ask();
        ask.count = count;
        Batch::new(vec![ask.op(None)], Vec::new()).err()
    };
    assert_eq!(of(0), Some(Malformed::Bounds));
    assert_eq!(of(1), None);
    assert_eq!(of(MAX_UNITS), None);
    assert_eq!(of(MAX_UNITS + 1), Some(Malformed::Bounds));

    let after = |first: Op, of| {
        let mut next = plain();
        next.at = Point::Of(StepPlace(0), of);
        Batch::new(vec![first, next.op(None)], Vec::new()).err()
    };
    for of in [PointOf::ChunkStart, PointOf::ChunkEnd] {
        assert_eq!(after(ask().op(None), of), None, "{of:?}");
        assert_eq!(after(plain().op(None), of), None, "{of:?}");
        let caret = batch::Caret {
            subject: focus_subject(),
            char_offset: false,
        };
        assert_eq!(
            after(caret.op(None), of),
            Some(Malformed::StepNamed),
            "{of:?}"
        );
    }
    assert_eq!(
        after(ask().op(None), PointOf::Caret),
        Some(Malformed::StepNamed)
    );
}

/// A plain chunk as speech takes it: its text in one run, in no control, with
/// no formatting.
#[test]
fn a_plain_chunk_is_one_run_in_no_control() {
    let mut objects = HeldObjects::of(PeerGeneration(request(2)));
    let chunk = batch::ReaderChunk::new(batch::UncheckedChunk {
        unit: TextUnit::Line,
        text: TEXT.to_owned(),
        start: sent(1, 1),
        offset: 5,
        fields: (),
        first: true,
        last: false,
        truncated: false,
    });
    let chunk = chunk
        .unwrap()
        .into_core(&mut objects.holding(None))
        .unformatted::<Named>();
    let [Piece::Run(run)] = chunk.fields.pieces() else {
        panic!("one run")
    };
    let whole = TextRun {
        end: END,
        format: Ok(Format::default()),
    };
    assert_eq!((run, chunk.offset, chunk.first), (&whole, 5, true));
}

/// A UI Automation text's controls are asked UI Automation's properties alone:
/// the MSAA and `IAccessible2` lists are empty though the set and the identity
/// name properties of both, so that another API's text joins with no change to
/// a recorded request.
#[test]
fn a_uia_texts_controls_are_asked_no_other_apis_properties() {
    use crate::peer::step::Step as _;
    for id in [PropertyId::MsaaAddress, PropertyId::Ia2UniqueId] {
        assert!(verbatim_model::property::OF_IDENTITY.contains(&id));
    }
    let Op::ReadTextWithFormatting(asked) = ask().op(None) else {
        panic!("another step");
    };
    let controls: serde_json::Value = serde_json::from_str(&encoded(&asked.step.controls)).unwrap();
    assert_eq!(controls["msaa"], serde_json::json!([]), "{controls}");
    assert_eq!(controls["ia2"], serde_json::json!([]), "{controls}");
    assert_ne!(controls["uia"], serde_json::json!([]), "{controls}");
}

/// The text's element and each control travel under the name of their API, as
/// a text step's subject does, so that another API's join them with no change
/// to what a recording holds.
#[test]
fn a_formatted_texts_references_name_their_api() {
    use crate::peer::step::Step as _;
    let json = |value: &str| -> serde_json::Value { serde_json::from_str(value).unwrap() };
    let element = sent::<UiaNode>(7, 1);
    let mut formatted = ask();
    formatted.subject = Subject::from(&element);
    let mut unformatted = plain();
    unformatted.subject = Subject::from(&element);
    let subject = |op: Op| {
        let op = json(&encoded(&op));
        let op = op.as_object().unwrap().values().next().unwrap().clone();
        op["step"]["subject"].clone()
    };
    let formatted = subject(formatted.op(None));
    assert_eq!(formatted, subject(unformatted.op(None)));
    let element = json(&encoded(&element));
    assert_eq!(formatted["Node"]["Uia"], element, "{formatted}");
    let start = json(&encoded(&start(7, StartEdge::Here, Inner::Contents)));
    assert_eq!(start["Start"]["control"]["node"]["Uia"], element, "{start}");
}
