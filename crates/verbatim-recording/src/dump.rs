//! A dump's format (`docs/design/trace.md`, "4. Dumps"): its folder's
//! names, the record of what its writer observed, `dump.json`, and which
//! entries of a dumps folder a writer prunes. The writing is
//! `verbatim_process::recording::dump`'s.
//!
//! A dump is a folder, `<kind>-<UTC time>-<pid>-<n>-<reason>`, holding
//! [`DUMP_FILE`] and one [`ring_file`] per section, each the section's
//! image up to its ring's extent ([`crate::ring::Copied::used`]); each panicking input
//! it holds is a file beside it, [`input_file`], named after it, since
//! `load_folder` refuses an unknown name in a folder. A folder or a file
//! is written under its name and [`PART`], then renamed whole.

use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};

use crate::ids::LogId;

/// The record of a dump, in its folder.
pub const DUMP_FILE: &str = "dump.json";

/// The ending of an entry being written, renamed away once whole.
pub const PART: &str = ".part";

/// What joins a dump's name and the rest of a panicking input's file name.
pub const INPUT_INFIX: &str = "-panicking-input-";

/// How many dumps of one kind each writer keeps.
pub const KEPT: usize = 2;

/// The raw image of `log`'s section, in a dump's folder.
#[must_use]
pub fn ring_file(log: LogId) -> String {
    format!("{log}.ring")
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
/// folder, a panicking input beside it, or either while written; none
/// for an entry not of `prefix`'s kind, or a minidump's `.dmp`, which the
/// guardian prunes by its own filter.
#[must_use]
pub fn owner<'a>(entry: &'a str, prefix: &str) -> Option<&'a str> {
    let minidump = std::path::Path::new(entry)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("dmp"));
    if !entry.starts_with(prefix) || minidump {
        return None;
    }
    let whole = entry.strip_suffix(PART).unwrap_or(entry);
    Some(
        whole
            .split_once(INPUT_INFIX)
            .map_or(whole, |(dump, _)| dump),
    )
}

/// The process id a dump's name holds, after its kind's `prefix` and its
/// time.
#[must_use]
pub fn pid_of(dump: &str, prefix: &str) -> Option<u32> {
    dump.strip_prefix(prefix)?.split('-').nth(1)?.parse().ok()
}

/// The entries of a dumps folder, by name, that a writer of `prefix`'s
/// kind deletes before it writes one more: every entry of a written dump
/// older than the newest [`KEPT`] less one, whose names sort by time, and
/// every entry still being written ([`PART`]) but those of `busy`, the
/// writer's own process id when its other threads may be writing.
#[must_use]
pub fn stale<'a>(entries: &[&'a str], prefix: &str, busy: Option<u32>) -> Vec<&'a str> {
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
            owner(entry, prefix).is_some_and(|dump| {
                let written =
                    entry.ends_with(PART) && (busy.is_none() || pid_of(dump, prefix) != busy);
                written || old.contains(&dump)
            })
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
            input.clone(),
            format!("{input}.part"),
        ] {
            assert_eq!(owner(&entry, "trace-"), Some(dump), "{entry}");
        }
        assert_eq!(owner("core-1-2-crash.dmp", "core-"), None);
        assert_eq!(owner(dump, "core-"), None);
        assert_eq!(pid_of(dump, "trace-"), Some(40));
    }

    /// As many dumps as are kept and one being written by another process: the oldest
    /// dump goes, with its input, and the other's part; a part of the
    /// writer's own process stays.
    #[test]
    fn a_writer_keeps_its_newest_and_its_own_parts() {
        let names: Vec<String> = (0..KEPT).map(name).collect();
        let input = format!("{}{INPUT_INFIX}core-1-1-5.jsonl", names[0]);
        let other = "trace-20261221T000100.000Z-41-0-asked.part".to_owned();
        let own = "trace-20261221T000101.000Z-40-0-asked.part".to_owned();
        let dmp = "core-20261221T000000.000Z-40-crash.dmp".to_owned();
        let mut entries: Vec<&str> = names.iter().map(String::as_str).collect();
        entries.extend([input.as_str(), other.as_str(), own.as_str(), dmp.as_str()]);
        let mut stale = stale(&entries, "trace-", Some(40));
        stale.sort_unstable();
        assert_eq!(stale, [names[0].as_str(), input.as_str(), other.as_str()]);
    }

    /// With no busy writer every part goes.
    #[test]
    fn a_lone_writer_deletes_every_part() {
        let part = "core-20261221T000000.000Z-40-crash.part";
        assert_eq!(stale(&[part], "core-", None), [part]);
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
