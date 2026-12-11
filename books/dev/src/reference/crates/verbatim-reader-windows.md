# verbatim-reader-windows

The rewrite's two reader binaries, `verbatim-outpost-rewrite.exe` and
`verbatim-listener-rewrite.exe`. Each `main` starts its reader through
[verbatim-live](verbatim-live.md) (`reader::outpost` or `reader::listener`),
makes its role's root (an `OutpostRoot` from
[verbatim-outpost-logic-rewrite](verbatim-outpost-logic-rewrite.md), a
`ListenerRoot` from
[verbatim-listener-logic-rewrite](verbatim-listener-logic-rewrite.md)) and
runs the reader shell over it. The crate depends on no Windows crate and no
Windows binding but verbatim-live, which the tier check holds it to
(`xtask/src/tiers.rs`, `DOORS`), and is in no role, so it reaches both
roles' logic crates while neither reaches it. Its tests launch the two
binaries over pipes (`crates/verbatim-reader-windows/tests/shell.rs`).
