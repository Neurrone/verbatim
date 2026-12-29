//! The rules the matrix's outpost judges windows by: the standard controls of
//! its cases are read through MSAA.

use std::sync::Arc;

use verbatim_extension_rules::{Supported, load};
use verbatim_rule_types::{ForPrograms, ModuleName, Named, Origin, RulesGeneration, WindowRules};

const STANDARD_CONTROLS: &str = r#"
applications = "any"
[[window-rules]]
id = "by-msaa"
[window-rules.match]
window-class = ["Button", "ComboBox", "Edit", "SysListView32", "SysTreeView32"]
[window-rules.action]
read-with = "msaa"
"#;

/// The rules, as an outpost's run holds them.
pub fn held_rules() -> Arc<WindowRules> {
    let module = load(
        STANDARD_CONTROLS,
        Origin::BuiltIn,
        &Supported::whole_format(),
    )
    .expect("the matrix's module loads");
    let programs = module.applications;
    let rules = module.window_rules.into_iter().map(|rule| ForPrograms {
        programs: programs.clone(),
        rule: Named {
            module: ModuleName::new("Matrix").expect("a module's name"),
            id: rule.id,
            rule: rule.rule,
        },
    });
    Arc::new(WindowRules {
        generation: RulesGeneration::FIRST,
        rules: rules.collect(),
    })
}
