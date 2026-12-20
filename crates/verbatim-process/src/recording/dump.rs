//! The one dump function (`docs/design/trace.md`, "4. Dumps"): a parent
//! copies whole sections of processes it traced, its own or its
//! children's, and writes one dump folder of their raw images and what it
//! observed, and each panicking input its copies hold beside the folder,
//! each written as a part and renamed whole after the folder.
//! Its format, its names and its pruning are
//! [`verbatim_recording::dump`]'s. The dying process writes nothing: its
//! section outlives it and its parent copies it.
//!
//! A dump is written on a thread allowed to block: Core's shell's
//! short-lived dump threads and the guardian's dump thread.

use std::fs::File;
use std::io::{self, BufWriter, Write as _};
use std::path::{Path, PathBuf};

use verbatim_log::{self as log, Category};
use verbatim_recording::dump::{
    CopyRecord, DUMP_FILE, DumpRecord, PART, SectionRecord, SlotRecord, Unwritten, input_file,
    ring_file, stale,
};
use verbatim_recording::ids::LogId;
use verbatim_recording::ring::{Copied, Input, Slot, copy, parse_slots};
use verbatim_win32::segment::rename_new;

use super::trace::Traced;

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

/// A dump's name, `<kind>-<UTC time>-<pid>-<n>-<reason>`, which sorts by
/// time. `pid` is the writer's process, or for the guardian the dead
/// Core's, whose entries still being written its pruning keeps; `n` is
/// the writer's own count of its dumps, which keeps apart by
/// construction any two dumps it names, however close in time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DumpName {
    kind: Kind,
    name: String,
}

impl DumpName {
    /// The name of the writer's `n`th dump of `kind`, made now, for the
    /// process `pid`, for `reason`.
    #[must_use]
    pub fn now(kind: Kind, pid: u32, n: u64, reason: &str) -> Self {
        Self {
            kind,
            name: format!("{}{}-{pid}-{n}-{reason}", kind.prefix(), utc_now()),
        }
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.name
    }
}

/// A section to copy, and whether its process had ended before the copy.
#[derive(Clone, Debug)]
pub struct ToCopy {
    /// The section.
    pub traced: Traced,
    /// Whether its process had ended.
    pub ended: bool,
}

/// Who writes into a dumps folder beside the writer, whose entries still
/// being written its pruning keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Writers {
    /// The writer alone: every part found is stale.
    Alone,
    /// Other threads of the process `pid`, whose name's dumps hold.
    Process(u32),
}

/// Copies `sections` and writes them as the dump `name` in `folder`,
/// after pruning the folder's dumps of `name`'s kind to make room for
/// one: each panicking input beside the folder as a part, then the folder
/// as a part, renamed whole, then each input's part renamed whole, so a
/// dump that fails leaves only parts, which the next pruning deletes.
/// Gives the folder's path.
///
/// # Errors
///
/// The folder, its part, a ring's file or the record could not be
/// written, or the part could not be renamed. A section that cannot be
/// mapped is noted in the record, and an input that cannot be written in
/// its slot's note; neither fails the dump. An input's part that cannot
/// be renamed once the folder is whole is logged, and left to the
/// pruning.
pub fn write(
    folder: &Path,
    name: &DumpName,
    sections: &[ToCopy],
    writers: Writers,
) -> io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    prune(folder, name.kind, writers);
    let part = folder.join(format!("{}{PART}", name.as_str()));
    std::fs::create_dir(&part)?;
    let mut record = DumpRecord {
        sections: Vec::with_capacity(sections.len()),
    };
    let mut inputs = Vec::new();
    for section in sections {
        let copy = match copy_section(&section.traced, &part) {
            Ok((clock_us, copied, (written, reserved))) => CopyRecord::Copied {
                clock_us,
                written,
                reserved,
                slots: write_inputs(
                    (folder, name.as_str()),
                    section.traced.log(),
                    &copied,
                    &mut inputs,
                ),
            },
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
    let whole = folder.join(name.as_str());
    rename_new(&part, &whole)?;
    for input in inputs {
        if let Err(error) = rename_new(&part_of(&input), &input) {
            log::warning!(
                Category::Recording,
                %error, path = %input.display(), "a panicking input's part could not be renamed"
            );
        }
    }
    Ok(whole)
}

/// Maps `traced`'s section, reads the run's clock, copies the section and
/// writes its image in `part`: the clock, the copy and its `written` and
/// `reserved`, or why not.
fn copy_section(traced: &Traced, part: &Path) -> Result<(u64, Copied, (u64, u64)), String> {
    let view = traced
        .section()
        .map()
        .map_err(|error| format!("the section could not be mapped: {error}"))?;
    let clock_us = crate::clock::now_us();
    let copied = copy(view.words());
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
    Ok((clock_us, copied, (written, reserved)))
}

/// Writes the words of `copied` a dump holds ([`Copied::used`]),
/// little-endian, to `path`.
fn write_image(path: &Path, copied: &Copied) -> io::Result<()> {
    let mut file = BufWriter::new(File::create_new(path)?);
    for word in copied.used() {
        file.write_all(&word.to_le_bytes())?;
    }
    file.into_inner()
        .map_err(io::IntoInnerError::into_error)?
        .sync_all()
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
/// one, and its stale parts; a failure is logged.
fn prune(folder: &Path, kind: Kind, writers: Writers) {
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
    let busy = match writers {
        Writers::Alone => None,
        Writers::Process(pid) => Some(pid),
    };
    for entry in stale(&entries, kind.prefix(), busy) {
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
#[must_use]
pub fn utc_now() -> String {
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
