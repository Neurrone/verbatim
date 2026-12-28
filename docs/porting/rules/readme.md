# The rules for NVDA's corrections

NVDA's corrections of applications and UI frameworks, written as rules for Verbatim and waiting to be built. The format is in [the Extensions guide](../../../books/extensions/src/reference/rules.md), its full lists in [the rules of extensions](../../design/extension-rules.md). None has been tried in its program. NVDA files in the comments are under `nvda/source/`.

- `apps-a-to-l`, `apps-m-to-z`, `handlers`, `msaa`, `shared` and `uia`, each ending in `.rules.toml`: 229 rules, each with NVDA's lines and what is heard. Each moves into its module under `extensions/builtin/` (planned) as it is built and tried in its program (the first in [rules-only extensions](../../roadmap/rules-only-extensions.md), the rest in [events and objects](../../roadmap/events-objects.md), "Corrections"), and a file goes when it is empty.
- `not-shipped.rules.toml`: 45 rules for programs and versions Verbatim leaves out, kept as test cases for the parser. It goes with the last of the others.
- `hooks.tsv`: the 155 NVDA functions that need code, each with the hook that replaces it and how. The first line names the columns: NVDA's file, class and method; `code` or `rule-and-code`; the rules' ids; and how. Rows marked "Not shipped" are for programs left out. A row goes when it is built.
- `check_rules.py` and `check_rules_test.py`: the load checks as a program, and its tests. The Rust parser, `crates/verbatim-extension-rules`, makes the same checks and its tests hold their cases.

To check the rules, in this folder:

```
python -I check_rules.py *.rules.toml
python -I check_rules_test.py
```
