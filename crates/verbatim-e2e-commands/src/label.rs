//! The name of a folder a command makes, and clears, in a folder of its own.

use std::fs;
use std::path::{Path, PathBuf};

/// The names Windows keeps for devices, each with a digit after it or none.
const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "COM", "LPT"];

/// One plain name of a folder: ASCII letters, digits, `-`, `_` and, inside it,
/// `.`. So joined to a folder it names one directly in it: it holds no
/// separator, drive or `..`, and Windows takes no end off it and makes no
/// device of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label(String);

impl Label {
    /// `name`, when it is a plain one.
    pub fn new(name: &str) -> Result<Self, String> {
        let plain = |letter: char| letter.is_ascii_alphanumeric() || "-_.".contains(letter);
        let stem = name.split('.').next().unwrap_or_default();
        let device = stem
            .trim_end_matches(|letter: char| letter.is_ascii_digit())
            .to_ascii_uppercase();
        if name.is_empty()
            || !name.chars().all(plain)
            || name.starts_with('.')
            || name.ends_with('.')
            || DEVICES.contains(&device.as_str())
        {
            return Err(format!(
                "{name:?} is no label: a label is one folder's name, of letters, digits, '-', '_' and '.' inside it, and no name of a device"
            ));
        }
        Ok(Self(name.to_owned()))
    }

    /// The folder of this name in `parent`, made anew: what an earlier one held
    /// is deleted.
    pub fn made_anew(&self, parent: &Path) -> Result<PathBuf, String> {
        let folder = parent.join(&self.0);
        if folder.exists() {
            fs::remove_dir_all(&folder)
                .map_err(|error| format!("could not clear {}: {error}", folder.display()))?;
        }
        fs::create_dir_all(&folder)
            .map_err(|error| format!("could not create {}: {error}", folder.display()))?;
        Ok(folder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A label clears the folder of its name in the one given and nothing
    /// beside it.
    #[test]
    fn a_label_clears_its_own_folder_alone() {
        let root = verbatim_test_temp::TempFolder::new("xtask-label");
        for name in ["review_word-debug-1", "v1.2"] {
            fs::create_dir(root.join(name)).expect("a folder");
            fs::write(root.join(name).join("old"), "").expect("a file");
        }
        let label = Label::new("v1.2").expect("a label");
        let folder = label.made_anew(&root).expect("made");
        assert_eq!(folder, root.join("v1.2"));
        assert_eq!(fs::read_dir(&folder).expect("lists").count(), 0);
        assert!(root.join("review_word-debug-1").join("old").exists());
    }

    /// What would name a folder elsewhere, the parent itself or a device is no
    /// label.
    #[test]
    fn a_path_is_no_label() {
        for name in [
            "",
            ".",
            "..",
            r"..\..",
            "../x",
            r"C:\Users\me\Documents",
            "C:",
            r"\x",
            "a/b",
            "a:b",
            ".. ",
            "...",
            "x.",
            "x ",
            "nul",
            "NUL.txt",
            "com1",
            "a*",
            "a\0",
        ] {
            assert!(Label::new(name).is_err(), "{name:?}");
        }
    }
}
