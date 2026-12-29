//! `cargo xtask reload-rules [module]`: the rules of this repository's
//! `extensions/builtin`, or of one module there, tried in the Verbatim that
//! runs, without a build. They are copied into the `extensions/builtin` beside
//! its Core, a module deleted here deleted there, and Verbatim is asked to
//! reload them. What came of each module is printed, one fact a line.
//!
//! Nothing outside that folder is written, and nothing before the running
//! Verbatim has said that it speaks this build's control protocol.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;
use std::{fs, io, thread};

use verbatim_control::client::{Client, ok_or_error};
use verbatim_control::protocol::{
    Frame, ModuleReload, ReloadOf, ReloadOutcome, ReplyPayload, Request, RuleMessage,
};
use verbatim_rule_types::ModuleName;

#[path = "../../build-support/copied_folder.rs"]
mod copied_folder;

/// How long Verbatim is given to answer, its status and the reload together: a
/// reload can wait behind a read of an application that does not respond.
const ANSWER_LIMIT: Duration = Duration::from_secs(20);

/// Entry point for `cargo xtask reload-rules`.
pub(crate) fn run(args: &[String]) -> ExitCode {
    let of = match args {
        [] => ReloadOf::All,
        [name] => match ModuleName::new(name) {
            Some(name) => ReloadOf::Module(name),
            None => return failed(&format!("{name:?} can be no module's name")),
        },
        _ => return failed("it takes one module's name, or none for every module"),
    };
    let (answers, answer) = mpsc::channel();
    // The pipe's reads have no limit of their own. The thread ends with this
    // process if Verbatim never answers.
    thread::spawn(move || {
        let _ = answers.send(reload(of));
    });
    match answer.recv_timeout(ANSWER_LIMIT) {
        Ok(Ok((generation, modules))) => {
            for line in lines(generation, &modules) {
                println!("{line}");
            }
            if modules.iter().any(is_refused) {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Ok(Err(error)) => failed(&error.to_string()),
        // The thread's panic has said why.
        Err(RecvTimeoutError::Disconnected) => failed("the reload's thread ended unanswered"),
        Err(RecvTimeoutError::Timeout) => failed(&format!(
            "Verbatim did not answer within {} seconds; the reload may still be carried out",
            ANSWER_LIMIT.as_secs()
        )),
    }
}

fn failed(why: &str) -> ExitCode {
    eprintln!("xtask reload-rules: {why}");
    ExitCode::FAILURE
}

/// Copies the rules beside the Verbatim that runs and has it reload them: the
/// generation then in force, and what came of each module.
fn reload(of: ReloadOf<ModuleName>) -> io::Result<(u64, Vec<ModuleReload>)> {
    // Its error says that no Verbatim runs, or that one of another version does.
    let mut client = Client::connect_pipe()?;
    let frame = ok_or_error(client.request(Request::Status)?)?;
    let Frame::Reply {
        payload: ReplyPayload::Status(status),
        ..
    } = frame
    else {
        return Err(unexpected("Status", &frame));
    };
    let core = verbatim_win32::process::QueryHandle::open(status.pid.get())
        .and_then(|process| process.image())
        .map_err(io::Error::from_raw_os_error)?;
    let folder = Path::new(&core)
        .parent()
        .ok_or_else(|| io::Error::other(format!("{core} is in no folder")))?;
    copy(&builtin(), &folder.join("extensions"), &of)?;
    let of = match of {
        ReloadOf::All => ReloadOf::All,
        ReloadOf::Module(name) => ReloadOf::Module(name.as_str().to_owned()),
    };
    let frame = ok_or_error(client.request(Request::ReloadRules { of })?)?;
    let Frame::Reply {
        payload:
            ReplyPayload::RulesReloaded {
                generation,
                modules,
            },
        ..
    } = frame
    else {
        return Err(unexpected("ReloadRules", &frame));
    };
    Ok((generation, modules))
}

fn unexpected(request: &str, reply: &Frame) -> io::Error {
    io::Error::other(format!("unexpected reply to {request}: {reply:?}"))
}

/// This repository's built-in modules.
fn builtin() -> PathBuf {
    let xtask = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repository = xtask.parent().unwrap_or(xtask);
    repository.join("extensions").join("builtin")
}

/// Makes `builtin` in the folder `extensions` hold what `source` does, or, for
/// one module, that module's folder alone, named as `source` names it, or deleted
/// where `source` has none.
fn copy(source: &Path, extensions: &Path, of: &ReloadOf<ModuleName>) -> io::Result<()> {
    copied_folder::refuse_links(extensions)?;
    let copies = extensions.join("builtin");
    let ReloadOf::Module(module) = of else {
        return copied_folder::make_same(source, &copies);
    };
    let ours = folder_of(source, module)?;
    let copied = if copies.exists() {
        folder_of(&copies, module)?
    } else {
        None
    };
    match (ours, copied) {
        (Some(folder), copied) => {
            // The names can differ in case, which a copy made into the folder
            // there would leave.
            if let Some(copied) = copied.filter(|copied| *copied != folder) {
                fs::rename(copies.join(copied), copies.join(&folder))?;
            }
            copied_folder::make_same(&source.join(&folder), &copies.join(&folder))
        }
        (None, Some(copied)) => fs::remove_dir_all(copies.join(copied)),
        (None, None) => Ok(()),
    }
}

/// The name of `module`'s folder in `folder`, or none. It is an error where
/// `folder` cannot be read, or holds something else of that name, such as a
/// link: neither says that the module was deleted.
fn folder_of(folder: &Path, module: &ModuleName) -> io::Result<Option<String>> {
    let entries = fs::read_dir(folder)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", folder.display())))?;
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let is_it = ModuleName::new(&name).is_some_and(|name| name.is_same_folder(module));
        if !is_it {
            continue;
        }
        if !entry.file_type()?.is_dir() {
            let path = entry.path();
            let error = format!("{} is no folder, or is a link", path.display());
            return Err(io::Error::other(error));
        }
        return Ok(Some(name));
    }
    Ok(None)
}

const fn is_refused(module: &ModuleReload) -> bool {
    matches!(module.outcome, ReloadOutcome::Refused { .. })
}

/// The answer as lines: each module, with every message of its file below it.
fn lines(generation: u64, modules: &[ModuleReload]) -> Vec<String> {
    let mut lines = Vec::new();
    for ModuleReload { module, outcome } in modules {
        let (came, messages): (_, &[RuleMessage]) = match outcome {
            ReloadOutcome::Loaded {
                rule_count,
                warnings,
            } => (format!("loaded, rules: {rule_count}"), warnings),
            ReloadOutcome::Refused {
                refusals,
                old_still_runs: true,
            } => (
                "refused, the version before still runs".to_owned(),
                refusals,
            ),
            ReloadOutcome::Refused {
                refusals,
                old_still_runs: false,
            } => ("refused, and it does not run".to_owned(), refusals),
            ReloadOutcome::Removed => ("removed".to_owned(), &[]),
        };
        lines.push(format!("{module}: {came}"));
        for RuleMessage { rule, key, reason } in messages {
            let file = format!("extensions/builtin/{module}/module.toml");
            let key = Some(key).filter(|key| !key.is_empty());
            let parts = [Some(&file), rule.as_ref(), key, Some(reason)];
            let parts: Vec<&str> = parts.into_iter().flatten().map(String::as_str).collect();
            lines.push(format!("  {}", parts.join(": ")));
        }
    }
    lines.push(format!("rules in force: generation {generation}"));
    lines
}

#[cfg(test)]
mod tests {
    use verbatim_test_temp::{TempFolder, junction};

    use super::*;

    fn module(name: &str) -> ReloadOf<ModuleName> {
        ReloadOf::Module(ModuleName::new(name).expect("a module's name"))
    }

    /// Each folder of `folder` with its file's text, in order.
    fn held(folder: &Path) -> Vec<(String, String)> {
        let entries = fs::read_dir(folder).expect("list the folder");
        let mut held: Vec<_> = entries
            .map(|entry| {
                let entry = entry.expect("an entry");
                let text = fs::read_to_string(entry.path().join("module.toml"));
                let name = entry.file_name().into_string().expect("text");
                (name, text.expect("its rules"))
            })
            .collect();
        held.sort();
        held
    }

    fn put(folder: &Path, module: &str, text: &str) {
        let folder = folder.join(module);
        fs::create_dir_all(&folder).expect("make the folder");
        fs::write(folder.join("module.toml"), text).expect("write the rules");
    }

    /// One module's reload touches that module alone, by any case of its name;
    /// one of all makes the copy the same. A module deleted here is deleted
    /// there, and nothing beside the modules' folder changes.
    #[test]
    fn a_copy_is_of_the_module_named_or_of_all() {
        let temp = TempFolder::new("reload-rules");
        let source = temp.path().join("source");
        let extensions = temp.path().join("extensions");
        let copies = extensions.join("builtin");
        put(&extensions, "other", "kept");
        for (name, text) in [("Edited", "new"), ("Also edited", "new")] {
            put(&source, name, text);
            put(&copies, name, "old");
        }
        put(&copies, "Deleted", "old");
        let expect = |expected: &[(&str, &str)]| {
            let expected: Vec<_> = expected
                .iter()
                .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
                .collect();
            assert_eq!(held(&copies), expected);
        };
        copy(&source, &extensions, &module("edited")).expect("copied");
        expect(&[
            ("Also edited", "old"),
            ("Deleted", "old"),
            ("Edited", "new"),
        ]);
        copy(&source, &extensions, &module("deleted")).expect("deleted");
        expect(&[("Also edited", "old"), ("Edited", "new")]);
        copy(&source, &extensions, &module("nowhere")).expect("nothing to do");
        put(&copies, "Deleted", "old");
        copy(&source, &extensions, &ReloadOf::All).expect("copied");
        expect(&[("Also edited", "new"), ("Edited", "new")]);
        let other = extensions.join("other").join("module.toml");
        assert_eq!(fs::read_to_string(other).expect("still there"), "kept");
    }

    /// A module renamed by case alone is copied under its new name, which is the
    /// one said.
    #[test]
    fn a_module_named_is_copied_with_the_case_of_its_name() {
        let temp = TempFolder::new("reload-rules-case");
        let (source, extensions) = (temp.join("source"), temp.join("extensions"));
        let copies = extensions.join("builtin");
        put(&source, "excel", "new");
        put(&copies, "Excel", "old");
        copy(&source, &extensions, &module("Excel")).expect("copied");
        assert_eq!(held(&copies), [("excel".to_owned(), "new".to_owned())]);
    }

    /// Only a module that is not in the source is deleted from the copy: not one
    /// that is a link there, nor any where the source itself is missing.
    #[test]
    fn a_link_or_a_missing_source_deletes_nothing() {
        let temp = TempFolder::new("reload-rules-link");
        let (source, extensions) = (temp.join("source"), temp.join("extensions"));
        let copies = extensions.join("builtin");
        put(&copies, "Edited", "old");
        put(temp.path(), "elsewhere", "new");
        copy(&source, &extensions, &module("Edited")).expect_err("no source");
        fs::create_dir_all(&source).expect("make the source");
        junction(&source.join("Edited"), &temp.join("elsewhere"));
        copy(&source, &extensions, &module("edited")).expect_err("a link");
        assert_eq!(held(&copies), [("Edited".to_owned(), "old".to_owned())]);
    }

    /// Each refusal names its file, rule, key and reason; a mistake of the file
    /// itself has no rule, and one of its TOML no key either.
    #[test]
    fn every_message_is_a_line_with_its_file_rule_key_and_reason() {
        let message = |rule: Option<&str>, key: &str| RuleMessage {
            rule: rule.map(str::to_owned),
            key: key.to_owned(),
            reason: "why".to_owned(),
        };
        let modules = [
            ModuleReload {
                module: "Excel".to_owned(),
                outcome: ReloadOutcome::Refused {
                    refusals: vec![message(Some("rule \"x\""), "match.role"), message(None, "")],
                    old_still_runs: true,
                },
            },
            ModuleReload {
                module: "Word".to_owned(),
                outcome: ReloadOutcome::Loaded {
                    rule_count: 2,
                    warnings: vec![message(None, "format")],
                },
            },
            ModuleReload {
                module: "Old".to_owned(),
                outcome: ReloadOutcome::Removed,
            },
        ];
        assert_eq!(
            lines(4, &modules),
            [
                "Excel: refused, the version before still runs",
                "  extensions/builtin/Excel/module.toml: rule \"x\": match.role: why",
                "  extensions/builtin/Excel/module.toml: why",
                "Word: loaded, rules: 2",
                "  extensions/builtin/Word/module.toml: format: why",
                "Old: removed",
                "rules in force: generation 4",
            ]
        );
    }
}
