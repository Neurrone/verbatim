//! The reload of the rules: the files read again off Core's thread, a new
//! generation begun by one job of Core's queue, and its answer once the
//! listener has taken it, its hook thread perhaps not yet, or has ended.
//!
//! Core waits for no outpost. A pipe keeps order, so what an outpost is asked
//! after its rules is read under them.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use verbatim_control_protocol::{ModuleReload, ReloadOutcome, ReplyPayload, RuleMessage};
use verbatim_extension_rules::{Refusal, Warning};
use verbatim_model::Phrase;
use verbatim_protocol::peer::batch::Malformed;
use verbatim_protocol::peer::{PeerGeneration, ToAssignedOutpost, ToListener};
use verbatim_rule_types::{Module, ModuleName, RulesGeneration, RulesInUse};

use super::{BuiltInModules, Generation, GoodModule, ReadModule};
use crate::machinery::cx::Cx;
use crate::machinery::jobs::queue::{Entry, Running};
use crate::machinery::processes::links::{Peer, ToChild};
use crate::machinery::reducer::harness::{Answer, ForClient, Reply};
use crate::machinery::reducer::started::About;
use crate::machinery::reducer::{Decision, Effect, Shared, ShellAct};

/// Which modules a reload is of, a name parsed.
pub type ReloadOf = verbatim_control_protocol::ReloadOf<ModuleName>;

/// What a reload that was carried out came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RulesReloaded {
    /// The generation in force, whether or not this reload began it.
    generation: RulesGeneration,
    /// Each module it was of.
    modules: Vec<ModuleReload>,
}

/// Why a reload was not carried out: nothing changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotReloaded {
    /// Another is under way.
    UnderWay,
    /// The modules' folder could not be read, for this reason.
    Unread(String),
}

impl fmt::Display for NotReloaded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnderWay => f.write_str("A reload is under way"),
            Self::Unread(reason) => f.write_str(reason),
        }
    }
}

/// How a request for a reload is answered.
pub type ReloadAnswer = Result<RulesReloaded, NotReloaded>;

impl ForClient for ReloadAnswer {
    fn payload(self) -> Result<ReplyPayload, String> {
        match self {
            Ok(RulesReloaded {
                generation,
                modules,
            }) => Ok(ReplyPayload::RulesReloaded {
                generation: generation.get(),
                modules,
            }),
            Err(why) => Err(why.to_string()),
        }
    }
}

/// The one answer to a [`ShellAct::ReadModules`](crate::ShellAct::ReadModules), handed back in
/// [`Input::ModulesRead`](crate::Input::ModulesRead) whether or not the
/// folder could be read. Only a reload makes one, so the files are read for
/// one at a time.
#[derive(Debug, serde::Serialize)]
pub struct ModulesTicket(());

/// Only a test of a shell, which runs no reducer, asks by itself.
#[cfg(feature = "sim")]
impl ModulesTicket {
    /// The ticket of a read that no reducer asked for.
    #[must_use]
    pub const fn fixture() -> Self {
        Self(())
    }
}

/// The reload under way, the reducer's own. One under way has no saved form,
/// since its reply has none, so Core is not quiet meanwhile.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) enum Reload {
    #[default]
    Idle,
    /// The files are read, or what was read waits in the queue as [`Job`].
    #[serde(skip)]
    Reading {
        of: ReloadOf,
        reply: Reply<ReloadAnswer>,
    },
    /// The new generation is in force in Core, and this listener was written
    /// it: its word that it uses it, or its end, is awaited.
    #[serde(skip)]
    Changing {
        listener: PeerGeneration,
        done: RulesReloaded,
        said: Vec<Phrase>,
        reply: Reply<ReloadAnswer>,
    },
}

impl Reload {
    pub(in crate::machinery) const fn is_under_way(&self) -> bool {
        !matches!(self, Self::Idle)
    }
}

/// What a step of the rules changed, which Core's step follows
/// ([`Shared::rules_changed`]): the rules themselves queue no phrase and no read of
/// the focus. Each holds what is still to be said of a reload that ended, nothing
/// where none did.
#[must_use = "what a reload says is lost with it"]
#[derive(Debug)]
pub(in crate::machinery) enum Changed {
    /// The generations the listener uses.
    InUse(Vec<Phrase>),
    /// Nothing that a listener running uses.
    NotInUse(Vec<Phrase>),
}

/// The job that begins the generation of the files read, between two others,
/// so that none sees its rules change under it.
#[derive(Debug)]
pub struct Job(pub(in crate::machinery) BuiltInModules);

impl From<Job> for crate::features::Job {
    fn from(job: Job) -> Self {
        Self::Rules(job)
    }
}

impl Entry for Job {
    fn name(&self) -> &'static str {
        "rules"
    }

    fn about(&self) -> About {
        About::NOTHING
    }

    fn run(self, cx: Cx) -> Running {
        Box::pin(async move {
            cx.with(true, move |shared| {
                let changed = shared.modules_read(self.0);
                shared.rules_changed(changed);
            });
            Ok(())
        })
    }
}

