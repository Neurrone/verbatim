//! Answers that few providers give (mockapp's `fault`), each read alike by a
//! program and by calls: a null list, a null child, a value of a type that no
//! text has, a property that fails, and a backward move answered with a positive
//! count.

use verbatim_model::property::PropertyId;
use verbatim_model::{FormatAttribute, TextMovement, TextUnit};
use verbatim_protocol::peer::batch::{
    Caret, Done, Move, Op, Point, ReadText, StepOutcome, Visible,
};

use super::super::check;
use super::super::step_read_text_with_formatting::{both_by_calls, both_of, in_words};
use crate::common::{Api, MockApp};
use crate::uia::step_read_text_with_formatting::{lines, lines_asking, lines_with, of_uia};

fn started(fault: &str) -> MockApp {
    let mut app = MockApp::start(Api::Uia);
    app.apply(&format!("fault notes {fault}"));
    app
}

/// A null selection is a text with no caret, as Microsoft documents it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_null_selection_is_no_caret() {
    let outcomes = check(&started("null_selection"), |node| {
        vec![Op::from(Caret {
            subject: node(),
            char_offset: true,
        })]
    });
    assert!(
        matches!(outcomes.as_slice(), [StepOutcome::NotThere(_)]),
        "{outcomes:?}"
    );
}

/// With no range said to be shown, null or an empty list, all the text is.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn null_visible_ranges_are_the_whole_text() {
    let outcomes = check(&started("null_visible_ranges"), |node| {
        vec![Op::from(Visible { subject: node() })]
    });
    let [StepOutcome::Done(Done::Visible(shown))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert!(shown.at_text_start, "{shown:?}");
}

/// A backward move is negative, whatever sign its provider gives.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_backward_move_is_negative() {
    let movement = TextMovement {
        unit: TextUnit::Line,
        count: -1,
    };
    let outcomes = check(&started("positive_moves"), |node| {
        vec![
            Op::from(Move {
                subject: node(),
                at: Point::End,
                movement,
                char_offset: true,
            }),
            Op::from(ReadText {
                subject: node(),
                at: Point::End,
                movement: Some(movement),
                unit: TextUnit::Line,
                whole: false,
                count: 1,
                trim: false,
                char_offset: true,
            }),
        ]
    });
    let [
        StepOutcome::Done(Done::Move(moved)),
        StepOutcome::Done(Done::ReadText(read)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    assert_eq!((moved.moved, read.moved), (-1, -1));
}

/// A null child of a range is passed over, and those beside it are read. A program
/// has no list of them, so the calls read their line.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_null_child_is_passed_over() {
    let mut app = MockApp::start_page();
    let [usual, _] = both_of(&mut app, None, |page| lines(page, 9));
    let fault = "fault page null_child";
    let [programs, by_calls] = both_by_calls(&mut app, fault, |page| lines(page, 9));
    assert_eq!(in_words(&programs), in_words(&usual));
    assert_eq!(in_words(&by_calls), in_words(&usual));
}

/// An attribute of a type that no text has fails the calls' read of them all, and is
/// never taken for an object, as a link is.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn an_attribute_of_another_type_is_no_object() {
    let formats = [FormatAttribute::Links, FormatAttribute::FontSize];
    for fault in ["unsigned_link", "long_link", "single_font_size"] {
        let fault = format!("fault page {fault}");
        let [programs, _] = both_by_calls(&mut MockApp::start_lacking(), &fault, |page| {
            lines_asking(page, 1, &[PropertyId::AutomationId], &formats)
        });
        let first = &in_words(&programs)[0];
        assert_eq!(first[..2], ["<mute", "?Mute"], "{fault}: {first:?}");
    }
}

/// A property that fails is one that its control lacks, to a program and to a
/// cache alike, and the control stays.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_property_that_fails_leaves_its_control() {
    let mut properties = of_uia();
    // Asked of a focus alone.
    properties.retain(|id| {
        !matches!(
            id,
            PropertyId::TextCanBeSelected | PropertyId::WindowLineCount
        )
    });
    // The control type, the name, the ARIA role and the full description.
    for property in [30003, 30005, 30101, 30159] {
        let fails = format!("answer-property {property} fail");
        let [programs, _] = both_of(&mut MockApp::start_lacking(), Some(&fails), |page| {
            lines_with(page, 1, &properties)
        });
        assert_eq!(programs.calls, 1, "{property}");
        let first = &in_words(&programs)[0];
        assert!(first.contains(&"<mute".to_owned()), "{property}: {first:?}");
    }
}
