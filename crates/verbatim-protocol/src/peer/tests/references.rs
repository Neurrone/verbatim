//! A message's references become Core's, and Core's a question's.

use std::collections::BTreeSet;

use super::encoded;
use crate::peer::fixtures::{held, request, sent};
use crate::peer::*;

/// The run whose references the tests turn.
fn run() -> PeerGeneration {
    PeerGeneration(request(2))
}

/// Object `number` of the root's.
const fn id(number: u64) -> Id {
    Id::mint(Keeper::Root, number)
}

/// A node of each kind in an enum stays of its kind in Core's, and goes back
/// to the same kind in a question, with the id and window it came with.
#[test]
fn a_reference_keeps_its_kind_its_id_and_its_window_through_cores() {
    let nodes = [
        ReaderNodeRef::Uia(sent(1, 4)),
        ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Plain(sent(2, 4))),
        ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Ia2(sent(3, 4))),
        ReaderNodeRef::Window(sent(4, 4)),
    ];
    for node in nodes {
        let text = encoded(&node);
        let core = held(run(), node);
        assert_eq!(core.object().of(), run());
        assert_eq!(
            format!("{:?}", core.object().window()),
            format!("{:?}", Some(&fixtures::window(4)))
        );
        let (asked, _taken) = Addressed::to(run(), ReaderNodeRef::from(&core));
        let (before, _window) = text.split_once(r#""window":"#).unwrap();
        let asked = encoded(&asked);
        assert!(
            asked.starts_with(&format!(r#"{before}"window":null"#)),
            "{asked}"
        );
    }
}

/// An id that comes twice has two records, and is held while either lives.
#[test]
fn an_id_brought_twice_is_held_while_either_reference_lives() {
    let mut objects = HeldObjects::of(run());
    let first = sent::<UiaNode>(7, 1).into_core(&mut objects.holding(None));
    let second = sent::<UiaNode>(7, 1).into_core(&mut objects.holding(None));
    assert!(!std::ptr::eq(first.object(), second.object()));
    drop(first);
    objects.prune();
    assert_eq!(objects.ids(), BTreeSet::from([id(7)]));
    drop(second);
    assert_eq!(objects.ids(), BTreeSet::new());
}

/// A question's reference turned back is the record it came from, which is
/// counted once, by the run that brought it.
#[test]
fn a_hold_turned_back_is_the_same_record_and_is_not_counted_again() {
    let first = held(run(), sent::<UiaNode>(7, 1));
    let mut later = HeldObjects::of(PeerGeneration(request(4)));
    let back = ReaderRef::from(&first).into_core(&mut later.holding(None));
    assert!(std::ptr::eq(first.object(), back.object()));
    assert_eq!(back.object().of(), run());
    assert_eq!(later.ids(), BTreeSet::new());
}

/// A question names an object of the run it goes to by its id, and an object
/// of another run, or an id Core does not hold, as one that is nowhere. Only
/// the first is held by the question.
#[test]
fn a_question_names_only_what_the_run_it_goes_to_keeps() {
    let of_run = ReaderRef::from(&held(run(), sent::<UiaNode>(7, 1)));
    let other = held(PeerGeneration(request(4)), sent::<UiaNode>(8, 1));
    let elsewhere = Id::mint(Keeper::Elsewhere, 0);
    for (named, asked, holds, unheld) in [
        (of_run, id(7), 1, false),
        (ReaderRef::from(&other), elsewhere, 0, false),
        (sent::<UiaNode>(9, 1), elsewhere, 0, true),
    ] {
        let label = format!("{named:?}");
        let (addressed, taken) = Addressed::to(run(), named);
        assert_eq!(addressed.as_question().id(), asked, "{label}");
        assert_eq!(
            (taken.holds.len(), taken.unheld),
            (holds, unheld),
            "{label}"
        );
        assert!(
            encoded(&addressed).ends_with(r#""window":null}"#),
            "{label}"
        );
    }
}

/// A hold has no form on the wire: a question not addressed fails to encode.
#[test]
fn a_hold_does_not_encode() {
    let hold = ReaderRef::from(&held(run(), sent::<UiaNode>(7, 1)));
    let refused = serde_json::to_string(&hold).unwrap_err();
    assert!(refused.to_string().contains("not addressed"), "{refused}");
}

/// Each answer with positions in a text becomes Core's with the same
/// values, every one of its references held.
#[test]
fn each_text_answer_keeps_every_value_and_holds_every_reference() {
    use verbatim_model::{EditSelection, TextUnit};
    let mut objects = HeldObjects::of(run());
    let ids = |numbers: &[u64]| numbers.iter().copied().map(id).collect::<BTreeSet<_>>();
    let mut by = objects.holding(None);
    let offsets = Some(EditSelection { start: 2, end: 5 });
    let caret = batch::ReaderCaretAt {
        caret: sent(1, 1),
        selection: Some(batch::ReaderHeldSelection {
            start: sent(2, 1),
            end: sent(3, 1),
            at_text_start: true,
        }),
        held: sent(4, 1),
        offsets,
        char_offset: Some(5),
    }
    .into_core(&mut by);
    let selection = caret.selection.as_ref().unwrap();
    assert_eq!(
        [
            caret.caret.id(),
            selection.start.id(),
            selection.end.id(),
            caret.held.id()
        ],
        [1, 2, 3, 4].map(id)
    );
    assert!(selection.at_text_start);
    assert_eq!((caret.offsets, caret.char_offset), (offsets, Some(5)));
    let chunk = |number, text: &str| {
        batch::ReaderChunk::new(batch::UncheckedChunk {
            unit: TextUnit::Word,
            text: text.to_owned(),
            start: sent(number, 1),
            offset: 1,
            fields: (),
            first: false,
            last: true,
            truncated: false,
        })
        .unwrap()
    };
    let chunks = batch::ReaderChunks {
        moved: 2,
        chunks: NonEmpty::new(vec![chunk(5, "one"), chunk(6, "two")]).unwrap(),
        padded: Some(vec![(1, 2)]),
        char_offset: Some(9),
    }
    .into_core(&mut by);
    let read: Vec<_> = chunks.chunks.iter().collect();
    let read: Vec<_> = read
        .iter()
        .map(|chunk| (chunk.start.id(), chunk.text.as_str(), chunk.last))
        .collect();
    assert_eq!(read, [(id(5), "one", true), (id(6), "two", true)]);
    assert_eq!((chunks.moved, chunks.padded), (2, Some(vec![(1, 2)])));
    assert_eq!(chunks.char_offset, Some(9));
    let sentence = batch::ReaderSentenceMoved {
        to: batch::Sentence::End,
        line: chunk(7, "line"),
        baseline: sent(8, 1),
    }
    .into_core(&mut by);
    assert_eq!(
        [sentence.line.start.id(), sentence.baseline.id()],
        [7, 8].map(id)
    );
    assert_eq!(sentence.to, batch::Sentence::End);
    let visible = batch::ReaderVisibleText {
        start: sent(9, 1),
        end: sent(10, 1),
        at_text_start: true,
        text: "shown".to_owned(),
        padded: vec![(3, 4)],
    }
    .into_core(&mut by);
    assert_eq!([visible.start.id(), visible.end.id()], [9, 10].map(id));
    assert_eq!(visible.text, "shown");
    assert_eq!(
        (visible.at_text_start, visible.padded),
        (true, vec![(3, 4)])
    );
    let moved = batch::ReaderMoved {
        moved: -1,
        from: sent(11, 1),
        to: sent(12, 1),
        char_offset: None,
    }
    .into_core(&mut by);
    assert_eq!([moved.from.id(), moved.to.id()], [11, 12].map(id));
    assert_eq!((moved.moved, moved.char_offset), (-1, None));
    assert_eq!(objects.ids(), ids(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]));
    drop((caret, chunks.chunks, sentence));
    drop((visible.start, visible.end));
    assert_eq!(objects.ids(), ids(&[11, 12]));
}

/// A tell becomes Core's with its element held; a focus's other kept
/// elements are held too, and a terminal's own node is not.
#[test]
fn a_tell_holds_what_cores_form_names() {
    let mut objects = HeldObjects::of(run());
    let kept = [(sent(6, 1), Ok(true))].into_iter().collect();
    let ListenerTell::UiaFocus(focus) = fixtures::tell(EventKind::UiaFocus, 5) else {
        panic!("a focus");
    };
    let focus = ReaderUiaFocusTell {
        checked: ReaderChecked {
            kept,
            ..focus.checked
        },
        ..focus
    };
    let at = focus.at;
    let focus = focus.into_core(&mut objects.holding(None));
    assert_eq!(focus.at, at);
    assert_eq!(objects.ids(), BTreeSet::from([id(5), id(6)]));
    let uia = fixtures::uia(UiaEvent::ElementSelected, 8);
    let terminal = ReaderOutpostTell::Terminal(ReaderTerminalTell {
        node: sent(9, 1),
        cached: uia.cached.clone(),
        window: uia.window.clone(),
        process: uia.process,
        at: uia.at,
        trace: crate::peer::fixtures::TRACE,
    });
    let selected = ReaderOutpostTell::Uia(uia).into_core(&mut objects.holding(None));
    let terminal = terminal.into_core(&mut objects.holding(None));
    assert_eq!(selected.kind(), UiaEvent::ElementSelected.kind());
    assert_eq!(terminal.kind(), EventKind::TerminalChanged);
    assert_eq!(objects.ids(), BTreeSet::from([id(5), id(6), id(8)]));
}
