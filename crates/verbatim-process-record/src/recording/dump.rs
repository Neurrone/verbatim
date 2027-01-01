//! The one dump function (`books/dev/src/explanation/design/dumps.md`, "Dumps"
//! and "What a dump holds"). A dump is everything a parent saves at one moment:
//! the minidump of a child that crashed or hung, and whole sections of processes
//! it traced, its own or its children's, copied into one folder of their raw
//! images and what it observed, with each panicking input its copies hold beside
//! the folder.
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
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use verbatim_log::{self as log, Category};
pub use verbatim_recording::dump::Kind;
use verbatim_recording::dump::{
    CopyRecord, DUMP_FILE, DumpName, DumpRecord, PART, SectionRecord, SlotRecord, Unwritten,
    input_file, minidump_file, ring_file, stale,
};
use verbatim_recording::ids::LogId;
use verbatim_recording::recorder::Recorder;
use verbatim_recording::ring::{Copied, Input, Slot, copy, parse_slots};
use verbatim_win32::rename::rename_new;
use verbatim_windows_calls::api::passed::DumpApi;
use verbatim_windows_calls::api::{Live, Misses, Recorded, Told};

use super::trace::Traced;
use crate::crash::{Captured, ExceptionAt, Freed, Minidump, MinidumpError, Snapshot};

/// Where a parent's dumps go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    /// The dumps folder, which keeps the newest dumps of each kind.
    Dumps(PathBuf),
    /// The folder of the run's recording, which holds the logs already and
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
    /// recording's folder takes the minidump alone.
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
            Destination::Recording(folder) => minidump.map(|minidump| {
                Self(Contents::Recorded {
                    folder: folder.clone(),
                    minidump,
                })
            }),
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

/// The calls that a dump is made by, each written by `recorder`, which a snapshot
/// keeps for its freeing.
pub(crate) const fn calls<'a>(recorder: &'static Recorder) -> Recorded<Raw<'a>> {
    let raw = Raw {
        recorder,
        given: PhantomData,
    };
    Recorded::new(raw, recorder)
}

/// The live calls, whose arguments are borrowed for `'a`.
pub(crate) struct Raw<'a> {
    recorder: &'static Recorder,
    given: PhantomData<&'a ()>,
}

impl Misses for Raw<'_> {
    type Miss = std::convert::Infallible;
}

impl Live for Raw<'_> {}

/// What is written of a dump.
pub(crate) enum Content<'a> {
    /// A minidump of a snapshot, to a file.
    Minidump {
        path: &'a Path,
        snapshot: &'a Snapshot,
        exception: Option<ExceptionAt>,
    },
    /// Copies of sections, to a folder of the dumps folder.
    Sections {
        dumps: &'a Path,
        name: &'a str,
        sections: &'a [ToCopy],
    },
}

/// Where it goes, and the logs whose sections are copied there.
impl Told for Content<'_> {
    fn told(&self) -> serde_json::Value {
        match self {
            Self::Minidump { path, .. } => {
                serde_json::json!({ "minidump": path.to_string_lossy() })
            }
            Self::Sections {
                dumps,
                name,
                sections,
            } => {
                let logs = sections.iter().map(|section| section.traced.log());
                serde_json::json!({
                    "sections": dumps.join(name).to_string_lossy(),
                    "of": logs.map(|log| log.to_string()).collect::<Vec<_>>(),
                })
            }
        }
    }
}

/// The dumps folder, as room is made in it for one more dump of a kind.
pub(crate) struct Room<'a> {
    dumps: &'a Path,
    kind: Kind,
}

impl Told for Room<'_> {
    fn told(&self) -> serde_json::Value {
        serde_json::json!({
            "folder": self.dumps.to_string_lossy(),
            "kind": self.kind.prefix(),
        })
    }
}

impl<'a> DumpApi for Raw<'a> {
    type Process = Captured<'a>;
    type Snapshot = Snapshot;
    type Freed = Freed<'a>;
    type Content = Content<'a>;
    type Folder = Room<'a>;

    fn snapshot(&mut self, process: Captured<'a>) -> Result<Snapshot, u32> {
        Snapshot::capture_now(process, self.recorder)
    }

    fn free(&mut self, snapshot: Freed<'a>) -> Result<(), String> {
        snapshot.free_now()
    }

    fn write(&mut self, content: Content<'a>) -> io::Result<()> {
        match content {
            Content::Minidump {
                path,
                snapshot,
                exception,
            } => write_snapshot(path, snapshot, exception),
            Content::Sections {
                dumps,
                name,
                sections,
            } => write_sections(dumps, name, sections),
        }
    }

