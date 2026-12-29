//! The `messages` column: Windows' own window messages, which an edit
//! control's text is read by. `facts` pins how real edit controls answer
//! each message the edit source sends, which its steps' cells rest on; the
//! step modules run the edit source's steps through a worker, over
//! mockapp's classic edit control and the Windows Forms text box.

mod act_release_at_exit;
mod act_send_held_stroke;
mod facts;
mod read_name;
mod read_states;
mod step_caret;
mod step_compare_selection;
mod step_read_range;
mod step_read_text;

use verbatim_model::WindowHandle;
use verbatim_model::objects::MsaaIds;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::{Done, Earlier, Op, StepOutcome, StepPlace, Subject};
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::peer::reference::PlainWindow;
use verbatim_protocol::peer::{CoreRef, ReaderMsaaNodeRef, ReaderNodeRef, ReaderRef, TextNodeRef};
use verbatim_reader_rules::run::Run;

use crate::common::{
    CLIENT, Child, Job, MockApp, Outcome, Reached, batch, hung_after, property_after, read,
};

/// What a window is read as without its application, a hung one's or one in
/// front that no API reads: the property `id` from Windows alone.
pub(crate) fn plain(window: WindowHandle, id: PropertyId) -> Option<PropertyValue> {
    let window = Subject::<CoreRef<PlainWindow>>::plain(window);
    property_after(Vec::new(), window, id)
}

/// The text the steps' cells read: two lines, the second the last.
pub(crate) const TEXT: &str = "First\r\nSecond";

/// Edit window `edit`'s client object, by its event ids: the object the
/// edit source answers.
pub(crate) const fn edit_client(edit: WindowHandle) -> Reached {
    Reached::Object(MsaaIds {
        window: edit,
        object: CLIENT,
        child: 0,
    })
}

/// The read of edit window `edit`'s client object with no property.
pub(crate) fn client(edit: WindowHandle) -> Op {
    read(edit_client(edit), &[])
}

/// The object the batch's first step read, as a text step's subject.
pub(crate) fn first() -> Subject<TextNodeRef> {
    Subject::earlier(Earlier::fixture(StepPlace(0), None))
}

/// The plain MSAA object a read answered.
pub(crate) fn object(outcome: &StepOutcome) -> ReaderRef<verbatim_protocol::peer::PlainMsaaNode> {
    let StepOutcome::Done(Done::Read(read)) = outcome else {
        panic!("not a read's answer: {outcome:?}");
    };
    let ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Plain(object)) = &read.node else {
        panic!("not a plain MSAA object: {:?}", read.node);
    };
    object.clone()
}

/// mockapp's classic edit control, holding [`TEXT`].
pub(crate) fn classic_edit() -> (MockApp, WindowHandle) {
    let mut app = MockApp::start(crate::common::Api::Msaa);
    let edit = app.native("Edit");
    let text = serde_json::to_string(TEXT).expect("a JSON string");
    app.apply(&format!("edit-text {text}"));
    (app, edit)
}

/// What `op` on mockapp's classic edit control answers when the
/// application holds the first message the step sends, its object kept by
/// a job before: the message held, and the step's outcome, as
/// [`hung_after`] gives them.
pub(crate) fn held(op: impl Fn(Subject<TextNodeRef>) -> Op) -> (String, Option<StepOutcome>) {
    let (mut app, edit) = classic_edit();
    hung_after(&mut app, Child::Notes, |run, _| {
        let job = Job::Steps(Run::new(
            request(1),
            None,
            batch(vec![client(edit)]),
            TRACE,
            verbatim_extension_rules::built_in_window_rules(),
            verbatim_reader_rules::run::AnswerPrograms::default(),
        ));
        let Outcome::Ran(kept) = run(job) else {
            panic!("the edit's object was not read");
        };
        let kept = object(kept.finish().first().expect("the read's outcome"));
        (0..9).map(|_| op(Subject::from(&kept))).collect()
    })
}
