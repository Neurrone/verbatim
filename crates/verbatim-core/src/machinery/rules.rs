//! The rules of extensions as Core holds them: numbered generations, each
//! every running module's rules whole, so that an event is judged by the
//! rules its reader judged it by (`docs/design/extension-rules.md`,
//! "When the rules change while Verbatim runs").

pub(crate) mod reload;

use std::collections::BTreeMap;
use std::sync::Arc;

use verbatim_extension_rules::{
    Action, EventWord, Fact, Judges, Moment, OnEvent, Refusal, Supported, Warning, WindowKey,
};
use verbatim_model::class::Class;
use verbatim_model::{Backend, Phrase};
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_rule_matcher::{Answer, Near, RawWindow, SeenClass, WindowJudge, WindowOutcome};
use verbatim_rule_types::{
    Event, ForPrograms, ListenerRules, Module, ModuleName, Named, ProgramName, Rule,
    RulesGeneration, RulesInUse, UiaKind, WindowRule, WindowRules,
};

use crate::core::{Core, NotSend};

impl Core {
    /// What Core and its readers can act on of a module's file, the one place
    /// that says so: a rule that needs more is refused as its file is loaded.
    /// The rules on windows are judged, by all that Windows says of one but its
    /// program's version and its own build, which nothing here reads yet. Of the
    /// rules on events, the listener judges the refusals it can before it tells
    /// Core: one of an MSAA event by the window's real class and the event's
    /// ids, for every program, since it knows neither the program nor more of
    /// the window without a call, and Core does not judge yet what it leaves.
    #[must_use]
    pub fn supported() -> Supported {
        let windows = Judges {
            actions: [WindowKey::ReadClassAs, WindowKey::ReadWith]
                .map(Action::Window)
                .into(),
            facts: [
                Fact::WindowClass,
                Fact::RawWindowClass,
                Fact::UnwrappedWindowClass,
                Fact::ParentWindowClass,
                Fact::TopLevelWindowClass,
                Fact::WindowControlId,
            ]
            .into(),
            programs: true,
            ..Judges::default()
        };
        let refuses = |facts: &[Fact]| Judges {
            actions: [Action::Event(OnEvent::Word(EventWord::Refuse))].into(),
            facts: facts.iter().copied().collect(),
            ..Judges::default()
        };
        let of_msaa = refuses(&[
            Fact::RawWindowClass,
            Fact::ObjectId,
            Fact::ChildId,
            Fact::IsWindowContent,
        ]);
        let of_uia = Judges {
            programs: true,
            ..refuses(&[
                Fact::WindowClass,
                Fact::RawWindowClass,
                Fact::ParentWindowClass,
                Fact::TopLevelWindowClass,
                Fact::AutomationId,
                Fact::UiaClassName,
            ])
        };
        // UI Automation's changes of a property are heard by an outpost, which
        // judges no refusal. Windows tells of the window in front, so its event
        // is MSAA's too.
        let heard = [
            UiaKind::Focus,
            UiaKind::MenuStart,
            UiaKind::Alert,
            UiaKind::Selection,
            UiaKind::SelectionAdd,
            UiaKind::SelectionRemove,
            UiaKind::LiveRegionChange,
            UiaKind::Notification,
            UiaKind::WindowOpen,
            UiaKind::ToolTipOpen,
        ]
        .map(Event::Uia);
        let hooked = Event::sent_by(Backend::Msaa).into_iter();
        let hooked = hooked.chain([Event::Uia(UiaKind::Foreground)]);
        let early: BTreeMap<_, _> = hooked
            .map(|event| (event, of_msaa.clone()))
            .chain(heard.map(|event| (event, of_uia.clone())))
            .collect();
        let events = early.keys().copied().collect();
        let early = early
            .into_iter()
            .map(|(event, judges)| (Moment::Early(event), judges));
        Supported {
            judged: early.chain([(Moment::BackendChosen, windows)]).collect(),
            events,
            ..Supported::default()
        }
    }
}

/// The built-in modules as they were read: before Core's thread starts, and
/// again at each reload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuiltInModules {
    /// Their folder is missing or could not be read, for this reason.
    Unlisted(String),
    /// What their folder held, in the order it is said in.
    Listed(Vec<ReadModule>),
}

/// One module's folder, and what its file came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadModule {
    /// The folder's name, as the listing gave it.
    folder: String,
    /// The module, or every reason it was refused for.
    outcome: Result<GoodModule, Vec<Refusal>>,
}

impl ReadModule {
    /// The folder `folder`, whose file came to `outcome`: the module, or every
    /// reason it was refused for.
    #[must_use]
    pub const fn new(folder: String, outcome: Result<GoodModule, Vec<Refusal>>) -> Self {
        Self { folder, outcome }
    }

    /// The folder's name, as the listing gave it.
    #[must_use]
    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// The module, or every reason it was refused for.
    ///
    /// # Errors
    ///
    /// Those reasons.
    pub fn outcome(&self) -> Result<&GoodModule, &[Refusal]> {
        self.outcome.as_ref().map_err(Vec::as_slice)
    }
}

