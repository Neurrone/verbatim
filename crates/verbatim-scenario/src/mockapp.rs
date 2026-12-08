//! mockapp's fixtures as a scenario's `mockapp mode=<mode>` fixture opens
//! them (`docs/design/rewrite/scenarios.md`, "Fixtures and the desktop's
//! state"): a mode names one of mockapp's own fixture files, read once into
//! a tree with a focused element, and titled for each run.

use std::fmt;
use std::fs;
use std::path::Path;

use serde_json::Value;

/// mockapp's fixture files, from the repository's root.
pub const FIXTURES: &str = "crates/mockapp/tests/fixtures";

/// A mode's name: a fixture file's stem, of letters, digits and `_` alone,
/// so that it names a file in [`FIXTURES`] and nothing outside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mode(String);

impl Mode {
    /// The mode `written`, or why it is none.
    ///
    /// # Errors
    ///
    /// When `written` is empty or holds anything but letters, digits and
    /// `_`.
    pub fn parse(written: &str) -> Result<Self, String> {
        let valid = !written.is_empty()
            && written
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_');
        if valid {
            Ok(Self(written.to_owned()))
        } else {
            Err(format!(
                "{written:?} is no mockapp mode: a mode is a fixture's file name, of letters, digits and _"
            ))
        }
    }

    /// Its fixture file, from the repository's root.
    #[must_use]
    pub fn file(&self) -> String {
        format!("{FIXTURES}/{}.json", self.0)
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A mode's fixture, read: its text, and where in its tree the element
/// mockapp focuses first is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tree {
    /// The fixture's JSON, with `{title}` where the window's title goes.
    text: String,
    /// The child indices from the root to the first element, depth first,
    /// whose states hold `focused`; empty for the root.
    focus: Vec<usize>,
}

/// A fixture as one run opens it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Titled {
    /// The JSON mockapp reads.
    pub json: String,
    /// What the focused element is named in it, which a reader says as the
    /// window comes forward.
    pub focused: String,
}

impl Tree {
    /// Reads `mode`'s fixture under the repository's `root`.
    ///
    /// # Errors
    ///
    /// When the file cannot be read, is not a JSON object, or has no
    /// focused element with a name.
    pub fn load(root: &Path, mode: &Mode) -> Result<Self, String> {
        let file = mode.file();
        let text =
            fs::read_to_string(root.join(&file)).map_err(|error| format!("{file}: {error}"))?;
        Self::parse(text).map_err(|error| format!("{file}: {error}"))
    }

    fn parse(text: String) -> Result<Self, String> {
        let root: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
        if !root.is_object() {
            return Err("the fixture is no JSON object".to_owned());
        }
        let focus = focus_of(&root).ok_or("no element is focused")?;
        if element_at(&root, &focus)
            .and_then(|element| element["name"].as_str())
            .is_none()
        {
            return Err("the focused element has no name".to_owned());
        }
        Ok(Self { text, focus })
    }

    /// The fixture for a window titled `title`: every `{title}` replaced by
    /// it, and the root named it, with the focused element's name read
    /// after, since the root may be the focused element.
    ///
    /// # Errors
    ///
    /// When the title, put in the JSON as it is, makes it no JSON object or
    /// takes the focused element's name.
    pub fn titled(&self, title: &str) -> Result<Titled, String> {
        let root = titled(&self.text, title)?;
        let focused = element_at(&root, &self.focus)
            .and_then(|element| element["name"].as_str())
            .ok_or_else(|| format!("titled {title:?}, the focused element has no name"))?
            .to_owned();
        let json = serde_json::to_string_pretty(&root).map_err(|error| error.to_string())?;
        Ok(Titled { json, focused })
    }
}

/// `fixture`, mockapp's JSON, with every `{title}` replaced by `title` and
/// its root named `title`, the window's title.
///
/// # Errors
///
/// When `fixture` is not a JSON object.
pub fn titled(fixture: &str, title: &str) -> Result<Value, String> {
    let mut root: Value = serde_json::from_str(&fixture.replace("{title}", title))
        .map_err(|error| error.to_string())?;
    let object = root
        .as_object_mut()
        .ok_or("the fixture is no JSON object")?;
    object.insert("name".to_owned(), Value::from(title));
    Ok(root)
}

/// The path to the first element, depth first, whose states hold `focused`.
fn focus_of(element: &Value) -> Option<Vec<usize>> {
    let focused = element["states"]
        .as_array()
        .is_some_and(|states| states.iter().any(|state| state == "focused"));
    if focused {
        return Some(Vec::new());
    }
    element["children"]
        .as_array()?
        .iter()
        .enumerate()
        .find_map(|(index, child)| {
            let mut path = focus_of(child)?;
            path.insert(0, index);
            Some(path)
        })
}

/// The element at `path`, `None` where the fixture has none there.
fn element_at<'a>(root: &'a Value, path: &[usize]) -> Option<&'a Value> {
    path.iter()
        .try_fold(root, |element, index| element.get("children")?.get(*index))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_names_a_fixture_file_and_nothing_outside_the_folder() {
        let mode = Mode::parse("owned_dialog").unwrap();
        assert_eq!(
            mode.file(),
            "crates/mockapp/tests/fixtures/owned_dialog.json"
        );
        for written in ["", "../secrets", "a.json", "a b"] {
            assert!(Mode::parse(written).is_err(), "{written:?}");
        }
    }

    #[test]
    fn a_focused_child_keeps_its_name_when_titled() {
        let tree = Tree::parse(
            r#"{"name": "x", "children": [{"name": "a"}, {"name": "{title} b", "states": ["focused"]}]}"#
                .to_owned(),
        )
        .unwrap();
        let titled = tree.titled("Win").unwrap();
        assert_eq!(titled.focused, "Win b");
        let json = "{\n  \"children\": [\n    {\n      \"name\": \"a\"\n    },\n    {\n      \
                    \"name\": \"Win b\",\n      \"states\": [\n        \"focused\"\n      ]\n    }\n  \
                    ],\n  \"name\": \"Win\"\n}";
        assert_eq!(titled.json, json);
    }

    #[test]
    fn a_focused_root_is_named_by_the_title() {
        let tree = Tree::parse(
            r#"{"name": "Mockapp List", "states": ["focused"], "children": []}"#.to_owned(),
        )
        .unwrap();
        assert_eq!(
            tree.titled("verbatim-e2e-a-mx1").unwrap().focused,
            "verbatim-e2e-a-mx1"
        );
    }

    #[test]
    fn a_fixture_with_no_focused_element_is_refused() {
        assert_eq!(
            Tree::parse(r#"{"name": "x", "children": [{"name": "a"}]}"#.to_owned()),
            Err("no element is focused".to_owned())
        );
        assert_eq!(
            Tree::parse("[1]".to_owned()),
            Err("the fixture is no JSON object".to_owned())
        );
    }

    #[test]
    fn a_mode_with_no_fixture_file_is_refused() {
        let root = verbatim_test_temp::TempFolder::new("scenario-mockapp-missing");
        let error = Tree::load(&root, &Mode::parse("nothing_here").unwrap()).unwrap_err();
        // The rest is the system's message, in its language and with its
        // own error code, for the same missing file: no folder of fixtures
        // is there.
        let missing =
            fs::read_to_string(root.join("crates/mockapp/tests/fixtures/nothing_here.json"))
                .unwrap_err();
        assert_eq!(
            error,
            format!("crates/mockapp/tests/fixtures/nothing_here.json: {missing}")
        );
    }
}
