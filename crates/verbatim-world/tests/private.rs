//! What a recording is refused for.

use serde_json::{Value as Json, json};
use verbatim_world::{private, profile_owner};

const EXPLORER: &str = include_str!("worlds/explorer.jsonl");
const NOTEPAD: &str = include_str!("worlds/notepad.jsonl");

/// What is found in these lines after a header.
fn found(lines: &[Json]) -> Vec<(usize, String)> {
    let mut world = EXPLORER.lines().next().expect("a header").to_owned();
    for line in lines {
        world.push('\n');
        world.push_str(&line.to_string());
    }
    private(&world).expect("the world loads")
}

fn one(line: usize, what: &str) -> Vec<(usize, String)> {
    vec![(line, what.to_owned())]
}

#[test]
fn a_path_into_somebodys_profile_names_them() {
    for text in [
        r"C:\Users\someone\src",
        r"PS c:\users\someone>",
        "file:///C:/Users/someone/a.txt",
        "cd /c/Users/someone",
        r"\\server\Users\someone\a",
        r"C:\Users\user\a and C:\Users\someone\a",
    ] {
        assert_eq!(profile_owner(text), Some("someone"), "{text}");
    }
    for text in [
        r"C:\Users\user\src",
        r"C:\Users\Public",
        r"C:\Users\",
        r"C:\Users",
        "Users and Groups/Users",
        "Users/someone",
    ] {
        assert_eq!(profile_owner(text), None, "{text}");
    }
}

#[test]
fn a_path_is_found_in_a_fact_and_in_a_messages_buffer() {
    let path = r"C:\Users\someone\a";
    let wide: Vec<u8> = path.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let message = json!({"message": {"t": 0, "hwnd": 1, "msg": 13, "wparam": 99, "lparam": 0,
        "sent": null, "answer": 18, "buffer": wide}});
    let event = json!({"event": {"t": 0, "kind": {"uia": {"sender": "a", "patterns": {},
        "signal": {"event": "MenuOpened"},
        "cached": {"Name": {"plain": {"text": path}, "ex": {"text": path}}}}}}});
    let what = "a path into a profile folder".to_owned();
    assert_eq!(found(&[message, event]), [(2, what.clone()), (3, what)]);
}

#[test]
fn a_password_fields_text_is_found_and_its_dots_are_not() {
    let field = |value: &str| {
        json!({"element": {"t0": 0, "t1": 0, "id": "secret", "runtime_id": [1],
            "view": {"control": true, "content": true}, "raw_parent": "none",
            "raw_children": {"complete": true, "items": []}, "patterns": {}, "props": {
                "IsPassword": {"plain": {"bool": true}, "ex": {"bool": true}},
                "ValueValue": {"plain": {"text": value}, "ex": {"text": value}}}}})
    };
    let change = json!({"event": {"t": 0, "kind": {"uia": {"sender": "secret", "cached": {},
        "patterns": {}, "signal": {"property": {"name": "ValueValue",
        "value": {"text": "hunter2"}}}}}}});
    let what = "a password field's text".to_owned();
    assert_eq!(
        found(&[field("hunter2"), change.clone()]),
        [(2, what.clone()), (3, what.clone())]
    );
    assert_eq!(found(&[change, field("●●●")]), [(2, what)]);
    let msaa = |states: i32| {
        json!({"msaa": {"t0": 0, "t1": 0, "id": {"hwnd": 1, "object": -4, "child": 0},
            "parent": "none", "children": {"complete": true, "items": []}, "focus": "none",
            "props": {"role": {"i4": 42}, "states": {"i4": states}, "name": "empty",
                "value": {"text": "hunter2"}, "description": "empty", "help": "empty",
                "shortcut": "empty", "default_action": "empty", "location": "empty"}}})
    };
    assert_eq!(
        found(&[msaa(0x2000_0000)]),
        one(2, "a password field's text")
    );
    assert_eq!(found(&[msaa(0)]), []);
}

#[test]
fn clipboard_text_is_the_scenarios_own_only_once_typed() {
    let step = json!({"step": {"t": 5, "n": 1, "part": "body", "action": "type",
        "target": "a red fox", "until": "handled"}});
    let clipboard = |t: u64, text: &str| json!({"clipboard": {"t": t, "text": text}});
    let what = "clipboard text the scenario did not type";
    assert_eq!(found(&[step.clone(), clipboard(9, "red")]), []);
    assert_eq!(found(&[step.clone(), clipboard(4, "red")]), one(3, what));
    assert_eq!(found(&[step, clipboard(9, "red\r\nblue")]), one(3, what));
}

#[test]
fn the_worlds_written_by_hand_hold_nothing_private() {
    assert_eq!(private(EXPLORER), Ok(vec![]));
    assert_eq!(private(NOTEPAD), Ok(vec![]));
}
