//! Which of rustc's incremental folders belong to the used units.
//!
//! rustc names the folder after the crate and its stable crate id, in base
//! 36, an id made from the metadata cargo gives each unit. Nothing cargo
//! writes has the id, but the unit's output does (rustc 1.101.0), which finds
//! each used unit's folder:
//!
//! - A library's metadata (`.rmeta`) holds the library's own id, as eight
//!   bytes, just after the position its header gives for its root.
//! - A program's or a dynamic library's debug information (`.pdb`) holds the
//!   id in the names of the crate's symbols: `Cs`, the id less two in base
//!   62, `_`, the name's length and the name (a crate root in Rust's v0
//!   mangling). It also names the libraries it links, one of which can have
//!   the crate's name, so the libraries' folders are taken out first.
//! - Clippy's output for a program or a test is empty. Its folder is one
//!   with a session that started while cargo last ran the unit: the
//!   session's name starts with its time, and cargo writes
//!   `invoked.timestamp` just before it starts rustc and the rest of the
//!   fingerprint after. Cargo runs one command at a time in a folder, so a
//!   unit of an earlier command does not fit; when more fit, all are kept.
//!
//! A folder is unused only when every used unit of a crate with its name was
//! matched to another one. When one was not, for any reason, a changed
//! format included, every folder left of that name may be its folder.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::{Used, entries};

/// The incremental folders told apart; one in neither set may be used.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Sorted {
    pub(super) used: BTreeSet<PathBuf>,
    pub(super) unused: BTreeSet<PathBuf>,
}

/// The incremental folders of one crate name, by stable crate id.
type Ids = BTreeMap<u64, PathBuf>;

/// Tells the folders of `incremental` apart by the `used` units.
pub(super) fn sort(incremental: &Path, used: &Used) -> io::Result<Sorted> {
    let mut crates: BTreeMap<String, Ids> = BTreeMap::new();
    for (path, data) in entries(incremental)? {
        let name = path.file_name().and_then(|name| name.to_str());
        if let Some((name, id)) = name.and_then(parse).filter(|_| data.is_dir()) {
            let ids = crates.entry(name.to_owned()).or_default();
            ids.insert(id, path.clone());
        }
    }
    let mut sorted = Sorted::default();
    for (name, ids) in crates {
        let units = used
            .iter()
            .filter(|(_, unit)| unit.as_deref() == Some(name.as_str()))
            .map(|(folder, _)| folder.as_path());
        let (matched, all) = of_crate(&name, &ids, units)?;
        for (id, path) in ids {
            if matched.contains(&id) {
                sorted.used.insert(path);
            } else if all {
                sorted.unused.insert(path);
            }
        }
    }
    Ok(sorted)
}

/// A folder's crate name and stable crate id, from its `name`.
fn parse(name: &str) -> Option<(&str, u64)> {
    let (name, id) = name.rsplit_once('-')?;
    // Thirteen digits, as many as the largest id has.
    (id.len() == 13)
        .then(|| u64::from_str_radix(id, 36).ok())
        .flatten()
        .map(|id| (name, id))
}

/// What a used unit's output says of its id.
enum Evidence {
    /// The start of its metadata's root.
    Metadata(Vec<u8>),
    /// The file with its symbols.
    Symbols(PathBuf),
    /// The microseconds since 1970 in which cargo ran the unit.
    Ran(RangeInclusive<u128>),
}

/// The ids of the crate `name`'s `ids` that its used `units` have, and
/// whether each unit was matched to one.
fn of_crate<'a>(
    name: &str,
    ids: &Ids,
    units: impl Iterator<Item = &'a Path>,
) -> io::Result<(BTreeSet<u64>, bool)> {
    let mut all = true;
    let mut matched = BTreeSet::new();
    let mut programs = Vec::new();
    let mut empty = Vec::new();
    for unit in units {
        match evidence(unit)? {
            Some(Evidence::Metadata(root)) => {
                let id = ids.keys().find(|id| {
                    root.windows(size_of::<u64>())
                        .any(|bytes| bytes == id.to_le_bytes())
                });
                matched.extend(id);
                all &= id.is_some();
            }
            Some(Evidence::Symbols(path)) => programs.push(path),
            Some(Evidence::Ran(times)) => empty.push(times),
            None => all = false,
        }
    }
    let left = |matched: &BTreeSet<u64>| -> BTreeSet<u64> {
        let ids = ids.keys().copied();
        ids.filter(|id| !matched.contains(id)).collect()
    };
    let candidates = left(&matched);
    for path in programs {
        let id = first_symbol(&path, name, &candidates)?;
        matched.extend(id);
        all &= id.is_some();
    }
    let candidates = left(&matched);
    for times in empty {
        let mut found = false;
        for id in &candidates {
            if sessions(&ids[id])?.iter().any(|time| times.contains(time)) {
                matched.insert(*id);
                found = true;
            }
        }
        all &= found;
    }
    Ok((matched, all))
}

