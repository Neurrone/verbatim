//! The rules a logic test's reader judges windows by: a small module for the
//! classes the tests' windows have, and any a test writes itself.

use std::sync::{Arc, LazyLock};

use verbatim_extension_rules::{Supported, load};
use verbatim_rule_types::{
    Applications, ForPrograms, ListenerRules, ModuleName, Named, Origin, Rule, RulesGeneration,
    WindowRules,
};

/// Classes the tests' windows have: standard controls read through MSAA, and
/// an edit field by another name.
pub(crate) const FOR_EVERY_PROGRAM: &str = r#"
applications = "any"

[[window-rules]]
id = "windows-forms"
[window-rules.match]
raw-window-class.prefix = "WindowsForms"
[window-rules.action]
read-class-as = { after = ".", before = ".app." }

[[window-rules]]
id = "edit"
[window-rules.match]
unwrapped-window-class = ["EDIT", "TEdit"]
[window-rules.action]
read-class-as = "Edit"

[[window-rules]]
id = "rich-edit"
[window-rules.match]
unwrapped-window-class = "RichEdit20W"
[window-rules.action]
read-class-as = "RichEdit20"

[[window-rules]]
id = "scintilla"
[window-rules.match]
unwrapped-window-class = "ScintillaWindowImpl"
[window-rules.action]
read-class-as = "Scintilla"

[[window-rules]]
id = "by-msaa"
[window-rules.match]
window-class = ["Edit", "SysTreeView32", "Button", "ComboBox"]
[window-rules.action]
read-with = "msaa"

[[window-rules]]
id = "lists-by-msaa"
[window-rules.match]
window-class = "SysListView32"
not.raw-window-class.prefix = "WindowsForms"
[window-rules.action]
read-with = "msaa"
"#;

/// The taskbar, so that each window judged has its top-level window read, as in
/// Explorer.
const FOR_THE_TASKBAR: &str = r#"
applications = "any"

[[window-rules]]
id = "taskbar"
[window-rules.match]
top-level-window-class = "Shell_TrayWnd"
[window-rules.action]
read-with = "uia"
"#;

static LISTENERS: LazyLock<Arc<ListenerRules>> =
    LazyLock::new(|| listener_rules_of(&[FOR_EVERY_PROGRAM, FOR_THE_TASKBAR]));

static OUTPOSTS: LazyLock<Arc<WindowRules>> = LazyLock::new(|| {
    let rules = LISTENERS.windows.iter().map(|rule| rule.rule.clone());
    Arc::new(WindowRules {
        generation: LISTENERS.generation,
        rules: rules.collect(),
    })
});

/// The tests' rules, as an outpost holds them.
pub(crate) fn outpost_rules() -> Arc<WindowRules> {
    Arc::clone(&OUTPOSTS)
}

/// The tests' rules, as the listener holds them.
pub(crate) fn listener_rules() -> Arc<ListenerRules> {
    Arc::clone(&LISTENERS)
}

/// The rules on windows of the modules `texts`, as the listener holds them.
pub(crate) fn listener_rules_of(texts: &[&str]) -> Arc<ListenerRules> {
    let modules = texts.iter().map(|text| {
        let module = load(text, Origin::BuiltIn, &Supported::whole_format());
        let module = module.unwrap_or_else(|refusals| panic!("{refusals:#?}"));
        module.held(Origin::BuiltIn).0
    });
    let modules: Vec<_> = modules.collect();
    fn each<R>(programs: &Applications, rules: Vec<Rule<R>>) -> Vec<ForPrograms<R>> {
        let rules = rules.into_iter().map(|rule| ForPrograms {
            programs: programs.clone(),
            rule: Named {
                module: ModuleName::new("Test").expect("a module's name"),
                id: rule.id,
                rule: rule.rule,
            },
        });
        rules.collect()
    }
    let (mut windows, mut refusals) = (Vec::new(), Vec::new());
    for module in modules {
        windows.extend(each(&module.applications, module.window_rules));
        refusals.extend(each(&module.applications, module.refusals));
    }
    Arc::new(ListenerRules {
        generation: RulesGeneration::FIRST,
        windows,
        refusals,
    })
}
