//! The rules of extensions as Core holds them: numbered generations, each
//! every running module's rules whole, so that an event is judged by the
//! rules its reader judged it by (`docs/design/extension-rules.md`,
//! "When the rules change while Verbatim runs").

use std::collections::BTreeMap;
use std::sync::Arc;

use verbatim_rule_types::{
    ForPrograms, ListenerRules, Module, ModuleName, Named, ProgramName, Rule, RulesGeneration,
    WindowRules,
};

use crate::core::NotSend;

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
        }
    }

    /// Begins the generation of `modules`, which is then the newest, and
    /// keeps the one before. The one way one is made after the first. `None`,
    /// with nothing begun, after the largest number there is.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "only a reload begins one, which is not built yet")
    )]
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

    /// The one in force as a new listener starts with it: every older one
    /// goes, since no listener is left that can name it.
    pub(crate) fn for_new_listener(&mut self) -> &Arc<Generation> {
        self.older.clear();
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
