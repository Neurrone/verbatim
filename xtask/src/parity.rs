//! Each phase's parity with NVDA as one number, computed from its phase
//! file's NVDA entries under `docs/roadmap/`, by the rule
//! `docs/porting/port-list/readme.md` states ("A phase file's NVDA
//! entries"), which the port list's `phases.py` reads by too: which lines
//! are entries, which are done, and which are ruled not applicable. Parity
//! is the done entries in scope against all of them.
//!
//! The tool writes each phase file's `Parity:` line under `## Progress`
//! (`cargo xtask parity --write`), and `cargo xtask docs` fails where the line
//! is not the one the checklist gives, so that it cannot drift.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The phase files' folder, from the workspace root.
const FOLDER: &str = "docs/roadmap";

/// The heading the parity line sits under.
const PROGRESS: &str = "## Progress";

/// What starts the parity line.
const PREFIX: &str = "Parity:";

/// What writes the lines again.
const COMMAND: &str = "cargo xtask parity --write";

/// One phase file's NVDA items, counted.
#[derive(Debug, Default, PartialEq, Eq)]
struct Parity {
    /// Ticked items in scope.
    done: usize,
    /// Items in scope, ticked or not.
    in_scope: usize,
    /// Items ruled not applicable, outside the scope.
    not_applicable: usize,
}

/// `cargo xtask parity [--write]`: prints each phase's parity, and with
/// `--write` writes each phase file's parity line.
pub fn run(args: &[String]) -> ExitCode {
    let write = match args {
        [] => false,
        [flag] if flag == "--write" => true,
        _ => {
            eprintln!("usage: cargo xtask parity [--write]");
            return ExitCode::from(2);
        }
    };
    let root = crate::workspace_root();
    let result = phase_files(root).and_then(|files| {
        for file in files {
            let text = read(&file)?;
            let parity = count(&text).map_err(|problem| located(root, &file, &problem))?;
            println!("{}: {}", stem(&file), summary(&parity));
            if write {
                let written = with_line(&text, &line(&parity))
                    .map_err(|problem| located(root, &file, &problem))?;
                if written != text {
                    fs::write(&file, written)
                        .map_err(|error| format!("{}: {error}", file.display()))?;
                }
            }
        }
        Ok(())
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask parity: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The check `cargo xtask docs` runs: a violation for each phase file whose
/// parity line is missing or not the one its checklist gives.
pub fn check(root: &Path) -> Result<Vec<String>, String> {
    let mut violations = Vec::new();
    for file in phase_files(root)? {
        let text = read(&file)?;
        let problem = count(&text).and_then(|parity| {
            let wanted = line(&parity);
            match with_line(&text, &wanted)? {
                written if written == text => Ok(()),
                _ => Err(format!(
                    "its parity line is not \"{wanted}\", which its checklist gives: run {COMMAND}"
                )),
            }
        });
        if let Err(problem) = problem {
            violations.push(located(root, &file, &problem));
        }
    }
    Ok(violations)
}

/// Every phase file, in order.
fn phase_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let folder = root.join(FOLDER);
    let mut files: Vec<PathBuf> = fs::read_dir(&folder)
        .map_err(|error| format!("{}: {error}", folder.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "md"))
        .collect();
    files.sort();
    Ok(files)
}

fn read(file: &Path) -> Result<String, String> {
    fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))
}

fn stem(file: &Path) -> String {
    file.file_stem()
        .map_or_default(|stem| stem.to_string_lossy().into_owned())
}

/// `problem`, after the file's path from the workspace root.
fn located(root: &Path, file: &Path, problem: &str) -> String {
    let relative = file.strip_prefix(root).unwrap_or(file);
    format!(
        "{}: {problem}",
        relative.display().to_string().replace('\\', "/")
    )
}

