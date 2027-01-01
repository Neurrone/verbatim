//! The launch arguments Core's shell gives its readers on their command
//! lines, defined once for the end that builds them and the end that
//! parses them ([`rewrite`]).

#![forbid(unsafe_code)]

use verbatim_model::Pid;
use verbatim_model::pids::parse_pids;

/// How an outpost reads its application, fixed for its whole life. Core's
/// shell passes it on each outpost's command line, from
/// `settings.toml`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutpostOptions {
    /// Whether a UIA focus's ancestors are read with a remote operation
    /// where the window's provider supports one (`uia.remote_operations`
    /// in `settings.toml`, on by default); off forces the classic walk.
    pub remote_operations: bool,
}

impl Default for OutpostOptions {
    fn default() -> Self {
        Self {
            remote_operations: true,
        }
    }
}

/// The flag of a process's own generation: Core's, from the guardian, and a
/// reader's ([`verbatim_model::ReaderGeneration`]), from Core.
pub const GENERATION: &str = "--generation";

/// The command-line option that hands the focus listener the pids of the
/// processes Verbatim ignores.
pub const IGNORE_PIDS_ARG: &str = "--ignore-pids";

/// The pids `value` lists, `None` for a list that names something other
/// than a process, which is written to standard error, the one place a
/// process whose command line does not parse reports to, before its usage.
fn ignored(value: &str) -> Option<Vec<Pid>> {
    parse_pids(value)
        .map_err(|bad| verbatim_log::report_error!("{IGNORE_PIDS_ARG}: {bad}"))
        .ok()
}

/// The values of the two pipe ends a child inherits, passed on its command
/// line as decimal: the one it reads commands from, then the one it writes
/// messages to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pipes {
    /// The end the child reads commands from.
    pub pipe_in: usize,
    /// The end the child writes messages to.
    pub pipe_out: usize,
}

/// The rewrite's readers' launch lines, which Core's shell writes: each
/// executable has one role, so neither line names its role, and an outpost
/// starts with no program, so its line names none.
pub mod rewrite {
    use std::ffi::{OsStr, OsString};

    use super::{GENERATION, IGNORE_PIDS_ARG, OutpostOptions, Pipes};
    use crate::links::inherited::{InheritedLink, InheritedPipes};
    use verbatim_model::{Origin, Pid, ReaderGeneration};
    use verbatim_process_record::crash::CRASH;
    use verbatim_process_record::log::ProcessName;
    use verbatim_process_record::recording::args::Recording;
    use verbatim_process_record::recording::trace::{InheritedSection, SectionValue};
    use verbatim_recording::ids::{LogId, ReaderRole};

    /// The flag of an outpost whose workers read by plain calls.
    const CLASSIC_UIA_ARG: &str = "--classic-uia";

    /// The flag of a reader whose crashes are left to Windows Error
    /// Reporting, on either reader's line.
    const WINDOWS_CRASH_DUMPS_ARG: &str = "--windows-crash-dumps";

