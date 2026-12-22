//! A dump's format (`docs/design/trace.md`, "4. Dumps"): its name
//! ([`DumpName`]), its folder's files' names, the record of what its writer observed, `dump.json`, and which
//! entries of a dumps folder a writer prunes. The writing is
//! `verbatim_process::recording::dump`'s.
//!
//! A dump is what was saved at one moment under one name: a folder of that name, a
//! minidump beside it ([`minidump_file`]), or both, which count as one
//! ([`stale`]). The folder holds [`DUMP_FILE`] and one [`ring_file`] per section, each the section's
//! image up to its ring's extent ([`crate::ring::Copied::used`]); each panicking input
//! it holds is a file beside it, [`input_file`], named after it, since
//! `load_folder` refuses an unknown name in a folder. A folder or a file
//! is written under its name and [`PART`], then renamed whole.

use std::fmt;
use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};

use crate::ids::LogId;

/// The record of a dump, in its folder.
pub const DUMP_FILE: &str = "dump.json";

/// The ending of an entry being written, renamed away once whole.
pub const PART: &str = ".part";

/// What joins a dump's name and the rest of a panicking input's file name.
pub const INPUT_INFIX: &str = "-panicking-input-";

/// The ending of a minidump's name after its dump's.
const MINIDUMP: &str = ".dmp";

/// How many dumps of one kind each writer keeps.
pub const KEPT: usize = 2;

/// The kind of a dump, by its writer, whose names start with its prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Core's shell's: `trace-`.
    Trace,
    /// The guardian's, of a dead Core's section, beside its minidump:
    /// `core-`.
    Core,
}

impl Kind {
    /// Every kind.
    pub const ALL: [Self; 2] = [Self::Trace, Self::Core];

    /// The prefix of its names.
    #[must_use]
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Trace => "trace-",
            Self::Core => "core-",
        }
    }
}

/// A dump's name in the dumps folder,
/// `<kind>-<UTC time>-<pid>-<n>-<reason>`, which sorts by time within its
/// kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DumpName<'a> {
    /// Its kind.
    pub kind: Kind,
    /// When it was written, in UTC, with no hyphen.
    pub time: &'a str,
    /// Its writer's process id, or for the guardian's the dead Core's.
    pub pid: u32,
    /// Its place among its writer's dumps.
    pub n: u64,
    /// Why it was made, which may hold hyphens.
    pub reason: &'a str,
}

impl<'a> DumpName<'a> {
    /// The parts of the dump's name `name`; none for any other name.
    #[must_use]
    pub fn parse(name: &'a str) -> Option<Self> {
        let (kind, rest) = Kind::ALL
            .into_iter()
            .find_map(|kind| Some((kind, name.strip_prefix(kind.prefix())?)))?;
        let mut fields = rest.splitn(4, '-');
        Some(Self {
            kind,
            time: fields.next()?,
            pid: fields.next()?.parse().ok()?,
            n: fields.next()?.parse().ok()?,
            reason: fields.next()?,
        })
    }
}

impl fmt::Display for DumpName<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            kind,
            time,
            pid,
            n,
            reason,
        } = self;
        write!(f, "{}{time}-{pid}-{n}-{reason}", kind.prefix())
    }
}

/// The raw image of `log`'s section, in a dump's folder.
#[must_use]
pub fn ring_file(log: LogId) -> String {
    format!("{log}.ring")
}

/// The minidump of the dump `dump`, beside its folder.
#[must_use]
pub fn minidump_file(dump: &str) -> String {
    format!("{dump}{MINIDUMP}")
}

/// The file beside the dump `dump` holding the input of `log`'s panic on
/// line `panic`.
#[must_use]
pub fn input_file(dump: &str, log: LogId, panic: NonZeroU64) -> String {
    format!("{dump}{INPUT_INFIX}{log}-{panic}.jsonl")
}

/// What a dump's writer observed, written as [`DUMP_FILE`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DumpRecord {
    /// Each section, in the order copied.
    pub sections: Vec<SectionRecord>,
}