/// The evidence in the unit's folder `unit`, or `None` when it has none that
/// can be read.
fn evidence(unit: &Path) -> io::Result<Option<Evidence>> {
    let files = entries(&unit.join("out"))?;
    let with = |extension: &str| {
        files
            .iter()
            .find(|(path, _)| path.extension().is_some_and(|found| found == extension))
    };
    if let Some((path, data)) = with("rmeta") {
        return if data.len() > 0 {
            Ok(root(&fs::read(path)?).map(Evidence::Metadata))
        } else {
            Ok(ran(unit)?.map(Evidence::Ran))
        };
    }
    Ok(with("pdb").map(|(path, _)| Evidence::Symbols(path.clone())))
}

/// The start of the root of a library's `metadata`: its header, extra file
/// name and stable crate id.
fn root(metadata: &[u8]) -> Option<Vec<u8>> {
    // `rust`, three zeros and the format's version, then the root's position.
    let position = metadata.strip_prefix(b"rust\0\0\0")?.get(1..9)?;
    let position = usize::try_from(u64::from_le_bytes(position.try_into().ok()?)).ok()?;
    let root = metadata.get(position..)?;
    Some(root[..root.len().min(256)].to_vec())
}

/// When cargo last ran the unit at `unit`.
fn ran(unit: &Path) -> io::Result<Option<RangeInclusive<u128>>> {
    let mut start = None;
    let mut end = 0;
    for (path, data) in entries(&unit.join("fingerprint"))? {
        let since = data.modified()?.duration_since(UNIX_EPOCH);
        let time = since.map_err(io::Error::other)?.as_micros();
        if path.ends_with("invoked.timestamp") {
            start = Some(time);
        }
        end = end.max(time);
    }
    Ok(start.map(|start| start..=end))
}

/// When each session in the incremental folder `folder` started, in
/// microseconds since 1970, from their names: `s-`, the time in base 36,
/// and more after a `-`.
fn sessions(folder: &Path) -> io::Result<Vec<u128>> {
    let sessions = entries(folder)?;
    let names = sessions
        .iter()
        .filter(|(_, data)| data.is_dir())
        .filter_map(|(path, _)| path.file_name()?.to_str()?.strip_prefix("s-"));
    Ok(names
        .filter_map(|name| u128::from_str_radix(name.split('-').next()?, 36).ok())
        .collect())
}

/// The first of `candidates` that the symbols in the file at `path` give as
/// the id of a crate called `name`. A crate's own symbols are near the
/// file's start, so little of it is read.
fn first_symbol(path: &Path, name: &str, candidates: &BTreeSet<u64>) -> io::Result<Option<u64>> {
    /// Longer than `Cs` and an id's eleven digits.
    const BEFORE: usize = 16;
    let suffix = format!("_{}{name}", name.len());
    let mut file = File::open(path)?;
    let mut bytes = Vec::new();
    loop {
        if file.by_ref().take(1 << 20).read_to_end(&mut bytes)? == 0 {
            return Ok(None);
        }
        // What is not text is replaced; a symbol is ASCII.
        let text = String::from_utf8_lossy(&bytes);
        for (end, _) in text.match_indices(&suffix) {
            let id = text[..end]
                .rfind("Cs")
                .filter(|start| end - start < BEFORE)
                .and_then(|start| base_62(&text[start + 2..end]));
            if let Some(id) = id.filter(|id| candidates.contains(id)) {
                return Ok(Some(id));
            }
        }
        // A symbol can lie across two reads.
        let keep = bytes.len().min(BEFORE + suffix.len());
        bytes.drain(..bytes.len() - keep);
    }
}

/// The id a symbol's `digits` give: digits, small letters, capitals, for the
/// id less two.
fn base_62(digits: &str) -> Option<u64> {
    let value = digits.bytes().try_fold(0_u64, |value, byte| {
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'z' => byte - b'a' + 10,
            b'A'..=b'Z' => byte - b'A' + 36,
            _ => return None,
        };
        value.checked_mul(62)?.checked_add(u64::from(digit))
    })?;
    value.checked_add(2)
}

#[cfg(test)]
mod tests;
