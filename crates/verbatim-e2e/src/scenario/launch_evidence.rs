//! The evidence beside a launched process that showed no window.

use std::path::Path;
use std::{fs, io};

use verbatim_agent::protocol::{ForegroundInfo, ProcessDiagnostics, ProcessState};
use verbatim_model::Tenths;

use super::dumps::{ProcessDump, process_dump};
use super::foreground::WindowWaitFailure;
use super::runner_load::read_runner_load;
use super::starting::StartFailure;
use super::wait_chains::window_wait_chains;
use super::{
    LAUNCHED_PROCESS_FILE_STEM, PROCESS_DUMP_TIMEOUT, RUNNER_LOAD_FILE_STEM, WAIT_CHAINS_FILE_NAME,
};
use crate::agent_client::AgentClient;

/// What the harness records when a window a launch was to open did not
/// open, or did not take the foreground, in time: the wait chains
/// ([`window_wait_chains`]), the machine's load ([`read_runner_load`]),
/// and the launched process's processor time, modules and minidump
/// (`Request::ProcessDiagnostics`), each part that could not be read
/// saying why.
#[derive(Clone, Debug)]
pub(crate) struct LaunchEvidence {
    /// The launched process.
    pub(super) pid: u32,
    /// The wait chains, one a line.
    pub(super) chains: Vec<String>,
    /// The machine's load, one fact a line, for
    /// `runner-load-launched-process-<pid>.txt`.
    load: Vec<String>,
    /// The machine's load summed up, for the failure's message.
    pub(super) load_summary: String,
    /// The launched process's state, processor time and modules, one fact
    /// a line ([`describe_process`]), for `launched-process-<pid>.txt`.
    process: Vec<String>,
    /// One line summing the process up, for the failure's message.
    pub(super) summary: String,
    /// The minidump's bytes, for `launched-process-<pid>.dmp`, when it was
    /// written and read.
    pub(super) dump: Option<Vec<u8>>,
}

impl LaunchEvidence {
    /// Records the evidence of the launch of `pid`, whose window, `window`
    /// when it opened, did not open or take the foreground in time, with
    /// `desktop` as the wait ended. The minidump is written by the agent
    /// into `run_dir`, its folder for the harness's files, read back, and
    /// deleted there.
    pub(super) fn record(
        agent: &mut AgentClient,
        run_dir: &str,
        desktop: &ForegroundInfo,
        window: Option<u64>,
        pid: u32,
    ) -> Self {
        let chains = window_wait_chains(agent, desktop, window, pid);
        let (load, load_summary) = read_runner_load(agent);
        let ProcessDump {
            process,
            summary,
            dump,
        } = process_dump(
            agent,
            run_dir,
            (LAUNCHED_PROCESS_FILE_STEM, "launched process"),
            pid,
            PROCESS_DUMP_TIMEOUT,
        );
        Self {
            pid,
            chains,
            load,
            load_summary,
            process,
            summary,
            dump: dump.ok(),
        }
    }
}

/// Writes what a failed start's `error` carries to the scenario's
/// artifacts in `dir`: the logs read when the start failed once Verbatim was
/// launched ([`StartFailure`]).
/// Writes nothing otherwise.
pub(crate) fn write_start_failure(dir: &Path, error: &io::Error) -> io::Result<()> {
    let Some(failure) = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<StartFailure>())
    else {
        return Ok(());
    };
    fs::create_dir_all(dir)?;
    for (name, log) in &failure.logs {
        fs::write(dir.join(name), log)?;
    }
    Ok(())
}

/// Whether the start that failed with `error` had launched Verbatim, so what
/// is recorded on the stage is this run's.
pub(crate) fn launched_verbatim(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(<dyn std::error::Error + Send + Sync>::is::<StartFailure>)
}

/// What was recorded of the launch `error` failed on, when a window wait
/// ran out ([`LaunchEvidence`]).
pub(crate) fn launch_evidence_of(error: &io::Error) -> Option<&LaunchEvidence> {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<WindowWaitFailure>())
        .map(|failure| &failure.evidence)
}