/// A module that loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoodModule {
    /// Its name.
    name: ModuleName,
    /// Its rules.
    module: Arc<Module>,
    /// What its author should change though it works.
    warnings: Vec<Warning>,
}

impl GoodModule {
    /// The module `name` of the rules `module`, with `warnings`, what its
    /// author should change though it works.
    #[must_use]
    pub fn new(name: ModuleName, module: Module, warnings: Vec<Warning>) -> Self {
        Self {
            name,
            module: Arc::new(module),
            warnings,
        }
    }

    /// Its rules.
    #[must_use]
    pub fn module(&self) -> &Module {
        &self.module
    }

    /// What its author should change though it works.
    #[must_use]
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }
}

impl BuiltInModules {
    /// A folder that holds none.
    #[must_use]
    pub const fn none() -> Self {
        Self::Listed(Vec::new())
    }

    /// The first generation's modules, and what is said of the others.
    pub(crate) fn into_parts(self) -> (BTreeMap<ModuleName, Arc<Module>>, Vec<Phrase>) {
        match self {
            Self::Unlisted(_) => (BTreeMap::new(), vec![Phrase::BuiltInModulesFailed]),
            Self::Listed(modules) => {
                let mut loaded = BTreeMap::new();
                let mut said = Vec::new();
                for ReadModule { folder, outcome } in modules {
                    // Why it was refused is in the log.
                    if let Ok(good) = outcome {
                        loaded.insert(good.name, good.module);
                    } else {
                        said.push(Phrase::BuiltInModuleFailed(folder));
                    }
                }
                (loaded, said)
            }
        }
    }
}

/// The rules of every module running at one time. What a reader is sent is
/// worked out from it at each send, never kept beside it.
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Generation {
    number: RulesGeneration,
    modules: BTreeMap<ModuleName, Arc<Module>>,
}

impl Generation {
    /// Its number, by which a message names it.
    pub(crate) const fn number(&self) -> RulesGeneration {
        self.number
    }

    /// The first, which holds no module, for a test.
    #[cfg(test)]
    pub(crate) fn none() -> Self {
        Self {
            number: RulesGeneration::FIRST,
            modules: BTreeMap::new(),
        }
    }

    /// The class that a window of the real class `class` is seen as by no rule,
    /// for a test.
    #[cfg(test)]
    pub(crate) fn unruled(class: &str) -> SeenClass {
        let seen = Self::none().on(None).seen(&Class::of(class), Some(0));
        seen.expect("nothing is left open")
    }

    /// How many modules it holds, for a test.
    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        self.modules.len()
    }

    /// What the listener judges by.
    pub(crate) fn listener_rules(&self) -> ListenerRules {
        ListenerRules {
            generation: self.number,
            windows: self.each(|module| &module.window_rules),
            refusals: self.each(|module| &module.refusals),
        }
    }

    /// What the outpost of the program `name` judges by: the window rules of
    /// each module that is for it, those for every program alone where its name
    /// was not read.
    pub(crate) fn window_rules(&self, name: Option<&ProgramName>) -> WindowRules {
        let modules = self.modules.iter();
        let modules = modules.filter(|(_, module)| module.applications.include(name));
        let rules = modules.flat_map(|(name, module)| {
            module.window_rules.iter().map(|rule| Named {
                module: name.clone(),
                id: rule.id.clone(),
                rule: rule.rule.clone(),
            })
        });
        WindowRules {
            generation: self.number,
            rules: rules.collect(),
        }
    }

    /// The rules for the program `name`, those for every program alone where it
    /// is `None`.
    pub(crate) const fn on<'a>(&'a self, name: Option<&'a ProgramName>) -> ProgramRules<'a> {
        ProgramRules { of: self, name }
    }

    /// Every module's rules of the kind `of` picks, each named and with the
    /// programs it is for.
    fn each<R: Clone>(&self, of: impl Fn(&Module) -> &[Rule<R>]) -> Vec<ForPrograms<R>> {
        let modules = self.modules.iter();
        let rules = modules.flat_map(|(name, module)| {
            of(module).iter().map(|rule| ForPrograms {
                programs: module.applications.clone(),
                rule: Named {
                    module: name.clone(),
                    id: rule.id.clone(),
                    rule: rule.rule.clone(),
                },
            })
        });
        rules.collect()
    }
}

/// One generation's rules for the program that a window is of, by which Core
/// judges the window as the readers do.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ProgramRules<'a> {
    of: &'a Generation,
    name: Option<&'a ProgramName>,
}

impl<'a> ProgramRules<'a> {
    fn judge(self) -> WindowJudge<'a, impl Iterator<Item = &'a WindowRule> + Clone> {
        let modules = self.of.modules.values();
        let modules = modules.filter(move |module| module.applications.include(self.name));
        WindowJudge {
            rules: modules.flat_map(|module| module.window_rules.iter().map(|rule| &rule.rule)),
            // Neither is read yet, and a rule that names one is refused as its
            // file is loaded (`Core::supported`).
            windows_build: Answer::Unreadable,
            version: Some(&Answer::Unreadable),
        }
    }

