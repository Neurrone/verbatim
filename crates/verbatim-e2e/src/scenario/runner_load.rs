//! The machine's load, read while a scenario runs.

use verbatim_agent::protocol::{ProcessLoad, RunnerLoad};
use verbatim_model::Tenths;

use super::{RUNNER_LOAD_FILE_STEM, RUNNER_LOAD_INTERVAL, RUNNER_LOAD_TIMEOUT, ScenarioRun};
use crate::agent_client::AgentClient;

impl ScenarioRun {
    /// Records the machine's load as a failed body ends, after the wait
    /// chains of any window not responding and before any dump, so it is
    /// read as near the failure as it can be: processor and memory use,
    /// the disks' queue, the processes that spent the most processor time
    /// over [`RUNNER_LOAD_INTERVAL`], and the Desktop Window Manager
    /// (`Request::RunnerLoad`). Kept as `runner-load.txt` in the scenario's
    /// artifacts. Returns a note for the failure's message; `None` when
    /// this body's failure has recorded it already.
    pub fn record_runner_load(&mut self) -> Option<String> {
        if self.runner_load.is_some() {
            return None;
        }
        let (lines, summary) = read_runner_load(&mut self.agent);
        self.runner_load = Some(lines);
        Some(format!("{summary}; see {RUNNER_LOAD_FILE_STEM}.txt"))
    }
}

/// The machine's load, read by the agent ([`AgentClient::runner_load`]),
/// one fact a line, and summed up in one line
/// ([`describe_runner_load`]); one line saying why when it could not be
/// read.
pub(super) fn read_runner_load(agent: &mut AgentClient) -> (Vec<String>, String) {
    match agent.runner_load(RUNNER_LOAD_INTERVAL, RUNNER_LOAD_TIMEOUT) {
        Ok(load) => describe_runner_load(&load),
        Err(error) => {
            let why = format!("the machine's load could not be read: {error}");
            (vec![why.clone()], why)
        }
    }
}

/// `tenths` of a percent, as a percentage with one decimal.
fn percent(tenths: u32) -> String {
    format!("{}.{}%", tenths / 10, tenths % 10)
}

/// `hundredths` as a number with two decimals.
fn hundredths(hundredths: u32) -> String {
    format!("{}.{:02}", hundredths / 100, hundredths % 100)
}

/// The names of the running services in process `pid`, none when the
/// services' list was not read.
fn services_in(load: &RunnerLoad, pid: u32) -> Vec<&str> {
    load.services.as_ref().map_or_else(
        |_| Vec::new(),
        |services| {
            services
                .iter()
                .filter(|service| service.pid == pid)
                .map(|service| service.name.as_str())
                .collect()
        },
    )
}

/// A process's name, with its services (`services`) if any, and its share
/// of the processors, for the summary line.
fn named_load(process: &ProcessLoad, services: &[&str]) -> String {
    let runs = if services.is_empty() {
        String::new()
    } else {
        format!(" ({})", services.join(", "))
    };
    format!(
        "{}{runs} {}",
        process.name,
        percent(process.processor_tenths)
    )
}

/// One process's use, on one line, ending with the services it runs, if
/// any (`services`).
fn describe_process_load(process: &ProcessLoad, services: &[&str]) -> String {
    let runs = if services.is_empty() {
        String::new()
    } else {
        format!(", services {}", services.join(", "))
    };
    format!(
        "{} pid {}: {} of the processors, {} ms in all, {} threads, working set {} KB{runs}",
        process.name,
        process.pid,
        percent(process.processor_tenths),
        Tenths(process.processor_us),
        process.threads,
        process.working_set_kb,
    )
}

