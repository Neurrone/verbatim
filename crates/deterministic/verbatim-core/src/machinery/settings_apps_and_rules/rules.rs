//! The rules of extensions as Core holds them: numbered generations, each
//! every running module's rules whole, so that an event is judged by the
//! rules its reader judged it by (`docs/design/extension-rules.md`,
//! "When the rules change while Verbatim runs").

pub(crate) mod reload;
pub(in crate::machinery) mod source;

pub(in crate::machinery) use source::AtArrival;

use std::collections::BTreeMap;
use std::sync::Arc;

use verbatim_extension_rules::{
    Action, EventWord, Fact, Judges, Moment, OnEvent, Refusal, Supported, Warning, WindowKey,
};
use verbatim_model::{Backend, Phrase};
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_rule_matcher::{Answer, KnownWindow, Near, SeenClass, WindowJudge, WindowOutcome};
use verbatim_rule_types::{
    Applications, ControlFlag, EarlyText, Event, EventFactName, ForPrograms, FurtherName,
    ListenerRules, Module, ModuleName, Named, ProgramName, Rule, RulesGeneration, RulesInUse,
    ToldBy, WindowRule, WindowRules,
};

use crate::core::{Core, NotSend};

impl Core {
    /// What Core and its readers can act on of a module's file: a rule that needs
    /// more is refused as its file is loaded. What Core judges is said in `source`,
    /// and what the readers do here. The rules on windows are judged by all that
    /// Windows says of one and of itself, and by the version of the window's
    /// program where a rule says how the window is read. Of the
    /// rules on events, the listener judges the refusals it can before it tells
    /// Core: one of an MSAA event by the window's real class and the event's
    /// ids, for every program, since it knows neither the program nor more of
    /// the window without a call. A refusal that needs more is Core's.
    #[must_use]
    pub fn supported() -> Supported {
        let read_with_it = FurtherName::ALL
            .iter()
            .copied()
            .filter(|fact| match fact.told_by() {
                ToldBy::Window | ToldBy::Windows => true,
                ToldBy::Program => false,
            });
        let of_a_window = [
            Fact::WindowClass,
            Fact::RawWindowClass,
            Fact::UnwrappedWindowClass,
            Fact::ParentWindowClass,
            Fact::TopLevelWindowClass,
        ];
        let of_a_window = of_a_window
            .into_iter()
            .chain(read_with_it.map(Fact::Further));
        let windows = Judges {
            actions: [WindowKey::ReadClassAs, WindowKey::ReadWith]
                .map(Action::Window)
                .into(),
            facts: of_a_window.clone().collect(),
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
            Fact::Event(EventFactName::ObjectId),
            Fact::Event(EventFactName::ChildId),
            Fact::Flag(ControlFlag::IsWindowContent),
        ]);
        let mut of_uia = Judges {
            programs: true,
            ..refuses(&[
                Fact::WindowClass,
                Fact::RawWindowClass,
                Fact::ParentWindowClass,
                Fact::TopLevelWindowClass,
            ])
        };
        let texts = EarlyText::ALL.iter().map(|text| Fact::Text((*text).into()));
        of_uia.facts.extend(texts);
        let events = source::events();
        let early = events.iter().map(|event| {
            let judges = match event {
                Event::Msaa(_) => &of_msaa,
                Event::Uia(_) => &of_uia,
            };
            (Moment::Early(*event), judges.clone())
        });
        Supported {
            judged: early
                .chain([(Moment::BackendChosen, windows)])
                .chain(source::judged())
                .collect(),
            facts_to_read_with: of_a_window
                .chain([Fact::Further(FurtherName::ApplicationVersion)])
                .collect(),
            behaviours: source::behaviours(),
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
    /// The build of the Windows Core runs on, the same in each, so that all that
    /// judge by a generation judge by one number: `None` for one not read.
    windows_build: Option<u32>,
    modules: BTreeMap<ModuleName, Arc<Module>>,
}

impl Generation {
    /// Its number, by which a message names it.
    pub(crate) const fn number(&self) -> RulesGeneration {
        self.number
    }

    /// The build of the Windows Core runs on.
    pub(crate) const fn windows_build(&self) -> Option<u32> {
        self.windows_build
    }

    /// The first, which holds no module, for a test.
    #[cfg(test)]
    pub(crate) fn none() -> Self {
        Self {
            number: RulesGeneration::FIRST,
            windows_build: None,
            modules: BTreeMap::new(),
        }
    }

