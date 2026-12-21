//! The one dump function (`docs/design/trace.md`, "4. Dumps", and
//! `docs/design/crash-dumps.md`, "6. The dump and the trace as one"). A
//! dump is everything a parent saves at one moment: the minidump of a child
//! that crashed or hung, and whole sections of processes it traced, its own
//! or its children's, copied into one folder of their raw images and what it
//! observed, with each panicking input its copies hold beside the folder.
//!
//! In the dumps folder all of it has one name, counts once and is deleted
//! together; the format, the names' parse and the pruning are
//! [`verbatim_recording::dump`]'s. In a recorded run the minidump alone goes
//! into the recording's folder, never counted or deleted
//! ([`verbatim_recording::extra`]). Everything is written as a part and
//! renamed once it is whole. The dying process writes nothing: its section
//! outlives it and its parent copies it.
//!
//! A dump is written on its process's one dump thread
//! ([`crate::crash::DumpWriter`]).

use std::fs::File;
use std::io::{self, BufWriter, Write as _};
use std::path::{Path, PathBuf};

use verbatim_log::{self as log, Category};
use verbatim_recording::dump::{
    CopyRecord, DUMP_FILE, DumpRecord, PART, SectionRecord, SlotRecord, Unwritten, input_file,
    minidump_file, ring_file, stale,
};
use verbatim_recording::ids::LogId;
use verbatim_recording::ring::{Copied, Input, Slot, copy, parse_slots};
use verbatim_win32::segment::rename_new;

use super::trace::Traced;
use crate::crash::{Minidump, MinidumpError};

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
    /// The prefix of its names.
    #[must_use]
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Trace => "trace-",
            Self::Core => "core-",
        }
    }
}

/// Where a parent's dumps go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    /// The dumps folder, which keeps the newest dumps of each kind.
    Dumps(PathBuf),
    /// The folder of the run's recording, which holds the trace already and
    /// takes the minidump alone.
    Recording(PathBuf),
}

/// What a dump's name in the dumps folder says of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Named {
    /// Its kind.
    pub kind: Kind,
    /// The writer's own process, or for the guardian the dead Core's.
    pub pid: u32,
    /// Why a dump with no minidump is made; a minidump's own reason names
    /// any other.
    pub reason: &'static str,
}

/// A section to copy, and whether its process had ended before the copy.
#[derive(Clone, Debug)]
pub struct ToCopy {
    /// The section.
    pub traced: Traced,
    /// Whether its process had ended.
    pub ended: bool,
}

/// A dump to write, which holds something to write.
#[derive(Debug)]
pub struct Dump(Contents);

/// A dump's contents, by where they go.
#[derive(Debug)]
enum Contents {
    /// Into the dumps folder: a minidump, sections or both.
    Kept {
        folder: PathBuf,
        named: Named,
        minidump: Option<Minidump>,
        sections: Vec<ToCopy>,
    },
    /// Into the recording's folder, under the minidump's own name.
    Recorded { folder: PathBuf, minidump: Minidump },
}

impl Dump {
    /// The dump of `minidump` and `sections` for `to`, `named` where it goes
    /// into the dumps folder: none when there is nothing to write there. A
    /// recorded run's processes have no sections, since their logs are their
    /// traces; one given is a defect, and is not dumped.
    #[must_use]
    pub fn of(
        to: &Destination,
        named: Named,
        minidump: Option<Minidump>,
        sections: Vec<ToCopy>,
    ) -> Option<Self> {
        match to {
            Destination::Dumps(folder) => (minidump.is_some() || !sections.is_empty()).then(|| {
                Self(Contents::Kept {
                    folder: folder.clone(),
                    named,
                    minidump,
                    sections,
                })
            }),
            Destination::Recording(folder) => {
                if !sections.is_empty() {
                    log::defect!(
                        Category::Recording,
                        sections = sections.len(),
                        reason = named.reason,
                        "a recorded run has a trace beside its logs; the trace is not dumped"
                    );
                }
                minidump.map(|minidump| {
                    Self(Contents::Recorded {
                        folder: folder.clone(),
                        minidump,
                    })
                })
            }
        }
    }
}

/// What became of each part a dump had.
#[derive(Debug)]
pub struct Written {
    /// The minidump's file, or why it could not be written.
    pub minidump: Option<io::Result<PathBuf>>,
    /// The folder of the sections, or why it could not be written.
    pub trace: Option<io::Result<PathBuf>>,
}

