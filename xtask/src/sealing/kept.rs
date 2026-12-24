//! The rules on the kept facts: what may lend one.

use super::{AS_OF, JUDGES, REPORTS, is_record};
use crate::items::words;

/// The findings of `code`, the file `path`, that lend a kept fact's means
/// past its owner: a `Seal` named outside its record module, a `Judging`
/// outside the job's context and the record modules, and the focus's
/// control report read outside the reducer.
pub(super) fn lends_kept_facts(path: &str, code: &[String]) -> Vec<String> {
    let record = is_record(path);
    let rules = [
        (
            "Seal",
            record || path.ends_with(AS_OF),
            "only a record module names its `Seal`: stamp, open and judge its kept facts there",
        ),
        (
            "SEAL",
            record,
            "only a record module names its `SEAL`: stamp, open and judge its kept facts there",
        ),
        (
            "Judging",
            record || path.ends_with(AS_OF) || path.ends_with(JUDGES),
            "only `Cx::is` and `Cx::still` judge a kept fact: name no `Judging` outside `cx.rs`",
        ),
        (
            "control_report",
            record || path.ends_with(REPORTS),
            "only the reducer reads the focus's control report, in its own step",
        ),
    ];
    let mut found = Vec::new();
    for (index, text) in code.iter().enumerate() {
        for (name, allowed, says) in rules {
            if !allowed && words(text).any(|word| word == name) {
                found.push(format!("{path}:{}: {says}", index + 1));
            }
        }
        if record && lends_seal(text) {
            found.push(format!(
                "{path}:{}: a record module's visible item lends no `Seal`: keep it private to the module",
                index + 1
            ));
        }
    }
    found
}

/// Whether `text`, a line of a record module, is a visible item that names
/// the seal, and so could hand it out by value or by reference: any but the
/// seal's own declaration.
fn lends_seal(text: &str) -> bool {
    let item = text.trim_start();
    item.starts_with("pub")
        && !item.starts_with("pub struct Seal(())")
        && words(text).any(|word| word == "Seal" || word == "SEAL")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crate::sealing::findings;

    /// The findings of a tree whose machinery has the files of kept facts,
    /// with `file` as `text`.
    fn kept_found(file: &str, text: &str) -> Vec<String> {
        let machinery = "crates/core/src/machinery";
        let sources = [
            (
                "as_of.rs",
                "pub trait JudgesIs<T>: FactOwner {\n    fn is(&self, kept: &AsOf<Self, T>, _: &Judging) -> bool;\n}\npub fn first(_: &O::Seal) {}\n",
            ),
            (
                "focus/record.rs",
                "pub struct Seal(());\nconst SEAL: Seal = Seal(());\nfn control_report() {}\nfn is(_: &Judging) {}\n",
            ),
            ("cx.rs", "pub struct Judging(());\n"),
            (
                "focus/record/kept_facts.rs",
                "fn open(_: &crate::sealing::Seal, _: &Judging) {\n    let _ = crate::sealing::SEAL;\n}\n",
            ),
            (
                "reducer/reports.rs",
                "fn report(core: &Core) {\n    core.focus.control_report();\n}\n",
            ),
            ("focus.rs", ""),
        ];
        let mut sources: BTreeMap<String, String> = sources
            .map(|(name, text)| (format!("{machinery}/{name}"), text.to_owned()))
            .into();
        sources.insert(format!("{machinery}/{file}"), text.to_owned());
        findings(&sources)
    }

    #[test]
    fn the_kept_facts_files_pass() {
        assert_eq!(kept_found("focus.rs", ""), Vec::<String>::new());
    }

    #[test]
    fn a_kept_facts_means_named_outside_its_files_fails() {
        for (file, text, line, says) in [
            (
                "focus.rs",
                "fn open(seal: &record::Seal) {}\n",
                1,
                "only a record module names its `Seal`",
            ),
            (
                "focus.rs",
                "fn open(seal: &<Focus as FactOwner>::Seal) {}\n",
                1,
                "only a record module names its `Seal`",
            ),
            (
                "what.rs",
                "fn judge(by: &Judging) {}\n",
                1,
                "only `Cx::is` and `Cx::still` judge a kept fact",
            ),
            (
                "focus.rs",
                "fn lent() {\n    let _ = record::SEAL;\n}\n",
                2,
                "only a record module names its `SEAL`",
            ),
            (
                "focus/record.rs",
                "pub struct Seal(());\nconst SEAL: Seal = Seal(());\npub(crate) const LENT: &Seal = &SEAL;\n",
                3,
                "a record module's visible item lends no `Seal`",
            ),
            (
                "focus/record.rs",
                "pub struct Seal(());\nconst SEAL: Seal = Seal(());\npub(in crate::sealing) fn seal() -> &'static Seal {\n    &SEAL\n}\n",
                3,
                "a record module's visible item lends no `Seal`",
            ),
            (
                "focus/record/kept_facts.rs",
                "pub(in crate::machinery::focus) fn seal() -> &'static Seal {\n    &SEAL\n}\n",
                1,
                "a record module's visible item lends no `Seal`",
            ),
            (
                "reducer.rs",
                "fn number(core: &Core) {\n    let _ = core.focus.control_report();\n}\n",
                2,
                "only the reducer reads the focus's control report",
            ),
            (
                "focus.rs",
                "fn number(core: &Core) {\n    let _ = core.focus.control_report();\n}\n",
                2,
                "only the reducer reads the focus's control report",
            ),
        ] {
            let found = kept_found(file, text);
            assert_eq!(found.len(), 1, "{found:?}");
            let at = format!("crates/core/src/machinery/{file}:{line}: {says}");
            assert!(found[0].starts_with(&at), "{found:?}");
        }
    }
}