    /// The focus listener's line: `--pipe-in <handle> --pipe-out <handle>
    /// --generation <core>.<reader>`, then `--windows-crash-dumps` when the setting is on, then
    /// `--crash` with its crash link, then
    /// `--ignore-pids <pids>` when any process is ignored, then its
    /// recording's arguments, which [`Inherited`] holds.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ListenerLine {
        /// Its generation.
        pub generation: ReaderGeneration,
        /// Whether its crashes are left to Windows Error Reporting
        /// (`windows_crash_dumps` in `settings.toml`, off by default).
        pub windows_crash_dumps: bool,
        /// The processes Verbatim ignores entirely, whose facts the
        /// listener drops.
        pub ignored: Vec<Pid>,
    }

    /// An outpost's line: `--pipe-in <handle> --pipe-out <handle>
    /// --generation <core>.<reader>`, then `--windows-crash-dumps` when the setting is on, then
    /// `--crash` with its crash link, then
    /// `--classic-uia` when remote operations are off, then its
    /// recording's arguments, which [`Inherited`] holds.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct OutpostLine {
        /// Its generation.
        pub generation: ReaderGeneration,
        /// Whether its crashes are left to Windows Error Reporting
        /// (`windows_crash_dumps` in `settings.toml`, off by default).
        pub windows_crash_dumps: bool,
        /// How it reads its application.
        pub options: OutpostOptions,
    }

    /// What the parse of a reader's line hands it to take, each once: the
    /// pipes it inherited, its crash link, and where its lines go, with the section it
    /// inherited when it is traced.
    #[derive(Debug, PartialEq, Eq)]
    pub struct Inherited {
        /// Its pipes.
        pub pipes: InheritedPipes,
        /// Its crash link; none where its line names none.
        pub crash: Option<InheritedLink>,
        /// Where its lines go.
        pub recording: Recording<InheritedSection>,
    }

    /// The log a reader of `role` and `generation` writes, as the process
    /// `pid`.
    pub(crate) const fn reader_log(
        role: ReaderRole,
        generation: ReaderGeneration,
        pid: std::num::NonZeroU32,
    ) -> LogId {
        LogId::Reader {
            role,
            pid,
            generation: generation.core,
            peer: generation.peer,
        }
    }

    /// Why a reader's line was refused.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct LineRefused(pub String);

    impl std::fmt::Display for LineRefused {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.0)
        }
    }

    impl ListenerLine {
        /// Its name in the log.
        #[must_use]
        pub fn log_name(&self) -> ProcessName {
            ProcessName::listener()
        }

        /// What its traces begin with.
        #[must_use]
        pub const fn origin(&self) -> Origin {
            Origin::Listener(self.generation)
        }

        /// The log it writes, as the process `pid`.
        #[must_use]
        pub const fn log_id(&self, pid: std::num::NonZeroU32) -> LogId {
            reader_log(ReaderRole::Listener, self.generation, pid)
        }

        /// The command line, given the child's pipe ends, its crash
        /// link's argument ([`verbatim_process_record::crash::CrashLink::argument`]) and its
        /// recording.
        #[must_use]
        pub fn command_line(
            &self,
            pipes: Pipes,
            crash: Option<&str>,
            recording: &Recording<SectionValue>,
        ) -> OsString {
            let mut line = common(pipes, self.generation, self.windows_crash_dumps, crash);
            if !self.ignored.is_empty() {
                let pids: Vec<String> = self
                    .ignored
                    .iter()
                    .map(|pid| pid.get().to_string())
                    .collect();
                line.push(format!(" {IGNORE_PIDS_ARG} {}", pids.join(",")));
            }
            line.push(recording.arguments());
            line
        }

        /// The line in `args`, the command line after the program's name,
        /// as `args_os` reads it.
        ///
        /// # Errors
        ///
        /// A pipe or the generation is missing or malformed, an argument is not the listener's, or its
        /// recording's arguments are malformed.
        pub fn parse(args: Vec<OsString>) -> Result<(Inherited, Self), LineRefused> {
            let (recording, args) =
                Recording::take(args).map_err(|malformed| LineRefused(malformed.0))?;
            let mut ignored = Vec::new();
            let (pipes, crash, generation, windows_crash_dumps) =
                parse(&args, |argument, value| match argument {
                    IGNORE_PIDS_ARG => {
                        ignored = super::ignored(value?)?;
                        Some(true)
                    }
                    _ => None,
                })
                .ok_or_else(|| LineRefused("not a listener's command line".to_owned()))?;
            let line = Self {
                generation,
                windows_crash_dumps,
                ignored,
            };
            let inherited = Inherited {
                pipes: InheritedPipes::named(pipes),
                crash,
                recording,
            };
            Ok((inherited, line))
        }
    }

    impl OutpostLine {
        /// Its name in the log.
        #[must_use]
        pub fn log_name(&self) -> ProcessName {
            ProcessName::outpost(self.generation.peer)
        }

        /// What its traces begin with.
        #[must_use]
        pub const fn origin(&self) -> Origin {
            Origin::Outpost(self.generation)
        }

        /// The log it writes, as the process `pid`.
        #[must_use]
        pub const fn log_id(&self, pid: std::num::NonZeroU32) -> LogId {
            reader_log(ReaderRole::Outpost, self.generation, pid)
        }

        /// The command line, given the child's pipe ends, its crash
        /// link's argument ([`verbatim_process_record::crash::CrashLink::argument`]) and its
        /// recording.
        #[must_use]
        pub fn command_line(
            &self,
            pipes: Pipes,
            crash: Option<&str>,
            recording: &Recording<SectionValue>,
        ) -> OsString {
            let mut line = common(pipes, self.generation, self.windows_crash_dumps, crash);
            if !self.options.remote_operations {
                line.push(format!(" {CLASSIC_UIA_ARG}"));
            }
            line.push(recording.arguments());
            line
        }

        /// The line in `args`, the command line after the program's name,
        /// as `args_os` reads it.
        ///
        /// # Errors
        ///
        /// A pipe or the generation is missing or malformed, an argument is not an outpost's, or its
        /// recording's arguments are malformed.
        pub fn parse(args: Vec<OsString>) -> Result<(Inherited, Self), LineRefused> {
            let (recording, args) =
                Recording::take(args).map_err(|malformed| LineRefused(malformed.0))?;
            let mut options = OutpostOptions::default();
            let (pipes, crash, generation, windows_crash_dumps) =
                parse(&args, |argument, _| match argument {
                    CLASSIC_UIA_ARG => {
                        options.remote_operations = false;
                        Some(false)
                    }
                    _ => None,
                })
                .ok_or_else(|| LineRefused("not an outpost's command line".to_owned()))?;
            let line = Self {
                generation,
                windows_crash_dumps,
                options,
            };
            let inherited = Inherited {
                pipes: InheritedPipes::named(pipes),
                crash,
                recording,
            };
            Ok((inherited, line))
        }
    }

    /// What both readers' lines begin with, which [`parse`] reads.
    fn common(
        pipes: Pipes,
        generation: ReaderGeneration,
        windows_crash_dumps: bool,
        crash: Option<&str>,
    ) -> OsString {
        let Pipes { pipe_in, pipe_out } = pipes;
        let mut line = OsString::from(format!(
            "--pipe-in {pipe_in} --pipe-out {pipe_out} {GENERATION} {generation}"
        ));
        if windows_crash_dumps {
            line.push(format!(" {WINDOWS_CRASH_DUMPS_ARG}"));
        }
        if let Some(crash) = crash {
            line.push(format!(" {crash}"));
        }
        line
    }

    /// The pipes, the crash link, the generation and whether Windows Error Reporting is left
    /// on in `args`, each other argument given to `other` with the
    /// one after it: `other` answers whether it took that value, or `None`
    /// for an argument the line does not have, which refuses the line. An
    /// argument that is not valid Unicode is none of a line's.
    fn parse(
        args: &[OsString],
        mut other: impl FnMut(&str, Option<&str>) -> Option<bool>,
    ) -> Option<(Pipes, Option<InheritedLink>, ReaderGeneration, bool)> {
        let mut pipe_in = None;
        let mut pipe_out = None;
        let mut generation = None;
        let mut windows_crash_dumps = false;
        let mut crash = None;
        let mut index = 0;
        while let Some(argument) = args.get(index) {
            let value = args
                .get(index.saturating_add(1))
                .map(OsString::as_os_str)
                .and_then(OsStr::to_str);
            let took = match argument.to_str()? {
                "--pipe-in" => {
                    pipe_in = Some(value?.parse().ok()?);
                    true
                }
                "--pipe-out" => {
                    pipe_out = Some(value?.parse().ok()?);
                    true
                }
                GENERATION => {
                    generation = Some(value?.parse().ok()?);
                    true
                }
                CRASH => {
                    // A malformed link does not refuse the line: its take
                    // says so, and the reader runs unlinked.
                    let value = value.unwrap_or_default().to_owned();
                    crash = Some(InheritedLink::named(value));
                    true
                }
                WINDOWS_CRASH_DUMPS_ARG => {
                    windows_crash_dumps = true;
                    false
                }
                argument => other(argument, value)?,
            };
            index = index.saturating_add(if took { 2 } else { 1 });
        }
        let pipes = Pipes {
            pipe_in: pipe_in?,
            pipe_out: pipe_out?,
        };
        Some((pipes, crash, generation?, windows_crash_dumps))
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::num::NonZeroU32;
    use std::path::PathBuf;

    use super::rewrite::{ListenerLine, OutpostLine};
    use super::*;
    use verbatim_model::ReaderGeneration;
    use verbatim_process_record::recording::args::Recording;
    use verbatim_process_record::recording::trace::{InheritedSection, SectionValue};
    use verbatim_recording::ids::{LogId, ReaderRole};

    const PIPES: Pipes = Pipes {
        pipe_in: 412,
        pipe_out: 416,
    };

    /// The seventh reader of the second Core.
    const GENERATION_7: ReaderGeneration = ReaderGeneration {
        core: std::num::NonZeroU32::new(2).unwrap(),
        peer: std::num::NonZeroU64::new(7).unwrap(),
    };

    /// What each reader's line starts with, for [`PIPES`] and [`GENERATION_7`].
    const BASE: &str = "--pipe-in 412 --pipe-out 416 --generation 2.7";

    /// What a line parsed holds beside its own arguments.
    fn inherited(recording: Recording<InheritedSection>) -> super::rewrite::Inherited {
        super::rewrite::Inherited {
            pipes: crate::links::inherited::InheritedPipes::named(PIPES),
            crash: None,
            recording,
        }
    }

    /// A line's recording into `section`, copied to `folder`, written or
    /// parsed.
    fn recorded<S>(section: S, folder: &str) -> Recording<S> {
        Recording::Traced {
            section,
            folder: Some(PathBuf::from(folder)),
        }
    }

    /// A reader's process, which its log is named by.
    const PID_5: NonZeroU32 = NonZeroU32::new(5).unwrap();

    /// The log of the reader of `role` and [`GENERATION_7`], as [`PID_5`].
    const fn log_of(role: ReaderRole) -> LogId {
        LogId::Reader {
            role,
            pid: PID_5,
            generation: GENERATION_7.core,
            peer: GENERATION_7.peer,
        }
    }

    /// The listener's line, with its recording and its ignored processes, reads back
    /// as what Core gave; and its log is a listener's.
    #[test]
    fn a_listeners_line_round_trips() {
        let listener = |ignored, windows_crash_dumps| ListenerLine {
            generation: GENERATION_7,
            windows_crash_dumps,
            ignored,
        };
        let log = listener(Vec::new(), false).log_id(PID_5);
        assert_eq!(log, log_of(ReaderRole::Listener));
        for (line, (written, parsed), text) in [
            (
                listener(Vec::new(), false),
                (Recording::Off, Recording::Off),
                "",
            ),
            (
                listener(vec![Pid::of::<30>(), Pid::of::<31>()], false),
                (Recording::Off, Recording::Off),
                " --ignore-pids 30,31",
            ),
            (
                listener(vec![Pid::of::<30>()], true),
                (Recording::Off, Recording::Off),
                " --windows-crash-dumps --ignore-pids 30",
            ),
            (
                listener(Vec::new(), false),
                (
                    recorded(SectionValue::raw(7), r"C:\rec"),
                    recorded(InheritedSection::of_value(7), r"C:\rec"),
                ),
                r" --trace 7 --recording-folder C:\rec",
            ),
        ] {
            let text = format!("{BASE}{text}");
            assert_eq!(
                line.command_line(PIPES, None, &written),
                OsString::from(&text)
            );
            assert_eq!(
                ListenerLine::parse(os_split(&text)),
                Ok((inherited(parsed), line))
            );
        }
    }

    /// As for the listener's line, with the outpost's own arguments; and the names its
    /// log and its traces have.
    #[test]
    fn an_outposts_line_round_trips() {
        let outpost = |remote_operations, windows_crash_dumps| OutpostLine {
            generation: GENERATION_7,
            windows_crash_dumps,
            options: OutpostOptions { remote_operations },
        };
        let logged = |line: &OutpostLine| (line.log_name(), line.origin().to_string());
        assert_eq!(
            logged(&outpost(true, false)),
            (
                verbatim_process_record::log::ProcessName::outpost(GENERATION_7.peer),
                "outpost-2.7".to_owned()
            )
        );
        let log = outpost(true, false).log_id(PID_5);
        assert_eq!(log, log_of(ReaderRole::Outpost));
        let off = || (Recording::Off, Recording::Off);
        for (line, (written, parsed), text) in [
            (outpost(true, false), off(), ""),
            (
                outpost(false, true),
                off(),
                " --windows-crash-dumps --classic-uia",
            ),
            (outpost(false, false), off(), " --classic-uia"),
            (
                outpost(true, false),
                (
                    recorded(SectionValue::raw(7), "runs"),
                    recorded(InheritedSection::of_value(7), "runs"),
                ),
                " --trace 7 --recording-folder runs",
            ),
        ] {
            let text = format!("{BASE}{text}");
            assert_eq!(
                line.command_line(PIPES, None, &written),
                OsString::from(&text)
            );
            assert_eq!(
                OutpostLine::parse(os_split(&text)),
                Ok((inherited(parsed), line))
            );
        }
    }

    /// Neither reader takes the other's arguments, one Core never gives, or a line with
    /// a part missing.
    #[test]
    fn each_readers_line_refuses_the_others_and_a_partial_one() {
        for refused in [
            "--pipe-in 412 --pipe-out 416 --generation 1.2 --classic-uia",
            "--pipe-in 412 --pipe-out 416 --generation 1",
            "--pipe-in 412 --pipe-out 416 --generation 1.2 --log-name x",
            "--listener --pipe-in 412 --pipe-out 416 --generation 1.2",
            "--pipe-in 412 --pipe-out 416",
            "--pipe-in 412 --pipe-out 416 --generation",
            "--pipe-in 412 --pipe-out 416 --generation 1.02",
            "--pipe-in 412 --generation 1.2",
            "--generation 1.2 --pipe-in 412 --pipe-out",
        ] {
            assert!(ListenerLine::parse(os_split(refused)).is_err(), "{refused}");
        }
        for refused in [
            "--pipe-in 412 --pipe-out 416 --generation 1.2 --ignore-pids 30",
            "--pipe-in 412 --pipe-out 416 --generation 1.2 --target-pid 7",
            "--pipe-in 412 --pipe-out 416 --generation 1.2 --spare 7",
            "--generation 1.2 --pipe-out 416",
            "--pipe-in 412 --pipe-out 416 --generation 1.2 --recording-folder C:\\rec",
        ] {
            assert!(OutpostLine::parse(os_split(refused)).is_err(), "{refused}");
        }
    }

    /// `line` split as `args_os` gives it.
    fn os_split(line: &str) -> Vec<OsString> {
        line.split(' ').map(OsString::from).collect()
    }
}
