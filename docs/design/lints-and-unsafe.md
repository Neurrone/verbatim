# Lints and unsafe

The design for lints and unsafe code, in [the skeleton phase](../roadmap/skeleton.md). Non-test code is made unable to panic on data by a set of denied Clippy lints, a miss that could only be a logic bug is removed by construction rather than defaulted, unsafe code is confined to small wrapper crates, sizes that applications control are bounded, terminal alignment stops being quadratic, and the parsers get generated tests and fuzzing. It is the prevention behind [containment](containment.md) and [the guardian](guardian.md), which bound a panic's impact but make every panic in Core cost a restart. Decided with Dickson on 2026-11-05.

## 1. The lint set

Denied in non-test code:

- Clippy: `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `indexing_slicing`, `string_slice`, `arithmetic_side_effects`, `as_conversions`, `unwrap_in_result`, `panic_in_result_fn` and `exit`. Reason: each names an operation that panics, wraps or truncates silently, or ends the process outside the one exit path.
- `unreachable` only through `#[expect(clippy::unreachable, reason = "...")]`, so each one states why it cannot be reached.
- The relay's `assert!`s in `crates/verbatim-process/src/overlapped.rs` become errors.
- rustc's `unsafe_code` (section 5).

The lints are denied in the root `Cargo.toml`'s `[workspace.lints.clippy]`, and `unsafe_code` in its `[workspace.lints.rust]`, so every crate that inherits the workspace's lints is held to them (Claude, 2026-12-07). Release builds keep wrapping arithmetic, since under the lint all arithmetic is explicit.

What is exempt, each by one attribute with its reason:

- Tests: the root `clippy.toml`, and the determinism copy every reducer crate keeps, set `allow-unwrap-in-tests`, `allow-expect-in-tests`, `allow-panic-in-tests` and `allow-indexing-slicing-in-tests`; each crate root takes `cfg_attr(test, allow(...))` for the rest, and each integration test, example and build script allows the set in its own root, since Clippy counts only `#[test]` functions and `#[cfg(test)]` modules as tests. Reason: a panic is how a test fails, and how a build script reports one.
- Test-only crates and developer tools, never shipped: mockapp, `verbatim-e2e`, `verbatim-agent`, `verbatim-test-console`, `verbatim-test-temp`, `verbatim-trace-waits`, `xtask` and the UIA facts' programs under `uia-facts/`, each with one crate-level allow.
- Crates the rewrite deletes ([the skeleton](../roadmap/skeleton.md), "Replaced and removed"): `verbatim-replay`, `verbatim-outpost`, `verbatim-listener`, `verbatim-supervisor`, `verbatim-event-record`, `verbatim-term-sim` and `verbatim-ext`, each with one crate-level allow, so their violations are not fixed, while today's `verbatim-core`, `verbatim-outpost-logic`, `verbatim-listener-logic`, `verbatim-reader-rules` and `verbatim-ext-api`, which already met the lints, stay held to them until they are deleted; and inside kept crates, the modules deleted with them: `verbatim-uia-rops`'s `batch/` and `verbatim-ia2`'s `batch.rs` (the old step executors) and `verbatim-uia`'s `shape/` (the read shapes), each with one module-level `expect`.

