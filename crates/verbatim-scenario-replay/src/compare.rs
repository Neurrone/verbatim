//! `cargo xtask recording compare`: how what recordings say differs, for a person to
//! read. It judges no replay. What counts as said is the replay's own answer
//! ([`crate::recorded_speech`]), so when an utterance ended, or whether it was cut
//! off, is not compared. A recording that lost lines ([`crate::lost`]), or that lacks a log
//! or a log's end ([`not_whole`]), is like no other, since what it said there is not known.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use verbatim_recording::finalize::not_whole;
use verbatim_recording::load::Folder;
use verbatim_recording_db::{DATABASE, load, markers};
use verbatim_scenario::speech::{without_stage, without_token};

use crate::debugging::began;
use crate::heard::{Unheard, token};
use crate::judge::Judge;
use crate::recording::Recording;
use crate::report::{SHORT, said};

/// What is said, each with its milliseconds from the recording's start, as it is
/// compared, with each sound's whole hash, and as it is printed, with that short.
type Speech = Vec<(u64, String, String)>;

/// Compares the recording `old`, or those in it, with `new`'s of the same paths, and
/// writes what differs and a total into `out`; whether all are alike.
///
/// # Errors
///
/// A folder cannot be read, neither holds a recording, or `out` cannot be written.
pub fn compare(old: &Path, new: &Path, out: &mut dyn Write) -> io::Result<bool> {
    let (old, new) = (recordings(old)?, recordings(new)?);
    let names: BTreeSet<&PathBuf> = old.keys().chain(new.keys()).collect();
    if names.is_empty() {
        return Err(io::Error::other("neither holds a recording"));
    }
    let mut unlike = 0_usize;
    for name in &names {
        let differs = match (old.get(*name), new.get(*name)) {
            (Some(old), Some(new)) => speech(old)
                .and_then(|old| Ok(between(&old, &speech(new)?)))
                .unwrap_or_else(|error| vec![error]),
            (Some(_), None) => vec!["only the old side has it".to_owned()],
            (None, _) => vec!["only the new side has it".to_owned()],
        };
        if !differs.is_empty() {
            unlike = unlike.saturating_add(1);
            writeln!(out, "{}:\n  {}", name.display(), differs.join("\n  "))?;
        }
    }
    let (total, alike) = (names.len(), names.len().saturating_sub(unlike));
    writeln!(
        out,
        "Recordings compared: {total}. Alike: {alike}. Not: {unlike}."
    )?;
    Ok(unlike == 0)
}

/// The recording at `path`, or each one below it, by its path from there.
fn recordings(path: &Path) -> io::Result<BTreeMap<PathBuf, PathBuf>> {
    if path.is_file() {
        return Ok(BTreeMap::from([(DATABASE.into(), path.into())]));
    }
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let (name, at) = (PathBuf::from(entry.file_name()), entry.path());
        if at.is_dir() {
            let below = recordings(&at)?.into_iter();
            found.extend(below.map(|(path, at)| (name.join(path), at)));
        } else if at.ends_with(DATABASE) {
            found.insert(name, at);
        }
    }
    Ok(found)
}

/// What the recording at `path` says, as [`speech_in`] has it.
fn speech(path: &Path) -> Result<(Speech, Vec<String>), String> {
    let folder = load(path).map_err(|error| error.to_string())?;
    let token = match token(&markers(path).map_err(|error| error.to_string())?) {
        // No scenario made it.
        Err(Unheard::Unmarked) => None,
        token => Some(token.map_err(|error| error.to_string())?),
    };
    speech_in(folder, token.as_deref())
}

