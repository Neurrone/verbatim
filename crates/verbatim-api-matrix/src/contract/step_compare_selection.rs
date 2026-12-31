//! `step CompareSelection` as a remote program.

use verbatim_model::{NewSelection, Order, SelectedText, SelectionChange, SelectionDifference};
use verbatim_protocol::peer::batch::{
    Before, Caret, CompareSelection, Done, Op, StepOutcome, StepPlace, StepRefusal, Subject,
};
use verbatim_protocol::peer::reference::TextNodeRef;

use super::{check, check_changed};
use crate::common::{Api, MockApp, baseline, caret};

fn compare(subject: Subject<TextNodeRef>, before: Before, whole: bool) -> Op {
    Op::from(CompareSelection {
        subject,
        before,
        after: StepPlace(0),
        whole,
    })
}

fn difference(outcomes: &[StepOutcome]) -> &SelectionDifference {
    match outcomes.last() {
        Some(StepOutcome::Done(Done::CompareSelection(difference))) => difference,
        _ => panic!("{outcomes:?}"),
    }
}

fn text(text: &str, characters: u32) -> SelectedText {
    SelectedText {
        text: text.to_owned(),
        characters,
    }
}

/// What changes in `was`, with `old` selected, once `changes` are applied:
/// the caret and the comparison one program, and as the calls read it.
fn changed(
    app: &mut MockApp,
    was: &str,
    old: &str,
    changes: &[String],
    whole: bool,
) -> SelectionDifference {
    let was = serde_json::to_string(was).expect("a JSON string");
    app.apply(&format!("set-text notes {was}"));
    app.apply(&format!("caret notes {old}"));
    let outcomes = check_changed(
        app,
        |node| vec![caret(node())],
        changes,
        |node, before| {
            let held = Before::Baseline(baseline(&before[0]));
            vec![caret(node()), compare(node(), held, whole)]
        },
    );
    difference(&outcomes).clone()
}

/// Each way a selection of "alpha beta gamma" can change, and the text
/// deleted under a held one, as NVDA's rule says it
/// ([`SelectionChange`]); a long selection; and two carets of one batch.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn contract() {
    use Order::{After, Before, Same};
    const TEXT: &str = "alpha beta gamma";
    type Case = (
        &'static str,
        &'static str,
        [Order; 2],
        &'static [(bool, &'static str)],
    );
    let cases: [Case; 8] = [
        // Nothing selected, before or after.
        ("3 3", "4 4", [After, After], &[]),
        ("6 6", "6 8", [Same, After], &[(true, "be")]),
        ("6 8", "8 8", [After, Same], &[(false, "be")]),
        ("6 8", "5 8", [Before, Same], &[(true, " ")]),
        ("6 8", "6 7", [Same, Before], &[(false, "e")]),
        ("6 8", "7 8", [After, Same], &[(false, "b")]),
        ("6 8", "5 9", [Before, After], &[(true, " "), (true, "t")]),
        // Moved to a place apart.
        (
            "0 5",
            "6 10",
            [After, After],
            &[(true, "beta"), (false, "alpha")],
        ),
    ];
    let mut app = MockApp::start(Api::Uia);
    for (old, new, [start, end], parts) in cases {
        for whole in [false, true] {
            let found = changed(&mut app, TEXT, old, &[format!("caret notes {new}")], whole);
            let (from, to) = new.split_once(' ').expect("two offsets");
            let [from, to] = [from, to].map(|at| at.parse::<usize>().expect("an offset"));
            let now = if from == to {
                NewSelection::Nothing
            } else if whole {
                NewSelection::Text(text(
                    &TEXT[from..to],
                    u32::try_from(to - from).expect("few"),
                ))
            } else {
                NewSelection::NotAsked
            };
            let parts = parts.iter().map(|(selected, part)| SelectionChange {
                selected: *selected,
                text: text(part, u32::try_from(part.len()).expect("few")),
            });
            let expected = SelectionDifference::Changed {
                start,
                end,
                parts: parts.collect(),
                now,
            };
            assert_eq!(found, expected, "{old} to {new}, whole {whole}");
        }
    }
    for at in ["3 3", "6 8"] {
        let found = changed(&mut app, TEXT, at, &[], true);
        assert_eq!(found, SelectionDifference::Unchanged, "{at}");
    }
    // The held range is empty once its text is deleted, so no part is
    // unselected, as in Notepad and in WPF and XAML text boxes (their ranges
    // seen 2026-12-25).
    let deleted = ["set-text notes \"alpha \"", "caret notes 6"].map(str::to_owned);
    let found = changed(&mut app, TEXT, "6 16", &deleted, false);
    assert_eq!(found, SelectionDifference::Unchanged);
    let emptied = ["set-text notes \"\"", "caret notes 0"].map(str::to_owned);
    let found = changed(&mut app, TEXT, "6 16", &emptied, false);
    assert_eq!(found, SelectionDifference::Unchanged);
    long_selections(&mut app);
    // A second application waits for the first to end.
    drop(app);
    two_carets();
    not_compared();
}

/// A selection past what is spoken is read whole and counted, and one past
/// 4 KiB cut.
fn long_selections(app: &mut MockApp) {
    for length in [600, 5000] {
        let long = "x".repeat(length);
        let found = changed(
            app,
            &long,
            "0 0",
            &[format!("caret notes 0 {length}")],
            false,
        );
        let SelectionDifference::Changed { parts, .. } = found else {
            panic!("{found:?}");
        };
        let [part] = parts.as_slice() else {
            panic!("{parts:?}");
        };
        assert_eq!(part.text.characters, u32::try_from(length).expect("few"));
        assert_eq!(part.text.text.len(), length.min(4096));
    }
}

/// A held selection that the provider does not compare with the one now is an
/// answer of the program, as of the calls. Each caret is asked alone, since its
/// place in the text is a comparison with the text's start.
fn not_compared() {
    refused(MockApp::start_apart(), "");
    // The starts are compared, and the ends then not.
    refused(MockApp::start(Api::Uia), "fault notes ends_apart");
}

/// That the comparison of two carets is refused once `fault`, none if empty, is there.
fn refused(mut app: MockApp, fault: &str) {
    let alone = |subject| {
        Op::from(Caret {
            subject,
            char_offset: false,
        })
    };
    app.apply("caret notes 2 2");
    let changes: Vec<_> = [fault, "caret notes 7 7"]
        .into_iter()
        .filter(|change| !change.is_empty())
        .map(str::to_owned)
        .collect();
    let outcomes = check_changed(
        &mut app,
        |node| vec![alone(node())],
        &changes,
        |node, before| {
            let held = Before::Baseline(baseline(&before[0]));
            vec![alone(node()), compare(node(), held, false)]
        },
    );
    assert!(
        matches!(
            outcomes.last(),
            Some(StepOutcome::Refused(StepRefusal::OutsideText))
        ),
        "{outcomes:?}"
    );
}

/// Two carets read in one program are compared too.
fn two_carets() {
    let mut app = MockApp::start(Api::Uia);
    app.apply("caret notes 2 8");
    let outcomes = check(&app, |node| {
        vec![
            caret(node()),
            caret(node()),
            Op::from(CompareSelection {
                subject: node(),
                before: Before::SelectionOf(StepPlace(0)),
                after: StepPlace(1),
                whole: false,
            }),
        ]
    });
    assert_eq!(difference(&outcomes), &SelectionDifference::Unchanged);
}
