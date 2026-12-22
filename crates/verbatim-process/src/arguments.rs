//! The launch arguments the supervisor gives its children on their command
//! lines, defined once for the end that builds them and the end that
//! parses them: an outpost's ([`OutpostArguments`]) and the focus
//! listener's ([`ListenerArguments`]), each with its command line and its
//! parse. Each executable's `main` parses its own and refuses the other's:
//! the listener's always begin with `--listener`, which an outpost refuses,
//! and the listener refuses an outpost's options.

#![forbid(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};

use verbatim_model::{OutpostId, Pid};

/// `argument` quoted by Windows' command-line rules, the inverse of `CommandLineToArgvW`: one
/// that is empty or holds a space, a tab, a newline or a quote is enclosed
/// in quotes; a quote inside it is preceded by a backslash; backslashes
/// before a quote, or before the closing quote, are doubled. Any other is
/// given as it is.
#[must_use]
pub fn quote(argument: &OsStr) -> OsString {
    /// `"`.
    const QUOTE: u16 = 0x22;
    /// `\`.
    const BACKSLASH: u16 = 0x5C;
    let wide: Vec<u16> = argument.encode_wide().collect();
    let plain = !wide.is_empty()
        && !wide.iter().any(|&unit| {
            [u16::from(b' '), u16::from(b'\t'), u16::from(b'\n'), QUOTE].contains(&unit)
        });
    if plain {
        return argument.to_owned();
    }
    let mut quoted = vec![QUOTE];
    let mut backslashes = 0_usize;
    for unit in wide {
        if unit == BACKSLASH {
            backslashes = backslashes.saturating_add(1);
            continue;
        }
        let doubled = if unit == QUOTE {
            backslashes.saturating_mul(2).saturating_add(1)
        } else {
            backslashes
        };
        quoted.extend(std::iter::repeat_n(BACKSLASH, doubled));
        quoted.push(unit);
        backslashes = 0;
    }
    quoted.extend(std::iter::repeat_n(
        BACKSLASH,
        backslashes.saturating_mul(2),
    ));
    quoted.push(QUOTE);
    OsString::from_wide(&quoted)
}

/// How an outpost reads its application, fixed for its whole life. The
/// supervisor passes it on each outpost's command line, from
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

/// The flag a listener's arguments begin with.
pub const LISTENER_ARG: &str = "--listener";

/// The flag of a process's own generation: Core's, from the guardian, and a
/// reader's ([`verbatim_model::ReaderGeneration`]), from Core.
pub const GENERATION: &str = "--generation";

/// The command-line option that hands the focus listener the pids of the
/// processes Verbatim ignores ([`crate::held::IgnoredProcesses`]).
pub const IGNORE_PIDS_ARG: &str = "--ignore-pids";

/// The pids `value` lists, `None` for a list that names something other
/// than a process, which is written to standard error, the one place a
/// process whose command line does not parse reports to, before its usage.
fn ignored(value: &str) -> Option<Vec<Pid>> {
    crate::held::parse_pids(value)
        .map_err(|bad| crate::report_error!("{IGNORE_PIDS_ARG}: {bad}"))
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

/// What an outpost watches, fixed for its life (decision D9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutpostTarget {
    /// One application, by its process id (`--target-pid`).
    Application(Pid),
    /// None yet: a spare, by the supervisor's number for its launch, which
    /// names its log (`--spare`; ADR 0001, "Focus").
    Spare(OutpostId),
}

/// An outpost's launch arguments: `--pipe-in <handle> --pipe-out <handle>`,
/// then `--target-pid <pid>` or `--spare <launch>`, then `--classic-uia`
/// when remote operations are off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutpostArguments {
    /// What it watches.
    pub target: OutpostTarget,
    /// How it reads its application.
    pub options: OutpostOptions,
}

impl OutpostArguments {
    /// The command line, given the child's pipe ends.
    #[must_use]
    pub fn command_line(&self, pipes: Pipes) -> String {
        let Pipes { pipe_in, pipe_out } = pipes;
        let target = match self.target {
            OutpostTarget::Application(pid) => format!("--target-pid {}", pid.get()),
            OutpostTarget::Spare(launch) => format!("--spare {}", launch.0),
        };
        let classic_uia = if self.options.remote_operations {
            ""
        } else {
            " --classic-uia"
        };
        format!("--pipe-in {pipe_in} --pipe-out {pipe_out} {target}{classic_uia}")
    }

