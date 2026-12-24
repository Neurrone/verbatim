//! The `cargo xtask ci` check that every cached read of a UI Automation
//! element is `verbatim_uia::ById::cached`, which refuses an id its request
//! did not hold.
//!
//! `ById::element` hands out the raw element for its live calls, and the
//! `windows` crate lets any crate that may write unsafe code call that
//! element's own cached getters. A read of a property the request did not
//! hold makes UI Automation raise an error, which cost a quarter of a
//! processor in a terminal flood. So this check fails, outside comments and
//! strings, on an identifier starting `GetCached` and on a `.Cached` getter
//! such as `.CachedName(`, anywhere but `crates/verbatim-uia/src/by_id.rs`.
//! Every Rust file under `crates` and `xtask` is checked, tests included.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::waits::{collect_crate_files, collect_rust_files, strip_comments, strip_strings};

/// The one file that makes a cached read.
const BY_ID: &str = "crates/verbatim-uia/src/by_id.rs";

/// Runs the check from the workspace root `root`. Returns the findings as
/// the error.
pub fn check(root: &Path) -> Result<(), String> {
    let mut files = Vec::new();
    collect_crate_files(root, &mut files)?;
    collect_rust_files(&root.join("xtask"), &mut files)?;
    let mut report = String::new();
    for file in files {
        let path = file.strip_prefix(root).unwrap_or(&file);
        let path = path.to_string_lossy().replace('\\', "/");
        if path == BY_ID {
            continue;
        }
        let source =
            fs::read_to_string(&file).map_err(|error| format!("{}: {error}", file.display()))?;
        for (number, line) in (1..).zip(source.lines()) {
            if is_cached_read(&strip_strings(&strip_comments(line))) {
                let _ = writeln!(
                    report,
                    "  {path}:{number}: a cached read outside {BY_ID}, read by `ById::cached` instead: {}",
                    line.trim()
                );
            }
        }
    }
    if report.is_empty() {
        Ok(())
    } else {
        Err(report)
    }
}

/// Whether `code`, a line without its comments and strings, makes a raw
/// cached read.
fn is_cached_read(code: &str) -> bool {
    let word = |character: char| character.is_ascii_alphanumeric() || character == '_';
    let getter = code.split(".Cached").skip(1).any(|rest| {
        let name = rest.split(|character| !word(character)).next();
        name.is_some_and(|name| {
            name.starts_with(|first: char| first.is_ascii_uppercase())
                && rest
                    .strip_prefix(name)
                    .is_some_and(|end| end.starts_with('('))
        })
    });
    getter
        || code
            .split(|character| !word(character))
            .any(|name| name.starts_with("GetCached"))
}

#[cfg(test)]
mod tests {
    use super::is_cached_read;

    #[test]
    fn a_raw_cached_read_is_found_and_other_code_is_not() {
        for read in [
            "let name = unsafe { element.GetCachedPropertyValue(UIA_NamePropertyId) };",
            "element.GetCachedPatternAs::<IUnknown>(pattern)",
            "let name = unsafe { element.CachedName() };",
        ] {
            assert!(is_cached_read(read), "{read}");
        }
        for other in [
            "let name = filled.cached(NAME, false);",
            "let read: Result<VARIANT, CachedRead> = read;",
            "crate::Cached::new(element)",
            "element.CurrentName()",
        ] {
            assert!(!is_cached_read(other), "{other}");
        }
    }
}
