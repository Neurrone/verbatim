# The rewrite's design records

The design of Verbatim's rewrite (`docs/roadmap.md`) and the work it rests on, written from 2026-11-28. The two designs are the records; the rest is the evidence behind them. Why each decision was taken is in [ADR 0007](../../../books/dev/src/reference/adr/0007-the-rewrite.md).

## The designs

- [design.md](design.md): the rewrite's design, holding every decision made for it: its goals and measures of success, its scope and placement, the skeleton (the protocol, the records in each process, Core's queue and async rules, the readers as reducers, held views), the simulator, the recorder and the verification against NVDA, and the questions still open.
- [extensions-design.md](extensions-design.md): the extensions design, rewritten for the rewrite, the extensions phase's design.
- [text-interface.md](text-interface.md): the text interface, the skeleton phase's first design: how Core's features and extensions read and move through text over the batch's text steps, with the steps it needs for Dickson's approval.
- [facts.md](facts.md): the fact tables `REVIEW.md` requires of a design, for the whole of design.md: every fact's owner, writers and readers in every process, every decision made outside Core's running job, and every mechanism added for speed with its measurement, with the failing rows listed first.
- [scenarios.md](scenarios.md): the skeleton's scenario file, the recording's markers, named fixtures, the files a scenario produces, the runner's walk of feature folders, the conversion of today's scenarios, and the real-API matrix's file and build check.

## What they rest on

- [options.md](options.md): the options weighed for the protocol, the queue, concurrency in the readers and element lifetime.
- [extensions-first.md](extensions-first.md): the line between Core and extensions, the hot path and the cost of crossing to an extension.
- [extension-api-additions.md](extension-api-additions.md): the first draft of the interfaces built-in extensions need.
- The NVDA inventory, every part of NVDA's source classed by what replaying it needs: [the core loop and input](nvda-inventory/core.md), [object classes and app modules](nvda-inventory/objects.md), [the accessibility handlers](nvda-inventory/handlers.md), [speech, braille and audio](nvda-inventory/speech.md), and [text, documents and terminals](nvda-inventory/text.md).
- The oracle experiments are in [experiments/nvda-oracle](../../../experiments/nvda-oracle/readme.md).

## The pre-mortem

- [premortem.md](premortem.md): the bug classes the design's own mechanisms invite, with their evidence and mitigations; design.md's "Guards from the pre-mortem" says which were adopted.

The feature walks, the pattern audit and the adversarial reviews, each folded into design.md or the skeleton phase, are in git at commit be4abe82f.