    /// The arguments in `args`, the command line after the program's name;
    /// `None` when they are incomplete, name both an application and a
    /// spare, or are a listener's.
    #[must_use]
    pub fn parse(args: &[String]) -> Option<(Pipes, Self)> {
        let mut pipe_in = None;
        let mut pipe_out = None;
        let mut target_pid = None;
        let mut spare = None;
        let mut options = OutpostOptions::default();
        let mut rest = args.iter();
        while let Some(argument) = rest.next() {
            // A bare flag, not a valued option: it consumes no following
            // argument.
            if argument == "--classic-uia" {
                options.remote_operations = false;
                continue;
            }
            // Every other argument, known or not, takes the one after it.
            let value = rest.next();
            match argument.as_str() {
                LISTENER_ARG => return None,
                "--pipe-in" => pipe_in = value.and_then(|value| value.parse().ok()),
                "--pipe-out" => pipe_out = value.and_then(|value| value.parse().ok()),
                "--target-pid" => {
                    target_pid = value
                        .and_then(|value| value.parse().ok())
                        .and_then(Pid::known);
                }
                "--spare" => spare = value.and_then(|value| value.parse().ok()),
                _ => {}
            }
        }
        let target = match (target_pid, spare) {
            (Some(pid), None) => OutpostTarget::Application(pid),
            (None, Some(launch)) => OutpostTarget::Spare(OutpostId(launch)),
            _ => return None,
        };
        Some((
            Pipes {
                pipe_in: pipe_in?,
                pipe_out: pipe_out?,
            },
            Self { target, options },
        ))
    }
}

/// The focus listener's launch arguments: `--listener --pipe-in <handle>
/// --pipe-out <handle> --generation <n>`, then
/// `--ignore-pids <pids>` when any process is ignored.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListenerArguments {
    /// The listener's generation, its launch's id: Core's views and
    /// requests name it, and the listener drops any naming another.
    pub generation: u64,
    /// The processes Verbatim ignores entirely, whose facts the listener
    /// drops.
    pub ignored: Vec<Pid>,
}

impl ListenerArguments {
    /// The command line, given the child's pipe ends.
    #[must_use]
    pub fn command_line(&self, pipes: Pipes) -> String {
        let Pipes { pipe_in, pipe_out } = pipes;
        let ignore = if self.ignored.is_empty() {
            String::new()
        } else {
            let pids: Vec<String> = self
                .ignored
                .iter()
                .map(|pid| pid.get().to_string())
                .collect();
            format!(" {IGNORE_PIDS_ARG} {}", pids.join(","))
        };
        let generation = self.generation;
        format!(
            "{LISTENER_ARG} --pipe-in {pipe_in} --pipe-out {pipe_out} {GENERATION} {generation}{ignore}"
        )
    }

    /// The arguments in `args`, the command line after the program's name;
    /// `None` when they do not begin with [`LISTENER_ARG`], are incomplete
    /// (the pipes and the generation are required), or carry an outpost's
    /// options.
    #[must_use]
    pub fn parse(args: &[String]) -> Option<(Pipes, Self)> {
        if args.first().map(String::as_str) != Some(LISTENER_ARG) {
            return None;
        }
        let mut pipe_in = None;
        let mut pipe_out = None;
        let mut generation = None;
        let mut arguments = Self::default();
        let mut rest = args.iter().skip(1);
        while let Some(argument) = rest.next() {
            let value = rest.next().map_or("", String::as_str);
            match argument.as_str() {
                "--pipe-in" => pipe_in = value.parse().ok(),
                "--pipe-out" => pipe_out = value.parse().ok(),
                GENERATION => generation = value.parse().ok(),
                IGNORE_PIDS_ARG => arguments.ignored = ignored(value)?,
                "--target-pid" | "--spare" | "--classic-uia" | "--attach" => return None,
                _ => {}
            }
        }
        arguments.generation = generation?;
        Some((
            Pipes {
                pipe_in: pipe_in?,
                pipe_out: pipe_out?,
            },
            arguments,
        ))
    }
}

/// The rewrite's readers' launch lines, which Core's shell writes: each
/// executable has one role, so neither line names its role, and an outpost
/// starts with no program, so its line names none.
pub mod rewrite {
    use std::ffi::{OsStr, OsString};

    use super::{GENERATION, IGNORE_PIDS_ARG, OutpostOptions, Pipes};
    use crate::crash::CRASH;
    use crate::log::ProcessName;
    use crate::recording::args::Recording;
    use crate::recording::trace::{InheritedSection, SectionValue};
    use crate::{InheritedLink, InheritedPipes};
    use verbatim_model::{Origin, Pid, ReaderGeneration};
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
        /// link's argument ([`crate::crash::CrashLink::argument`]) and its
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
        /// link's argument ([`crate::crash::CrashLink::argument`]) and its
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
    use std::path::PathBuf;