/// Writes `dump`, its writer's `n`th, whose count keeps the names of any
/// two dumps of one writer apart, however close in time. Neither the
/// minidump's failure nor the trace's stops the other.
///
/// In the dumps folder its name is `<kind>-<UTC time>-<pid>-<n>-<reason>`,
/// which sorts by time, and the older dumps of its kind are pruned first,
/// once, to make room for it. The minidump is written first, so that its
/// snapshot is freed before the sections are copied.
pub(crate) fn write(dump: Dump, n: u64) -> Written {
    let (folder, named, minidump, sections) = match dump.0 {
        Contents::Recorded { folder, minidump } => {
            let path = folder.join(minidump.name.to_string());
            return Written {
                minidump: Some(write_minidump(&path, minidump)),
                trace: None,
            };
        }
        Contents::Kept {
            folder,
            named,
            minidump,
            sections,
        } => (folder, named, minidump, sections),
    };
    if let Err(error) = std::fs::create_dir_all(&folder) {
        let failed = || {
            Err(io::Error::new(
                error.kind(),
                format!("the dumps folder could not be made: {error}"),
            ))
        };
        return Written {
            minidump: minidump.map(|minidump| {
                // Its snapshot is waited for within its bound, not by a drop.
                drop(minidump.stacks.resolve());
                failed()
            }),
            trace: (!sections.is_empty()).then(failed),
        };
    }
    prune(&folder, named.kind);
    let reason = minidump
        .as_ref()
        .map_or(named.reason, |minidump| minidump.name.reason().word());
    let name = format!(
        "{}{}-{}-{n}-{reason}",
        named.kind.prefix(),
        utc_now(),
        named.pid
    );
    Written {
        minidump: minidump
            .map(|minidump| write_minidump(&folder.join(minidump_file(&name)), minidump)),
        trace: (!sections.is_empty()).then(|| {
            write_sections(&folder, &name, &sections)
                .map_err(|error| failed_at(&folder.join(&name), &error))
        }),
    }
}