/// The NVDA entries of a phase file's text, counted; or the first checklist
/// entry whose box is neither `[ ]` nor `[x]`, with its line.
fn count(text: &str) -> Result<Parity, String> {
    let mut parity = Parity::default();
    for (index, line) in text.lines().enumerate() {
        let Some(rest) = line.trim_start().strip_prefix("- ") else {
            continue;
        };
        let ticked = if let Some(boxed) = rest.strip_prefix('[') {
            match boxed.get(..2) {
                Some(" ]") => Some(false),
                Some("x]") => Some(true),
                _ if boxed.chars().nth(1) == Some(']') => {
                    return Err(format!(
                        "line {}: a checklist box is `[ ]` or `[x]`",
                        index + 1
                    ));
                }
                _ => None,
            }
        } else if rest.strip_prefix("**").is_some_and(|named| {
            ["`", "Dialog", "Menu item"]
                .iter()
                .any(|start| named.starts_with(start))
        }) {
            // A named entry has no box: none is done.
            Some(false)
        } else {
            None
        };
        let Some(ticked) = ticked else {
            continue;
        };
        if !cites_source(line) {
            continue;
        }
        if line.to_lowercase().contains("not applicable:") {
            parity.not_applicable += 1;
        } else {
            parity.in_scope += 1;
            parity.done += usize::from(ticked);
        }
    }
    Ok(parity)
}

/// Whether `line` cites a Python file of NVDA's source,
/// `nvda/source/<path>.py` or `.pyw`, a path being word characters, dots and
/// slashes.
fn cites_source(line: &str) -> bool {
    line.match_indices("nvda/source/").any(|(at, cited)| {
        let rest = &line[at + cited.len()..];
        let path: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '/'))
            .collect();
        // As a pattern would match it: a `.py` with something before it.
        path.match_indices(".py").any(|(end, _)| end > 0)
    })
}

/// The phase's parity line.
fn line(parity: &Parity) -> String {
    let mut line = format!(
        "{PREFIX} {} of {} NVDA items in scope done",
        parity.done, parity.in_scope
    );
    if parity.not_applicable > 0 {
        let _ = write!(
            line,
            ", with {} more ruled not applicable",
            parity.not_applicable
        );
    }
    line.push('.');
    line
}

/// The printed summary: the one number, and what it is of.
fn summary(parity: &Parity) -> String {
    if parity.in_scope == 0 {
        return "no NVDA items".to_owned();
    }
    // Whole percents of a count of items in the thousands at most.
    #[allow(clippy::cast_precision_loss)]
    let percent = parity.done as f64 * 100.0 / parity.in_scope as f64;
    format!(
        "{percent:.0}% ({} of {} NVDA items)",
        parity.done, parity.in_scope
    )
}

