# Extensions and built-ins

Part of [the porting guide](readme.md). How to decide that an NVDA behaviour is an extension, and how a built-in module is laid out and written. The model is [the rewrite's extensions design](../design/rewrite/extensions-design.md), with its open questions on their recommended defaults until Dickson rules; [the rewrite's design](../../books/dev/src/reference/adr/0007-the-rewrite.md) wins where they differ.

## Core or extension

- Anything an NVDA add-on could implement through Verbatim's extension API is an extension. What add-ons build on stays in Core. Anything on the hot path stays in Core: key intake, caret and typing echo, event intake and the queue, event speech, and the speech pipeline.
- A correction for one application or for a UI framework's bug is an extension, wherever NVDA keeps it ([ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), "What lives in Core and what in extensions"). Where Core needs a mechanism for it, the mechanism has a neutral name and the extension's rule says which controls need it.
- NVDA's own placement settles any other doubtful case: a behaviour in an app module is an extension; one in `eventHandler`, `api`, `NVDAObjects`, the API handlers, `review`, `speech`, `sayAll`, `braille` or the keyboard handler stays in Core.
- Core is kept as small as possible. The port list classes every item as Core or extension, with its reason; follow it, and report an item you believe is misclassed rather than moving it.
- Review and navigation commands, say-all's commands, the status bar, previous and next command, toasts and help balloons stay in Core until Dickson decides whether they move.
- An extension that needs something the extension API does not offer: write `TODO(port): needs <import or hook>` and report it; every addition to the interface goes to Dickson, as one list per phase.

## A built-in's folder

- A built-in extension groups related commands and modules by theme, never one command per extension: global commands by what they report (window and focus reports; time, date and battery; spoken text and the clipboard), and application modules one extension per application, or per family where NVDA's modules share code. [The extensions phase](../roadmap/windows-builtins.md), "Built-in extensions", is the grouping.
- Each extension lives in `extensions/builtin/<extension>/`, named after its application (`explorer`, `calculator`) or its theme. Within it, each module keeps the order of the NVDA module or script range it ports, so the side-by-side review holds.
- The folder holds `module.toml`, the guest's source (its crate in the guest workspace), its `locale/` strings, its tests through the guest test helper, and `scenarios/` with each scenario file, its recordings and its snapshot.
- Built-ins are GPL tier and may port NVDA's module; the API crate and the SDK are original code.

## Writing a module

- Data first. Express a behaviour as a rule or a declaration in `module.toml` wherever one can (window rules, event drops and accepts, focus vetoes on cached properties, node rules, `sleep-mode`, `[typing-echo]`); Core and the listener apply rules with no crossing. Write code only for what a rule cannot say.
- A hook is registered narrowly, by kind and matcher, and its matcher names only what the event already carries. A holding hook (`on-focus`, holding `on-event`, `on-node`, `status-bar`) declares `ends-on` and `on-cancel` where NVDA's handler needs other than the defaults (`["later-key"]` and `pass`); a hook whose answer cannot change the event's speech is a following one.
- Guest code mirrors NVDA's module: each hook's function keeps the NVDA handler's name in snake case (`event_name_change`, `script_calculator_result`), in NVDA's order, with its source cited ([Where NVDA's code goes](map.md#matching-nvdas-structure)).
- Read from the context first: it carries the event's subject, Core's committed focus and its ancestors, the foreground, the queue's pending facts, the keys and the session. A hook that needs only the context makes no read. Otherwise one `read` with up to sixteen typed steps, the same steps Core uses.
- Every effect is judged by Core in turn, by the key fence, attention, the lock-screen rule and the announcement it belongs to. The context's pending facts are read when the call is made due and again at each read's `Resume`, so check them where NVDA calls `isPendingEvents`: after a read, they are as of its answer ([the extensions design](../design/rewrite/extensions-design.md), "The context").
- A command does not hold the queue; its speech is judged by the key fence. A command whose key must pass through takes `pass-through = true`, and its call is due before the events its key causes.
- An instance's memory is its state, one instance per process for an app module, lost at reload and at the instance's end; persistence is explicit. Sharing across an application's processes, which NVDA's module attributes give, is a difference the parity ledger states.
- A built-in that ports an NVDA behaviour speaks NVDA's English text, from its own `locale/`.

## Verifying a built-in

As Core's features are ([Tests, scenarios and recordings](verification.md)): scenarios, recordings and a snapshot in the module's folder, replayed with the real module, NVDA's own app module or `globalCommands` script as the reference, live end-to-end scenarios for its application, and the guest test helper for unit tests. A synthesizer passes the synthesizer contract suite.
