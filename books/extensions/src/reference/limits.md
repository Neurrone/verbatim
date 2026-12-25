# Limits

[Reliability](../explanation/reliability.md) explains how these work for you. The extension host is not built, so sizes that need measuring are not set.

## Time

- Waiting for your hook: no limit. The user ends the wait by pressing a key, clicking or touching the screen. This is not settled.
- One read of a program: at most 11 seconds.
- Your code's own processor time for each call: limited, not set. Time spent waiting for a read does not count.
- After a cancel, a DLL that does not stop within about a second loses its copy of the module.

## Failures

- Three within a minute turn an installed extension off, until Verbatim restarts or the user turns it on again.

## Size

- Memory of each copy of a module, and of the extension's process: limited, not set.
- The data folder: limited, not set. It comes later.

## Rules

- A rule looks at up to 1,000 other controls each time it is judged. One that would need more does nothing, and the log says so.
- At most three steps in a path, and at most three of `not` and `any-of` inside each other.

## Not limited

- How many events and controls your code asks for.
- How much you speak, show or log.
- The steps in a path that your code reads.

## File names in a package

Plain names only: no `..`, drive, absolute path, link, colon, reserved Windows device name, or dot or space at the end.
