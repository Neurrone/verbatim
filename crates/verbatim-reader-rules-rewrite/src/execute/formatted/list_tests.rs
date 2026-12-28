//! The join, over lists of named controls.

use verbatim_model::{Format, MAX_CHUNK_BYTES};
use verbatim_protocol::peer::AppFailure;
use verbatim_protocol::peer::batch::{
    EndEdge, Inner, MAX_CONTROLS, MAX_OPENING, MAX_RUNS, Piece, StartEdge,
};

use super::{Ended, Full, List, ListedText, Start, counts};

#[expect(clippy::unnecessary_wraps, reason = "what a run holds")]
fn bold(is: bool) -> Result<Format, AppFailure> {
    Ok(Format {
        bold: Some(is),
        ..Format::default()
    })
}

#[expect(clippy::unnecessary_wraps, reason = "what a list starts")]
const fn control<C>(control: C, empty: bool) -> Option<Start<C>> {
    Some(Start {
        control,
        edge: StartEdge::Here,
        inner: Inner::Contents,
        empty,
    })
}

/// A list a test adds to by words: `<name` starts a control and `<name!` an
/// empty one, `<` one that has gone, `>` ends one, `|` notes a clean place and
/// anything else is text, `*` before it for bold.
fn listed(words: &[&'static str]) -> List<&'static str> {
    let mut list = List::new();
    for word in words {
        let added = match word.split_at(word.len().min(1)) {
            ("<", "") => list.start(None),
            ("<", name) => {
                let named = name.strip_suffix('!');
                list.start(control(named.unwrap_or(name), named.is_some()))
            }
            (">", _) => {
                list.end(EndEdge::Here);
                Ok(())
            }
            ("|", _) => {
                list.note_clean();
                Ok(())
            }
            ("*", text) => list.text(&units(text), bold(true)),
            _ => list.text(&units(word), bold(false)),
        };
        added.expect("room");
    }
    list
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// `joined` in words: `<name`, `>` with how it ends, and each run's text.
fn said(joined: &ListedText<&'static str>) -> Vec<String> {
    let mut at = 0;
    let mut said = Vec::new();
    for piece in &joined.pieces {
        said.push(match piece {
            Piece::Start(start) => format!("<{}", start.control),
            Piece::End(EndEdge::Here) => ">".to_owned(),
            Piece::End(edge) => format!(">{edge:?}"),
            Piece::StandIn { .. } => panic!("no source gives one"),
            Piece::Run(run) => {
                let end = usize::try_from(run.end).expect("an offset");
                let text = joined.text.get(at..end).expect("whole characters");
                at = end;
                match &run.format {
                    Err(AppFailure::Code(_) | AppFailure::TimedOut | AppFailure::Unreadable) => {
                        format!("?{text}")
                    }
                    Ok(format) if format.bold == Some(true) => format!("*{text}"),
                    Ok(_) => text.to_owned(),
                }
            }
        });
    }
    assert_eq!(at, joined.text.len(), "the runs are the text");
    said
}

fn whole(words: &[&'static str], plain: &str) -> Vec<String> {
    said(&listed(words).joined(Ended::Whole, plain))
}

/// Runs of equal formatting are one, but not across a control's edge, and a
/// control gone keeps its text.
#[test]
fn equal_neighbours_are_one_run() {
    assert_eq!(whole(&["a", "b", "*c"], "abc"), ["ab", "*c"]);
    assert_eq!(
        whole(&["a", "<x", "b", ">", "c"], "abc"),
        ["a", "<x", "b", ">", "c"]
    );
    assert_eq!(whole(&["a", "<", "b", ">", "c"], "abc"), ["abc"]);
}

/// A character split between two runs is whole, and in the later one; half a
/// one alone is a replacement character.
#[test]
fn a_split_character_is_decoded_once() {
    let mut list = List::<&str>::new();
    let pair = units("a\u{1f600}b");
    let (before, after) = pair.split_at(2);
    list.text(before, bold(false)).expect("room");
    list.text(after, bold(true)).expect("room");
    let joined = list.joined(Ended::Whole, "");
    assert_eq!(said(&joined), ["a", "*\u{1f600}b"]);
    let mut list = List::<&str>::new();
    list.text(before, bold(false)).expect("room");
    assert_eq!(said(&list.joined(Ended::Whole, "")), ["a\u{fffd}"]);
}

/// An empty control is answered only between others of its parent's, and the
/// text on its sides is then one run.
#[test]
fn an_empty_first_or_last_control_is_dropped() {
    let middle = ["<a", "x", ">", "<b!", "", ">", "<c", "y", ">"];
    assert_eq!(
        whole(&middle, "xy"),
        ["<a", "x", ">", "<b", "", ">", "<c", "y", ">"]
    );
    assert_eq!(whole(&["x", "<a!", "", ">", "y"], "xy"), ["xy"]);
    let nested = [
        "<p", "<a!", "", ">", "x", "<b", "y", ">", "<c!", "", ">", ">",
    ];
    assert_eq!(whole(&nested, "xy"), ["<p", "x", "<b", "y", ">", ">"]);
    assert_eq!(whole(&["<a!", "", ">"], ""), [""]);
    // One in another, both dropped: the outer to its own end.
    let within = ["<a!", "<b!", "", ">", ">", "x"];
    assert_eq!(whole(&within, "x"), ["x"]);
}

/// A read that stopped goes back to the last clean place, ends what is open
/// there unread, and gives the rest plain.
#[test]
fn the_rest_is_plain_from_the_last_clean_place() {
    let ended = Ended::Plain(AppFailure::TimedOut);
    let stopped = |words: &[&'static str]| said(&listed(words).joined(ended, "abcdef"));
    let at_a_start = ["|", "<l", "a", "|", "b", "|", "<m", "c"];
    assert_eq!(stopped(&at_a_start), ["<l", "ab", ">Unread", "?cdef"]);
    // An equal run read after the place has joined the one before it.
    assert_eq!(
        stopped(&["<l", "a", "|", "b", "<m"]),
        ["<l", "a", ">Unread", "?bcdef"]
    );
    // A control that ended after the place is open there.
    let ended_after = ["<l", "a", "|", "b", ">", "c"];
    assert_eq!(stopped(&ended_after), ["<l", "a", ">Unread", "?bcdef"]);
    assert_eq!(stopped(&["<l", "a"]), ["?abcdef"]);
    // An empty control just before the place is the last one known, not the
    // last one there is.
    let empty = ["<l", "a", ">", "<m!", "", ">", "|", "b"];
    assert_eq!(stopped(&empty), ["<l", "a", ">", "<m", "", ">", "?bcdef"]);
}

/// The controls are cut at the most an answer holds, those open ending later.
#[test]
fn a_list_is_cut_at_its_most_controls_and_runs() {
    let mut list = listed(&["<outer", "<inner", "a"]);
    for _ in 2..MAX_CONTROLS {
        list.start(control("c", false)).expect("room");
        list.text(&units("b"), bold(false)).expect("room");
        list.end(EndEdge::Here);
    }
    assert_eq!(list.start(control("past", false)), Err(Full));
    let joined = list.joined(Ended::Full, "");
    assert!(joined.truncated);
    assert_eq!(counts(&joined.pieces), (MAX_CONTROLS, MAX_CONTROLS - 1));
    let said = said(&joined);
    assert_eq!(
        said.last_chunk(),
        Some(&[">Later", ">Later"].map(str::to_owned))
    );

    let mut list = List::<&str>::new();
    for run in 0..MAX_RUNS {
        list.text(&units("b"), bold(run % 2 == 0)).expect("room");
    }
    assert_eq!(list.text(&units("b"), bold(true)), Err(Full));
    assert_eq!(counts(&list.joined(Ended::Full, "").pieces), (0, MAX_RUNS));
}

/// Text deeper than an answer opens keeps its innermost controls.
#[test]
fn very_deep_text_keeps_the_innermost_controls() {
    let mut list = List::new();
    for level in 0..2_100 {
        list.start(control(level, false)).expect("room");
    }
    list.text(&units("deep"), bold(false)).expect("room");
    for _ in 0..2_100 {
        list.end(EndEdge::Here);
    }
    let joined = list.joined(Ended::Whole, "deep");
    assert!(joined.outer_missing);
    assert!(!joined.truncated);
    assert_eq!(joined.text, "deep");
    let opening: Vec<_> = joined.pieces.iter().filter_map(Piece::control).collect();
    assert_eq!(opening.len(), MAX_OPENING);
    assert_eq!(opening.first(), Some(&&(2_100 - MAX_OPENING)));
    let ends = joined.pieces.iter();
    let ends = ends.filter(|piece| matches!(piece, Piece::End(_))).count();
    assert_eq!(ends, MAX_OPENING);
}

/// How many controls start before the first run or end of `joined`.
fn opening<C>(joined: &ListedText<C>) -> usize {
    let starts = joined.pieces.iter();
    let starts = starts.map(|piece| matches!(piece, Piece::Start(_)));
    starts.take_while(|starts| *starts).count()
}

/// An empty control before very deep text, which is dropped as the first in
/// what it is in, does not let the text open in more controls than an answer
/// does, nor take the room the text needs: here one at each level.
#[test]
fn an_empty_first_control_leaves_room_for_very_deep_text() {
    let alone: fn(usize) -> bool = |level| level == MAX_OPENING - 1;
    // An empty one at the last level takes a place while it is open.
    let every: fn(usize) -> bool = |_| true;
    for (empties, left) in [(alone, MAX_OPENING), (every, MAX_OPENING - 1)] {
        let mut list = List::new();
        for level in 0..2_100 {
            list.start(control(level, false)).expect("room");
            if empties(level) {
                list.start(control(level, true)).expect("room");
                list.text(&[], bold(false)).expect("room");
                list.end(EndEdge::Here);
            }
        }
        list.text(&units("deep"), bold(false)).expect("room");
        for _ in 0..2_100 {
            list.end(EndEdge::Here);
        }
        let joined = list.joined(Ended::Whole, "deep");
        assert!(joined.outer_missing);
        assert_eq!(joined.text, "deep");
        assert_eq!(opening(&joined), left);
        assert_eq!(counts(&joined.pieces), (left, 1));
    }
}

/// An empty control that gives text all the same is kept with it.
#[test]
fn an_empty_control_with_text_keeps_it() {
    assert_eq!(whole(&["x", "<a!", "y", ">"], "xy"), ["x", "<a", "y", ">"]);
}

/// A list with no room before any text gives the text plain.
#[test]
fn a_list_full_before_its_text_is_the_plain_text() {
    let mut list = List::new();
    for _ in 0..MAX_CONTROLS {
        list.start(control("c", true)).expect("room");
        list.text(&[], bold(false)).expect("room");
        list.end(EndEdge::Here);
    }
    assert_eq!(list.start(control("past", false)), Err(Full));
    let joined = list.joined(Ended::Full, "text");
    assert!(!joined.truncated);
    assert_eq!(said(&joined), ["?text"]);
}

/// A read that stops with as many runs as an answer holds goes back to where
/// it held one fewer, so that no control before is left without its text.
#[test]
fn a_full_list_that_stops_keeps_each_controls_text() {
    let mut list = List::new();
    for run in 0..MAX_RUNS - 1 {
        list.note_clean();
        list.text(&units("b"), bold(run % 2 == 0)).expect("room");
    }
    list.note_clean();
    list.start(control("c", false)).expect("room");
    list.text(&units("in"), bold(false)).expect("room");
    list.end(EndEdge::Here);
    list.note_clean();
    let plain = "b".repeat(MAX_RUNS - 1) + "in past";
    let joined = list.joined(Ended::Plain(AppFailure::TimedOut), &plain);
    assert_eq!(counts(&joined.pieces), (0, MAX_RUNS));
    assert_eq!(said(&joined).last().map(String::as_str), Some("?in past"));
}

/// A text past the most bytes is cut at a whole character, with what is past it.
#[test]
fn a_long_text_is_cut_and_its_controls_end_later() {
    let mut list = listed(&["<l"]);
    let most = units(&"a".repeat(MAX_CHUNK_BYTES - 1));
    list.text(&most, bold(false)).expect("room");
    assert_eq!(list.text(&units("éb"), bold(true)), Err(Full));
    let joined = list.joined(Ended::Full, "");
    assert_eq!(joined.text.len(), MAX_CHUNK_BYTES - 1);
    assert!(joined.truncated);
    assert!(matches!(
        joined.pieces.as_slice(),
        [
            Piece::Start(_),
            Piece::Run(_),
            Piece::Run(_),
            Piece::End(EndEdge::Later)
        ]
    ));
}