/// The modules after a reload, with what it did.
struct Next {
    modules: BTreeMap<ModuleName, Arc<Module>>,
    outcomes: Vec<ModuleReload>,
    /// Those that changed or were named, then each refusal.
    said: Vec<Phrase>,
}

impl Generation {
    /// What this generation becomes by a reload of `of`, given `read`, all
    /// that the folder holds. A module refused keeps its running version.
    /// Folders are told apart as Windows does, so one renamed by its case
    /// alone is the same module.
    fn reloaded(&self, of: &ReloadOf, read: Vec<ReadModule>) -> Next {
        let is_of = |name: &ModuleName| match of {
            ReloadOf::All => true,
            ReloadOf::Module(only) => only.is_same_folder(name),
        };
        let is_named = matches!(of, ReloadOf::Module(_));
        let mut modules = self.modules.clone();
        let mut outcomes = Vec::new();
        let (mut reloaded, mut failed) = (Vec::new(), Vec::new());
        let mut found = Vec::new();
        for ReadModule { folder, outcome } in read {
            let name = ModuleName::new(&folder);
            // A folder whose name can be no module's is of every module alone.
            if !name.as_ref().map_or(!is_named, is_of) {
                continue;
            }
            let running = name.as_ref().and_then(|name| self.running(name));
            let outcome = match outcome {
                Ok(GoodModule {
                    name,
                    module,
                    warnings,
                }) => {
                    if is_named || running.is_none_or(|(_, before)| *before != module) {
                        reloaded.push(folder.clone());
                    }
                    let rule_count = u32::try_from(module.rule_count()).unwrap_or(u32::MAX);
                    if let Some((before, _)) = running {
                        modules.remove(before);
                    }
                    modules.insert(name, module);
                    ReloadOutcome::Loaded {
                        rule_count,
                        warnings: warnings.iter().map(warned).collect(),
                    }
                }
                Err(refusals) => {
                    failed.push(Phrase::ModuleReloadFailed {
                        module: folder.clone(),
                        reason: refusals.first().map_or_default(first_line),
                    });
                    ReloadOutcome::Refused {
                        refusals: refusals.iter().map(refused).collect(),
                        old_still_runs: running.is_some(),
                    }
                }
            };
            found.extend(name);
            outcomes.push(ModuleReload {
                module: folder,
                outcome,
            });
        }
        let is_found = |name: &ModuleName| found.iter().any(|each| each.is_same_folder(name));
        for name in self.modules.keys() {
            if is_of(name) && !is_found(name) {
                modules.remove(name);
                reloaded.push(name.as_str().to_owned());
                outcomes.push(ModuleReload {
                    module: name.as_str().to_owned(),
                    outcome: ReloadOutcome::Removed,
                });
            }
        }
        if let (ReloadOf::Module(name), []) = (of, &*outcomes) {
            let reason = "there is no module of this name".to_owned();
            failed.push(Phrase::ModuleReloadFailed {
                module: name.as_str().to_owned(),
                reason: reason.clone(),
            });
            outcomes.push(ModuleReload {
                module: name.as_str().to_owned(),
                outcome: ReloadOutcome::Refused {
                    refusals: vec![RuleMessage {
                        rule: None,
                        key: String::new(),
                        reason,
                    }],
                    old_still_runs: false,
                },
            });
        }
        let mut said: Vec<_> = reloaded.into_iter().map(Phrase::ModuleReloaded).collect();
        said.append(&mut failed);
        if said.is_empty() {
            said.push(Phrase::RulesReloaded);
        }
        Next {
            modules,
            outcomes,
            said,
        }
    }

    /// The running module of `name`'s folder.
    fn running(&self, name: &ModuleName) -> Option<(&ModuleName, &Arc<Module>)> {
        let mut modules = self.modules.iter();
        modules.find(|(each, _)| each.is_same_folder(name))
    }
}

fn first_line(said: &impl ToString) -> String {
    let said = said.to_string();
    said.lines().next().unwrap_or_default().to_owned()
}

fn refused(refusal: &Refusal) -> RuleMessage {
    RuleMessage {
        rule: refusal.rule.as_ref().map(ToString::to_string),
        key: refusal.key.clone(),
        reason: refusal.reason.clone(),
    }
}

fn warned(warning: &Warning) -> RuleMessage {
    RuleMessage {
        rule: warning.rule.as_ref().map(ToString::to_string),
        key: warning.key.clone(),
        reason: warning.reason.clone(),
    }
}

impl Shared {
    /// A reload of `of` is asked for: the files are read for it, or it is
    /// refused while another is under way.
    pub(in crate::machinery) fn reload(&mut self, of: ReloadOf, reply: Reply<ReloadAnswer>) {
        if self.core.reducer.reload.is_under_way() {
            return self.reload_answered(reply, Err(NotReloaded::UnderWay));
        }
        self.core.reducer.reload = Reload::Reading { of, reply };
        self.effects
            .push(Effect::Act(ShellAct::ReadModules(ModulesTicket(()))));
    }

