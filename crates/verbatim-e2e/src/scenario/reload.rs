//! A scenario file's `reload` step: a module's rules written beside the
//! Verbatim of the run, and the reload of that module asked for through the
//! control plane. The run removes the module as it ends. One that was cut short
//! leaves it to the next, as a remote run stages nothing: what it wrote is known
//! by a harness folder made first ([`MARK`]).

use std::io;

use verbatim_control::client::ok_or_error;
use verbatim_control::protocol::{Frame, ReloadOf, ReplyPayload, Request};
use verbatim_rule_types::ModuleName;

use super::{DOCUMENT_MARKER, ScenarioRun};
use crate::agent_client::AgentClient;

/// What follows [`DOCUMENT_MARKER`] and comes before a module's name in the name
/// of the folder that says a run wrote that module.
const MARK: &str = "module-";

/// Verbatim's own modules, in the folder of its executable.
const MODULES: &str = r"extensions\builtin";

/// Writes `rules` as those of the module `module` beside the Verbatim in
/// `directory`.
///
/// # Errors
///
/// A module of that name is there that no run wrote, which would be lost as the
/// run ends; or a request fails.
fn write_module(
    agent: &mut AgentClient,
    directory: &str,
    module: &ModuleName,
    rules: &[u8],
) -> io::Result<()> {
    let name = module.as_str();
    let modules = format!(r"{directory}\{MODULES}");
    let written = written_modules(agent, directory)?;
    if !written.iter().any(|it| it.is_same_folder(module)) {
        let there = agent.list_folders(&modules)?;
        let mut there = there.iter().filter_map(|name| ModuleName::new(name));
        if there.any(|it| it.is_same_folder(module)) {
            return Err(io::Error::other(format!(
                "{name} is one of Verbatim's own modules, which a scenario does not replace"
            )));
        }
        let mark = format!(r"{directory}\{DOCUMENT_MARKER}{MARK}{name}\written");
        agent.write_file(&mark, &[])?;
    }
    agent.write_file(&format!(r"{modules}\{name}\module.toml"), rules)
}

/// The modules that runs wrote beside the Verbatim in `directory`.
fn written_modules(agent: &mut AgentClient, directory: &str) -> io::Result<Vec<ModuleName>> {
    let folders = agent.list_folders(directory)?;
    let of = |name: &String| {
        let name = name.strip_prefix(DOCUMENT_MARKER)?.strip_prefix(MARK)?;
        ModuleName::new(name)
    };
    Ok(folders.iter().filter_map(of).collect())
}

/// Removes the modules that this run or an earlier one wrote beside the Verbatim
/// in `directory`, each before what says that it was written.
///
/// # Errors
///
/// A request fails, such as for a file held open.
pub(super) fn remove_modules(agent: &mut AgentClient, directory: &str) -> io::Result<()> {
    for module in written_modules(agent, directory)? {
        let name = module.as_str();
        agent.delete_folder(&format!(r"{directory}\{MODULES}\{name}"))?;
        agent.delete_folder(&format!(r"{directory}\{DOCUMENT_MARKER}{MARK}{name}"))?;
    }
    Ok(())
}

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
    /// Returns an error if the file cannot be written ([`write_module`]), or the
    /// request cannot be sent.
    pub(crate) fn ask_reload(
        &mut self,
        module: &ModuleName,
        rules: &[u8],
    ) -> io::Result<AskedReload> {
        let name = module.as_str();
        write_module(&mut self.agent, &self.run_dir, module, rules)?;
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

#[cfg(test)]
mod tests {
    use verbatim_test_temp::TempFolder;

    use super::*;
    use crate::run_recording::tests::agent;

    /// The modules a run wrote are removed, by it or by the next, and nothing
    /// else there; one that no run wrote is not written over.
    #[test]
    fn only_the_modules_a_run_wrote_are_removed() {
        let temp = TempFolder::new("written-modules");
        let directory = temp.path().to_str().expect("text");
        let shipped = temp.join(MODULES).join("Shipped");
        std::fs::create_dir_all(&shipped).expect("make a module");
        let held = |folder: &std::path::Path| {
            let entries = std::fs::read_dir(folder).expect("list the folder");
            let names = entries.map(|entry| entry.expect("an entry").file_name());
            let mut names: Vec<_> = names.collect();
            names.sort();
            names
        };
        let module = |name| ModuleName::new(name).expect("a module's name");
        let mut agent = agent();
        for rules in [&b"mistaken"[..], b"mended"] {
            write_module(&mut agent, directory, &module("Trial"), rules).expect("written");
            let file = temp.join(MODULES).join("Trial").join("module.toml");
            assert_eq!(std::fs::read(file).expect("its rules"), rules);
        }
        write_module(&mut agent, directory, &module("shipped"), b"").expect_err("not its own");
        remove_modules(&mut agent, directory).expect("removed");
        assert_eq!(held(&temp.join(MODULES)), ["Shipped"]);
        assert_eq!(held(temp.path()), ["extensions"]);
    }
}
