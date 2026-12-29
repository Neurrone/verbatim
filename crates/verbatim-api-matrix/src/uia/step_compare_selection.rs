//! `step CompareSelection` through UI Automation: what changed in the
//! selection of a node of mockapp's fixture since a caret step held it.

use verbatim_model::{NewSelection, Order, SelectedText, SelectionChange, SelectionDifference};
use verbatim_protocol::peer::batch::{
    Before, CompareSelection, Done, Missing, Op, StepOutcome, StepPlace, StepRefusal, Subject,
};
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::peer::{Baseline, ReaderRef, TextNodeRef};
use verbatim_reader_rules::run::Run;

use crate::common::{
    Api, Child, Job, MockApp, Outcome, Reader, abandoned, baseline, batch, caret, reached,
};

/// The caret now and how its selection differs from the one held.
fn pass(node: &dyn Fn() -> Subject<TextNodeRef>, held: &ReaderRef<Baseline>) -> Vec<Op> {
    vec![
        caret(node()),
        Op::from(CompareSelection {
            subject: node(),
            before: Before::Baseline(held.clone()),
            after: StepPlace(0),
            whole: true,
        }),
    ]
}

fn text(text: &str) -> SelectedText {
    SelectedText {
        text: text.to_owned(),
        characters: u32::try_from(text.len()).expect("few"),
    }
}

/// "pha line" of "alpha line" selected and then "lpha": its start out, its
/// end in, and the whole of it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let mut app = MockApp::start(Api::Uia);
    app.apply("caret notes 2 10");
    let mut reader = Reader::new();
    let (subject, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let mut held = reader.keep(vec![caret(subject.clone())]);
    app.apply("caret notes 1 5");
    let mut read = reader.keep(pass(&|| subject.text(), &baseline(&held[0])));
    let part = |selected, part| SelectionChange {
        selected,
        text: text(part),
    };
    let expected = SelectionDifference::Changed {
        start: Order::Before,
        end: Order::Before,
        parts: vec![part(true, "l"), part(false, " line")],
        now: NewSelection::Text(text("lpha")),
    };
    let StepOutcome::Done(Done::CompareSelection(found)) = &read[1] else {
        panic!("{read:?}");
    };
    assert_eq!(found, &expected);
    reader.release_all(&mut [&mut read, &mut held, &mut kept]);
}

/// A control gone before the read has no caret, and nothing to compare; one
/// gone in the middle of it, between two of its texts, is not there.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    for goes in ["disconnect notes", "disconnect notes RangeGetText"] {
        let mut app = MockApp::start(Api::Uia);
        app.apply("caret notes 2 4");
        let mut reader = Reader::new();
        let (subject, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
        let mut held = reader.keep(vec![caret(subject.clone())]);
        app.apply("caret notes 1 5");
        app.apply(goes);
        let mut read = reader.keep(vec![
            Op::from(verbatim_protocol::peer::batch::Caret {
                subject: subject.text(),
                char_offset: false,
            }),
            pass(&|| subject.text(), &baseline(&held[0])).remove(1),
        ]);
        assert!(
            matches!(read[1], StepOutcome::NotThere(Missing::Object)),
            "{goes}: {read:?}"
        );
        let caret_gone = matches!(read[0], StepOutcome::Refused(StepRefusal::NoText));
        assert_eq!(caret_gone, goes == "disconnect notes", "{read:?}");
        reader.release_all(&mut [&mut read, &mut held, &mut kept]);
    }
}

/// A worker abandoned while the application holds a call answers once the
/// call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start(Api::Uia);
    let (held, outcome) = abandoned(&mut app, Child::Notes, |run, subject| {
        let steps = |number, steps| {
            Job::Steps(Run::new(
                request(number),
                None,
                batch(steps),
                TRACE,
                verbatim_extension_rules::built_in_window_rules(),
                verbatim_reader_rules::run::AnswerPrograms::default(),
            ))
        };
        let at = match run(steps(1, vec![caret(subject.clone())])) {
            Outcome::Ran(run) => run.finish(),
            other @ (Outcome::Own(_) | Outcome::Done | Outcome::Abandoned(_)) => {
                panic!("the caret's job gave {other:?}")
            }
        };
        steps(2, pass(&|| subject.text(), &baseline(&at[0])))
    });
    assert_eq!(held, "FragmentRoot");
    let Outcome::Abandoned(run) = outcome else {
        panic!("the pass's job gave {outcome:?}");
    };
    let answered = run.finish();
    assert!(answered.is_empty(), "no step is answered: {answered:?}");
}