    /// The class that a window of the real class `class` is seen as by no rule,
    /// for a test.
    #[cfg(test)]
    pub(crate) fn unruled(class: &str) -> SeenClass {
        let class = verbatim_model::class::Class::of(class);
        let seen = Self::none().on(None).seen(KnownWindow::OfClass(&class));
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
            windows: Arc::new(self.window_rules()),
            refusals: self.each(|module| &module.refusals),
        }
    }

    /// The rules on windows, which every reader is sent: each judges a window by
    /// those for the program that owns it.
    pub(crate) fn window_rules(&self) -> WindowRules {
        WindowRules {
            generation: self.number,
            windows_build: self.windows_build,
            rules: self.each(|module| &module.window_rules),
        }
    }

    /// The same as a judge takes it: no test of one not read holds.
    pub(in crate::machinery) fn build(&self) -> Answer<u32> {
        self.windows_build.map_or(Answer::Unreadable, Answer::Is)
    }

    /// The rules for the program `name`, those for every program alone where it
    /// is `None`.
    pub(crate) const fn on<'a>(&'a self, name: Option<&'a ProgramName>) -> ProgramRules<'a> {
        ProgramRules { of: self, name }
    }

    /// The modules, the lowest layer first: those for any application, then those for
    /// some, and of one layer by name. Whatever goes through them does by this, so that
    /// rules on events, windows and controls have one order.
    fn in_order(&self) -> impl Iterator<Item = (&ModuleName, &Module)> + Clone {
        let is_for_any = |module: &Module| module.applications == Applications::Any;
        let of_layer = move |any| {
            let modules = self.modules.iter().map(|(name, module)| (name, &**module));
            modules.filter(move |(_, module)| is_for_any(module) == any)
        };
        of_layer(true).chain(of_layer(false))
    }

    /// Those for the program `name`, in the same order.
    pub(in crate::machinery) fn for_program<'a>(
        &'a self,
        name: Option<&ProgramName>,
    ) -> impl Iterator<Item = (&'a ModuleName, &'a Module)> + Clone {
        let modules = self.in_order();
        modules.filter(move |(_, module)| module.applications.include(name))
    }

    /// Every module's rules of the kind `of` picks, each named and with the
    /// programs it is for.
    pub(in crate::machinery) fn each<R: Clone>(
        &self,
        of: impl Fn(&Module) -> &[Rule<R>],
    ) -> Vec<ForPrograms<R>> {
        let modules = self.in_order();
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
        let modules = self.of.for_program(self.name);
        WindowJudge {
            rules: modules
                .flat_map(|(_, module)| module.window_rules.iter().map(|rule| &rule.rule)),
            windows_build: self.of.build(),
            // Core is told no window's: the window's probe judges by it.
            version: None,
        }
    }

    /// The class `window` is seen as. `None` is only for a rule that waits for a
    /// fact, and none here does.
    pub(crate) fn seen(self, window: KnownWindow<'_>) -> Option<SeenClass> {
        match self.judge().seen(window) {
            WindowOutcome::Judged(seen) => Some(seen),
            WindowOutcome::Open(_) => None,
        }
    }

    /// The interface the rules say the window of `facts` is read through, `None`
    /// where none says it and its probe is to be taken, as it is for a rule that
    /// waits for the version of the window's program.
    pub(crate) fn backend(self, facts: &WindowFacts) -> Option<Backend> {
        let window = KnownWindow::Read(&facts.window.raw);
        let parent = facts.parent.as_ref().map(KnownWindow::Read);
        let parent = parent.map_or(Near::None, Near::Is);
        let top_level = Near::Is(KnownWindow::Read(&facts.root.raw));
        let seen = self.seen(window)?;
        match self.judge().backend(window, &seen, parent, top_level) {
            WindowOutcome::Judged(backend) => backend,
            // Every window a rule may name is told, so it waits for the version.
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
    /// The first, of `modules`, where Windows' build was not read, for a test.
    #[cfg(test)]
    pub(crate) fn first(modules: BTreeMap<ModuleName, Arc<Module>>) -> Self {
        Self::of(modules, None)
    }

    /// The first, of `modules`, on the Windows of `windows_build`, which each
    /// generation after it takes over.
    pub(crate) fn of(
        modules: BTreeMap<ModuleName, Arc<Module>>,
        windows_build: Option<u32>,
    ) -> Self {
        Self {
            _not_send: NotSend::default(),
            newest: Arc::new(Generation {
                number: RulesGeneration::FIRST,
                windows_build,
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
        let begun = Arc::new(Generation {
            number,
            windows_build: self.newest.windows_build,
            modules,
        });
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
