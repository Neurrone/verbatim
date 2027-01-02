# Installed copy and UIAccess

Verbatim as an installed product: UIAccess, so elevated windows and UAC prompts are read and receive the keys Verbatim sends; the installer, the installed copy's folders, a portable copy, first run, help and the updater.

Rules: NVDA's behaviour in [installation and updates](../nvda/installation-and-updates.md); [the security model](../design/security-model.md), section 4.1.

Designs:

- UIAccess: the signed, installed binary that holds it, which processes carry it, AT registration and test signing in the VM. UIAccess is not inherited by child processes, and the listener, every outpost and Core's hook need it together.
- The installed copy: the configuration root in the user's profile; compiled code, logs and dumps in local application data (L4); built-ins in the administrator-owned installation (X5).
- The updater: where updates are checked and fetched, how a pending update is installed, and how its notice reaches the user.

Waiting for Dickson: UIAccess, a trust boundary; capturing NVDA on an elevated console window needs an elevation prompt he approves.

## The work

### Own work

- [ ] UIAccess, with AT registration and test signing in the VM.
- [ ] With UIAccess, caret keys are held in elevated windows as in any other; without it, none is held in a window of higher integrity ([holding caret keys](../../books/dev/src/explanation/design/key-holding.md), "Elevated windows").
- [ ] A key's release whose press is still unsent waits behind it, whatever the permit, so no key is left down as a window Verbatim cannot hold keys in comes to the front; with UIAccess this holds in every window ([verbatim-input](../../crates/deterministic/verbatim-input/src/lib.rs)).
- [ ] An elevated console window is read with one name, "Administrator: <title>" or "<title>", matched to NVDA's capture.
- [ ] The installer and updater.
- [ ] Started by Windows' accessibility settings while Verbatim already runs, the new copy leaves quietly and the running one stays, as NVDA's does (`nvda/source/nvda.pyw`, the `easeOfAccess` argument). Any other start replaces the running one.
- [ ] Two matrix tests, planned in `crates/deterministic/verbatim-protocol/matrix.txt`: the screen reader flag, raised, is seen by another process and put back; and Restart Manager, which the updater relies on, closes a window like the guardian's by the messages it handles.
- [ ] Investigate a Windows Error Reporting helper for the crashes that end a process at once (a fast fail, a corrupted heap), which run no code of Verbatim's and so leave only the trace: a runtime exception module (`WerRegisterRuntimeExceptionModule`), a DLL Windows loads outside the crashed process, listed in the registry by the installer. Find out whether it can save the call stacks as [the crash link](../../books/dev/src/explanation/design/dumps.md) does for other crashes, and how long the process is held meanwhile: with Windows' own report that was 2.3 to 3.9 seconds without speech. Build it only if the restart stays fast.
- [ ] The installed copy's folders, as designed above.
- [ ] The `.vext` file type registered machine-wide to the helper, as NVDA's installer registers `.nvda-addon` (`nvda/source/installer.py`, `registerAddonFileAssociation`).
- [ ] Verbatim's own notices raised as Windows toasts: extensions that failed to load and available updates.
- [ ] A machine-wide, signed, administrator-owned installation (X1); signed updates fetched and applied by a process of their own (X9), tested with an unsigned and a wrongly signed download; Verbatim never running elevated (B2); diagnostics' home and limits (L4).
- [ ] Developer mode in UIAccess builds turned on only in Verbatim's own window (C1).
- [ ] A lower copy never replaces a higher one (C6), tested with a UIAccess copy: a portable or development copy started while the installed one runs is refused, says why, and leaves it running. The refusal and its message are built (`Failure::HeldHigher` in `crates/verbatim-guardian/src/launch.rs`), tested so far only with a pipe that stands in for the higher copy's and with a Low-integrity process.
- [ ] [Holding caret keys](../../books/dev/src/explanation/design/key-holding.md), `crates/verbatim-win32/src/integrity.rs` and [processes and security](../../books/dev/src/explanation/windows/processes-and-security.md) corrected: the integrity guard on held keys goes only for an administrator's UIAccess copy, since a standard user's UIAccess program runs at medium integrity (Microsoft's documentation).

### Installer, portable copy, first run and help

- [ ] **Setting `general.showWelcomeDialogAtStartup`**: default boolean(default=true). `nvda/source/config/configSpec.py:30`. Generated.
- [ ] "Loading NVDA. Please wait..." in Verbatim's words, spoken when starting has taken more than five seconds (`nvda/source/core.py:810`).
- [ ] The option to leave the system's screen reader flag alone, NVDA's `--no-sr-flag` (`nvda/source/argsParsing.py:180`, `nvda/source/nvda.pyw:285`).
- [ ] **Dialog `IndeterminateProgressDialog`** `nvda/source/gui/__init__.py:968`.
- [ ] **Dialog `_CopyAddonsDialog`** `nvda/source/gui/addonStoreGui/controls/messageDialogs.py:638`.
- [ ] **Dialog `InstallerDialog`** `nvda/source/gui/installerGui.py:325`.
- [ ] **Dialog `InstallingOverNewerVersionDialog`** `nvda/source/gui/installerGui.py:473`.
- [ ] **Dialog `PortableCopyOverNewerVersionDialog`** `nvda/source/gui/installerGui.py:546`.
- [ ] **Dialog `PortableCreaterDialog`** `nvda/source/gui/installerGui.py:685`.
- [ ] **Dialog `WelcomeDialog`** `nvda/source/gui/startupDialogs.py:22`.
- [ ] **Dialog `LauncherDialog`** `nvda/source/gui/startupDialogs.py:187`.
- [ ] **Menu item "About"**: About NVDA. `nvda/source/gui/__init__.py:885`.
- [ ] **Menu item "Help"**: submenu. `nvda/source/gui/__init__.py:889`.
- [ ] **Menu item "Create portable copy"** `nvda/source/gui/__init__.py:715`.
- [ ] **Menu item "Run System Accessibility Repair Tool"** `nvda/source/gui/__init__.py:722`.
- [ ] **Menu item "User Guide"** `nvda/source/gui/__init__.py:848`. Verbatim: the User guide exists as `books/user/`.
- [ ] **Menu item "Commands Quick Reference"** `nvda/source/gui/__init__.py:851`.
- [ ] **Menu item "What's new"** `nvda/source/gui/__init__.py:854`.
- [ ] **Menu item "License"** `nvda/source/gui/__init__.py:872`.
- [ ] **Menu item "Welcome dialog"** `nvda/source/gui/__init__.py:876`.
- [ ] **Menu item "Install NVDA"** `nvda/source/gui/__init__.py:719`.

### Updater

- [ ] **Setting `update.autoCheck`**: default boolean(default=true). `nvda/source/config/configSpec.py:322`. Generated.
- [ ] **Setting `update.startupNotification`**: default boolean(default=true). `nvda/source/config/configSpec.py:323`. Generated.
- [ ] **Setting `update.serverURL`**: default string(default=""). `nvda/source/config/configSpec.py:326`. Generated.
- [ ] **Dialog `_SetURLDialog`** `nvda/source/gui/_SetURLDialog.py:29`.
- [ ] **Dialog `UpdateResultDialog`** `nvda/source/updateCheck.py:488`.
- [ ] **Dialog `UpdateAskInstallDialog`** `nvda/source/updateCheck.py:623`.
- [ ] **Menu item "Install pending update"**: Execute a previously downloaded NVDA update. `nvda/source/gui/__init__.py:902`.
- [ ] **Menu item "Check for update"** `nvda/source/gui/__init__.py:881`.

### Ruled not applicable

- **`startWxInspectionTool`**: Opens the WX GUI inspection tool. `nvda/source/globalCommands.py:3261`. Not applicable: wxPython's inspection tool.
- **Setting `debugLog.gui`**: default boolean(default=false). `nvda/source/config/configSpec.py:340`. Not applicable: Python or wxPython log category. Generated.
- **Setting `debugLog.garbageHandler`**: default boolean(default=false). `nvda/source/config/configSpec.py:350`. Not applicable: Python or wxPython log category. Generated.
- **Setting `debugLog.externalPythonDependencies`**: default boolean(default=False). `nvda/source/config/configSpec.py:352`. Not applicable: Python or wxPython log category. Generated.
- **Dialog `DonateRequestDialog`** `nvda/source/updateCheck.py:939`. Not applicable: NV Access's donation request.
- **Menu item "Donate"** `nvda/source/gui/__init__.py:737`. Not applicable: NV Access's own links.
- **Menu item "NV Access web site"** `nvda/source/gui/__init__.py:860`. Not applicable: NV Access's own links.
- **Menu item "Help, training and support"** `nvda/source/gui/__init__.py:863`. Not applicable: NV Access's own links.
- **Menu item "NV Access shop"** `nvda/source/gui/__init__.py:866`. Not applicable: NV Access's own links.

## Verification

- Scenarios on an installed UIAccess copy: a UAC prompt read, an elevated console read and typed in with held caret keys, the installer run through, a portable copy made, and an update installed from a test server.

## Exit

- A UAC prompt and an elevated console are read in the VM.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 5 rows (Usage statistics sent to NV Access, out of scope, 4; Usage statistics sent to NV Access, out of scope, 1).