/// Writes what was recorded of each launch in `evidence` to `dir`: every
/// wait chain to [`WAIT_CHAINS_FILE_NAME`], and each launched process's
/// facts and minidump to files named for it
/// ([`LAUNCHED_PROCESS_FILE_STEM`]), with the machine's load as its wait
/// ran out ([`RUNNER_LOAD_FILE_STEM`](super::RUNNER_LOAD_FILE_STEM)). Writes nothing when there is none.
pub(crate) fn write_launch_evidence(dir: &Path, evidence: &[LaunchEvidence]) -> io::Result<()> {
    if evidence.is_empty() {
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    let chains: Vec<&str> = evidence
        .iter()
        .flat_map(|launch| launch.chains.iter().map(String::as_str))
        .collect();
    fs::write(dir.join(WAIT_CHAINS_FILE_NAME), chains.join("\n") + "\n")?;
    for launch in evidence {
        let stem = format!("{LAUNCHED_PROCESS_FILE_STEM}-{}", launch.pid);
        fs::write(
            dir.join(format!("{stem}.txt")),
            launch.process.join("\n") + "\n",
        )?;
        fs::write(
            dir.join(format!("{RUNNER_LOAD_FILE_STEM}-{stem}.txt")),
            launch.load.join("\n") + "\n",
        )?;
        if let Some(dump) = &launch.dump {
            fs::write(dir.join(format!("{stem}.dmp")), dump)?;
        }
    }
    Ok(())
}

/// The facts of process `pid` as the agent read them (`read`), one a
/// line: whether it runs, its processor time, which
/// `System.Windows.Forms` it loaded (`.ni.dll`, the precompiled native
/// image, or `.dll`, compiled as it loads), each module, and the
/// minidump, `<stem>-<pid>.dmp`; and one line summing up the first three,
/// naming the process as `what`.
pub(super) fn describe_process(
    pid: u32,
    (stem, what): (&str, &str),
    read: &ProcessDiagnostics,
) -> (Vec<String>, String) {
    let state = match &read.state {
        Ok(ProcessState::Running) => "running".to_owned(),
        Ok(ProcessState::Exited {
            exit_code: Some(code),
        }) => format!("exited with code {code}"),
        Ok(ProcessState::Exited { exit_code: None }) => "exited".to_owned(),
        Err(error) => format!("state could not be read: {error}"),
    };
    let time = match &read.processor {
        Ok(time) => format!(
            "processor time {} ms in user mode and {} ms in kernel mode",
            Tenths(time.user_us),
            Tenths(time.kernel_us)
        ),
        Err(error) => format!("processor time could not be read: {error}"),
    };
    let forms = match &read.modules {
        Err(error) => {
            format!("System.Windows.Forms unknown, since the modules could not be read: {error}")
        }
        Ok(modules) => modules
            .iter()
            .find_map(|module| {
                let name = Path::new(module).file_name()?.to_str()?;
                if name.eq_ignore_ascii_case("System.Windows.Forms.ni.dll") {
                    Some(format!(
                        "System.Windows.Forms loaded as the precompiled native image {module}"
                    ))
                } else if name.eq_ignore_ascii_case("System.Windows.Forms.dll") {
                    Some(format!(
                        "System.Windows.Forms loaded as the plain assembly {module}"
                    ))
                } else {
                    None
                }
            })
            .unwrap_or_else(|| "System.Windows.Forms not loaded".to_owned()),
    };
    let mut lines = vec![
        format!("process {pid}: {state}"),
        time.clone(),
        forms.clone(),
    ];
    match &read.modules {
        Err(error) => lines.push(format!("modules: {error}")),
        Ok(modules) => {
            lines.push(format!("modules, {} in load order:", modules.len()));
            lines.extend(modules.iter().cloned());
        }
    }
    lines.push(match &read.dump {
        Ok(()) => format!("minidump: {stem}-{pid}.dmp"),
        Err(error) => format!("minidump: {error}"),
    });
    lines.push(format!(
        "read, the minidump included, in {} ms",
        Tenths(read.elapsed_us)
    ));
    let summary = format!("{what} {pid}: {state}, {time}, {forms}");
    (lines, summary)
}

#[cfg(test)]
mod tests {
    use verbatim_agent::protocol::ProcessorTime;

    use super::*;

    /// A launched process is described by its state, its processor time,
    /// which `System.Windows.Forms` it loaded, its modules and its
    /// minidump, with how long the reading took, and summed up by the
    /// first three.
    #[test]
    fn a_launched_process_is_described_with_its_windows_forms_image() {
        let forms = r"C:\Windows\assembly\NativeImages_v4.0.30319_64\System.Windows.Forms\0f8d\System.Windows.Forms.ni.dll";
        let read = ProcessDiagnostics {
            state: Ok(ProcessState::Running),
            processor: Ok(ProcessorTime {
                user_us: 31_250_125,
                kernel_us: 1_500_000,
            }),
            modules: Ok(vec![
                r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe".to_owned(),
                forms.to_owned(),
            ]),
            dump: Ok(()),
            elapsed_us: 41_870_450,
        };
        let (lines, summary) = describe_process(
            14224,
            (LAUNCHED_PROCESS_FILE_STEM, "launched process"),
            &read,
        );
        let time = "processor time 31250.1 ms in user mode and 1500.0 ms in kernel mode";
        let loaded = format!("System.Windows.Forms loaded as the precompiled native image {forms}");
        assert_eq!(
            lines,
            vec![
                "process 14224: running".to_owned(),
                time.to_owned(),
                loaded.clone(),
                "modules, 2 in load order:".to_owned(),
                r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe".to_owned(),
                forms.to_owned(),
                "minidump: launched-process-14224.dmp".to_owned(),
                "read, the minidump included, in 41870.5 ms".to_owned(),
            ]
        );
        assert_eq!(
            summary,
            format!("launched process 14224: running, {time}, {loaded}")
        );
    }

    /// A process that the agent could not open is not told as exited: its
    /// state is the reason.
    #[test]
    fn a_process_that_was_not_read_is_described_by_the_reason() {
        let refused = "process 14224 could not be opened: Access is denied.";
        let read = ProcessDiagnostics {
            state: Err(refused.to_owned()),
            processor: Err(refused.to_owned()),
            modules: Err("no modules".to_owned()),
            dump: Err("no dump".to_owned()),
            elapsed_us: 1_000,
        };
        let (lines, summary) = describe_process(
            14224,
            (LAUNCHED_PROCESS_FILE_STEM, "launched process"),
            &read,
        );
        let state = format!("state could not be read: {refused}");
        let time = format!("processor time could not be read: {refused}");
        let forms = "System.Windows.Forms unknown, since the modules could not be read: no modules";
        assert_eq!(
            lines,
            vec![
                format!("process 14224: {state}"),
                time.clone(),
                forms.to_owned(),
                "modules: no modules".to_owned(),
                "minidump: no dump".to_owned(),
                "read, the minidump included, in 1.0 ms".to_owned(),
            ]
        );
        assert_eq!(
            summary,
            format!("launched process 14224: {state}, {time}, {forms}")
        );
    }
}
