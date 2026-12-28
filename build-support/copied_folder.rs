//! Makes a folder a copy of another. Included with `#[path]` by the build
//! script of `verbatim-core-shell`, which puts folders beside the executables
//! (`beside.rs`), and by `verbatim-e2e`, which stages them and runs the tests
//! here.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

/// Makes `copy` the same as `source`: replaces only files whose contents
/// differ, so that a Verbatim that reads the copy meanwhile never finds one
/// missing, and removes what `source` lacks, since Core would load a module
/// that no longer ships. Names are compared with their case, which is part of
/// a module's name.
///
/// # Errors
///
/// As [`refuse_links`], before anything is changed; or a read, a write or a
/// removal failed.
pub fn make_same(source: &Path, copy: &Path) -> io::Result<()> {
    refuse_links(copy)?;
    fill(source, copy)
}

/// Refuses a `copy` that is a link, or that holds one at any depth: to write or
/// remove through it would change files that are no copy.
///
/// # Errors
///
/// It names the link and says what to do; or the copy cannot be looked at.
pub fn refuse_links(copy: &Path) -> io::Result<()> {
    let data = match fs::symlink_metadata(copy) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        data => data.map_err(|error| naming(copy, &error))?,
    };
    // A junction is one too.
    if data.is_symlink() {
        return Err(io::Error::other(format!(
            "{} is a link, and nothing is copied or removed through one: remove the link itself, \
             not what it leads to, and a copy is put in its place",
            copy.display()
        )));
    }
    if data.is_dir() {
        for entry in fs::read_dir(copy).map_err(|error| naming(copy, &error))? {
            refuse_links(&entry?.path())?;
        }
    }
    Ok(())
}

/// [`make_same`], for a `copy` that holds no link.
fn fill(source: &Path, copy: &Path) -> io::Result<()> {
    // Each name as the listing gives it, and whether it is a folder's. To ask
    // for a path instead would find a name of another case.
    let mut wanted = BTreeMap::new();
    for entry in fs::read_dir(source).map_err(|error| naming(source, &error))? {
        let entry = entry?;
        wanted.insert(entry.file_name(), entry.file_type()?.is_dir());
    }
    fs::create_dir_all(copy).map_err(|error| naming(copy, &error))?;
    for entry in fs::read_dir(copy).map_err(|error| naming(copy, &error))? {
        let entry = entry?;
        let is_folder = entry.file_type()?.is_dir();
        if wanted.get(&entry.file_name()) == Some(&is_folder) {
            continue;
        }
        let path = entry.path();
        let removed = if is_folder {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        };
        removed.map_err(|error| naming(&path, &error))?;
    }
    for (name, is_folder) in wanted {
        let from = source.join(&name);
        let to = copy.join(&name);
        if is_folder {
            fill(&from, &to)?;
            continue;
        }
        let contents = fs::read(&from).map_err(|error| naming(&from, &error))?;
        if fs::read(&to).ok().as_ref() != Some(&contents) {
            fs::write(&to, contents).map_err(|error| naming(&to, &error))?;
        }
    }
    Ok(())
}

/// `error` with the path it is about, as when a process that still runs from
/// the copy holds a file.
fn naming(path: &Path, error: &io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use verbatim_test_temp::{TempFolder, junction};

    /// Writes `text` to `file`, making its folder.
    fn put(file: &Path, text: &str) {
        fs::create_dir_all(file.parent().expect("a folder")).expect("make the folder");
        fs::write(file, text).expect("write the file");
    }

    /// The paths in `folder` at any depth, as the listings give them.
    fn held(folder: &Path) -> Vec<String> {
        let mut paths = Vec::new();
        for entry in fs::read_dir(folder).expect("list the folder") {
            let entry = entry.expect("an entry");
            let name = entry.file_name().into_string().expect("text");
            if entry.file_type().expect("its kind").is_dir() {
                let inside = held(&entry.path());
                paths.extend(inside.iter().map(|path| format!("{name}/{path}")));
            }
            paths.push(name);
        }
        paths.sort();
        paths
    }

    /// Windows finds a name in any case, and a module's name is said as its
    /// folder is written.
    #[test]
    fn what_was_renamed_by_case_alone_has_its_new_name() {
        let temp = TempFolder::new("copied-folder-case");
        let (source, copy) = (temp.join("source"), temp.join("copy"));
        put(&source.join("excel/module.toml"), "same");
        put(&copy.join("Excel/Module.toml"), "same");
        put(&copy.join("Removed/module.toml"), "old");
        // A file where the source has a folder, and a folder for a file.
        put(&source.join("readme.md/a"), "a");
        put(&copy.join("readme.md"), "old");
        put(&source.join("b"), "b");
        put(&copy.join("b/old"), "old");
        make_same(&source, &copy).expect("copies");
        assert_eq!(held(&copy), held(&source));
        assert_eq!(fs::read_to_string(copy.join("b")).expect("the file"), "b");
    }

    /// Nothing behind a link is written or removed, whether the copy is the
    /// link, or a folder in it that the source has or lacks; and the rest of
    /// the copy is left as it was.
    #[test]
    fn a_link_in_the_copy_is_refused_and_nothing_behind_it_changes() {
        let temp = TempFolder::new("copied-folder-link");
        let source = temp.join("source");
        put(&source.join("builtin/Word/module.toml"), "new");
        let elsewhere = temp.join("elsewhere");
        put(&elsewhere.join("mine.toml"), "mine");
        put(&elsewhere.join("builtin/Mine/module.toml"), "mine");
        let before = held(&elsewhere);
        for (number, link) in ["", "builtin", "Old", r"Old\deeper"]
            .into_iter()
            .enumerate()
        {
            let copy = temp.join(format!("copy-{number}"));
            let link = if link.is_empty() {
                copy.clone()
            } else {
                put(&copy.join("stale"), "stale");
                copy.join(link)
            };
            fs::create_dir_all(link.parent().expect("a folder")).expect("make it");
            junction(&link, &elsewhere);
            let error = make_same(&source, &copy).expect_err("a link is refused");
            let named = format!("{} is a link", link.display());
            assert!(error.to_string().starts_with(&named), "{error}");
            assert_eq!(held(&elsewhere), before);
            assert!(link == copy || copy.join("stale").is_file());
            // The folder is removed only when no link is left in it.
            fs::remove_dir(&link).expect("remove the link");
            make_same(&source, &copy).expect("a copy takes its place");
            assert_eq!(held(&copy), held(&source));
        }
        assert_eq!(held(&elsewhere), before);
    }

    /// A source that is not there leaves the copy as it was.
    #[test]
    fn a_missing_source_empties_no_copy() {
        let temp = TempFolder::new("copied-folder-missing");
        let copy = temp.join("copy");
        put(&copy.join("a"), "a");
        let error = make_same(&temp.join("source"), &copy).expect_err("no source");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(held(&copy), ["a"]);
    }
}
