//! `read UiaProvider` through MSAA: the provider probe of the node's
//! window, one `WM_GETOBJECT` into its application. A probe the window does
//! not answer in time is its `missing` outcome.

use std::sync::Arc;

use verbatim_core::Core;
use verbatim_model::Backend;
use verbatim_model::objects::ProviderAnswer;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::fixtures;
use verbatim_protocol::peer::reference::NodeRef;
use verbatim_reader_rules::run::Run;
use verbatim_rule_types::{ForPrograms, ModuleName, Named, Origin};

use crate::common::{
    Api, Child, Job, MockApp, Outcome, Reader, Taskbar, answer_alone, batch, msaa_child, property,
    property_after, property_gone, read, values, window,
};

/// What the probe of `subject`'s window comes to by the one rule that a window
/// of the class `class`, whose program's version passes `version`, is read through
/// UI Automation.
fn probed_by(class: &str, version: &str, subject: impl Into<Subject<NodeRef>>) -> ProviderAnswer {
    let text = format!(
        "applications = \"any\"\n[[window-rules]]\nid = \"a\"\n[window-rules.match]\n\
         raw-window-class = \"{class}\"\napplication-version.{version}\n[window-rules.action]\nread-with = \"uia\""
    );
    let module = verbatim_extension_rules::load(&text, Origin::BuiltIn, &Core::supported());
    let module = module.expect("the rule loads");
    let programs = module.applications;
    let named = module.window_rules.into_iter().map(|rule| ForPrograms {
        programs: programs.clone(),
        rule: Named {
            module: ModuleName::new("Test").expect("a module's name"),
            id: rule.id,
            rule: rule.rule,
        },
    });
    let mut rules = fixtures::window_rules();
    rules.rules = named.collect();
    let rules = Arc::new(rules);
    let steps = batch(vec![read(subject, &[PropertyId::UiaProvider])]);
    let run = Run::of_test(1, steps).by_rules(rules);
    let Outcome::Ran(run) = Reader::new().run(Job::Steps(run)) else {
        panic!("the read did not run");
    };
    let outcomes = run.finish();
    let [Some(PropertyValue::Probe(probe))] = values(&outcomes[0])[..] else {
        panic!("{outcomes:?}");
    };
    probe.answer
}

/// mockapp's MSAA window has no UI Automation provider of its own, and its UI
/// Automation window has one. A rule that names the version of the window's
/// program answers for a window with none: File Explorer has a version, mockapp
/// does not.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let app = MockApp::start(Api::Msaa);
    let probe = property(&app, Child::Notes, PropertyId::UiaProvider);
    let Some(PropertyValue::Probe(probe)) = probe else {
        panic!("{probe:?}");
    };
    assert_eq!(
        (probe.window, probe.answer),
        (app.window(), ProviderAnswer::NoProvider)
    );
    drop(app);

    let app = MockApp::start(Api::Uia);
    let own = msaa_child(app.window(), 0);
    let probe = property_after(Vec::new(), own, PropertyId::UiaProvider);
    let Some(PropertyValue::Probe(probe)) = probe else {
        panic!("{probe:?}");
    };
    assert_eq!(
        (probe.window, probe.answer),
        (app.window(), ProviderAnswer::Provider)
    );
    drop(app);

    let by_rule = ProviderAnswer::ByRule(Backend::Uia);
    let taskbar = Taskbar::find();
    let of_explorer = |version| probed_by("Shell_TrayWnd", version, taskbar.subject(Api::Msaa));
    assert_eq!(of_explorer("at-least = \"1\""), by_rule);
    assert_ne!(of_explorer("missing = true"), by_rule);
    drop(taskbar);

    let app = MockApp::start(Api::Msaa);
    let class = verbatim_win32::window::window_class_name(isize::from(app.window()));
    let of_mockapp = |version| probed_by(&class, version, msaa_child(app.window(), 0));
    assert_eq!(of_mockapp("missing = true"), by_rule);
    assert_eq!(of_mockapp("at-least = \"0\""), ProviderAnswer::NoProvider);
}

/// A window that answers later than the probe waits has its own answer,
/// which the API decision reads as no provider.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn missing() {
    let mut app = MockApp::start(Api::Msaa);
    // Past the probe's wait (`UIA_RAW_PROBE_TIMEOUT_MS`).
    app.apply("slow 3200");
    // Asked of the window itself, so that only the probe waits.
    let outcome = answer_alone(read(window(&app), &[PropertyId::UiaProvider]));
    let [Some(PropertyValue::Probe(probe))] = values(&outcome)[..] else {
        panic!("{outcome:?}");
    };
    assert_eq!(
        (probe.window, probe.answer),
        (app.window(), ProviderAnswer::TimedOut)
    );
}

/// The probe asks the object's window, not the object: an object gone where it
/// stands is named by its window and ids, so the probe of its window
/// answers as before.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start(Api::Msaa);
    let probe = property_gone(&mut app, Child::Notes, PropertyId::UiaProvider);
    let Some(PropertyValue::Probe(probe)) = probe else {
        panic!("{probe:?}");
    };
    assert_eq!(
        (probe.window, probe.answer),
        (app.window(), ProviderAnswer::NoProvider)
    );
}