/// What the recording `folder` says, each Core's after the one before it, with its
/// run's `token` and the folder of its pages written as a snapshot has them; and what
/// it lost, as a replay lists it, and then each log that it does not hold whole.
fn speech_in(folder: Folder, token: Option<&str>) -> Result<(Speech, Vec<String>), String> {
    let start = began(&folder.logs);
    let not_whole = not_whole(&folder);
    let split = crate::parts::split(folder).map_err(|error| error.to_string())?;
    if let Some(coreless) = split.coreless.first() {
        return Err(coreless.to_string());
    }
    let (mut spoken, mut judge) = (Vec::new(), Judge::default());
    for part in split.parts {
        let processes = Recording::of(part).processes.into_iter().map(Rc::new);
        let processes: Vec<_> = processes.collect();
        crate::lost(&processes, &mut judge);
        spoken.extend(crate::recorded_speech(&processes, |_, _| true));
    }
    let speech = spoken.iter().filter_map(|(at, spoken)| {
        let text = |digits| {
            let said = without_stage(&said(spoken, digits)?);
            Some(token.map_or_else(|| said.clone(), |token| without_token(&said, token)))
        };
        let at = at.saturating_sub(start) / 1_000;
        Some((at, text(usize::MAX)?, text(SHORT)?))
    });
    let mut lost = judge.misses;
    lost.extend(not_whole.iter().map(ToString::to_string));
    Ok((speech.collect(), lost))
}

/// What keeps `old` and `new` from being alike: what either lost, since what was said
/// there is not known, then where they differ.
fn between(old: &(Speech, Vec<String>), new: &(Speech, Vec<String>)) -> Vec<String> {
    let lost = [("old", &old.1), ("new", &new.1)].into_iter();
    lost.flat_map(|(side, lost)| {
        lost.iter()
            .map(move |it| format!("the {side} recording is not whole: {it}"))
    })
    .chain(differences(&old.0, &new.0))
    .collect()
}