/// `error`, as the failure to write `path`.
fn failed_at(path: &Path, error: &io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

/// Takes `minidump`'s snapshot, waiting for one still coming, writes it to
/// `path` as a part, renamed once it is whole, and
/// frees its snapshot. The record's exception is at an address the crashed
/// process wrote; where the dump fails with it, it is written again without,
/// since the snapshot's stacks are whole, unless its clone has ended. A part that stays says that a dump
/// was lost.
fn write_minidump(path: &Path, minidump: Minidump) -> io::Result<PathBuf> {
    let (snapshot, record) = minidump
        .stacks
        .resolve()
        .map_err(|error| failed_at(path, &error))?;
    let part = part_of(path);
    let exception = record.and_then(|record| record.exception());
    let written = match snapshot.write_dump(&part, exception) {
        Err(MinidumpError::Failed(error)) if exception.is_some() => {
            log::warning!(
                Category::Processes,
                %error, ?exception,
                "a minidump could not be written with its exception; it is written without"
            );
            snapshot.write_dump(&part, None)
        }
        written => written,
    };
    written
        .map_err(io::Error::from)
        .and_then(|()| rename_new(&part, path))
        .map_err(|error| failed_at(path, &error))?;
    Ok(path.to_owned())
}

/// Copies `sections` and writes them as the dump `name` in `folder`: each
/// panicking input beside the folder as a part, then the folder as a part,
/// renamed whole, then each input's part renamed whole, so a dump that fails
/// leaves only parts, which the next pruning deletes. Gives the folder's
/// path.
///
/// # Errors
///
/// The folder's part, a ring's file or the record could not be written, or
/// the part could not be renamed. A section that cannot be mapped is noted
/// in the record, and an input that cannot be written in its slot's note;
/// neither fails the dump. An input's part that cannot be renamed once the
/// folder is whole is logged, and left to the pruning.
///
/// Its first and last lines in the log say when it began and how long the
/// copying of memory and the writing of files each took, so a dump that is
/// slow, or never done, shows which step it was in: the minidump, before the
/// first line, or the disk.
fn write_sections(folder: &Path, name: &str, sections: &[ToCopy]) -> io::Result<PathBuf> {
    let began_us = crate::clock::now_us();
    let mut copying_us = 0_u64;
    log::info!(
        Category::Recording,
        name,
        sections = sections.len(),
        "a dump's sections are being written"
    );
    let part = folder.join(format!("{name}{PART}"));
    std::fs::create_dir(&part)?;
    let mut record = DumpRecord {
        sections: Vec::with_capacity(sections.len()),
    };
    let mut inputs = Vec::new();
    for section in sections {
        let copy = match copy_section(&section.traced, &part) {
            Ok((clock_us, copied, (written, reserved), took_us)) => {
                copying_us = copying_us.saturating_add(took_us);
                CopyRecord::Copied {
                    clock_us,
                    written,
                    reserved,
                    slots: write_inputs((folder, name), section.traced.log(), &copied, &mut inputs),
                }
            }
            Err(why) => CopyRecord::Failed { why },
        };
        record.sections.push(SectionRecord {
            log: section.traced.log(),
            ended: section.ended,
            copy,
        });
    }
    let text = serde_json::to_vec_pretty(&record).map_err(io::Error::other)?;
    std::fs::write(part.join(DUMP_FILE), text)?;
    let whole = folder.join(name);
    rename_new(&part, &whole)?;
    for input in inputs {
        if let Err(error) = rename_new(&part_of(&input), &input) {
            log::warning!(
                Category::Recording,
                %error, path = %input.display(), "a panicking input's part could not be renamed"
            );
        }
    }
    let took_us = crate::clock::now_us().saturating_sub(began_us);
    log::info!(
        Category::Recording,
        copying_ms = copying_us / 1000,
        writing_ms = took_us.saturating_sub(copying_us) / 1000,
        "a dump's sections were written"
    );
    Ok(whole)
}

/// Maps `traced`'s section, reads the run's clock, copies the section and
/// writes its image in `part`: the clock, the copy, its `written` and
/// `reserved`, and how many microseconds the copy took, or why not.
fn copy_section(traced: &Traced, part: &Path) -> Result<(u64, Copied, (u64, u64), u64), String> {
    let view = traced
        .section()
        .map()
        .map_err(|error| format!("the section could not be mapped: {error}"))?;
    let clock_us = crate::clock::now_us();
    let copied = copy(view.words());
    let took_us = crate::clock::now_us().saturating_sub(clock_us);
    drop(view);
    let (Some(written), Some(reserved)) = (copied.written(), copied.reserved()) else {
        return Err(format!(
            "the section's {} words hold no ring's header",
            copied.image.len()
        ));
    };
    let path = part.join(ring_file(traced.log()));
    write_image(&path, &copied)
        .map_err(|error| format!("{} could not be written: {error}", path.display()))?;
    Ok((clock_us, copied, (written, reserved), took_us))
}

/// Writes the words of `copied` a dump holds ([`Copied::used`]),
/// little-endian, to `path`. It is not flushed to the disk: the file
/// outlives the process without that, and a flush waits behind whatever else
/// the disk is given, on the thread Core's exit may wait for, while guarding
/// one file of a dump, whose record and minidump are not flushed, against the
/// machine's own crash alone (Claude, 2026-12-22).
fn write_image(path: &Path, copied: &Copied) -> io::Result<()> {
    let mut file = BufWriter::new(File::create_new(path)?);
    for word in copied.used() {
        file.write_all(&word.to_le_bytes())?;
    }
    file.flush()
}

/// Writes each panicking input `copied`'s slots hold beside the dump
/// `dump` in `folder` as a part, each written one's path pushed to
/// `written` for its rename, and gives each slot's note: none for an empty
/// slot.
fn write_inputs(
    (folder, dump): (&Path, &str),
    log: LogId,
    copied: &Copied,
    written: &mut Vec<PathBuf>,
) -> Vec<SlotRecord> {
    let slots = match parse_slots(copied) {
        Ok(slots) => slots,
        Err(why) => return vec![SlotRecord::Unread { why }],
    };
    let mut notes: Vec<SlotRecord> = slots
        .slots
        .into_iter()
        .enumerate()
        .filter_map(|(slot, read)| match read {
            Slot::Empty => None,
            Slot::Torn => Some(SlotRecord::Torn { slot }),
            Slot::Held(held) => {
                let unwritten = |why| SlotRecord::Unwritten {
                    slot,
                    panic: held.panic,
                    input: held.input,
                    why,
                };
                Some(match held.content {
                    Input::Copied(bytes) => {
                        let file = input_file(dump, log, held.panic);
                        let path = folder.join(&file);
                        match std::fs::write(part_of(&path), &bytes) {
                            Ok(()) => {
                                written.push(path);
                                SlotRecord::Written {
                                    slot,
                                    panic: held.panic,
                                    input: held.input,
                                    file,
                                }
                            }
                            Err(error) => unwritten(Unwritten::Failed(error.to_string())),
                        }
                    }
                    Input::Overwritten => unwritten(Unwritten::Overwritten),
                    Input::TooLong => unwritten(Unwritten::TooLong),
                    Input::NotInRing => unwritten(Unwritten::NotInRing),
                })
            }
        })
        .collect();
    if let Some((slot, why)) = slots.rejected {
        notes.push(SlotRecord::Rejected { slot, why });
    }
    notes
}

/// The part `path` is written as before its rename.
fn part_of(path: &Path) -> PathBuf {
    let mut part = path.as_os_str().to_owned();
    part.push(PART);
    PathBuf::from(part)
}

/// Deletes `folder`'s dumps of `kind` older than the newest kept less
/// one, and its parts, all stale, since the kind's one writer is writing
/// nothing now; a failure is logged.
fn prune(folder: &Path, kind: Kind) {
    let names: Vec<String> = match std::fs::read_dir(folder) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect(),
        Err(error) => {
            log::warning!(
                Category::Recording,
                %error, folder = %folder.display(), "the dumps folder could not be read; no old dump is deleted"
            );
            return;
        }
    };
    let entries: Vec<&str> = names.iter().map(String::as_str).collect();
    for entry in stale(&entries, kind.prefix()) {
        let path = folder.join(entry);
        let removed = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        if let Err(error) = removed {
            log::warning!(
                Category::Recording,
                %error, path = %path.display(), "an old dump could not be deleted"
            );
        }
    }
}

