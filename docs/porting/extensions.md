# Extensions and built-ins

Part of [the porting guide](readme.md). How to decide that an NVDA behaviour is an extension, and how a built-in module is laid out and written. The model is [the extension system](../design/extensions.md) and [the rules of extensions](../design/extension-rules.md), whose choices marked open wait for Dickson; [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md) wins where they differ.

## Core or extension

- Anything an NVDA add-on could implement through Verbatim's extension API is an extension. What add-ons build on stays in Core. Anything on the hot path stays in Core: key intake, caret and typing echo, event intake and the queue, event speech, and the speech pipeline.
- A correction for one application or for a UI framework's bug is an extension, wherever NVDA keeps it ([ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), "What lives in Core and what in extensions"). Where Core needs a mechanism for it, the mechanism has a neutral name and the extension's rule says which controls need it.
- Where neither rule settles it, NVDA's own placement does: a behaviour in an app module is an extension; one in `eventHandler`, `api`, `NVDAObjects`, the API handlers, `review`, `speech`, `sayAll`, `braille` or the keyboard handler stays in Core.
- Core is kept as small as possible. The port list classes every item as Core or extension, with its reason; follow it, and report an item you believe is misclassed rather than moving it.
- Review and navigation commands, say-all's commands, the status bar, previous and next command, toasts and help balloons stay in Core until Dickson decides whether they move.
- An extension that needs something the extension API does not offer: write `TODO(port): needs <import or hook>` and report it; every addition to the interface goes to Dickson, as one list per phase.

## A built-in's folder

- A built-in extension groups related commands and modules by theme, never one command per extension: global commands by what they report (window and focus reports; time, date and battery; spoken text and the clipboard), and application modules one extension per application, or per family where NVDA's modules share code. [The Windows built-ins phase](../roadmap/windows-builtins.md) and [the third-party built-ins phase](../roadmap/third-party-builtins.md) give the grouping.
- Each extension lives in `extensions/builtin/<extension>/`, named after its application (`explorer`, `calculator`) or its theme. Within it, each module keeps the order of the NVDA module or script range it ports, so the side-by-side review holds.
- The folder holds `module.toml`, the guest's source (its crate in the guest workspace), its `locale/` strings, its tests through the guest test helper, and `scenarios/` with each scenario file, its recordings and its snapshot.
- Built-ins are GPL tier and may port NVDA's module; the API crate and the SDK are original code.

## Writing a module

- Data first. Express a behaviour as a rule or a declaration in `module.toml` wherever one can; Core and the readers apply them with no crossing. Most of NVDA's corrections are written already: start from [the rules for NVDA's corrections](rules/readme.md), and from `hooks.tsv` beside them, which names the hook for each NVDA function that needs code. A rule or row leaves those files when it is built and tried in its program.
- Refusing a focus, or trusting one, is always a rule. `on-event` for a focus runs after the focus is committed, as NVDA's `event_gainFocus` does.
- A hook is registered narrowly, by kind and matcher, and its matcher names only what the event already carries. The event waits for the hook, until the user does something; `on-cancel` says what happens to the event then, and is written where NVDA's handler needs other than `pass`.
- Guest code mirrors NVDA's module: each hook's function keeps the NVDA handler's name in snake case (`event_name_change`, `script_calculator_result`), in NVDA's order, with its source cited ([Where NVDA's code goes](map.md#matching-nvdas-structure)).
- The event, the focus and the foreground are handles whose values the host already has, so using them makes no read. Anything else is one of the seven read functions, each one request ([the extension system](../design/extensions.md), "Reads").
- Every effect is judged by Core in turn, by the key fence, attention, the lock-screen rule and the announcement it belongs to. `event.pending` is as fresh as the call's last read, so check it where NVDA calls `isPendingEvents` ([the extension system](../design/extensions.md), "Hooks").
- A command does not hold the queue; its speech is judged by the key fence. A command whose key must pass through takes `pass-through = true`, and its call is due before the events its key causes.
- An instance's memory is its state, one instance per process for an app module, lost at reload and at the instance's end; persistence is explicit. Sharing across an application's processes, which NVDA's module attributes give, is a difference the parity ledger states.
- A built-in that ports an NVDA behaviour speaks NVDA's English text, from its own `locale/`.

## Verifying a built-in

As Core's features are ([Tests, scenarios and recordings](verification.md)): scenarios, recordings and a snapshot in the module's folder, replayed with the real module, NVDA's own app module or `globalCommands` script as the reference, live end-to-end scenarios for its application, and the guest test helper for unit tests. A synthesizer passes the synthesizer contract suite.
