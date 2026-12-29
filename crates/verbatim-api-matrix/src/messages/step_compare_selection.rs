//! `step CompareSelection` by window messages: the edit source's
//! `EM_GETSEL` before and after, on real edit controls.

use verbatim_model::{NewSelection, Order, SelectedText, SelectionChange, SelectionDifference};
use verbatim_protocol::peer::TextNodeRef;
use verbatim_protocol::peer::batch::{
    Before, Caret, CompareSelection, Done, Op, StepOutcome, StepPlace, Subject,
};
use verbatim_protocol::peer::reference::ReaderRef;

use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_reader_rules::run::Run;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Controls::EM_SETSEL;
use windows::Win32::UI::WindowsAndMessaging::SendMessageW;

use super::{TEXT, classic_edit, client, first, object};
use crate::common::{Child, Job, Outcome, Reader, TextBox, abandoned, baseline, batch, caret};

fn compare(subject: Subject<TextNodeRef>, before: Before, after: u8) -> Op {
    Op::from(CompareSelection {
        subject,
        before,
        after: StepPlace(after),
        whole: true,
    })
}

fn text(text: &str) -> SelectedText {
    SelectedText {
        text: text.to_owned(),
        characters: u32::try_from(text.len()).expect("few"),
    }
}

/// The offsets are compared, and each part is what its offsets hold now:
/// grown at its start and shrunk at its end; and the text replaced by a
/// shorter one under the held offsets, which stay where they were, as
/// NVDA's do.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let (mut app, edit) = classic_edit();
    let part = |selected, part| SelectionChange {
        selected,
        text: text(part),
    };
    let cases = [
        (
            vec!["caret notes 1 3"],
            Order::Before,
            vec![part(true, "i"), part(false, "st")],
            NewSelection::Text(text("ir")),
        ),
        (
            vec!["edit-text \"xFi\"", "caret notes 1 1"],
            Order::Before,
            vec![part(false, "i")],
            NewSelection::Nothing,
        ),
    ];
    for (changes, end, parts, now) in cases {
        app.apply(&format!(
            "edit-text {}",
            serde_json::to_string(TEXT).expect("a JSON string")
        ));
        app.apply("caret notes 2 5");
        let mut reader = Reader::new();
        let mut before = reader.keep(vec![client(edit), caret(first())]);
        for change in changes {
            app.apply(change);
        }
        let held = Before::Baseline(baseline(&before[1]));
        let mut read = reader.keep(vec![
            client(edit),
            caret(first()),
            compare(first(), held, 1),
        ]);
        let expected = SelectionDifference::Changed {
            start: Order::Before,
            end,
            parts,
            now,
        };
        let StepOutcome::Done(Done::CompareSelection(found)) = &read[2] else {
            panic!("{read:?}");
        };
        assert_eq!(found, &expected);
        reader.release_all(&mut [&mut before, &mut read]);
    }
}

/// An edit control whose window has gone, its process ended, is not there.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p verbatim-e2e`"]
fn gone() {
    let mut reader = Reader::new();
    let form = TextBox::start(TEXT);
    let mut kept = reader.keep(vec![client(form.edit()), caret(first())]);
    let edit = object(kept.first().expect("the read's outcome"));
    let held: ReaderRef<_> = baseline(&kept[1]);
    drop(form);
    let mut outcomes = reader.keep(vec![
        caret(Subject::<TextNodeRef>::from(&edit)),
        compare(Subject::from(&edit), Before::Baseline(held), 0),
    ]);
    assert!(
        matches!(outcomes[1], StepOutcome::NotThere(_)),
        "{outcomes:?}"
    );
    reader.release_all(&mut [&mut kept, &mut outcomes]);
}

/// A worker abandoned while the control holds the caret's `EM_GETSEL`
/// answers the caret once the send returns, and the comparison, whose
/// changed part needs the control's text, sends nothing for it and is not
/// answered.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
#[expect(unsafe_code, reason = "a message sent to the control is a raw call")]
fn hang() {
    let (mut app, edit) = classic_edit();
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
    let (held, outcome) = abandoned(&mut app, Child::Notes, |run, _| {
        let Outcome::Ran(kept) = run(steps(1, vec![client(edit), caret(first())])) else {
            panic!("the edit's object and caret were not read");
        };
        let kept = kept.finish();
        let window = HWND(std::ptr::with_exposed_provenance_mut(
            usize::try_from(edit.get()).expect("a handle"),
        ));
        // SAFETY: `EM_SETSEL` carries two offsets and no pointer.
        let _ = unsafe { SendMessageW(window, EM_SETSEL, Some(WPARAM(1)), Some(LPARAM(3))) };
        let edit = object(&kept[0]);
        let held = Before::Baseline(baseline(&kept[1]));
        let subject = || Subject::<TextNodeRef>::from(&edit);
        let caret = Op::from(Caret {
            subject: subject(),
            char_offset: false,
        });
        steps(2, vec![caret, compare(subject(), held, 0)])
    });
    assert_eq!(held, "EM_GETSEL");
    let Outcome::Abandoned(run) = outcome else {
        panic!("the comparison's job gave {outcome:?}");
    };
    let answered = run.finish();
    assert!(
        matches!(answered.as_slice(), [StepOutcome::Done(Done::Caret(_))]),
        "{answered:?}"
    );
}