/// The time now in UTC, as `YYYYMMDDTHHMMSS.mmmZ`, which sorts by time;
/// a clock before 1970 is logged and reads as 1970, the dump still
/// written, its pid keeping it apart.
fn utc_now() -> String {
    let (seconds, millis) = match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
    {
        Ok(since) => (since.as_secs(), since.subsec_millis()),
        Err(before) => {
            log::warning!(
                Category::Recording,
                by = ?before.duration(), "the clock is before 1970; the dump's name reads 1970"
            );
            (0, 0)
        }
    };
    let days = seconds / 86_400;
    let rest = seconds % 86_400;
    let (year, month, day) = civil(days);
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}.{millis:03}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The calendar date of a day count since 1970-01-01, after Howard
/// Hinnant's `civil_from_days`.
///
/// Every operation saturates; none can reach a bound for a day count of
/// this era.
const fn civil(days: u64) -> (u64, u64, u64) {
    let shifted = days.saturating_add(719_468);
    let era = shifted.wrapping_div(146_097);
    let of_era = shifted.saturating_sub(era.saturating_mul(146_097));
    let year_of_era = of_era
        .saturating_sub(of_era.wrapping_div(1460))
        .saturating_add(of_era.wrapping_div(36_524))
        .saturating_sub(of_era.wrapping_div(146_096))
        .wrapping_div(365);
    let day_of_year = of_era.saturating_sub(
        year_of_era
            .saturating_mul(365)
            .saturating_add(year_of_era.wrapping_div(4))
            .saturating_sub(year_of_era.wrapping_div(100)),
    );
    let shifted_month = day_of_year
        .saturating_mul(5)
        .saturating_add(2)
        .wrapping_div(153);
    let day = day_of_year
        .saturating_sub(
            shifted_month
                .saturating_mul(153)
                .saturating_add(2)
                .wrapping_div(5),
        )
        .saturating_add(1);
    let month = if shifted_month < 10 {
        shifted_month.saturating_add(3)
    } else {
        shifted_month.saturating_sub(9)
    };
    let year = year_of_era
        .saturating_add(era.saturating_mul(400))
        .saturating_add(if month <= 2 { 1 } else { 0 });
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_count_is_its_calendar_date() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(11_016), (2000, 2, 29));
        assert_eq!(civil(20_796), (2026, 12, 9));
    }
}
