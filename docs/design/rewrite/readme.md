# The rewrite's design records

The design of Verbatim's rewrite (`docs/roadmap.md`) and the work it rests on, written from 2026-11-28. The scope and the two designs are the records; the rest is the evidence behind them.

## The designs

- [scope.md](scope.md): everything Dickson has agreed for the rewrite as of 2026-12-03; it wins over design.md until design.md is revised around it.
- [design.md](design.md): the rewrite's skeleton: the protocol, the records in each process, Core's queue and async rules, the readers as reducers, held views, the simulator, the recorder and the verification against NVDA, with Dickson's decisions and what is provisional.
- [extensions-design.md](extensions-design.md): the extensions design, rewritten for the rewrite, the extensions phase's design.

## What they rest on

- [options.md](options.md): the options weighed for the protocol, the queue, concurrency in the readers and element lifetime.
- [extensions-first.md](extensions-first.md): the line between Core and extensions, the hot path and the cost of crossing to an extension.
- [extension-api-additions.md](extension-api-additions.md): the first draft of the interfaces built-in extensions need.
- The NVDA inventory, every part of NVDA's source classed by what replaying it needs: [the core loop and input](nvda-inventory/core.md), [object classes and app modules](nvda-inventory/objects.md), [the accessibility handlers](nvda-inventory/handlers.md), [speech, braille and audio](nvda-inventory/speech.md), and [text, documents and terminals](nvda-inventory/text.md).
- The oracle experiments are in [experiments/nvda-oracle](../../../experiments/nvda-oracle/readme.md).

## The pre-mortem

- [premortem.md](premortem.md): the bug classes the design's own mechanisms invite, with their evidence and mitigations, which design.md's adopted table carries.

The feature walks, the pattern audit and the adversarial reviews, each folded into design.md, the scope or the skeleton phase, are in git at commit be4abe82f.