/// Where `old` and `new` differ, a line each, between the last they both say before
/// it and the next, which is the one that passes over the fewest.
fn differences(
    mut old: &[(u64, String, String)],
    mut new: &[(u64, String, String)],
) -> Vec<String> {
    let (mut lines, mut before) = (Vec::new(), None);
    loop {
        let meet = |(gone, come): &(usize, usize)| {
            let both = old.get(*gone).zip(new.get(*come));
            both.is_some_and(|((_, one, _), (_, other, _))| one == other)
        };
        let (gone, come) = (0..old.len().saturating_add(new.len()))
            .flat_map(|passed| (0..=passed).map(move |gone| (gone, passed.saturating_sub(gone))))
            .find(meet)
            .unwrap_or((old.len(), new.len()));
        let differs = (gone, come) != (0, 0);
        if differs {
            lines.extend(before.take());
        }
        for (side, only) in [("old", old.get(..gone)), ("new", new.get(..come))] {
            let only = only.into_iter().flatten();
            lines.extend(only.map(|(at, _, said)| format!("only {side}, at {at} ms: {said}")));
        }
        let Some(((at, _, said), (to, ..))) = old.get(gone).zip(new.get(come)) else {
            return lines;
        };
        let both = format!("both, at {at} ms and {to} ms: {said}");
        if differs {
            lines.push(both);
        } else {
            before = Some(both);
        }
        old = old.get(gone.saturating_add(1)..).unwrap_or_default();
        new = new.get(come.saturating_add(1)..).unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use verbatim_recording::finalize::{Recorded, finalize};
    use verbatim_recording::ids::LogId;
    use verbatim_recording::line::Exit;
    use verbatim_recording::memory::Memory;
    use verbatim_test_temp::TempFolder;

    use super::*;
    use crate::keep::committed;

    /// Two worktrees' recordings of one page are alike, each page's address being
    /// its worktree's.
    #[test]
    fn a_pages_address_is_the_same_from_every_worktree() {
        let Some(recording) = committed("editable_text/scenarios/address_bar") else {
            return;
        };
        let (said, _) = speech(&recording).unwrap();
        let addresses: Vec<_> = said
            .iter()
            .filter(|(_, whole, _)| whole.contains("file:///"))
            .collect();
        assert_ne!(addresses.len(), 0);
        for (_, whole, _) in addresses {
            assert!(whole.contains("file:///{stage}/"), "{whole}");
        }
    }

    #[test]
    fn a_recording_is_like_itself_alone_and_one_that_is_missing_differs() {
        let compared = |old: &Path, new: &Path| {
            let mut out = Vec::new();
            let alike = compare(old, new, &mut out).unwrap();
            (alike, String::from_utf8(out).unwrap())
        };
        let recordings = ["theme_sounds", "readers_crash"]
            .map(|name| committed(&format!("focus/scenarios/{name}")));
        let [Some(one), Some(other)] = recordings else {
            return;
        };
        let [one, other] = [&one, &other].map(|recording| recording.parent().unwrap());
        let scenarios = one.parent().unwrap();
        let same = "Recordings compared: 1. Alike: 1. Not: 0.\n";
        assert_eq!(compared(one, &one.join(DATABASE)), (true, same.to_owned()));

        let (alike, text) = compared(one, other);
        let title = r#" ms: the utterance "verbatim-e2e-theme_sounds-{run}.txt - Notepad""#;
        let shown = |line: &str| line.starts_with("  only old, at ") && line.ends_with(title);
        assert!(!alike && text.lines().any(shown), "{text}");

        let some = TempFolder::new("compare");
        std::fs::copy(one.join(DATABASE), some.path().join(DATABASE)).unwrap();
        let (alike, text) = compared(scenarios, some.path());
        assert!(
            !alike && text.contains("only the new side has it"),
            "{text}"
        );
        assert!(text.contains("only the old side has it"), "{text}");
    }

    #[test]
    fn a_recording_that_lost_lines_is_not_alike_and_says_so() {
        let id = LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        };
        // As sealing writes a log: a `cut` line where it is short.
        let sealed = |short: Option<&str>| {
            let logs = [(LogId::Guardian, None), (id, short)].map(|(id, short)| {
                let recorded = Recorded {
                    log: Memory::start(id).unwrap().log().unwrap(),
                    short: short.map(str::to_owned),
                };
                finalize(recorded, Exit::Unknown, 1).log
            });
            Folder { logs: logs.into() }
        };
        let (whole, mut headless) = (sealed(None), sealed(None));
        headless.logs.remove(0);
        let folders = [whole, sealed(Some("the disk was full")), headless];
        let [whole, cut, headless] = folders.map(|it| speech_in(it, None).unwrap());
        assert_eq!(between(&whole, &whole), Vec::<String>::new());
        let found = [between(&whole, &cut), between(&headless, &whole)];
        let said = [
            format!(
                "the new recording is not whole: {id} is cut before its process's end: the disk was full"
            ),
            "the old recording is not whole: it holds no log of guardian".to_owned(),
        ];
        assert_eq!(found, said.map(|it| vec![it]));
    }

    #[test]
    fn two_files_that_print_alike_still_differ() {
        let said = |hash: &str| [(0, hash.to_owned(), "5596b5fd".to_owned())];
        let found = differences(&said("5596b5fd01"), &said("5596b5fd02"));
        assert_eq!(found.len(), 2, "{found:?}");
    }

    #[test]
    fn a_difference_stands_between_what_both_say() {
        let speech = |all: &str| {
            let said = |(at, it): (u64, &str)| (at, it.to_owned(), it.to_owned());
            (0..).zip(all.split(' ')).map(said).collect::<Speech>()
        };
        let found = differences(&speech("a b c d e f"), &speech("a b x d e f g"));
        let shown = [
            "both, at 1 ms and 1 ms: b",
            "only old, at 2 ms: c",
            "only new, at 2 ms: x",
            "both, at 3 ms and 3 ms: d",
            "both, at 5 ms and 5 ms: f",
            "only new, at 6 ms: g",
        ];
        assert_eq!(found, shown);
    }
}