impl DumpRecord {
    /// The record [`DUMP_FILE`] holds.
    ///
    /// # Errors
    ///
    /// The text is not a dump's record.
    pub fn parse(text: &[u8]) -> Result<Self, String> {
        serde_json::from_slice(text).map_err(|error| format!("no dump's record: {error}"))
    }
}

/// One section of a dump.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionRecord {
    /// The log its ring holds, from the writer's own records.
    pub log: LogId,
    /// Whether its process had ended before the copy.
    pub ended: bool,
    /// Its copy.
    pub copy: CopyRecord,
}

/// What became of a section's copy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CopyRecord {
    /// Copied into its [`ring_file`].
    Copied {
        /// The run's clock, in microseconds, read just before the copy
        /// loaded `written`: a bound on the lines a live section holds.
        clock_us: u64,
        /// `written`, as the copy loaded it.
        written: u64,
        /// `reserved`, as the copy loaded it after its words.
        reserved: u64,
        /// Each panic slot not empty, and any the copy could not read.
        slots: Vec<SlotRecord>,
    },
    /// Not copied, and why: no ring file.
    Failed {
        /// Why.
        why: String,
    },
}

/// A panic slot of a copied section, or why its slots were not read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SlotRecord {
    /// Its input was written beside the dump.
    Written {
        /// The slot's index.
        slot: usize,
        /// The `panic` line's number.
        panic: NonZeroU64,
        /// The input line's number.
        input: NonZeroU64,
        /// The file's name.
        file: String,
    },
    /// It holds no input to write, or its file could not be written.
    Unwritten {
        /// The slot's index.
        slot: usize,
        /// The `panic` line's number.
        panic: NonZeroU64,
        /// The input line's number.
        input: NonZeroU64,
        /// Why.
        why: Unwritten,
    },
    /// It was being written, or written again, during the copy.
    Torn {
        /// The slot's index.
        slot: usize,
    },
    /// It holds a word no writer writes; the slots after it are not read.
    Rejected {
        /// The slot's index.
        slot: usize,
        /// Why.
        why: String,
    },
    /// The copy's header is not a begun ring's, so no slot was read.
    Unread {
        /// Why.
        why: String,
    },
}

/// Why a held slot's input has no file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unwritten {
    /// Its frame had been overwritten before the panic.
    Overwritten,
    /// It was longer than a slot.
    TooLong,
    /// It was in no ring frame.
    NotInRing,
    /// Its file could not be written.
    Failed(String),
}

/// The dump an entry of a dumps folder belongs to, by its name: a dump's
/// folder, its minidump or a panicking input beside it, or any of them while
/// written; none for an entry not of `prefix`'s kind.
#[must_use]
pub fn owner<'a>(entry: &'a str, prefix: &str) -> Option<&'a str> {
    if !entry.starts_with(prefix) {
        return None;
    }
    let whole = entry.strip_suffix(PART).unwrap_or(entry);
    Some(match whole.split_once(INPUT_INFIX) {
        Some((dump, _)) => dump,
        None => whole.strip_suffix(MINIDUMP).unwrap_or(whole),
    })
}