/// The machine's load (`load`), one fact a line: how long it took, the
/// processor use, memory, the disks' queue, each `dwm.exe`, then the
/// processes that spent the most processor time, each with the services it
/// runs; each part not read says why. And one line summing up the
/// processor, memory and disk figures, the three busiest processes with
/// their services, and the Desktop Window Manager.
fn describe_runner_load(load: &RunnerLoad) -> (Vec<String>, String) {
    let mut lines = vec![format!(
        "the machine's load, read in {} ms",
        Tenths(load.elapsed_us)
    )];
    let mut summary = Vec::new();
    match &load.processor {
        Ok(processor) => {
            lines.push(format!(
                "processor: {} busy over {} ms, {} processes",
                percent(processor.busy_tenths),
                Tenths(processor.interval_us),
                processor.processes
            ));
            summary.push(format!("processor {} busy", percent(processor.busy_tenths)));
        }
        Err(error) => {
            lines.push(format!("processor: {error}"));
            summary.push("processor not read".to_owned());
        }
    }
    match &load.memory {
        Ok(memory) => {
            lines.push(format!(
                "memory: {}% in use, {} of {} MB available, commit {} of {} MB available",
                memory.load_percent,
                memory.available_mb,
                memory.total_mb,
                memory.commit_available_mb,
                memory.commit_limit_mb
            ));
            summary.push(format!("memory {}% in use", memory.load_percent));
        }
        Err(error) => {
            lines.push(format!("memory: {error}"));
            summary.push("memory not read".to_owned());
        }
    }
    match &load.disk {
        Ok(disk) => {
            lines.push(format!(
                "disks' queue: {} at the end, {} on average",
                hundredths(disk.current_hundredths),
                hundredths(disk.average_hundredths)
            ));
            summary.push(format!(
                "disks' queue {} on average",
                hundredths(disk.average_hundredths)
            ));
        }
        Err(error) => {
            lines.push(format!("disks' queue: {error}"));
            summary.push("disks' queue not read".to_owned());
        }
    }
    if let Err(error) = &load.services {
        lines.push(format!("services: {error}"));
    }
    let services_of = |pid: u32| services_in(load, pid);
    let mut busiest = String::new();
    if let Ok(processor) = &load.processor {
        if processor.dwm.is_empty() {
            lines.push("dwm.exe: none running".to_owned());
        }
        let describe =
            |process: &ProcessLoad| describe_process_load(process, &services_of(process.pid));
        lines.extend(processor.dwm.iter().map(describe));
        lines.push(format!(
            "the {} processes that spent the most processor time over the interval:",
            processor.top.len()
        ));
        lines.extend(processor.top.iter().map(describe));
        let named = |process: &ProcessLoad| named_load(process, &services_of(process.pid));
        let dwm = if processor.dwm.is_empty() {
            "no dwm.exe".to_owned()
        } else {
            processor
                .dwm
                .iter()
                .map(named)
                .collect::<Vec<_>>()
                .join(", ")
        };
        busiest = format!(
            "; busiest {}; {dwm}",
            processor
                .top
                .iter()
                .take(3)
                .map(named)
                .collect::<Vec<_>>()
                .join(", "),
        );
    }
    let summary = format!("the machine's load: {}{busiest}", summary.join(", "));
    (lines, summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The machine's load is written with each part read, each
    /// `dwm.exe` and the top processes with their services, one a line, and summed up by the
    /// system's figures, the three busiest processes and the Desktop Window
    /// Manager; a part not read says why, in both.
    #[test]
    fn the_machine_s_load_is_described_with_its_busiest_processes() {
        let process = |name: &str, pid, processor_tenths| ProcessLoad {
            name: name.to_owned(),
            pid,
            processor_tenths,
            processor_us: 52_340_250,
            working_set_kb: 91_340,
            threads: 22,
        };
        let dwm = process("dwm.exe", 1180, 5);
        let load = RunnerLoad {
            memory: Ok(verbatim_agent::protocol::MemoryLoad {
                load_percent: 61,
                total_mb: 16_383,
                available_mb: 6_390,
                commit_limit_mb: 20_479,
                commit_available_mb: 9_002,
            }),
            processor: Ok(verbatim_agent::protocol::ProcessorLoad {
                interval_us: 1_003_150,
                busy_tenths: 974,
                processes: 141,
                top: vec![
                    process("MsMpEng.exe", 3804, 612),
                    process("TiWorker.exe", 7716, 250),
                    process("svchost.exe", 9012, 80),
                    dwm.clone(),
                ],
                dwm: vec![dwm],
            }),
            disk: Err("the disks' queue was not read within 5s".to_owned()),
            services: Ok(["wuauserv", "BITS", "EventLog"]
                .into_iter()
                .zip([9012, 9012, 1064])
                .map(|(name, pid)| verbatim_agent::protocol::RunningService {
                    name: name.to_owned(),
                    pid,
                })
                .collect()),
            elapsed_us: 5_001_049,
        };
        let (lines, summary) = describe_runner_load(&load);
        let line = |name: &str, pid, share: &str| {
            format!(
                "{name} pid {pid}: {share} of the processors, 52340.3 ms in all, 22 threads, working set 91340 KB"
            )
        };
        assert_eq!(
            lines,
            vec![
                "the machine's load, read in 5001.0 ms".to_owned(),
                "processor: 97.4% busy over 1003.2 ms, 141 processes".to_owned(),
                "memory: 61% in use, 6390 of 16383 MB available, commit 9002 of 20479 MB available"
                    .to_owned(),
                "disks' queue: the disks' queue was not read within 5s".to_owned(),
                line("dwm.exe", 1180, "0.5%"),
                "the 4 processes that spent the most processor time over the interval:".to_owned(),
                line("MsMpEng.exe", 3804, "61.2%"),
                line("TiWorker.exe", 7716, "25.0%"),
                format!(
                    "{}, services wuauserv, BITS",
                    line("svchost.exe", 9012, "8.0%")
                ),
                line("dwm.exe", 1180, "0.5%"),
            ]
        );
        assert_eq!(
            summary,
            "the machine's load: processor 97.4% busy, memory 61% in use, disks' queue not read; busiest MsMpEng.exe 61.2%, TiWorker.exe 25.0%, svchost.exe (wuauserv, BITS) 8.0%; dwm.exe 0.5%"
        );
        let unread = RunnerLoad {
            services: Err("the services' list was not read within 5s".to_owned()),
            ..load
        };
        let (lines, summary) = describe_runner_load(&unread);
        assert_eq!(
            lines,
            vec![
                "the machine's load, read in 5001.0 ms".to_owned(),
                "processor: 97.4% busy over 1003.2 ms, 141 processes".to_owned(),
                "memory: 61% in use, 6390 of 16383 MB available, commit 9002 of 20479 MB available"
                    .to_owned(),
                "disks' queue: the disks' queue was not read within 5s".to_owned(),
                "services: the services' list was not read within 5s".to_owned(),
                line("dwm.exe", 1180, "0.5%"),
                "the 4 processes that spent the most processor time over the interval:".to_owned(),
                line("MsMpEng.exe", 3804, "61.2%"),
                line("TiWorker.exe", 7716, "25.0%"),
                line("svchost.exe", 9012, "8.0%"),
                line("dwm.exe", 1180, "0.5%"),
            ]
        );
        assert_eq!(
            summary,
            "the machine's load: processor 97.4% busy, memory 61% in use, disks' queue not read; busiest MsMpEng.exe 61.2%, TiWorker.exe 25.0%, svchost.exe 8.0%; dwm.exe 0.5%"
        );
    }
}