    use super::rewrite::{ListenerLine, OutpostLine};
    use super::*;
    use crate::recording::args::Recording;
    use crate::recording::trace::{InheritedSection, SectionValue};
    use verbatim_model::ReaderGeneration;

    const PIPES: Pipes = Pipes {
        pipe_in: 412,
        pipe_out: 416,
    };

    /// The seventh reader of the second Core.
    const GENERATION_7: ReaderGeneration = ReaderGeneration {
        core: std::num::NonZeroU32::new(2).unwrap(),
        peer: std::num::NonZeroU64::new(7).unwrap(),
    };

    /// `line` split as a child's command line is, after its program's name.
    fn split(line: &str) -> Vec<String> {
        line.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn an_outposts_arguments_round_trip_through_the_command_line() {
        for (arguments, line) in [
            (
                OutpostArguments {
                    target: OutpostTarget::Application(Pid::of::<1234>()),
                    options: OutpostOptions::default(),
                },
                "--pipe-in 412 --pipe-out 416 --target-pid 1234",
            ),
            (
                OutpostArguments {
                    target: OutpostTarget::Spare(OutpostId(7)),
                    options: OutpostOptions {
                        remote_operations: false,
                    },
                },
                "--pipe-in 412 --pipe-out 416 --spare 7 --classic-uia",
            ),
        ] {
            assert_eq!(arguments.command_line(PIPES), line);
            assert_eq!(
                OutpostArguments::parse(&split(line)),
                Some((PIPES, arguments))
            );
        }
    }

    #[test]
    fn a_listeners_arguments_round_trip_through_the_command_line() {
        for (arguments, line) in [
            (
                ListenerArguments {
                    generation: 1,
                    ignored: Vec::new(),
                },
                "--listener --pipe-in 412 --pipe-out 416 --generation 1",
            ),
            (
                ListenerArguments {
                    generation: 7,
                    ignored: vec![Pid::of::<30>(), Pid::of::<31>()],
                },
                "--listener --pipe-in 412 --pipe-out 416 --generation 7 --ignore-pids 30,31",
            ),
        ] {
            assert_eq!(arguments.command_line(PIPES), line);
            assert_eq!(
                ListenerArguments::parse(&split(line)),
                Some((PIPES, arguments))
            );
        }
    }

    #[test]
    fn each_executable_refuses_the_others_arguments() {
        let listener = ListenerArguments::default().command_line(PIPES);
        let outpost = OutpostArguments {
            target: OutpostTarget::Application(Pid::of::<1234>()),
            options: OutpostOptions::default(),
        }
        .command_line(PIPES);
        assert_eq!(OutpostArguments::parse(&split(&listener)), None);
        assert_eq!(ListenerArguments::parse(&split(&outpost)), None);
        assert_eq!(
            ListenerArguments::parse(&split(
                "--listener --pipe-in 412 --pipe-out 416 --generation 1 --spare 7"
            )),
            None
        );
        assert_eq!(
            ListenerArguments::parse(&split("--listener --pipe-in 412 --pipe-out 416")),
            None,
            "a listener's generation is required"
        );
        for no_process in [
            "--pipe-in 412 --pipe-out 416 --target-pid 0",
            "--pipe-in 412 --pipe-out 416 --target-pid x",
        ] {
            assert_eq!(
                OutpostArguments::parse(&split(no_process)),
                None,
                "{no_process}"
            );
        }
    }

    /// The rewrite readers' lines round-trip, and each refuses the other's
    /// arguments and the old lines' roles, programs and generations.
    #[test]
    fn the_rewrite_lines_round_trip_and_refuse_the_others() {
        /// A line's recording into `section`, copied to `folder`, written or
        /// parsed.
        fn recorded<S>(section: S, folder: &str) -> Recording<S> {
            Recording::Traced {
                section,
                folder: Some(PathBuf::from(folder)),
            }
        }
        let listener = |ignored, windows_crash_dumps| ListenerLine {
            generation: GENERATION_7,
            windows_crash_dumps,
            ignored,
        };
        let outpost = |remote_operations, windows_crash_dumps| OutpostLine {
            generation: GENERATION_7,
            windows_crash_dumps,
            options: OutpostOptions { remote_operations },
        };
        let inherited = |recording| super::rewrite::Inherited {
            pipes: crate::InheritedPipes::named(PIPES),
            crash: None,
            recording,
        };
        for (line, (written, parsed), text) in [
            (
                listener(Vec::new(), false),
                (Recording::Off, Recording::Off),
                "--pipe-in 412 --pipe-out 416 --generation 2.7".to_owned(),
            ),
            (
                listener(vec![Pid::of::<30>(), Pid::of::<31>()], false),
                (Recording::Off, Recording::Off),
                "--pipe-in 412 --pipe-out 416 --generation 2.7 --ignore-pids 30,31".to_owned(),
            ),
            (
                listener(vec![Pid::of::<30>()], true),
                (Recording::Off, Recording::Off),
                "--pipe-in 412 --pipe-out 416 --generation 2.7 --windows-crash-dumps --ignore-pids 30".to_owned(),
            ),
            (
                listener(Vec::new(), false),
                (
                    recorded(SectionValue::raw(7), r"C:\rec"),
                    recorded(InheritedSection::named(7), r"C:\rec"),
                ),
                r"--pipe-in 412 --pipe-out 416 --generation 2.7 --trace 7 --recording-folder C:\rec"
                    .to_owned(),
            ),
        ] {
            assert_eq!(line.command_line(PIPES, None, &written), OsString::from(&text));
            assert_eq!(
                ListenerLine::parse(os_split(&text)),
                Ok((inherited(parsed), line))
            );
        }
        let logged = |line: &OutpostLine| (line.log_name(), line.origin().to_string());
        assert_eq!(
            logged(&outpost(true, false)),
            (
                crate::log::ProcessName::outpost(GENERATION_7.peer),
                "outpost-2.7".to_owned()
            )
        );
        for (line, text) in [
            (
                outpost(true, false),
                "--pipe-in 412 --pipe-out 416 --generation 2.7",
            ),
            (
                outpost(false, true),
                "--pipe-in 412 --pipe-out 416 --generation 2.7 --windows-crash-dumps --classic-uia",
            ),
            (
                outpost(false, false),
                "--pipe-in 412 --pipe-out 416 --generation 2.7 --classic-uia",
            ),
        ] {
            assert_eq!(
                line.command_line(PIPES, None, &Recording::Off),
                OsString::from(text)
            );
            assert_eq!(
                OutpostLine::parse(os_split(text)),
                Ok((inherited(Recording::Off), line))
            );
        }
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

    /// Each argument quoted by `quote` reaches a real child's `args_os`
    /// whole: a space, a trailing backslash, a quote, backslashes before a
    /// quote, and an empty one. (The test harness reads its arguments as
    /// Unicode, so a name that is not is checked by the next test.)
    #[test]
    fn quoted_arguments_reach_a_real_child_whole() {
        use std::os::windows::process::CommandExt as _;
        if std::env::var_os(QUOTE_CHILD).is_some() {
            let given: Vec<OsString> = std::env::args_os().skip(4).collect();
            let expected: Vec<OsString> = expected_arguments();
            assert_eq!(given, expected, "{expected:?}");
            return;
        }
        let mut line = OsString::new();
        for argument in expected_arguments() {
            line.push(" ");
            line.push(quote(&argument));
        }
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "arguments::tests::quoted_arguments_reach_a_real_child_whole",
                "--",
            ])
            .raw_arg(&line)
            .env(QUOTE_CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success(), "{line:?}");
    }

    /// The variable that makes the test above its own child.
    const QUOTE_CHILD: &str = "VERBATIM_QUOTE_CHILD";

    fn expected_arguments() -> Vec<OsString> {
        vec![
            OsString::from(r"C:\my rec"),
            OsString::from(r"C:\my rec\"),
            OsString::from(r#"say "hi""#),
            OsString::from(r#"a\\"b"#),
            OsString::new(),
            OsString::from("plain"),
        ]
    }

    /// A name that is not valid Unicode keeps its code units through
    /// `quote`, and a trailing backslash is doubled before the closing
    /// quote.
    #[test]
    fn quote_keeps_code_units_and_doubles_a_closing_backslash() {
        use std::os::windows::ffi::OsStringExt as _;
        let name = OsString::from_wide(&[0x43, 0xD800, 0x20, 0x5C]);
        let quoted: Vec<u16> = quote(&name).encode_wide().collect();
        assert_eq!(quoted, [0x22, 0x43, 0xD800, 0x20, 0x5C, 0x5C, 0x22]);
    }
}
