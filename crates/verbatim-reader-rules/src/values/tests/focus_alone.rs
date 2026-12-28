//! What is asked of the focus alone: whether its text can be selected, and the
//! lines of a window whose caret blinks in it.

use verbatim_model::WindowHandle;
use verbatim_model::objects::{HeldIds, MsaaIds};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::{AppFailure, FailureCode, NodeRef, ReadSet};

use super::msaa_values::msaa;
use super::{WINDOW, element, facts, readings};
use crate::platform::{CallError, GoneBy, Value};
use crate::scripted::{Script, el, scripted};
use crate::values::{Object, Source, read, uia};

/// NVDA asks a text pattern what of its text can be selected
/// (`NVDAObjects/UIA/__init__.py` 1481 to 1491) only when the role does not
/// already make the text navigable, and catches no failure of it, which is
/// never taken for none. An element whose cache gives a text pattern that a
/// call no longer finds has no text to select.
#[test]
fn text_is_asked_for_its_selection_only_where_the_role_does_not_say() {
    const TEXT: i32 = 50020;
    const EDIT: i32 = 50004;
    const DOCUMENT: i32 = 50030;
    let of = |control_type, has_text| {
        element(&[
            (uia::HAS_TEXT, Value::Bool(has_text)),
            (uia::CONTROL_TYPE, Value::I4(control_type)),
        ])
    };
    let set = [PropertyId::TextCanBeSelected];
    for (supported, can_be) in [(0, false), (1, true), (2, true)] {
        let mut script = of(TEXT, true);
        script
            .world()
            .supported_selection(el("e"), Ok::<_, CallError>(Some(supported)));
        let read = readings(&mut script, &set);
        assert_eq!(read, [Ok(Some(PropertyValue::Flag(can_be)))]);
        assert_eq!(script.take_counts().uia, 2, "the pattern, and what it says");
    }
    for (control_type, has_text) in [(TEXT, false), (EDIT, true), (DOCUMENT, true)] {
        let mut script = of(control_type, has_text);
        assert_eq!(readings(&mut script, &set), [Ok(None)], "{control_type}");
        assert_eq!(script.take_counts().uia, 0, "{control_type}");
    }
    let mut script = of(TEXT, true);
    script
        .world()
        .supported_selection(el("e"), Ok::<_, CallError>(None));
    assert_eq!(readings(&mut script, &set), [Ok(None)]);
    let mut script = of(TEXT, true);
    let failed = CallError::Failed(AppFailure::TimedOut);
    script.world().supported_selection(el("e"), Err(failed));
    assert_eq!(readings(&mut script, &set), [Err(AppFailure::TimedOut)]);
}

/// NVDA gives its window's classes to an element that is a window alone
/// (`NVDAObjects/UIA/__init__.py` 1493 to 1506), so only such an element, which its
/// own text does not already make one that edits text, is asked the lines at its
/// thread's caret; what its text can be is asked once for both facts.
#[test]
fn only_an_element_that_is_a_window_is_asked_the_lines_at_the_caret() {
    use verbatim_windows_calls::api::msaa::IntegerMessage::LineCount;
    const PANE: i32 = 50033;
    const DOCUMENT: i32 = 50030;
    let thread = facts("", true).thread;
    let native = i32::try_from(WINDOW.get()).expect("a small handle");
    let of = |control_type, has_text, native| {
        element(&[
            (uia::HAS_TEXT, Value::Bool(has_text)),
            (uia::CONTROL_TYPE, Value::I4(control_type)),
            (uia::NATIVE_WINDOW, Value::I4(native)),
        ])
    };
    let caret = |script: &mut Script| {
        script
            .window(WINDOW, Some(facts("Drawn", true)))
            .blinking_caret(thread, Some(WINDOW))
            .message(WINDOW, LineCount, 0, 0, Ok::<_, CallError>(2));
    };
    let lines = || Ok(Some(PropertyValue::Count(2)));
    let set = [PropertyId::WindowLineCount];
    let mut script = of(PANE, false, native);
    caret(script.world());
    assert_eq!(readings(&mut script, &set), [lines()]);
    for (control_type, has_text, native) in [(PANE, false, 0), (DOCUMENT, true, native)] {
        let mut script = of(control_type, has_text, native);
        assert_eq!(readings(&mut script, &set), [Ok(None)], "{control_type}");
        assert!(script.world().done());
    }
    // Answered in the order of a set: what both APIs read first.
    let both = [PropertyId::WindowLineCount, PropertyId::TextCanBeSelected];
    for (supported, second) in [(0, lines()), (1, Ok(None))] {
        let mut script = of(PANE, true, native);
        (script.world()).supported_selection(el("e"), Ok::<_, CallError>(Some(supported)));
        if supported == 0 {
            caret(script.world());
        }
        let first = Ok(Some(PropertyValue::Flag(supported != 0)));
        assert_eq!(readings(&mut script, &both), [second, first]);
        assert!(script.world().done());
    }
    let mut script = of(PANE, true, native);
    let failed = CallError::Failed(AppFailure::TimedOut);
    script.world().supported_selection(el("e"), Err(failed));
    let failed = || Err(AppFailure::TimedOut);
    assert_eq!(readings(&mut script, &both), [failed(), failed()]);
}

