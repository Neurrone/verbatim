# What calling an extension costs

How long Core waits for an extension's hook, with the hook's code in a contained process of its own. Measured on 2026-12-24, optimised, on an x64 virtual machine with Windows 11. [The extension system](../../docs/design/extensions.md), "Cost", rests on it.

**One call to a guest in an AppContainer, at a key's pace, takes about 0.13 ms,** 0.18 at the 90th percentile, and no longer with every processor busy. An older figure was 1 to 1.5 ms. The 10 ms budget is not at risk from calling extensions. A read's cost in the program being read was not measured, and is probably now the larger part.

## How

Core and host used Verbatim's own pipes, ports and thread priorities (commit f1513f4fd). The guest had its own thread, at normal priority. It took a focus event with four ancestors and returned a changed name. Core answered reads at once.

Each figure is median, 90th percentile, worst, in ms: 20 samples after 3 warm-up calls, first run, then second. "Idle" and "busy" are one call every 100 ms.

## The contained host

**Round trip answered by the host's main thread**
- Back to back: 0.041, 0.047, 0.052; then 0.049, 0.057, 0.059.
- Idle: 0.103, 0.108, 0.114; then 0.084, 0.107, 0.111.
- Busy: 0.069, 0.092, 0.099; then 0.072, 0.100, 0.102.

**The same, answered by the guest's thread, no Wasm**
- Back to back: 0.065, 0.070, 0.088; then 0.073, 0.079, 0.083.
- Idle: 0.118, 0.145, 0.178; then 0.115, 0.142, 0.147.
- Busy: 0.112, 0.124, 0.137; then 0.109, 0.134, 0.144.

**Hook, no read**
- Back to back: 0.066, 0.076, 0.095; then 0.086, 0.092, 0.094.
- Idle: 0.135, 0.177, 0.181; then 0.131, 0.183, 0.217.
- Busy: 0.111, 0.140, 0.153; then 0.131, 0.137, 0.144.

**Hook, one read**
- Back to back: 0.113, 0.124, 0.136; then 0.129, 0.157, 0.176.
- Idle: 0.223, 0.286, 0.363; then 0.190, 0.258, 0.469.
- Busy: 0.181, 0.215, 0.223; then 0.168, 0.216, 0.232.

**Hook, three reads**
- Back to back: 0.246, 0.299, 0.678; then 0.283, 0.333, 0.357.
- Idle: 0.319, 0.482, 0.515; then 0.277, 0.484, 0.496.
- Busy: 0.307, 0.341, 0.343; then 0.306, 0.346, 0.349.

**The guest's call alone, inside the host**
- Back to back: 0.003, 0.003, 0.005; then 0.005, 0.005, 0.007.
- Idle: 0.012, 0.015, 0.019; then 0.012, 0.015, 0.025.
- Busy: 0.011, 0.015, 0.015; then 0.013, 0.014, 0.015.

The first hook in a new host took 0.11 ms.

An ordinary process was at most about 0.1 ms faster, with one sample of 2.05 ms. Raising the guest thread's priority gained nothing clear. Every case is in `sum.txt`.

## Rules, in Core

Walking every rule, only the last matching:
- 100 rules, idle: 0.008, 0.009, 0.010; then 0.008, 0.009, 0.010.
- 100 rules, busy: 0.008, 0.011, 0.013; then 0.006, 0.009, 0.013.
- 1,000 rules, idle: 0.012, 0.015, 0.028; then 0.011, 0.014, 0.018.
- 1,000 rules, busy: 0.011, 0.013, 0.018; then 0.011, 0.017, 0.018.

A thousand rules cost about a tenth of one hook. Most were rejected on role or text length, so rules differing late in a long text would cost more.

## Starting, contained

Ten launches a run:
- Launch to the host's own code: 9.5, 10.4, 11.1; then 9.9, 10.4, 10.6.
- Loading the compiled guest: 0.47, 0.50, 0.52; then 0.51, 0.59, 0.60.
- Making the instance: 0.08, 0.09, 0.09; then 0.08, 0.09, 0.13.
- Launch to the first hook's answer: 10.4, 11.3, 12.1; then 10.9, 11.5, 11.8.

Compiling a 225 KB guest, four samples a run: 36, 39, 39; then 36, 41, 41.

The new file's very first load, by the ordinary host, took 7 ms.

A host with one instance commits 2.3 MB. Each more adds 1.1 MB, nearly all the guest's own memory; 11 KB of it is in use.

## The two surprises

**Busy is no slower because of Windows' wake-up boost.** Processors were 100 percent busy. With the boost turned off for the guest's thread, a hook took 8 and 15 ms at the median, 26 at worst. Never turn it off.

**The old 1 to 1.5 ms was mostly not the pipe.** One unoptimised run, overlapped by another build, gave 0.24 ms for the round trip and 0.41 for a hook. The old figure also included logging and an outpost's work, not separated here.

## What this can't show

- A real Rust guest. This one is hand-written and padded; Rust allocates more and imports WASI.
- Real reads, Core's other work, logging or recording.
- Asynchronous imports, a host's memory and processor caps, ARM64, or a physical machine: this is a virtual one.
- Busy threads above normal priority.
- Rare delays: 20 samples cannot show one in a hundred.

## The files, and running it again

- `src/` and `Cargo.toml.txt`: the program, for Core and for the host. `src/guest.wat` is the guest.
- `run1.txt`, `run2.txt` and `rundbg.txt`: what the two optimised runs and the unoptimised one printed. `results1.csv`, `results2.csv` and `resultsdbg.csv` hold every sample.
- `sum.txt`: the two optimised runs side by side, as `sum.py` makes it from the samples.
- `dependencies.txt`: the third-party crates with their versions and licences. The compiler was Rust 1.100.1.

To run it, check out commit f1513f4fd into a folder named `rewrite`, copy this folder beside it, rename `Cargo.toml.txt` to `Cargo.toml`, build with `cargo build --release` and start the program with nothing else running. It writes `results.csv` beside the manifest. A run that was killed leaves an AppContainer profile and a folder `run`, which `--clean` removes.
