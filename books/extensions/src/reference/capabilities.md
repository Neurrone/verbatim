# Capabilities and the install dialog

A capability is a group of functions that a component imports. Verbatim works out what an extension can do from that list of imports, never from what its author claims, and builds the install dialog from it. [The security model](../explanation/security-model.md) explains why.

There is no install dialog yet. **What an installed extension may do is not settled;** this page describes what is proposed.

## The install dialog

It is made to be read with a screen reader, one control at a time, in this order:

1. The line "Only install extensions from people you trust."
2. Read-only fields for the extension's name, version and author.
3. Its description, in a read-only field.
4. **Applications**, a list: each application the extension touches, and what it does there, such as "Notepad: changes how Verbatim reads it" or "File Explorer: reads it". A global module's commands add an "Everywhere" row.
5. **Commands**, a list: each command, its gesture, where it works, and the command it replaces if the gesture is already in use.
6. **Before you install**, a list of warnings, shown only when there are any.
7. Install and Cancel.

The Extensions dialog shows an installed extension's details with the same lists.

## What shows in the lists

- **Rules or hooks for an application:** "changes how Verbatim reads it". Whether the module uses rules, hooks or both is not shown.
- **A global module's `reads`:** "reads it".
- **Commands:** each in the Commands list.
- **A synthesizer:** "Adds the speech synthesizer" and its name.
- **A speech-text stage,** later: "Changes what Verbatim says before it is spoken".
- **A braille driver,** later: "Connects to" and the display.
- **Selecting text or moving the caret,** later: "moves the caret in it".

Speaking, tones, lists, windows of text, copying, settings, the time, the battery and the log show nothing.

## Warnings

- "Sees what you type": a command on a plain character key.
- "Changes how Verbatim reads every application": rules with `applications = "any"`. Whether installed extensions may have them is not settled.
- "Contains native code that runs outside Verbatim's extension sandbox": a DLL.

Once extensions can use the network, there is one warning for each way that the user's content can leave, naming the hosts:

- "Can send what it reads from Notepad to api.example.com."
- "Can send the text Verbatim speaks to api.example.com."
- "Can send what you copy to api.example.com."
- "Can send what you type to api.example.com."

"The address you enter" stands for the hosts where the user chooses one, and "any site" for a DLL that uses the network. A warning says what the extension can do, not what it does.

## What the manifest declares

Only what an import cannot say:

- the hosts it may reach over the network;
- the devices a braille driver drives;
- whether a DLL uses the network.

## Updates

An update asks the user again if it adds anything to what the dialog showed: an import, an application, rules for every application, a DLL, a command on a plain character key, or a new way for content to leave. Until the user agrees, the old version stays. The dialog lists only what is new.

## Refused

A refusal shows one message and a Close button:

- "Can't install Example Fixes: it changes Notepad, and so does Notepad Tools, which is already installed. Uninstall Notepad Tools first."
- "Can't install Example Fixes: it contains two parts that both change Notepad."

[Imports](imports.md#what-no-extension-gets) lists what is never available.