/// The entries of a dumps folder, by name, that a writer of `prefix`'s
/// kind deletes before it writes one more: every entry of a written dump
/// older than the newest [`KEPT`] less one, whose names sort by time, and
/// every part ([`PART`]), which a writer that ended midway left, since a
/// kind's one writer writes one dump at a time.
#[must_use]
pub fn stale<'a>(entries: &[&'a str], prefix: &str) -> Vec<&'a str> {
    let mut dumps: Vec<&str> = entries
        .iter()
        .filter(|entry| !entry.ends_with(PART))
        .filter_map(|entry| owner(entry, prefix))
        .collect();
    dumps.sort_unstable();
    dumps.dedup();
    let old = dumps
        .get(..dumps.len().saturating_sub(KEPT.saturating_sub(1)))
        .unwrap_or_default();
    entries
        .iter()
        .copied()
        .filter(|entry| {
            owner(entry, prefix).is_some_and(|dump| entry.ends_with(PART) || old.contains(&dump))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use super::*;

    fn name(n: usize) -> String {
        format!("trace-20261221T0000{n:02}.000Z-40-0-asked")
    }

    /// A dump's name of either kind reads back as it was written, whatever
    /// hyphens its reason holds, and an entry that is no dump's does not.
    #[test]
    fn a_dumps_name_reads_back() {
        for kind in Kind::ALL {
            for reason in ["asked", "ended-by-core"] {
                let name = DumpName {
                    kind,
                    time: "20261221T000000.000Z",
                    pid: 40,
                    n: 3,
                    reason,
                };
                let written = name.to_string();
                assert_eq!(DumpName::parse(&written), Some(name), "{written}");
                assert!(written.starts_with(kind.prefix()), "{written}");
            }
        }
        for other in ["notes.txt", "trace-20261221T000000.000Z-40-0", "core-1-1-2"] {
            assert_eq!(DumpName::parse(other), None, "{other}");
        }
    }

    #[test]
    fn an_entry_belongs_to_its_dump_by_name() {
        let dump = "trace-20261221T000000.000Z-40-0-asked";
        let log = LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        };
        let input = input_file(dump, log, NonZeroU64::MIN);
        assert_eq!(
            input,
            "trace-20261221T000000.000Z-40-0-asked-panicking-input-core-1-1-1.jsonl"
        );
        for entry in [
            dump.to_owned(),
            format!("{dump}.part"),
            minidump_file(dump),
            format!("{dump}.dmp.part"),
            input.clone(),
            format!("{input}.part"),
        ] {
            assert_eq!(owner(&entry, "trace-"), Some(dump), "{entry}");
        }
        assert_eq!(owner(dump, "core-"), None);
    }

    /// Each dump's minidump, folder and panicking input count as one dump
    /// and go together: with as many dumps as are kept, each of all three,
    /// the oldest's three go, and the newer's three and a dump of another
    /// kind stay.
    #[test]
    fn a_dumps_entries_count_as_one_and_go_together() {
        let entries_of = |n| {
            let dump = name(n);
            let input = format!("{dump}{INPUT_INFIX}core-1-1-5.jsonl");
            [dump.clone(), minidump_file(&dump), input]
        };
        let names: Vec<String> = (0..KEPT).flat_map(entries_of).collect();
        let mut entries: Vec<&str> = names.iter().map(String::as_str).collect();
        entries.push("core-20261220T000000.000Z-40-0-crash.dmp");
        let mut stale = stale(&entries, "trace-");
        stale.sort_unstable();
        let mut oldest = entries_of(0);
        oldest.sort_unstable();
        assert_eq!(stale, oldest);
    }

    /// A dump of a minidump alone and one of a folder alone each count as
    /// one.
    #[test]
    fn a_dump_of_either_alone_counts_as_one() {
        let minidump = minidump_file(&name(0));
        let folder = name(1);
        let kept = [minidump.as_str(), folder.as_str()];
        assert_eq!(kept.len(), KEPT);
        assert_eq!(stale(&kept, "trace-"), [minidump.as_str()]);
    }

    /// Every part of its kind goes, whichever process left it, and counts
    /// towards no dump kept.
    #[test]
    fn a_writer_deletes_every_part_of_its_kind() {
        let kept = name(9);
        let parts = [
            "trace-20261221T000100.000Z-41-0-asked.part",
            "trace-20261221T000101.000Z-40-0-crashed.dmp.part",
        ];
        let other = "core-20261221T000000.000Z-40-0-crash.part";
        assert_eq!(
            stale(&[kept.as_str(), parts[0], parts[1], other], "trace-"),
            parts
        );
    }

    #[test]
    fn a_record_reads_back() {
        let record = DumpRecord {
            sections: vec![SectionRecord {
                log: LogId::Guardian,
                ended: true,
                copy: CopyRecord::Copied {
                    clock_us: 7,
                    written: 64,
                    reserved: 64,
                    slots: vec![SlotRecord::Unwritten {
                        slot: 0,
                        panic: NonZeroU64::new(9).unwrap(),
                        input: NonZeroU64::new(8).unwrap(),
                        why: Unwritten::Overwritten,
                    }],
                },
            }],
        };
        let text = serde_json::to_vec(&record).unwrap();
        assert_eq!(DumpRecord::parse(&text).unwrap(), record);
    }
}
