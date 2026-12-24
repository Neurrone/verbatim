# The rewrite's design records

The design of Verbatim's rewrite (`docs/roadmap.md`) and the work it rests on, written from 2026-11-28. The designs are the records; the rest is the evidence behind them. Why each decision was taken is in [ADR 0007](../../../books/dev/src/reference/adr/0007-the-rewrite.md), and for verifying against NVDA in [ADR 0008](../../../books/dev/src/reference/adr/0008-verification-without-recordings-of-nvda.md).

## The designs

The extension system is in [extensions.md](../extensions.md).

- [text-interface.md](text-interface.md): the text interface, the skeleton phase's first design: how Core's features and extensions read and move through text over the batch's text steps, with the steps it needs for Dickson's approval.
- [text-with-formatting.md](text-with-formatting.md): text read with the controls it is in and its formatting, NVDA's `getTextWithFields`: the request, its answer, how each source fills it, and the remote program that resumes where it stopped. Approved; the skeleton phase builds it.
- [facts.md](facts.md): the fact tables `REVIEW.md` requires of a design, for the whole rewrite: every fact's owner, writers and readers in every process, every decision made outside Core's running job, and every mechanism added for speed with its measurement, with the failing rows listed first.
