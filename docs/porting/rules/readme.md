# The rules for NVDA's corrections

NVDA's corrections of applications and UI frameworks, written as rules for Verbatim and waiting to be built. The format is in [the Extensions guide](../../../books/extensions/src/reference/rules.md), its full lists in [the rules of extensions](../../design/extension-rules.md). None here has been tried in its program. A rule moves into its module once Verbatim can do all that it asks and nothing else in its comment holds it back; one not heard in its program says "Unverified" there. NVDA files in the comments are under `nvda/source/`.

- `apps-a-to-l`, `apps-m-to-z`, `msaa`, `shared` and `uia`, each ending in `.rules.toml`: the rules to build, each with NVDA's lines and what is heard. What each lacks is what the loader refuses it for, or what its comment says it waits for. Each moves into its module under `extensions/builtin/` as that is built (the first in [rules-only extensions](../../roadmap/rules-only-extensions.md), the rest in [events and objects](../../roadmap/events-objects.md), "Corrections"), and a file goes when it is empty.
- `not-shipped.rules.toml`: rules for programs and versions Verbatim leaves out, kept as test cases for the parser. It goes with the last of the others.
- `hooks.tsv`: the NVDA functions that need code, each with the hook that replaces it and how. The first line names the columns: NVDA's file, class and method; `code` or `rule-and-code`; the rules' ids; and how. Rows marked "Not shipped" are for programs left out. A row goes when it is built.

Each `.rules.toml` file holds several modules, each below a `[[file]]`, whose headings begin with `file.`, as in `[[file.control-rules]]`. To check them, run the parser's tests, which load every one:

```
cargo test -p verbatim-extension-rules
```
