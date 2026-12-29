//! A scenario file's `reload` step: a module's rules written beside the
//! Verbatim of the run, whose stage the next run makes anew, and the reload of
//! that module asked for through the control plane.

use std::io;

use verbatim_control::client::ok_or_error;
use verbatim_control::protocol::{Frame, ReloadOf, ReplyPayload, Request};
use verbatim_rule_types::ModuleName;

use super::ScenarioRun;

/// A reload asked for and not yet answered.
#[derive(Debug)]
#[must_use = "the step waits for its answer"]
pub(crate) struct AskedReload(u64);

impl ScenarioRun {
    /// Writes `rules` as those of Verbatim's own module `module`, and asks for
    /// that module to be read again, without waiting for the answer.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be written, or the request cannot be
    /// sent.
    pub(crate) fn ask_reload(
        &mut self,
        module: &ModuleName,
        rules: &[u8],
    ) -> io::Result<AskedReload> {
        let name = module.as_str();
        let file = format!(r"{}\extensions\builtin\{name}\module.toml", self.run_dir);
        self.agent.write_file(&file, rules)?;
        self.timeline.push_action("reload", name);
        let control = self.control_client("reload rules (reload)")?;
        let of = ReloadOf::Module(name.to_owned());
        control.send(Request::ReloadRules { of }).map(AskedReload)
    }

    /// Waits for the answer to the reload asked for, refused modules being an
    /// answer too: what was said of them is the step's speech.
    ///
    /// # Errors
    ///
    /// Returns an error if the reload was not carried out, or was not answered
    /// within the bound of the control plane's replies.
    pub(crate) fn reloaded(&mut self, AskedReload(asked): AskedReload) -> io::Result<()> {
        let control = self.control_client("hear of a reload (reload)")?;
        // The connection has subscribed to nothing, and has one request out.
        let frame = ok_or_error(control.next_frame()?)?;
        let modules = match &frame {
            Frame::Reply {
                to,
                payload: ReplyPayload::RulesReloaded { modules, .. },
            } if *to == asked => format!("{modules:?}"),
            Frame::Reply { .. }
            | Frame::Error { .. }
            | Frame::JobStarted { .. }
            | Frame::SpeechQueued { .. }
            | Frame::SpeechStarted { .. }
            | Frame::SpeechEnded { .. }
            | Frame::OutpostEnded { .. }
            | Frame::Sound { .. }
            | Frame::SpeechPaused { .. } => {
                return Err(io::Error::other(format!(
                    "unexpected reply to ReloadRules: {frame:?}"
                )));
            }
        };
        self.timeline.push_action("reloaded", &modules);
        Ok(())
    }
}
