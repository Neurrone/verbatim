# Reliability

Someone who cannot see the screen is left without a computer when speech stops. So Verbatim makes sure that the user can always get speech back, and turns off an extension that keeps failing. [Limits](../reference/limits.md) has the numbers.

## Rules cannot fail this way

Verbatim applies a rule itself. No code of yours runs, so nothing can hang or crash. Prefer a rule wherever one can do the job.

## What waits for your code

- **A hook on an event or a control** holds up speech. The event and all that follow it wait until you answer.
- **A command** holds up nothing but its own answer.
- **`caret-moved`** holds up nothing.

Each read costs far more than the call to your hook, since it goes into the program. So:

- Name in the `match` exactly what you need.
- Read the one control you want, not everything on the way to it.
- Never hook every change of a busy program and read for each. You would not keep up.

## When your code is slow

No clock ends a waiting hook. The user does, by pressing a key, clicking or touching the screen. Your call is then cancelled:

- Your next import gives the error `cancelled`. Return at once. Your module keeps its memory.
- Nothing you do afterwards is spoken or shown.
- The event goes on as `on-cancel` says ([Hooks](../reference/hooks.md#on-event)).

Code that spins without waiting for anything is ended by a limit on its own processor time.

That a hook may wait without a limit is not settled yet.

## When your code crashes

- The event goes on as `on-cancel` says. A command says nothing.
- What you had changed on a control is dropped.
- The module's memory is lost, and a new copy starts for the next call.

## Being turned off

These count as failures: a crash, a limit passed, a DLL that will not stop, and the extension's process ending during one of its calls. A slow program does not count.

After three in a minute, Verbatim turns the extension off for the session and says its name. The user can turn it on again in the Extensions dialog.

In developer mode, Verbatim will show what each extension uses.

An extension that answers in time but wrongly is not caught. The user can start Verbatim with all installed extensions off, and remove it.
