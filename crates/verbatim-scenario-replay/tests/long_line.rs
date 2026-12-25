//! A line of more than 1,000 characters, in the recording of `text_box_keys`: heard
//! whole in pieces, and cut by a key once its first piece was over. The scenario's
//! snapshot holds an utterance's text, not which of it was given or heard.

#![allow(clippy::expect_used, clippy::panic, clippy::wildcard_enum_match_arm)]

use std::path::Path;

use serde_json::Value;
use verbatim_recording::ids::LogId;
use verbatim_speech::reducer::PIECE;

/// Core's lines, each its time and what it holds.
fn core() -> Vec<(u64, Value)> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../verbatim-core-rewrite/src/features")
        .join("editable_text/scenarios/text_box_keys")
        .join(verbatim_recording_db::DATABASE);
    let folder = verbatim_recording_db::load(&path).expect("the committed recording loads");
    let mut logs = folder.logs.iter();
    let log = logs.find(|log| matches!(log.id, LogId::Core { .. }));
    let lines = log.expect("Core's log").lines.iter().map(|line| {
        let text = line.line.text().expect("a line's text");
        (
            line.line.t,
            serde_json::from_str(&text).expect("a line is JSON"),
        )
    });
    lines.collect()
}

/// The number at `pointer`.
fn number(line: &Value, pointer: &str) -> Option<u64> {
    line.pointer(pointer).and_then(Value::as_u64)
}

/// The utterance and the text of the sequence at `pointer`.
fn sequence(line: &Value, pointer: &str) -> Option<(u64, String)> {
    let sequence = line.pointer(pointer)?;
    let items = sequence.get("items")?.as_array()?.iter();
    let texts = items.filter_map(|item| item.get("Text")?.as_str());
    Some((number(sequence, "/utterance")?, texts.collect()))
}

/// A piece given to the synthesizer.
struct Piece {
    /// Which of Core's lines gave it.
    place: usize,
    text: String,
    /// When it was heard to its end.
    finished: Option<u64>,
}

/// What of the utterance `id` the synthesizer was given, in order.
fn pieces(lines: &[(u64, Value)], id: u64) -> Vec<Piece> {
    let given = lines.iter().enumerate().filter_map(|(place, (_, line))| {
        let speak = line.pointer("/sd/hand/item/Host/1/Speak")?;
        let (utterance, text) = sequence(speak, "/sequence")?;
        let generation = number(speak, "/generation");
        let finished = lines.iter().find_map(|(_, line)| {
            let finished = line.pointer("/sd/hand/item/Played/Finished")?;
            (number(finished, "/generation") == generation).then(|| number(finished, "/at"))?
        });
        (utterance == id).then_some(Piece {
            place,
            text,
            finished,
        })
    });
    given.collect()
}

#[test]
fn a_long_line_is_heard_in_pieces_until_a_key_cuts_it() {
    let lines = core();
    let said = lines
        .iter()
        .filter_map(|(_, line)| sequence(line, "/sd/hand/item/Say/sequence"));
    let long: Vec<(u64, String)> = said
        .filter(|(_, text)| text.chars().count() > PIECE.get())
        .collect();
    let [(whole, text), (cut, again)] = long.as_slice() else {
        panic!("the line is not said twice: {long:?}");
    };
    assert_eq!(text, again);

    let heard = pieces(&lines, *whole);
    assert!(heard.len() >= 4, "{} pieces", heard.len());
    let joined: String = heard.iter().map(|piece| piece.text.as_str()).collect();
    assert_eq!(joined, *text);
    for piece in &heard {
        assert!(piece.text.chars().count() <= PIECE.get());
        assert!(piece.finished.is_some(), "{:?} was not heard", piece.text);
    }

    // The key that cut it is the last before its end.
    let ended = lines.iter().position(|(_, line)| {
        line.pointer("/sp/what").and_then(Value::as_str) == Some("cut")
            && number(line, "/sp/item/utterance") == Some(*cut)
    });
    let before = lines.iter().take(ended.expect("it was cut")).enumerate();
    let mut keys =
        before.filter(|(_, (_, line))| number(line, "/tk/key/item/KeyPressed").is_some());
    let (key, (pressed, _)) = keys.next_back().expect("a key cut it");
    let given = pieces(&lines, *cut);
    let first = given.first().expect("it was given");
    let finished = first.finished.expect("its first piece was heard");
    assert!(finished < *pressed, "{finished} {pressed}");
    assert!(given.iter().any(|piece| piece.finished.is_none()));
    let late = given.iter().find(|piece| piece.place > key);
    assert!(late.is_none(), "{:?}", late.map(|piece| &piece.text));
}