    fn prune(&mut self, Room { dumps, kind }: Room<'a>) -> io::Result<()> {
        std::fs::create_dir_all(dumps)?;
        prune(dumps, kind);
        Ok(())
    }
}

/// Writes `dump`, its writer's `n`th, whose count keeps the names of any
/// two dumps of one writer apart, however close in time. Neither the
/// minidump's failure nor the trace's stops the other.
///
/// In the dumps folder its name is a [`DumpName`],
/// which sorts by time, and the older dumps of its kind are pruned first,
/// once, to make room for it. The minidump is written first, so that its
/// snapshot is freed before the sections are copied. `recorder` writes each step.
pub(crate) fn write(dump: Dump, n: u64, recorder: &'static Recorder) -> Written {
    let (folder, named, minidump, sections) = match dump.0 {
        Contents::Recorded { folder, minidump } => {
            let path = folder.join(minidump.name.to_string());
            return Written {
                minidump: Some(write_minidump(&path, minidump, recorder)),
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
    let kind = named.kind;
    let room = Room {
        dumps: &folder,
        kind,
    };
    if let Err(error) = calls(recorder).prune(room) {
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
    let reason = minidump
        .as_ref()
        .map_or(named.reason, |minidump| minidump.name.reason().word());
    let name = DumpName {
        kind,
        time: &utc_now(),
        pid: named.pid,
        n,
        reason,
    }
    .to_string();
    Written {
        minidump: minidump
            .map(|minidump| write_minidump(&folder.join(minidump_file(&name)), minidump, recorder)),
        trace: (!sections.is_empty()).then(|| {
            let whole = folder.join(&name);
            let written = calls(recorder).write(Content::Sections {
                dumps: &folder,
                name: &name,
                sections: &sections,
            });
            match written {
                Ok(()) => Ok(whole),
                Err(error) => Err(failed_at(&whole, &error)),
            }
        }),
    }
}

/// `error`, as the failure to write `path`.
fn failed_at(path: &Path, error: &io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

/// Takes `minidump`'s snapshot, waiting for one still coming, writes it to
/// `path` ([`write_snapshot`]) and frees it.
fn write_minidump(
    path: &Path,
    minidump: Minidump,
    recorder: &'static Recorder,
) -> io::Result<PathBuf> {
    let (snapshot, record) = minidump
        .stacks
        .resolve()
        .map_err(|error| failed_at(path, &error))?;
    let written = calls(recorder).write(Content::Minidump {
        path,
        snapshot: &snapshot,
        exception: record.and_then(|record| record.exception()),
    });
    written.map_err(|error| failed_at(path, &error))?;
    Ok(path.to_owned())
}

/// Writes `snapshot`'s minidump to `path` as a part, renamed once it is whole. The
/// exception is at an address the crashed process wrote; where the dump fails with it,
/// it is written again without, since the snapshot's stacks are whole, unless its clone
/// has ended. A part that stays says that a dump was lost.
fn write_snapshot(
    path: &Path,
    snapshot: &Snapshot,
    exception: Option<ExceptionAt>,
) -> io::Result<()> {
    let part = part_of(path);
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
}

/// Copies `sections` and writes them as the dump `name` in `folder`: each
/// panicking input beside the folder as a part, then the folder as a part,
/// renamed whole, then each input's part renamed whole, so a dump that fails
/// leaves only parts, which the next pruning deletes.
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
fn write_sections(folder: &Path, name: &str, sections: &[ToCopy]) -> io::Result<()> {
    let began_us = verbatim_win32::clock::now_us();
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
            Ok((copied, (written, reserved), took_us)) => {
                copying_us = copying_us.saturating_add(took_us);
                CopyRecord::Copied {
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
    let took_us = verbatim_win32::clock::now_us().saturating_sub(began_us);
    log::info!(
        Category::Recording,
        copying_ms = copying_us / 1000,
        writing_ms = took_us.saturating_sub(copying_us) / 1000,
        "a dump's sections were written"
    );
    Ok(())
}

/// Maps `traced`'s section, copies it and writes its image in `part`: the
/// copy, its `written` and `reserved`, and how many microseconds the copy took, or why not.
fn copy_section(traced: &Traced, part: &Path) -> Result<(Copied, (u64, u64), u64), String> {
    let view = traced
        .section()
        .map()
        .map_err(|error| format!("the section could not be mapped: {error}"))?;
    let began_us = verbatim_win32::clock::now_us();
    let copied = copy(view.words());
    let took_us = verbatim_win32::clock::now_us().saturating_sub(began_us);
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
    Ok((copied, (written, reserved), took_us))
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
    let (year, month, day) = verbatim_recording::date::civil(days);
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}.{millis:03}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}
