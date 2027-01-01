//! `verbatim-synth-host.exe`: one synthesizer, in its own process
//! (decision D18).
//!
//! Core launches it, contained in a kill-on-close job, as
//! `--pipe-in <handle> --pipe-out <handle> --synth <id>`, over two
//! overlapped pipes, and talks to it with the protocol in
//! `verbatim_speech::hosting`. The host builds the named synthesizer's
//! driver and serves Core on its one thread ([`verbatim_synth_host::serve`])
//! until the command pipe closes.
//!
//! The host renders nothing: it only synthesizes, and Core's mixer plays
//! the audio, so recording, device recovery, and mixing stay in one place.

// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]
// Its Windows calls are made here until the shared safe wrappers take them, which is
// open work in the resilience phase.
#![allow(unsafe_code)]

use std::process::ExitCode;
use std::sync::Arc;

use verbatim_log::Category;
use verbatim_log::report_error;
use verbatim_process::links::start_fault;
use verbatim_process_record::log;
use verbatim_speech::hosting::synth_ids;
use verbatim_speech::{SynthDriver, SynthError};
use verbatim_synth_host::{parse_args, serve};
use verbatim_win32::event::Event;

fn main() -> ExitCode {
    log::write_panics();
    let Some((pipe_in, pipe_out, synth)) = parse_args(&std::env::args().collect::<Vec<_>>()) else {
        report_error!(
            "usage: verbatim-synth-host --pipe-in <handle> --pipe-out <handle> --synth <id>"
        );
        return ExitCode::from(2);
    };
    // Core redirects this process's output to a log file of its own.
    let name = log::ProcessName::synth(&synth);
    log::start(name, None, log::Chosen::from_env());
    // A debug build's start fault, under `synth:`: its one is `panic`, a
    // panic once its log has started.
    let fault = match start_fault::read(start_fault::Taker::Synth, &[("panic", ())]) {
        Ok(fault) => fault,
        Err(refused) => {
            report_error!("the synthesizer host cannot start: {refused}");
            log::finish(verbatim_recording::recorder::quit());
            return ExitCode::FAILURE;
        }
    };
    assert!(
        fault.is_none(),
        "the synthesizer host's fault: a panic on purpose"
    );
    if let Err(error) = verbatim_win32::clock::start() {
        report_error!("the run's clock cannot be read: {error}");
        log::finish(verbatim_recording::recorder::quit());
        return ExitCode::FAILURE;
    }
    // SAFETY: Core passes the values of the pipe ends it created for this
    // process, which inherited them and uses them nowhere else;
    // `inherited_pipe_handles` checks that they are distinct open pipes, so
    // a malformed command line fails here.
    let pipes =
        unsafe { verbatim_process::links::inherited::inherited_pipe_handles(pipe_in, pipe_out) };
    let Ok((commands, replies)) = pipes.inspect_err(|error| report_error!("{error}")) else {
        log::finish(verbatim_recording::recorder::quit());
        return ExitCode::from(2);
    };

    let code = serve(commands, replies, |command_event| {
        // Logged before and after building the synthesizer, so a host that
        // never becomes ready shows in its log where it stopped.
        verbatim_log::info!(Category::Synthesizers, %synth, "synthesizer host starting");
        let building = std::time::Instant::now();
        let driver = build(&synth, command_event)?;
        verbatim_log::info!(
            Category::Synthesizers,
            %synth, elapsed_ms = building.elapsed().as_millis(), "synthesizer host ready"
        );
        Ok(driver)
    });
    log::finish(verbatim_recording::recorder::quit());
    code
}

/// Builds the driver of the named synthesizer. `OneCore`, which waits for
/// its synthesizer, waits on the command event as well.
fn build(synth: &str, command_event: &Arc<Event>) -> Result<Box<dyn SynthDriver>, SynthError> {
    match synth {
        synth_ids::ESPEAK => Ok(Box::new(verbatim_synth_espeak::EspeakSynth::new()?)),
        synth_ids::ONECORE => Ok(Box::new(
            verbatim_synth_onecore::OneCoreSynth::new()?.interrupted_by(Arc::clone(command_event)),
        )),
        other => Err(SynthError::Unavailable(format!(
            "this host has no synthesizer named {other}"
        ))),
    }
}