    /// The class a window of the real class `class`, with the control id
    /// `control_id` where that was read, is seen as. `None` is only for a rule
    /// that waits for a fact, and none here does.
    pub(crate) fn seen(self, class: &Class, control_id: Option<i32>) -> Option<SeenClass> {
        match self.judge().seen(RawWindow { class, control_id }) {
            WindowOutcome::Judged(seen) => Some(seen),
            WindowOutcome::Open(_) => None,
        }
    }

    /// The interface the rules say the window of `facts` is read through, `None`
    /// where none says it and its provider is to be asked.
    pub(crate) fn backend(self, facts: &WindowFacts) -> Option<Backend> {
        let raw = |class, control_id| RawWindow {
            class,
            control_id: Some(control_id),
        };
        let window = raw(&facts.window.class, facts.window.control_id);
        let parent = facts.parent.as_ref();
        let parent = parent.map_or(Near::None, |parent| {
            Near::Is(raw(&parent.class, parent.control_id))
        });
        let top_level = Near::Is(raw(&facts.root.class, facts.root.control_id));
        let seen = self.seen(window.class, window.control_id)?;
        match self.judge().backend(window, &seen, parent, top_level) {
            WindowOutcome::Judged(backend) => backend,
            // Every window a rule may name is told.
            WindowOutcome::Open(_) => None,
        }
    }
}

/// The generations Core holds: the one in force, and each older one that the
/// listener may still name in an event. An event holds its own itself, so one
/// that waits never loses the rules it is judged by as they leave here.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Generations {
    _not_send: NotSend,
    #[serde(with = "crate::machinery::saved::held")]
    newest: Arc<Generation>,
    /// By number, each below the newest's.
    #[serde(with = "older")]
    older: BTreeMap<RulesGeneration, Arc<Generation>>,
    /// What the listener last said it uses, from the rules it was launched
    /// with on.
    used: RulesInUse,
}

impl Generations {
    /// The first, of `modules`.
    pub(crate) fn first(modules: BTreeMap<ModuleName, Arc<Module>>) -> Self {
        Self {
            _not_send: NotSend::default(),
            newest: Arc::new(Generation {
                number: RulesGeneration::FIRST,
                modules,
            }),
            older: BTreeMap::new(),
            used: RulesInUse::only(RulesGeneration::FIRST),
        }
    }

    /// Begins the generation of `modules`, which is then the newest, and
    /// keeps the one before. The one way one is made after the first. `None`,
    /// with nothing begun, after the largest number there is.
    pub(crate) fn begin(
        &mut self,
        modules: BTreeMap<ModuleName, Arc<Module>>,
    ) -> Option<&Arc<Generation>> {
        let number = self.newest.number.next()?;
        let begun = Arc::new(Generation { number, modules });
        let before = std::mem::replace(&mut self.newest, begun);
        self.older.insert(before.number, before);
        Some(&self.newest)
    }

    /// The one in force.
    pub(crate) const fn newest(&self) -> &Arc<Generation> {
        &self.newest
    }

    /// The generation numbered `number`, `None` for one not held.
    pub(crate) fn held(&self, number: RulesGeneration) -> Option<&Arc<Generation>> {
        if self.newest.number == number {
            Some(&self.newest)
        } else {
            self.older.get(&number)
        }
    }

    /// The listener uses the generations `used` says: each older one goes, since
    /// no event names it from here on. `false`, with nothing dropped, for one
    /// that is not held, and for one older than it said before, since it takes
    /// the rules in the order they were written.
    pub(crate) fn in_use(&mut self, used: RulesInUse) -> bool {
        let is_held = [used.newest(), used.oldest()]
            .iter()
            .all(|number| self.held(*number).is_some());
        let goes_on = used.newest() >= self.used.newest() && used.oldest() >= self.used.oldest();
        if !(is_held && goes_on) {
            return false;
        }
        self.used = used;
        self.older.retain(|number, _| *number >= used.oldest());
        true
    }

    /// The one in force as a new listener starts with it: every older one
    /// goes, since no listener is left that can name it.
    pub(crate) fn for_new_listener(&mut self) -> &Arc<Generation> {
        self.older.clear();
        self.used = RulesInUse::only(self.newest.number);
        &self.newest
    }
}

/// The older generations saved as their handles.
mod older {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use serde::{Deserializer, Serializer};
    use verbatim_rule_types::RulesGeneration;

    use super::Generation;
    use crate::machinery::saved::Held;

    pub(super) fn serialize<S: Serializer>(
        older: &BTreeMap<RulesGeneration, Arc<Generation>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let handles: Vec<_> = older.values().map(Arc::clone).collect();
        handles.save(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<RulesGeneration, Arc<Generation>>, D::Error> {
        let handles = Vec::<Arc<Generation>>::restore(deserializer)?;
        Ok(handles
            .into_iter()
            .map(|each| (each.number, each))
            .collect())
    }
}

#[cfg(test)]
mod tests;
