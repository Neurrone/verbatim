//! `read TextSummary` through MSAA: an edit control's client object's
//! text, read by its window messages, as NVDA's object speech reads an
//! `EditTextInfo` (`speech/speech.py` 905 to 921).

use verbatim_model::property::{PropertyId, PropertyValue, TextSummary};
use verbatim_protocol::peer::batch::{StepOutcome, Subject};
use verbatim_protocol::peer::{MsaaNodeRef, ReaderMsaaNodeRef};

use crate::common::{Api, Child, MockApp, Reader, TextBox, answer_alone, property, read, values};
use crate::messages::{TEXT, classic_edit, client, edit_client, object};

/// The line at the caret, the selection being empty.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let (mut app, edit) = classic_edit();
    app.apply("caret notes 8 8");
    let summary = values(&answer_alone(read(
        edit_client(edit),
        &[PropertyId::TextSummary],
    )));
    let line = TextSummary::Line("Second".to_owned());
    assert_eq!(
        summary,
        [Some(PropertyValue::TextSummary(line))],
        "{TEXT:?}"
    );
}

/// An object that is not an edit control's client object has none: the
/// fixture's slider.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let app = MockApp::start(Api::Msaa);
    assert_eq!(property(&app, Child::Level, PropertyId::TextSummary), None);
}

/// An edit control whose window has gone, its process ended, is not
/// there.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p verbatim-e2e`"]
fn gone() {
    let mut reader = Reader::new();
    let form = TextBox::start(TEXT);
    let mut kept = reader.keep(vec![client(form.edit())]);
    let edit = object(kept.first().expect("the read's outcome"));
    drop(form);
    let subject = Subject::<MsaaNodeRef>::from(&ReaderMsaaNodeRef::Plain(edit));
    let mut outcomes = reader.keep(vec![read(subject, &[PropertyId::TextSummary])]);
    assert!(
        matches!(outcomes.first(), Some(StepOutcome::NotThere(_))),
        "{outcomes:?}"
    );
    reader.release_all(&mut [&mut kept, &mut outcomes]);
}