    /// The files were read as `read`, and this is the turn of what they
    /// change: the generation begins if the running rules differ, and is
    /// written to every reader that judges.
    fn modules_read(&mut self, read: BuiltInModules) -> Changed {
        let (of, reply) = match std::mem::take(&mut self.core.reducer.reload) {
            Reload::Reading { of, reply } => (of, reply),
            // Only the ticket of one being read brings the files.
            other @ (Reload::Idle | Reload::Changing { .. }) => {
                self.core.reducer.reload = other;
                return Changed::NotInUse(Vec::new());
            }
        };
        let read = match read {
            BuiltInModules::Listed(read) => read,
            BuiltInModules::Unlisted(reason) => return self.not_reloaded(reply, reason),
        };
        let running = self.core.rules.newest();
        let Next {
            modules,
            outcomes,
            said,
        } = running.reloaded(&of, read);
        let mut done = RulesReloaded {
            generation: running.number,
            modules: outcomes,
        };
        let mut listener = None;
        if modules != running.modules {
            let Some(begun) = self.core.rules.begin(modules).map(Arc::clone) else {
                return self.not_reloaded(reply, "no more rules can be numbered".to_owned());
            };
            done.generation = begun.number;
            listener = self.send_rules(&begun);
        }
        if let Some(listener) = listener {
            self.core.reducer.reload = Reload::Changing {
                listener,
                done,
                said,
                reply,
            };
            // Its own word, or its end, is what ends the reload.
            Changed::NotInUse(Vec::new())
        } else {
            self.reload_answered(reply, Ok(done));
            Changed::NotInUse(said)
        }
    }

    /// Writes the generation `begun` to the listener and to every outpost with
    /// a program, one launched and not yet up included. One not launched yet
    /// is told the newest as it is. Gives the listener written to.
    fn send_rules(&mut self, begun: &Generation) -> Option<PeerGeneration> {
        let programs: Vec<_> = self.core.links.programs().map(|(run, _)| run).collect();
        for run in programs {
            let Some(outpost) = self.core.links.serving(Peer::Outpost(run)) else {
                continue;
            };
            if self.core.links.linked(outpost).is_none() {
                continue;
            }
            let rules = ToAssignedOutpost::Rules(begun.window_rules());
            if let Some((_, _, open)) = self.core.links.sending(outpost) {
                open.send(&mut self.effects, ToChild::Assigned(rules), None);
            }
        }
        let listener = self.core.links.serving(Peer::Listener)?;
        let (_, _, open) = self.core.links.sending(listener)?;
        let rules = ToListener::Rules(begun.listener_rules());
        open.send(&mut self.effects, ToChild::Listener(rules), None);
        Some(listener)
    }

    /// The listener `from` says which generations it uses. The older ones go,
    /// and a reload that waited for it ends.
    pub(in crate::machinery) fn rules_in_use(
        &mut self,
        from: PeerGeneration,
        used: RulesInUse,
    ) -> Changed {
        if !self.core.rules.in_use(used) {
            // Its use of rules cannot be known, so it is replaced. Its end, followed
            // as it is killed, has ended a reload that waited for it and had it said.
            self.log_own(Decision::Malformed(from, Some(Malformed::Generation)));
            self.kill(from);
            return Changed::NotInUse(Vec::new());
        }
        Changed::InUse(
            self.changed_over(|listener, begun| listener == from && begun == used.newest()),
        )
    }

    /// The listener `ended`: a reload that waited for it ends, as no process
    /// uses the rules before.
    pub(in crate::machinery) fn listener_with_rules_ended(
        &mut self,
        ended: PeerGeneration,
    ) -> Changed {
        Changed::NotInUse(self.changed_over(|listener, _| listener == ended))
    }

    /// Answers the reload that waits for its listener where `is_over`, given
    /// that listener and the generation begun, and gives what is to be said.
    fn changed_over(
        &mut self,
        is_over: impl FnOnce(PeerGeneration, RulesGeneration) -> bool,
    ) -> Vec<Phrase> {
        match std::mem::take(&mut self.core.reducer.reload) {
            Reload::Changing {
                listener,
                done,
                said,
                reply,
            } if is_over(listener, done.generation) => {
                self.reload_answered(reply, Ok(done));
                said
            }
            other @ (Reload::Idle | Reload::Reading { .. } | Reload::Changing { .. }) => {
                self.core.reducer.reload = other;
                Vec::new()
            }
        }
    }

    /// The reload changed nothing, for `reason`.
    fn not_reloaded(&mut self, reply: Reply<ReloadAnswer>, reason: String) -> Changed {
        let said = Phrase::ReloadFailed(first_line(&reason));
        self.reload_answered(reply, Err(NotReloaded::Unread(reason)));
        Changed::NotInUse(vec![said])
    }

    fn reload_answered(&mut self, reply: Reply<ReloadAnswer>, answer: ReloadAnswer) {
        self.effects
            .push(Effect::Answer(Answer::reload(reply, answer)));
    }
}
