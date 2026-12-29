//! The renames of windows' classes that Verbatim ships for every program, for
//! what names a class with no window to judge.

use std::sync::LazyLock;

use verbatim_model::class::Class;
use verbatim_rule_matcher::{Answer, RawWindow, SeenClass, WindowJudge, WindowOutcome};
use verbatim_rule_types::{Origin, WindowRule};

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
        rules: RULES.iter(),
        windows_build: Answer::Unreadable,
        version: Some(&Answer::Unreadable),
    };
    let window = RawWindow {
        class: &Class::of(class),
        control_id: None,
    };
    match judge.seen(window) {
        WindowOutcome::Judged(seen) => seen,
        WindowOutcome::Open(open) => panic!("{open:?}"),
    }
}

static RULES: LazyLock<Vec<WindowRule>> = LazyLock::new(shipped);

/// Read as a file that is not built in, since reading a built-in one asks for
/// these.
#[expect(
    clippy::panic,
    reason = "the file is part of the build, whose tests load it"
)]
fn shipped() -> Vec<WindowRule> {
    let text = include_str!("../../../extensions/builtin/every-program/module.toml");
    match crate::load(text, Origin::Installed, &Supported::whole_format()) {
        Ok(module) => module
            .window_rules
            .into_iter()
            .map(|rule| rule.rule)
            .collect(),
        Err(refusals) => panic!("the rules for every program do not load: {refusals:?}"),
    }
}