/// NVDA asks a window's client object, in no class that edits text, how many
/// lines it has, once its thread's caret blinks in it
/// (`NVDAObjects/window/__init__.py` 138 to 148): none for any other object, class
/// or caret, no lines counted as 0, and a message that fails a failure.
#[test]
fn a_client_whose_caret_blinks_in_it_is_asked_its_lines() {
    use verbatim_windows_calls::api::msaa::IntegerMessage::LineCount;
    let thread = facts("", true).thread;
    let read = |ids: i32, class: &str, script: &dyn Fn(&mut Script)| {
        let event = MsaaIds {
            window: WINDOW,
            object: ids,
            child: 0,
        };
        let ids = HeldIds {
            event: Some(event.event_ids()),
            held_child: 0,
        };
        let mut platform = scripted();
        platform.world().object_ids(el("o"), ids);
        if ids.event.is_some_and(|ids| ids.object == -4) {
            for _ in 0..2 {
                (platform.world()).window(WINDOW, Some(facts(class, true)));
            }
        }
        script(platform.world());
        let read = msaa(&mut platform, &[PropertyId::WindowLineCount]);
        assert!(platform.world().done(), "every scripted call: {platform:?}");
        read
    };
    let caret_in = |at: Option<WindowHandle>, answer: Option<Result<i64, CallError>>| {
        read(-4, "Drawn", &move |script| {
            script.blinking_caret(thread, at);
            if let Some(answer) = answer {
                script.message(WINDOW, LineCount, 0, 0, answer);
            }
        })
    };
    let lines = |count| [Ok(Some(PropertyValue::Count(count)))];
    assert_eq!(caret_in(Some(WINDOW), Some(Ok(4))), lines(4));
    assert_eq!(caret_in(Some(WINDOW), Some(Ok(0))), lines(0));
    assert_eq!(caret_in(None, None), [Ok(None)]);
    let other = WindowHandle::of::<7777>();
    assert_eq!(caret_in(Some(other), None), [Ok(None)]);
    let code = FailureCode::try_from(-2_147_024_891).expect("a failure code");
    let failed = CallError::Failed(AppFailure::Code(code));
    assert_eq!(
        caret_in(Some(WINDOW), Some(Err(failed))),
        [Err(AppFailure::Code(code))]
    );
    for class in ["Edit", "RichEdit20W", "Scintilla", "ConsoleWindowClass"] {
        assert_eq!(read(-4, class, &|_| {}), [Ok(None)], "{class}");
    }
    // The window's own object takes no class of its window's.
    assert_eq!(read(0, "Drawn", &|_| {}), [Ok(None)]);
}

/// A client whose window goes during the read is gone, which is no window without
/// lines: at each of the two reads of the window's class, and as it is sent its
/// message.
#[test]
fn a_client_whose_window_goes_as_its_lines_are_asked_is_gone() {
    use verbatim_windows_calls::api::msaa::IntegerMessage::LineCount;
    let drawn = || Some(facts("Drawn", true));
    let at_its_message: &[Option<_>] = &[drawn(), drawn()];
    for windows in [&[None][..], &[drawn(), None], at_its_message] {
        let mut platform = scripted();
        let client = MsaaIds {
            window: WINDOW,
            object: -4,
            child: 0,
        };
        let ids = HeldIds {
            event: Some(client.event_ids()),
            held_child: 0,
        };
        platform.world().object_ids(el("o"), ids);
        for window in windows {
            platform.world().window(WINDOW, window.clone());
        }
        if windows.iter().all(Option::is_some) {
            let gone = Err::<i64, _>(CallError::Gone(GoneBy::Check));
            (platform.world())
                .blinking_caret(facts("", true).thread, Some(WINDOW))
                .message(WINDOW, LineCount, 0, 0, gone);
        }
        let object = Object::Msaa(platform.world().object_of(el("o")));
        let set = ReadSet::<NodeRef>::of(&[PropertyId::WindowLineCount]);
        let lines = read(&mut platform, WINDOW, Source::Object(&object, &set));
        assert!(matches!(lines, Err(CallError::Gone(_))), "{lines:?}");
        assert!(platform.world().done(), "every scripted call: {platform:?}");
    }
}
