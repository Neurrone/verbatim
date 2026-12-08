# verbatim-braille

The display-independent foundation for braille: Rust translation, position maps
and fixed-size cell windows. The crate is in the logic tier and has no
platform-specific translation backend. The buffer has no I/O, clock or thread.
No product executable links this crate yet.

## Public API

`RustLouis` uses the public API of louis-rs 0.4.2. The root manifest selects
the patched source under `third_party/louis-rs`; its `VERBATIM_PATCHES.md`
records the upstream commit and local compatibility fixes. Its `load`
constructor takes ordered table paths and explicit search
directories, so lookup does not depend on either translator's environment
variable. Table includes must resolve in those directories. Its
`from_table_source` constructor is for self-contained table text without
includes. Both compile a forward and a backward translator once. The sole
translation engine is the patched louis-rs source, compatible with the public
API in [Kostenkov-2021/louis-rs](https://github.com/Kostenkov-2021/louis-rs).
Tables remain separate data; this crate does not bundle them.

The local compatibility policy is to reproduce C liblouis behavior for existing
tables, including behavior deliberately changed upstream. Backward negated
attribute tests, runtime numeric and nocont state, multipass selection and
position maps now follow the checked C cases. The patch record distinguishes
local test results from the unchanged upstream parity baseline. The vendored
Translator can select C table encoding explicitly; this adapter uses Unicode
braille cells. The YAML runner also reproduces C's cursor behavior when a test
does not request output positions; adapter results always include both maps.

`translate` returns a `Translation`: byte-sized dot patterns, source positions
for each cell, cell positions for each source character, and the optional
cursor. Public positions count Unicode scalar values. Embedded NUL is rejected,
preserving source positions. `back_translate` accepts dot patterns for a
completed input sequence; contracted input composition is not implemented here.

Input is limited to 65536 scalar values. Output is checked against 1048576
cells or scalar values. This is a result check, not an engine memory bound.
Translation failures are returned to the caller. No worker, timer or process
is started by this crate.

`Translation::new` validates map lengths, map bounds and cursor bounds.
`DisplayBuffer` owns the current translation, width, window start and
generation. `show` replaces content and brings its cursor's page into view;
`pan` moves a page. Either operation invalidates old routing gestures. A
`Frame` contains exactly the configured number of cells, a generation and
the visible cursor. Cursor blinking is a dot overlay and leaves the generation
and translation unchanged. `route` rejects old generations, indexes outside
the display and padding. A blank representing a caret after the text routes
to the source's end position.

## Diagnostic viewer

The terminal example opens no braille hardware and runs no screen reader.
For example, using the tables of an installed NVDA with the Rust backend:

```powershell
cargo run -p verbatim-braille --example viewer -- 'C:\Program Files\NVDA\louis\tables\ru-comp8.utb' 40
```

Enter text to translate, `:next` or `:back` to pan, `:route N` to inspect
a zero-based cell's source character, or `:quit` to end. Output includes
Unicode braille and numeric cell patterns so it can also be inspected without
a font that shows the dots. This example does not change or launch NVDA.

## Tests and limits

The unit tests cover contractions and expansions in routing maps, padding,
end carets, generation changes, invalid inputs and Rust translation. They
compile self-contained tables and check contractions, capital indicators,
non-BMP characters and complete deletion. An input character removed by a rule
can map to the end of the output, including an empty output; the validated maps
permit that sentinel. No test in this crate loads C liblouis.

The vendored engine's regression fixtures preserve observed C results, and
its YAML runner checks compatibility against the pinned liblouis table corpus.
Those checks run the Rust engine. They do not establish parity for every C API
or packaged table revision. Back-translation alone cannot decide when
unfinished contracted input is safe to commit; see the
[input finality issue](https://github.com/liblouis/louis-rs/issues/29).
ARM64 and physical devices require separate verification.

This crate provides no hardware driver or discovery, driver host, Core
integration, GUI viewer, word wrapping, messages, selection rendering,
focus/review tether, secure-desktop handoff or contracted input composition.
The product therefore still has no braille display support. The remaining
work is tracked in the
[braille phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/braille.md).

## Sources

- [Liblouis translation API](https://liblouis.io/documentation/liblouis/lou_005ftranslate.html):
  the two position maps and the cursor parameter.
- [Liblouis translation modes](https://liblouis.io/documentation/liblouis/lou_005ftranslateString.html):
  dots input/output and partial translation.
- [Pinned liblouis submodule](https://github.com/nvaccess/nvda/tree/732d1ce2f/include/liblouis):
  reference source for table compatibility. Liblouis is itself a submodule there.
- [Pinned NVDA translation helper](https://github.com/nvaccess/nvda/blob/732d1ce2f/source/louisHelper.py):
  dot-pattern conversion and noUndefined back-translation.
- [louis-rs public API](https://docs.rs/louis-rs/0.4.2/louis/): translation,
  explicit search paths and scalar-value position maps.
- [louis-rs differences](https://github.com/liblouis/louis-rs/blob/v0.4.2/doc/Differences_From_Liblouis.md):
  table lookup and display encoding differences.

This is original adapter and buffer code, not a port of NVDA's region,
window or event-handling algorithms; their parity is not claimed.
