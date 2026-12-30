//! The rules on windows that Verbatim ships for every program, for what judges
//! by them with no Core to send them.

use std::sync::{Arc, LazyLock};

use verbatim_model::class::Class;
use verbatim_rule_matcher::{Answer, KnownWindow, SeenClass, WindowJudge, WindowOutcome};
use verbatim_rule_types::{ForPrograms, ModuleName, Named, Origin, RulesGeneration, WindowRules};

use crate::support::Supported;

/// The class that a window of the real class `class` is seen as by the rules
/// for every program, as their file stood when this was built. Nothing else of
/// the window, its program or Windows is known, so no test of more holds.
///
/// # Panics
///
/// Never: the shipped file loads, which the build's tests hold.
#[must_use]
#[expect(
    clippy::panic,
    reason = "a rule waits for nothing but a version, which is given"
)]
pub fn seen_by_built_in_rules(class: &str) -> SeenClass {
    let judge = WindowJudge {
        rules: RULES.of(None),
        windows_build: Answer::Unreadable,
        version: Some(&Answer::Unreadable),
    };
    let class = Class::of(class);
    match judge.seen(KnownWindow::OfClass(&class)) {
        WindowOutcome::Judged(seen) => seen,
        WindowOutcome::Open(open) => panic!("{open:?}"),
    }
}

/// The rules on windows for every program, as their file stood when this was
/// built and as a reader holds them.
///
/// # Panics
///
/// Never: the shipped file loads, which the build's tests hold.
#[must_use]
pub fn built_in_window_rules() -> Arc<WindowRules> {
    Arc::clone(&RULES)
}

static RULES: LazyLock<Arc<WindowRules>> = LazyLock::new(|| Arc::new(shipped()));

/// Read as a file that is not built in, since reading a built-in one asks for
/// these, and with none of its other rules, which may do what only a built-in one may.
#[expect(
    clippy::panic,
    reason = "the file is part of the build, whose tests load it"
)]
fn shipped() -> WindowRules {
    let text = include_str!("../../../../extensions/builtin/every-program/module.toml");
    // The lines before the first rule, then each rule on windows.
    let mut parts = text.split("\n[[");
    let head = parts.next().unwrap_or_default().to_owned();
    let on_windows = parts.filter(|rule| rule.starts_with("window-rules]]"));
    let text = on_windows.fold(head, |file, rule| file + "\n[[" + rule);
    let name = ModuleName::new("every-program");
    match (
        name,
        crate::load(&text, Origin::Installed, &Supported::whole_format()),
    ) {
        (Some(name), Ok(module)) => {
            let programs = module.applications;
            let rules = module.window_rules.into_iter().map(|rule| ForPrograms {
                programs: programs.clone(),
                rule: Named {
                    module: name.clone(),
                    id: rule.id,
                    rule: rule.rule,
                },
            });
            WindowRules {
                generation: RulesGeneration::FIRST,
                windows_build: None,
                rules: rules.collect(),
            }
        }
        (name, loaded) => panic!(
            "the rules for every program do not load: {name:?}, {:?}",
            loaded.err()
        ),
    }
}
