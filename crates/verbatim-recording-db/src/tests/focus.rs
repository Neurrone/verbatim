//! The focus events of a recording, in words.

use crate::print_focus;

use super::*;

/// A line of each kind says what the recording holds of it, in the order of time.
#[test]
fn each_kind_of_focus_event_is_told_in_order() {
    let scenarios = "../verbatim-core/src/features/focus/scenarios";
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(scenarios);
    let recording = path.join("notepad_keys").join(DATABASE);
    if !recording.exists() {
        eprintln!("not run: {}", super::order::AWAITING);
        return;
    }
    let mut out = Vec::new();
    print_focus(&[recording], &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    let mut before = 0;
    for line in text.lines().skip(1) {
        let (at, _) = line.split_once(" ms: ").unwrap();
        let at: u64 = at.parse().unwrap();
        assert!(before <= at, "{line} comes after {before}");
        before = at;
    }
    for (what, whose) in [
        (
            "foreground change, in Notepad.exe, process ",
            " of class Notepad, object -4, child 0",
        ),
        (
            "MSAA or IAccessible2 focus, in Notepad.exe, process ",
            " of class ComboBox, object -4, child 0",
        ),
        (
            r#"UI Automation focus, "Text editor", Document, in Notepad.exe, process "#,
            " of class RichEditD2DPT",
        ),
    ] {
        let told = |line: &str| line.contains(&format!(" ms: {what}")) && line.ends_with(whose);
        assert!(text.lines().any(told), "{what}{whose}: {text}");
    }
}