`clippy.toml` also bans `std::thread::sleep`: a fixed sleep guesses at time, so code that paces work on purpose says what it paces in an item-level `expect` (the capture tool's timed recording, the scenario replay's time limit, the crossing example's producer), and mockapp's scripted delays and `xtask`'s polls of other processes are allowed with their crates. `clippy::map_err_ignore` is denied with the rest: an error replaced in `map_err` carries its source or is logged where it is dropped, and where its kind is its whole content (an integer that does not fit, a send to a receiver that has ended) the function says so in an item-level `expect`; test-only and deleted crates, and their tests, allow it with the other lints (Claude, 2026-12-07). `clippy::let_underscore_must_use` is not adopted: in the kept crates every `let _ =` (345 sites) is a deliberate discard (a handle closed in a `Drop`, a write to a `String`, a send to a receiver that may have ended), so the lint's fix is another spelling that carries no more information (Claude, 2026-12-07).

## 2. How each lint is fixed

Behaviour must not change for inputs that don't overflow or miss.

- **Arithmetic**: `checked_*` returning an error where a wrong result matters (offsets, lengths, sizes from outside); `saturating_*` for counts, durations, clocks and budgets; `wrapping_*` only where the arithmetic is meant to be modular (sequence numbers, hashes), with a comment.
- **Indexing**: iterators, `get()`, `split_first` or `chunks`. A miss that data can cause takes the function's existing error path, or is skipped with a debug log where the crate logs; a miss that only a logic bug can cause is removed by construction (section 3).
- **String slices**: `get()` with character-boundary checks, or `verbatim-text`'s boundary helpers.
- **Casts**: `From` or `TryFrom`; float to integer through one named helper per crate stating its saturating behaviour.
- **`unwrap` and `expect`**: an error path; a poisoned lock recovers with `unwrap_or_else(PoisonError::into_inner)`; a truly static table becomes a `const`, or a `OnceLock` built by a test-checked function.
- **Silent paths never hang or spin**: a record the audio thread cannot admit is dropped, ending its utterance; a converter that makes no progress ends its loop.
- **Exemptions are item-level only**, each with a reason. Examples of each kind: the binding and loader functions in `verbatim-input` and `verbatim-i18n` that parse fixed literals take `#[expect(clippy::expect_used, reason)]`, the audio builder's `control`, `lane` and `speech_lane` take `#[expect(clippy::indexing_slicing, reason)]`, a process's one exit takes `#[expect(clippy::exit, reason)]` (`core_exit`, the guardian's own exits, the shell's exit without its window, a child's end and the scenario replay's watchdog), an `unreachable!` its `#[expect(clippy::unreachable, reason)]`, a replay tool's loud failure on a world that lacks what a read needs, and a thread's panic where a fault must end it (the reader's worker, `verbatim-win32`'s held locks), each its `#[expect(clippy::panic, reason)]`, and a fixed numeric layout (a remote operation's opcode, a pixel count) its `#[expect(clippy::as_conversions, reason)]`. The exceptions are the module-level exemptions above, and a test bench's module, whose failed expectations fail its test.

### Code a planned rework rewrites

Code a planned rework rewrites wholesale, in a crate that is kept, takes an item-level `#[expect(..., reason = "rewritten by <rework>")]`, removed by that rework: `verbatim-synth-hosted`'s `HostedSynth` state (the native synthesizer host). Code in a crate the rewrite deletes is exempt with its crate (section 1). Everything else is fixed.

## 3. No fallback for a logic bug: removal by construction

Bug-only paths, ordering rules and thread confinement are made to fail to compile where that needs no awkward types: no generic associated types, no emulated higher-kinded types and no hard-to-read type machinery; run-time checks stay only for values from another process, the system or a file (Dickson, 2026-12-08).

Code reaches no fallback that could only be a logic bug: a miss is removed by construction, or passed up as an error, never defaulted silently. Reason: a silent default hides the bug in release and in tests alike, and a debug assertion beside a fallback still leaves two behaviours to reason about. The first lint pass kept such fallbacks beside `debug_assert!(false, ...)`, read through a `proven` module; `verbatim-text` has none left, the skeleton phase removes the audio mixer's, and today's `verbatim-core` keeps its own `proven` module (`crates/verbatim-core/src/proven.rs`) until it is deleted with it.

The root pattern is producers that return offsets (`line_start`, `line_end`, `crlf_lines`, `boundary`, `floor_boundary`, `words`, `grapheme_at`, `word_start`, `Line.rows`) that callers apply again. The producers return `&str` or `&[T]` instead. By technique:

- 27 sites: the finder returns the subslice or the reference;
- 13: iterators, `zip`, `split_inclusive`, or moving ownership;
- 3: merging parallel collections into one (the mixer's `SourceRun`, `Screen::trim`);
- 3: a type that owns the invariant (the alignment's `Likeness` masks, `LineState`);
- 1: a handle passed by value (`in_flight`'s abandon);
- 4: a total clamp, where clamping an outpost's data is the intent, which is not a fallback.

A rewrite with `skip` or `take` counts as removal only where the index provably comes from the same data; where it comes from another function, the producer returns the slice. The largest changes: `Outcome` and `Line` owning their rows and `NewRows`; `words` and the grapheme API returning `&str`, a change to `verbatim-text`'s public API; `Screen` and `LineState`, which are serialized; the mixer's `SourceRun`. `BufferedPiece::text` stores its own copy of its text.

The terminal alignment's two tables, what each row of a read and of the last read became, write no row by an index another function gave: the kept pairs, in order in both reads, are taken in one pass that makes the tables, each later step writes the row its own check found free, and `align::pair` takes its candidates with the rows they write and returns them paired, walking its steps in order.

One site cannot be removed in safe Rust, and gets a mechanism instead: **`Text`** (`crates/verbatim-text/src/terminal_rows.rs`), an `Arc<str>` with a range into it, which is self-referential: it keeps one checked slice in `as_str`, and `prefix` enforces character boundaries, so `Text`'s invariant is enforced where it is made.

## 4. Latent bugs to fix

None is open: the alignment's `Likeness` keeps each character's mask under the character itself, so no slot number can saturate and two characters never share a mask.

## 5. Unsafe code

- **`unsafe_code` is denied workspace-wide, with an allow only in the wrapper crates**, each of which wraps one Windows or C interface behind a safe API; every other crate is held to the denial, and many forbid it. Reason: unsafe code reviewed in a few small places, behind types that make misuse unrepresentable, instead of spread through every Windows crate. The wrapper crates are `verbatim-win32`, `verbatim-uia`, `verbatim-ia2`, `verbatim-process`, `verbatim-control`, `verbatim-audio-wasapi`, `verbatim-input-windows`, `verbatim-synth-espeak` and `verbatim-synth-onecore`, and `verbatim-world`'s C interface module. `verbatim-app`, `verbatim-gui`, `verbatim-capture`, `verbatim-synth-host` and `verbatim-inspect` still make their own Windows calls under a crate-level allow, removed as the safe wrappers below take them. The rewrite's readers forbid it but for their programs' one taking of inherited pipe handles, an item-level `expect`, since an inherited handle's ownership cannot be checked; `verbatim-api-matrix` has one item-level `expect` for its `FindWindowW` call.
- **Safe wrappers**, shared where today each crate repeats the calls: an `OwnedHandle`, window enumeration, `SendMessageTimeout`, a COM apartment guard and a message-only window, which remove about 60 sites.
- **Safety that today holds by convention becomes a type or an `unsafe fn`**: `RawPipe` in `verbatim-control` is `Sync` with `read(&self)`, so two readers could leave a stack `OVERLAPPED` pending; `end_of` is a safe function that dereferences a raw pointer; `leave_mta` and `release_mta_usage` are safe functions; the WASAPI sink's `Send` is wrong on `RPC_E_CHANGED_MODE`; the OneCore driver blocks in a single-threaded apartment with no message pump; and `crates/verbatim-process/src/port_queue.rs` posts raw `Box` pointers through a completion port, which the design principles forbid.

## 6. Bounds on sizes applications control

Moved in from the security fixes (the security model's U2 to U4), because a size an application controls is a panic, a stall or an allocation Core pays for:

- **Walks** have a hop cap, a time budget and, where identity exists, repeat detection: a walk stops at an element it already visited, keyed by runtime id for UIA, and by window handle, object id and child id for an MSAA object with an address of its own. The remote operation's search for a window above the walk gets a cap of its own.
- **Lists are capped before they are fetched**, since the provider decides how much it returns and the cost is paid on fetching.
- **Strings are capped where they are read, and a cut is known**: each property at the outpost, and grapheme clusters in length during segmentation. How a cut is spoken is the product phase's speech reducer's.

Test: a hostile `mockapp` mode (a self-parent, a parent cycle, a very deep chain, a million children, a 30 MB name), each asserting the exact speech and that another application keeps speaking within a stated time.

## 7. Terminal alignment in less than quadratic time

Terminal alignment (`crates/verbatim-text/src/terminal_rows/align.rs`) is quadratic in both rows and row width, and Core is shared by every application, so one terminal can stall all speech (the security model's U5). It becomes:

- **identical rows matched by hash first**, which settles the common case of unchanged and scrolled rows in linear time;
- **a cap** on the rows and row width compared exactly among those left;
- **a scroll-shift fallback** past the cap, aligning the rows by how far the screen scrolled rather than row against row.

What is heard for ordinary output does not change; the existing alignment tests and terminal scenarios pin it. Test: a terminal printing very wide rows of distinct characters keeps Core's time and memory within stated bounds, measured before and after.

## 8. Generated tests and fuzzing at the parsers

Every parser of data from outside Verbatim gets generated tests (any input: no panic, no read past the end, and its stated round trip or invariant), and fuzzing, highest exposure first: the frame and raw-section decoders, terminal alignment and the control-plane reader, then the configuration and package readers and the synthesizer escapes (the security model's X12). A short run per change and a longer one nightly; each failure is kept as a fixed regression test. Kani proofs are not used; generated tests take their place (Dickson). Settings loading and applying are the configurability phase's.

## Limitations

- Test code and test-only crates may still panic.
- A wrapper crate's `unsafe` is only as sound as its review.
- Past the alignment's cap, rows are aligned by the scroll shift alone, so an edit that also moved rows can be read as more change than it was.

## Costs

The lints and the construction changes add no call, lock or wake-up; a checked operation costs a branch. The alignment's hashing is one pass per row, measured with the terminal flood scenarios before and after, and recorded in `books/dev/src/reference/performance.md`, since the alignment is on the event path.
