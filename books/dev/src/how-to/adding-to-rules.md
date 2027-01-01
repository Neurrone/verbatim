# Adding a fact or an action

How to give [the rules](rules.md) a word they lack: a fact that a match can name, or an action.

1. **Is it allowed?** [What stops this becoming a programming language](https://github.com/Neurrone/verbatim/blob/main/docs/design/extension-rules.md#what-stops-this-becoming-a-programming-language) says what a new word needs, and which were refused. The format is a public contract, so Dickson decides each addition before it is built.
2. **Which case is it?** Each has its section in [What each kind of change touches](https://github.com/Neurrone/verbatim/blob/main/docs/porting/changes.md), with its files in order:
   - [a fact](https://github.com/Neurrone/verbatim/blob/main/docs/porting/changes.md#a-fact-that-a-rule-can-name). One that Verbatim does not read yet is [a property of a control](https://github.com/Neurrone/verbatim/blob/main/docs/porting/changes.md#a-property-of-a-control) first; `properties!`, in `crates/deterministic/verbatim-model/src/property/table.rs`, lists those it reads;
   - [a property that a rule can correct](https://github.com/Neurrone/verbatim/blob/main/docs/porting/changes.md#a-property-that-a-rule-can-correct), for a new word of `set` or `clear`;
   - [an action on an event or a window](https://github.com/Neurrone/verbatim/blob/main/docs/porting/changes.md#an-action-on-an-event-or-a-window);
   - [a behaviour](https://github.com/Neurrone/verbatim/blob/main/docs/porting/changes.md#a-behaviour-of-the-focus), for a word of `add-behaviours`.
3. **When is it known?** A rule may name a fact only at the moments that have it: [When each rule is judged](https://github.com/Neurrone/verbatim/blob/main/docs/design/extension-rules.md#when-each-rule-is-judged). The fact's row says it for each interface, in the words of `crates/deterministic/verbatim-rule-types/src/known.rs`.
4. **Let the compiler lead.** Add the row, the word or the variant, then follow the errors of `cargo check` in `verbatim-extension-rules`, then `verbatim-core`. The sections say what nothing asks for. Look for these before you finish: mockapp's answer to a new read, the control protocol's version for a new correction, the line in the log for a new action on an event, and the documents.
5. **Run the tests** of each crate you changed, with `cargo test -p <crate>`, and of these even where you did not:
   - `verbatim-extension-rules`: the good and the bad files, and every rule in the repository;
   - `verbatim-rule-matcher`: how a match and a window's rules are judged;
   - `verbatim-core`: what Core reads for a rule, and does by it;
   - `verbatim-reader-rules`, for a new read, and `verbatim-window-facts`, for one of a window;
   - `verbatim-control-protocol` and `verbatim-inspect`, for a new correction.

   A new read also has its rows in the API matrix, `verbatim-api-matrix`. Then run `cargo xtask check`.
6. **Try it in the program:** write a rule that uses the word, and [load it without a build](rules.md). A Verbatim built before the word refuses the file, naming the word.
