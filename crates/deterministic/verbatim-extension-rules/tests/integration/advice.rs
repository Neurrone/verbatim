//! What a refusal tells its author to write loads, and means what the author
//! meant.

use verbatim_extension_rules::{Module, load};
use verbatim_rule_types::{Matcher, NearFact, ObjectFact, Origin, Relative, RuleFact, Step};

use crate::cases::{advice, broken, rule};
use crate::supported::all;

fn refusals(text: &str) -> Vec<String> {
    let refusals = load(text, Origin::BuiltIn, &all()).err();
    let refusals = refusals.unwrap_or_default().into_iter();
    refusals.map(|each| each.to_string()).collect()
}

fn module(shows: &str, text: &str) -> Module {
    load(text, Origin::BuiltIn, &all())
        .unwrap_or_else(|refusals| panic!("{shows}: {refusals:#?}\n{text}"))
}

/// Whether the text holds this form, whose `...` stand for anything.
fn holds(text: &str, form: &str) -> bool {
    let mut parts = form.split("...");
    parts
        .try_fold(text, |rest, part| Some(rest.split_once(part)?.1))
        .is_some()
}

#[test]
fn what_a_refusal_advises_loads() {
    for case in advice() {
        let found = refusals(&case.broken);
        let is_said = found.iter().any(|each| each.contains(case.advice));
        assert!(is_said, "{}: {found:#?}", case.shows);
        let mended = case.mended.first().unwrap();
        // The advice's code stands between its backticks.
        for form in case.advice.split('`').skip(1).step_by(2) {
            let is_done = holds(mended, form);
            assert!(is_done, "{}: {form} in {mended}", case.shows);
        }
        let module = module(case.shows, mended);
        for same in case.mended.iter().skip(1) {
            assert_eq!(module, self::module(case.shows, same), "{}", case.shows);
        }
    }
}

/// Each fact named after "by one of" says which controls a rule is about,
/// where it was refused for not saying it.
#[test]
fn every_fact_said_to_identify_a_control_does() {
    let mut tried = 0;
    for case in broken() {
        let Some((_, advised)) = case.refusal.split_once(", by one of ") else {
            continue;
        };
        let (advised, _) = advised.split_once(';').unwrap();
        for fact in advised.split(", ") {
            let test = match fact {
                "role" => "role = \"pane\"",
                "states" => "states = \"focused\"",
                "presentation" => "presentation = \"content\"",
                "control-type" => "control-type = \"Button\"",
                "attributes" => "attributes.tag = \"a\"",
                "is-window-content = true" => fact,
                _ => &format!("{fact} = \"a\""),
            };
            let all_of = format!(".match]\nall-of = [{{ {test} }}]\n");
            let mended = case.file.replacen(".match]\n", &all_of, 1);
            assert_eq!(refusals(&mended), [""; 0], "{}: {fact}", case.shows);
            tried += 1;
        }
    }
    assert!(tried > 90, "{tried}");
}

/// The word asked for by "did you mean" loads in place of the one refused.
#[test]
fn every_word_asked_for_loads() {
    let mut tried = 0;
    for case in broken() {
        let Some((before, meant)) = case.refusal.split_once("; did you mean \"") else {
            continue;
        };
        let (meant, _) = meant.split_once('"').unwrap();
        let (key, reason) = before.split_once(": ").unwrap();
        let (wrong, right) = if reason.starts_with("is not a") {
            let word = key.rsplit('.').next().unwrap();
            (word.to_owned(), meant.to_owned())
        } else {
            let word = reason.split('"').nth(1).unwrap();
            (format!("\"{word}\""), format!("\"{meant}\""))
        };
        let mended = case.file.replace(&wrong, &right);
        assert_ne!(mended, case.file, "{}", case.shows);
        assert_eq!(refusals(&mended), [""; 0], "{}", case.shows);
        tried += 1;
    }
    assert!(tried > 15, "{tried}");
}

/// A child that is one thing and not another is one child.
#[test]
fn a_child_beside_its_denial_is_one_child() {
    let case = "child.role = \"list-item\"\nchild.not.states = \"selected\"";
    let refusal = refusals(&rule(
        &format!("role = \"list\"\n{case}"),
        "clear = \"name\"",
    ));
    let advised = refusal.first().unwrap().split('`').nth(1).unwrap();
    let mended = rule(
        &format!("all-of = [{{ role = \"list\" }}, {{ {advised} }}]"),
        "clear = \"name\"",
    );
    let module = module(case, &mended);
    let Matcher::All(facts) = &module.control_rules.first().unwrap().rule.when else {
        panic!("{module:?}")
    };
    let Some(Matcher::Fact(RuleFact::Step(Step::Is(Relative::Child, child)))) = facts.iter().nth(1)
    else {
        panic!("{facts:?}")
    };
    let Matcher::All(facts) = &**child else {
        panic!("{child:?}")
    };
    let facts: Vec<_> = facts.iter().collect();
    let [
        Matcher::Fact(NearFact::Object(ObjectFact::Role(_))),
        Matcher::Not(denied),
    ] = facts.as_slice()
    else {
        panic!("{facts:?}")
    };
    assert!(matches!(
        &**denied,
        Matcher::Fact(NearFact::Object(ObjectFact::States(_)))
    ));
}
