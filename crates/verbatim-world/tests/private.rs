//! What a recording is refused for.

use serde_json::{Value as Json, json};
use verbatim_world::{others, private, profile_owner, shell_texts};

const EXPLORER: &str = include_str!("worlds/explorer.jsonl");
const NOTEPAD: &str = include_str!("worlds/notepad.jsonl");

/// These lines after a header.
fn world(lines: &[Json]) -> String {
    let mut world = EXPLORER.lines().next().expect("a header").to_owned();
    for line in lines {
        world.push('\n');
        world.push_str(&line.to_string());
    }
    world
}

/// What is found in them.
fn found(lines: &[Json]) -> Vec<(usize, String)> {
    private(&world(lines), &["Jo Bloggs".to_owned()]).expect("the world loads")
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
    let clipboard = |t: u64, text: &str| json!({"clipboard": {"t": t, "text": {"is": text}}});
    let what = "clipboard text the scenario neither typed nor shows";
    assert_eq!(found(&[step.clone(), clipboard(9, "red")]), []);
    assert_eq!(found(&[step.clone(), clipboard(4, "red")]), one(3, what));
    assert_eq!(
        found(&[step.clone(), clipboard(9, "red\r\nblue")]),
        one(3, what)
    );
    let shown = json!({"text": {"t0": 7, "t1": 7, "element": "box", "model": "uia",
        "content": "blue plums", "runs": [], "selection": {"complete": false, "items": []},
        "caret": "unrecorded", "visible": {"complete": false, "items": []},
        "boundaries": {}, "end": "reachable", "embedded": {"complete": true, "items": []}}});
    assert_eq!(found(&[step, shown, clipboard(9, "red\r\nblue")]), []);
}

#[test]
fn a_persons_name_is_found_as_words_of_its_own() {
    let window = |text: &str| {
        json!({"window": {"t": 0, "hwnd": 7, "class": "a", "text": text,
        "style": 0, "exstyle": 0, "control_id": 0, "parent": null, "owner": null, "pid": 9,
        "tid": 9, "visible": true, "enabled": true, "rect": [0, 0, 0, 0], "hung": false,
        "uia_server_side": false, "ghost": null}})
    };
    assert_eq!(
        found(&[window("Mail, JO BLOGGS")]),
        one(2, "somebody's name")
    );
    assert_eq!(found(&[window("Banjo Bloggsworth")]), []);
}

#[test]
fn the_programs_beside_the_scenarios_are_named() {
    let mut lines = Vec::new();
    for (pid, name) in [(1, "notepad"), (2, "explorer"), (3, "mail"), (4, "quiet")] {
        lines.push(
            json!({"process": {"t": 0, "pid": pid, "created": 0, "event": "start",
            "image": format!(r"C:\{name}.exe"), "identity": name, "helper": "absent",
            "product": null, "version": null, "architecture": "x64"}}),
        );
        lines.push(json!({"window": {"t": 0, "hwnd": pid, "class": "a",
            "text": if name == "quiet" { "" } else { "a title" },
            "style": 0, "exstyle": 0, "control_id": 0, "parent": null, "owner": null,
            "pid": pid, "tid": 9, "visible": true, "enabled": true, "rect": [0, 0, 0, 0],
            "hung": false, "uia_server_side": false, "ghost": null}}));
    }
    lines.push(
        json!({"step": {"t": 5, "n": 1, "part": "setup", "action": "launch",
        "target": "Notepad.exe", "until": null}}),
    );
    let others = others(&world(&lines)).expect("the world loads");
    assert_eq!(others.into_iter().collect::<Vec<_>>(), ["mail.exe"]);
}

#[test]
fn the_desktops_and_the_taskbars_text_is_the_scenarios_or_windows_own() {
    let window = |hwnd: u32, class: &str, parent: Json, text: &str| {
        json!({"window": {"t": 0, "hwnd": hwnd, "class": class, "text": text,
        "style": 0, "exstyle": 0, "control_id": 0, "parent": parent, "owner": null, "pid": 9,
        "tid": 9, "visible": true, "enabled": true, "rect": [0, 0, 0, 0], "hung": false,
        "uia_server_side": false, "ghost": null}})
    };
    let element = |id: &str, parent: &str, runtime_id: Json, name: &str| {
        json!({"element": {"t0": 0, "t1": 0, "id": id, "runtime_id": runtime_id,
        "view": {"control": true, "content": true}, "raw_parent": {"is": parent},
        "raw_children": {"complete": true, "items": []}, "patterns": {},
        "props": {"Name": {"plain": {"text": name}, "ex": {"text": name}}}}})
    };
    let lines = [
        window(1, "#32769", Json::Null, ""),
        window(2, "Progman", json!(1), "Program Manager"),
        window(3, "SysListView32", json!(2), "a person's"),
        window(4, "Shell_TrayWnd", json!(1), ""),
        window(5, "Notepad", json!(1), "beside it"),
        element("icons", "top", json!([42, 3]), "Desktop"),
        element("icon", "icons", json!([7, 1]), "holiday"),
        element(
            "button",
            "taskbar",
            json!([42, 4, 1]),
            "Notes.exe - 1 running window",
        ),
        element("file", "icons", json!([7, 2]), "notes of mine"),
        element("inside", "window", json!([42, 5]), "a document"),
        json!({"process": {"t": 0, "pid": 1, "created": 0, "event": "start", "image": "notes.exe",
            "identity": "notes", "helper": "absent", "product": null, "version": null,
            "architecture": "x64"}}),
        json!({"step": {"t": 5, "n": 1, "part": "setup", "action": "launch",
            "target": "notes.exe", "until": null}}),
    ];
    let texts = shell_texts(&world(&lines)).expect("the world loads");
    let texts: Vec<_> = texts
        .iter()
        .map(|text| (text.line, text.text.as_str(), text.fixture))
        .collect();
    let expected = [
        (3, "Program Manager", true),
        (4, "a person's", false),
        (7, "Desktop", true),
        (8, "holiday", false),
        (9, "Notes.exe - 1 running window", true),
        (10, "notes of mine", false),
    ];
    assert_eq!(texts, expected);
    let what = "text of the desktop or the taskbar that the scenario did not put there";
    assert_eq!(
        found(&lines),
        [one(4, what), one(8, what), one(10, what)].concat()
    );
}

#[test]
fn the_worlds_written_by_hand_hold_nothing_private() {
    assert_eq!(private(EXPLORER, &[]), Ok(vec![]));
    assert_eq!(private(NOTEPAD, &[]), Ok(vec![]));
}