/// `text` with the first line starting [`PREFIX`] under [`PROGRESS`] replaced
/// by `wanted`; an error when the section or its line is missing.
fn with_line(text: &str, wanted: &str) -> Result<String, String> {
    let mut in_progress = false;
    let mut replaced = false;
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\r', '\n']);
        if bare.starts_with("## ") {
            in_progress = bare == PROGRESS;
        }
        if in_progress && !replaced && bare.starts_with(PREFIX) {
            out.push_str(wanted);
            out.push_str(&line[bare.len()..]);
            replaced = true;
        } else {
            out.push_str(line);
        }
    }
    if replaced {
        Ok(out)
    } else {
        Err(format!(
            "no line starting \"{PREFIX}\" under \"{PROGRESS}\""
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A phase file with `items` as its checklist and `parity` as its line.
    fn phase(items: &str, parity: &str) -> String {
        format!(
            "# A phase\n\n## NVDA's items\n\n{items}\n## Progress\n\n{parity}\n\nOut of scope: 0 rows.\n"
        )
    }

    #[test]
    fn a_ticked_item_is_done_and_an_unticked_one_is_in_scope() {
        let text = phase(
            "- [x] Command `a`. NVDA: `nvda/source/globalCommands.py:10`.\n\
             - [ ] Command `b`. NVDA: `nvda/source/globalCommands.py:20`.\n\
             - [ ] Verbatim's own work, citing nothing of NVDA's.\n",
            "",
        );
        let parity = count(&text).unwrap();
        assert_eq!(
            parity,
            Parity {
                done: 1,
                in_scope: 2,
                not_applicable: 0
            }
        );
        assert_eq!(line(&parity), "Parity: 1 of 2 NVDA items in scope done.");
        assert_eq!(summary(&parity), "50% (1 of 2 NVDA items)");
    }

    #[test]
    fn an_item_ruled_not_applicable_is_outside_the_scope() {
        let text = phase(
            "- [x] Provider `a`. NVDA: `nvda/source/a.py:1`. Not applicable: a test provider.\n\
             - [ ] Class `b`. `nvda/source/b.py:2`. not applicable: NVDA's own windows.\n\
             - [ ] Class `c`. `nvda/source/c.py:3`.\n",
            "",
        );
        let parity = count(&text).unwrap();
        assert_eq!(
            line(&parity),
            "Parity: 0 of 1 NVDA items in scope done, with 2 more ruled not applicable."
        );
    }

    #[test]
    fn named_entries_count_and_citations_of_no_python_file_do_not() {
        let text = phase(
            "- **Dialog `DonateRequestDialog`** `nvda/source/updateCheck.py:939`. Not applicable: NV Access's.
             - **Menu item \"Donate\"** `nvda/source/gui/__init__.py:737`.
             - **`event_show` on `Bar`**: shown. `nvda/source/NVDAObjects/IAccessible/__init__.py:2810`.
             - **Note**: not an entry, though it cites `nvda/source/a.py:1`.
             - [ ] Gestures. `nvda/source/locale/en/gestures.ini`.
             - [x] Measure the sink against `nvda/nvdaHelper/local/wasapi.cpp`.
             - [x] Command `a`. `nvda/source/globalCommands.pyw:3`.
",
            "",
        );
        assert_eq!(
            count(&text).unwrap(),
            Parity {
                done: 1,
                in_scope: 3,
                not_applicable: 1
            }
        );
    }

    #[test]
    fn a_stale_parity_line_is_a_violation_of_the_docs_check() {
        let root = verbatim_test_temp::TempFolder::new("xtask-parity-stale");
        let folder = root.join(FOLDER);
        fs::create_dir_all(&folder).unwrap();
        let items = "- [x] Command `a`. `nvda/source/globalCommands.py:10`.
";
        fs::write(
            folder.join("current.md"),
            phase(items, "Parity: 1 of 1 NVDA items in scope done."),
        )
        .unwrap();
        fs::write(
            folder.join("stale.md"),
            phase(items, "Parity: 0 of 1 NVDA items in scope done."),
        )
        .unwrap();
        assert_eq!(
            check(&root),
            Ok(vec![format!(
                "docs/roadmap/stale.md: its parity line is not \"Parity: 1 of 1 NVDA items in scope done.\", which its checklist gives: run {COMMAND}"
            )])
        );
    }

    #[test]
    fn a_phase_with_no_nvda_items_has_none_in_scope() {
        let text = phase("- [x] Verbatim's own.\n- [ ] Another.\n", "");
        let parity = count(&text).unwrap();
        assert_eq!(parity, Parity::default());
        assert_eq!(line(&parity), "Parity: 0 of 0 NVDA items in scope done.");
        assert_eq!(summary(&parity), "no NVDA items");
    }

    #[test]
    fn a_box_other_than_space_or_x_is_refused_with_its_line() {
        let text = phase("- [X] Command `a`. `nvda/source/a.py:1`.\n", "");
        assert_eq!(
            count(&text),
            Err("line 5: a checklist box is `[ ]` or `[x]`".to_owned())
        );
    }

    #[test]
    fn the_line_under_progress_is_written_and_nothing_else() {
        let text = phase(
            "Parity: an earlier line outside the section stays.\n",
            "Parity: 3 of 9 by hand.\r",
        );
        let written = with_line(&text, "Parity: 0 of 0 NVDA items in scope done.").unwrap();
        assert_eq!(
            written,
            phase(
                "Parity: an earlier line outside the section stays.\n",
                "Parity: 0 of 0 NVDA items in scope done.\r"
            )
        );
    }

    #[test]
    fn a_progress_section_with_no_parity_line_is_refused() {
        let text = phase("", "NVDA parity: 0 of 3.");
        assert_eq!(
            with_line(&text, "Parity: 0 of 0 NVDA items in scope done."),
            Err("no line starting \"Parity:\" under \"## Progress\"".to_owned())
        );
    }
}
