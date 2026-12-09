# Phase: installation

Verbatim as an installed product: UIAccess, so that elevated windows, UAC prompts and higher-privilege windows are read and receive the keys Verbatim sends; the installer, the installed copy's folders, a portable copy and the updater; first run and the help menu; logging, the log viewer and the support tools beside it, the speech viewer among them. The lock and logon screens are listed here but their placement waits for Dickson.

It depends on the skeleton and product phases (the processes, key holding, the GUI and settings) and on the extensions phase for the extension file type it registers. Its in-memory log ring, a minimal log viewer and the Verbatim+F1 focus report are built first, during the extensions phase, since module failures and rule provenance need somewhere to be read.

## Rules that apply

- [The porting guide](../porting/readme.md): how each NVDA pattern is written in Verbatim, the planned records, and the rules every port follows; read it before porting any item.
- [The state plan](../porting/state.md): the planned records this phase builds (the updater and the committed focus's sleeping state on the secure desktop); a record the plan lacks is shaped there first.
- [The rewrite's design](../design/rewrite/design.md): ["What Core may ask"](../design/rewrite/design.md#what-core-may-ask) (sending held keys to higher-privilege windows relies on UIAccess), ["Verification, end to end"](../design/rewrite/design.md#verification-end-to-end), ["How the port is run"](../design/rewrite/design.md#how-the-port-is-run) and ["The installation phase"](../design/rewrite/design.md#the-installation-phase-the-secure-desktop).
- [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md): ["The processes"](../../books/dev/src/reference/adr/0007-the-rewrite.md#the-processes), ["How Core asks the readers"](../../books/dev/src/reference/adr/0007-the-rewrite.md#how-core-asks-the-readers) and ["Verification"](../../books/dev/src/reference/adr/0007-the-rewrite.md#verification).
- [The security model](../design/security-model.md) for the installed copy's folders, and [holding caret keys](../../books/dev/src/explanation/design/key-holding.md), "Elevated windows".
- NVDA's behaviour in prose: [installation and updates](../nvda/installation-and-updates.md), [secure mode](../nvda/secure-mode.md), [logging](../nvda/logging.md).

## Designs needed before building

- **UIAccess.** The signed, installed binary that holds UIAccess, which processes carry it, AT registration, and the test-signing story in the VM. It builds on Core's input-desktop fact, the at-once switch, the sleeping focus, the hook view's desktop and lock parts and the lock state. UIAccess is not inherited by child processes, and the hook's guard compares integrity levels, so the guard is not simply removed. The listener, every outpost and Core's hook need UIAccess together, since the listener holds every application's events: a listener without it silences every elevated window's events at once. Verified first: Microsoft's "Security Considerations for Assistive Technologies" says a UIAccess program started by a user outside the administrators group runs at medium-plus integrity and cannot reach high-integrity windows; if so, the hook's integrity guard and the view's integrity part stay for standard users, this phase's exit holds only for an administrator's session, and that scope is Dickson's. An elevated process's exit may never be told if the listener cannot open it. A request to an elevated window fails quickly; an answer "unreadable: higher integrity" lets Core stop asking. Verbatim's own injected keys (Windows+U for Ease of Access, `nvda/source/easeOfAccess.py:66`) pass as its own input with no entry. The secure instance has its own Core, hook, listener and outposts and no control plane (security model, C1). At the lock screen, navigation stops at the lock application's boundary (`nvda/source/NVDAObjects/lockscreen.py:17`), the lock application module handles the navigator, and braille is cleared.
- **The installed copy.** The configuration root resolved to the user's profile for an installed copy ([security model](../design/security-model.md), section 4.1): settings, profiles, gestures, installed extensions and the developer folder per user; compiled code, logs and dumps in the user's local application data (L4); built-ins and their compiled code in the administrator-owned installation, the same for every user (X5) (Dickson, 2026-11-09). Decides whether user configuration goes in roaming or local application data, as NVDA offers both (`nvda/source/config/__init__.py`, `getInstalledUserConfigPath` and `getUserDefaultConfigPath`).
- **The updater.** Where updates are checked and fetched, how a pending update is installed, and how its notice reaches the user.
- **Logging.** User-facing levels and categories, logging to a file over the in-memory ring, and the tracing spans, collected standard error and panic dumps brought into one log.

Decisions waiting for Dickson:

- UIAccess and the secure screens are trust boundaries (CLAUDE.md, "Who decides").
- The lock and logon screens' placement, and the secure-desktop instance (`--secure`) with it.
- Capturing NVDA on an elevated console window needs an elevation prompt he approves.

## The work

### Absorbed from the roadmap

- [ ] UIAccess, with AT registration and test signing in the VM.
- [ ] With UIAccess, caret keys are held in elevated windows as in any other; without it, none is held in a window of higher integrity ([holding caret keys](../../books/dev/src/explanation/design/key-holding.md), "Elevated windows"; Dickson, 2026-10-22).
- [ ] A key's release whose press still waits in the line waits behind it, whatever the permit, so no key is left down as a window Verbatim cannot hold keys in comes to the front; with UIAccess this holds in every window ([verbatim-input](../../books/dev/src/reference/crates/verbatim-input.md); Dickson, 2026-11-01).
- [ ] The secure desktop and the lock screen are read once UIAccess is in place (Dickson, 2026-10-12); their placement waits for Dickson.
- [ ] An elevated console window is read with one name, "Administrator: <title>" or "<title>", matched to NVDA's capture.
- [ ] The installer and updater.
- [ ] The installed copy's folders, as designed above (Dickson, 2026-11-09).
- [ ] The `.vext` file type registered machine-wide to the helper, as NVDA's installer registers `.nvda-addon` (`nvda/source/installer.py`, `registerAddonFileAssociation`).
- [ ] Verbatim's own notices raised as Windows toasts: extensions that failed to load and available updates (Dickson, 2026-11-09).
- [ ] User-facing log levels and categories, logging to a file, and one log for tracing, standard error and panic dumps.
- [ ] The log viewer readable with Verbatim at every level and category.
- [ ] Commands to open the log viewer, report the most recent error and cycle the log level at run time.
- [ ] The in-memory log ring and a minimal log viewer window, built during the extensions phase so that module failures and rule provenance can be read; the Verbatim+F1 focus report is `navigatorObject_devInfo` below.
- [ ] The installer carries the recorder, so a user can record what an application raises while Verbatim runs.
- [ ] No content in logs at default levels ([security model](../design/security-model.md), L3), tested by scanning a full suite run's logs for planted text.
- [ ] A machine-wide, signed, administrator-owned installation (X1); signed updates fetched and applied by a process of their own (X9), tested with an unsigned and a wrongly signed download; Verbatim never running elevated (B2); diagnostics' home and limits (L4).
- [ ] The UIAccess measurement first (B1), then the lock and secure-screen rules (B3 to B8), with the secure instance's menu and dialogs as an allowlist, no file choice, and the toolkit's dialogs routed to the log (G1, G2, G4); tested by a list of every window and command the secure instance can reach equalling the allowlist, and by each of NVDA's secure-screen advisories as a scenario.
- [ ] The administrator's copy for secure screens follows no links (X13), tested with a planted junction.
- [ ] Developer mode in UIAccess builds turned on only in Verbatim's own window (C1).
- [ ] The secure instance's children started without SYSTEM (B10), tested by reading their tokens.
- [ ] "Secure Desktop" said when Windows switches to it (B11; `nvda/source/winAPI/secureDesktop.py:53`); until then a switch is silent apart from the cut.
- [ ] The secure instance's own screen curtain.
- [ ] [Holding caret keys](../../books/dev/src/explanation/design/key-holding.md), lines 20 and 42, `crates/verbatim-win32/src/integrity.rs`, lines 10 to 11, and [processes and security](../../books/dev/src/explanation/windows/processes-and-security.md), lines 18 to 30, corrected to say the integrity guard on held keys goes only for an administrator's UIAccess copy and stays for standard users, since Microsoft documents that a standard user's UIAccess program runs at medium integrity and cannot reach elevated windows, which holds for NVDA too (Dickson, 2026-12-03).

NVDA's behaviours follow, by area.

### Lock and logon screens

- [ ] **`event_foreground` on `AppModule`**: the window came to the front. `nvda/source/appModules/lockapp.py:75`. Core: secure screens; trust boundary, Dickson's. Verbatim: today's product handles the secure desktop and the lock state.
- [ ] **`event_appModule_gainFocus` on `AppModule`**: the application comes to the front. `nvda/source/appModules/lockapp.py:94`. Core: secure screens; trust boundary, Dickson's. Verbatim: today's product handles the secure desktop and the lock state.
- [ ] **`event_appModule_loseFocus` on `AppModule`**: the application leaves the front. `nvda/source/appModules/lockapp.py:102`. Core: secure screens; trust boundary, Dickson's. Verbatim: today's product handles the secure desktop and the lock state.
- [ ] **`event_gainFocus` on `AppModule`**: what is said and done when it gains the focus. `nvda/source/appModules/lockapphost.py:10`. Core: secure screens; trust boundary, Dickson's. Verbatim: today's product handles the secure desktop and the lock state.
- [ ] **`event_gainFocus` on `LogonDialog`**: what is said and done when it gains the focus. `nvda/source/appModules/logonui.py:27`. Core: logon screen; trust boundary, Dickson's. Verbatim: today's product handles the secure desktop and the lock state.
- [ ] **`changeUser` (`XPPasswordField`) (upArrow, downArrow)** `nvda/source/appModules/logonui.py:68`, `nvda/source/appModules/logonui.py:56`. Core: logon screen; trust boundary, Dickson's. Verbatim: today's product handles the secure desktop and the lock state.
- [ ] **`event_NVDAObject_init` on `AppModule`**: adjusts each object of the application as it is made. `nvda/source/appModules/logonui.py:79`. Core: logon screen; trust boundary, Dickson's. Verbatim: today's product handles the secure desktop and the lock state.
- [ ] **`event_gainFocus` on `AppModule`**: what is said and done when it gains the focus. `nvda/source/appModules/logonui.py:111`. Core: logon screen; trust boundary, Dickson's. Verbatim: today's product handles the secure desktop and the lock state.
- [ ] **`LockAppContainer` in `lockapp`**: a kind of UIA. `nvda/source/appModules/lockapp.py:55`, `nvda/source/appModules/lockapp.py:44`. Core: secure screens; trust boundary, Dickson's. Verbatim: today's product handles the secure desktop and the lock state.
- [ ] **`LockScreenObject` in `lockapp`** `nvda/source/appModules/lockapp.py:55`. Core: secure screens; trust boundary, Dickson's. Verbatim: today's product handles the secure desktop and the lock state.
- [ ] **`Win8PasswordField` in `logonui`**: a kind of UIA. `nvda/source/appModules/logonui.py:85`, `nvda/source/appModules/logonui.py:43`. Core: logon screen; trust boundary, Dickson's. Verbatim: today's product handles the secure desktop and the lock state.
- [ ] **`LogonDialog` in `logonui`**: a kind of Dialog. `nvda/source/appModules/logonui.py:85`, `nvda/source/appModules/logonui.py:23`. Core: logon screen; trust boundary, Dickson's. Verbatim: today's product handles the secure desktop and the lock state.
- [ ] **`XPPasswordField` in `logonui`**: a kind of IAccessible. `nvda/source/appModules/logonui.py:85`, `nvda/source/appModules/logonui.py:53`. Core: logon screen; trust boundary, Dickson's. Verbatim: today's product handles the secure desktop and the lock state.
- [ ] **Application module `lockapp`**: for the executables lockapp. `nvda/source/appModules/lockapp.py:49`, `nvda/source/appModules/lockapp.py:1`. Core: secure screens; trust boundary, Dickson's. Verbatim: today's product handles the secure desktop and the lock state.
- [ ] **Application module `lockapphost`**: for the executables lockapphost. `nvda/source/appModules/lockapphost.py:9`, `nvda/source/appModules/lockapphost.py:1`. Core: secure screens; trust boundary, Dickson's. Verbatim: today's product handles the secure desktop and the lock state.
- [ ] **Application module `logonui`**: for the executables logonui. `nvda/source/appModules/logonui.py:78`, `nvda/source/appModules/logonui.py:1`. Core: logon screen; trust boundary, Dickson's. Verbatim: today's product handles the secure desktop and the lock state.
- [ ] **`LockScreenObject` in `lockscreen`**: a kind of NVDAObject. `nvda/source/NVDAObjects/lockscreen.py:10`. Core: secure-screen restriction; trust boundary, Dickson's. Verbatim: today's product handles the secure desktop and the lock state.

### Logging, the log viewer and support tools

- [ ] **`navigatorObject_devInfo` (NVDA+f1)**: Logs information about the current navigator object which is useful to developers and activates the log viewer so the information can be examined. `nvda/source/globalCommands.py:3278`. Port: the Verbatim+F1 focus report for the log; verbatim-inspect is a developer tool, not this command. Verbatim: not yet.
- [ ] **`log_markStartThenCopy` (NVDA+control+shift+f1)**: Mark the current end of the log as the start of the fragment to be copied to clipboard by pressing again. `nvda/source/globalCommands.py:3304`. Port: logging and support tools. Verbatim: not yet.
- [ ] **`openUserConfigurationDirectory`**: Opens NVDA configuration directory for the current user. `nvda/source/globalCommands.py:3334`. Port: logging and support tools. Verbatim: not yet.
- [ ] **Setting `general.loggingLevel`**: default string(default="INFO"). `nvda/source/config/configSpec.py:29`. Port: logging. Verbatim: today's product: tracing and the flight recorder only.
- [ ] **Setting `debugLog.hwIo`**: default boolean(default=false). `nvda/source/config/configSpec.py:336`. Port: logging category. Verbatim: not yet.
- [ ] **Setting `debugLog.MSAA`**: default boolean(default=false). `nvda/source/config/configSpec.py:337`. Port: logging category. Verbatim: not yet.
- [ ] **Setting `debugLog.UIA`**: default boolean(default=false). `nvda/source/config/configSpec.py:338`. Port: logging category. Verbatim: not yet.
- [ ] **Setting `debugLog.audioDucking`**: default boolean(default=false). `nvda/source/config/configSpec.py:339`. Port: logging category. Verbatim: not yet.
- [ ] **Setting `debugLog.timeSinceInput`**: default boolean(default=false). `nvda/source/config/configSpec.py:342`. Port: logging category. Verbatim: not yet.
- [ ] **Setting `debugLog.speech`**: default boolean(default=false). `nvda/source/config/configSpec.py:344`. Port: logging category. Verbatim: not yet.
- [ ] **Setting `debugLog.speechManager`**: default boolean(default=false). `nvda/source/config/configSpec.py:345`. Port: logging category. Verbatim: not yet.
- [ ] **Setting `debugLog.synthDriver`**: default boolean(default=false). `nvda/source/config/configSpec.py:346`. Port: logging category. Verbatim: not yet.
- [ ] **Setting `debugLog.nvwave`**: default boolean(default=false). `nvda/source/config/configSpec.py:347`. Port: logging category. Verbatim: not yet.
- [ ] **Setting `debugLog.annotations`**: default boolean(default=false). `nvda/source/config/configSpec.py:348`. Port: logging category. Verbatim: not yet.
- [ ] **Setting `debugLog.events`**: default boolean(default=false). `nvda/source/config/configSpec.py:349`. Port: logging category. Verbatim: not yet.
- [ ] **Setting `debugLog.bdDetect`**: default boolean(default=False). `nvda/source/config/configSpec.py:353`. Port: logging category. Verbatim: not yet.
- [ ] **Setting `featureFlag.playErrorSound`**: default integer(0, 2, default=0). `nvda/source/config/configSpec.py:372`. Port: logging. Verbatim: not yet.
- [ ] **Dialog `LogViewer`** `nvda/source/gui/logViewer.py:19`. Port: logging. Verbatim: not yet.
- [ ] **Menu item "View log"** `nvda/source/gui/__init__.py:679`. Port: logging. Verbatim: not yet.
- [ ] **Menu item "Refresh F5"** `nvda/source/gui/logViewer.py:51`. Port: logging. Verbatim: not yet.
- [ ] **Menu item "Save as Ctrl+S"** `nvda/source/gui/logViewer.py:54`. Port: logging. Verbatim: not yet.
- [ ] **Menu item "Exit"** `nvda/source/gui/logViewer.py:58`. Port: logging. Verbatim: not yet.
- [ ] **Menu item "Log"** `nvda/source/gui/logViewer.py:61`. Port: logging. Verbatim: not yet.

### Speech viewer

- [ ] **`toggleSpeechViewer`**: Toggles the NVDA Speech viewer, a floating window that allows you to view all the text that NVDA is currently speaking. `nvda/source/globalCommands.py:3786`. Port: speech viewer, a tool beside the log. Verbatim: not yet.
- [ ] **Setting `speechViewer.showSpeechViewerAtStartup`**: default boolean(default=false). `nvda/source/config/configSpec.py:168`. Port: speech viewer setting. Verbatim: not yet.
- [ ] **Setting `speechViewer.autoPositionWindow`**: default boolean(default=True). `nvda/source/config/configSpec.py:169`. Port: speech viewer setting. Verbatim: not yet.
- [ ] **Setting `speechViewer.x`**: default integer(). `nvda/source/config/configSpec.py:173`. Port: speech viewer setting. Verbatim: not yet.
- [ ] **Setting `speechViewer.y`**: default integer(). `nvda/source/config/configSpec.py:174`. Port: speech viewer setting. Verbatim: not yet.
- [ ] **Setting `speechViewer.width`**: default integer(). `nvda/source/config/configSpec.py:175`. Port: speech viewer setting. Verbatim: not yet.
- [ ] **Setting `speechViewer.height`**: default integer(). `nvda/source/config/configSpec.py:176`. Port: speech viewer setting. Verbatim: not yet.
- [ ] **Setting `speechViewer.displays`**: default string_list(). `nvda/source/config/configSpec.py:177`. Port: speech viewer setting. Verbatim: not yet.
- [ ] **Dialog `SpeechViewerFrame`** `nvda/source/speechViewer.py:21`. Port: speech viewer, a tool beside the log. Verbatim: not yet.
- [ ] **Menu item "Speech viewer"** `nvda/source/gui/__init__.py:682`. Port: speech viewer, a tool beside the log. Verbatim: not yet.

### Installer, portable copy, first run and help

- [ ] **Setting `general.showWelcomeDialogAtStartup`**: default boolean(default=true). `nvda/source/config/configSpec.py:30`. Port: first run. Verbatim: not yet.
- [ ] "Loading NVDA. Please wait..." in Verbatim's words, spoken when starting has taken more than five seconds (`nvda/source/core.py:810`).
- [ ] The option to leave the system's screen reader flag alone, NVDA's `--no-sr-flag` (`nvda/source/argsParsing.py:180`, `nvda/source/nvda.pyw:285`).
- [ ] **Dialog `IndeterminateProgressDialog`** `nvda/source/gui/__init__.py:968`. Port: installer progress. Verbatim: not yet.
- [ ] **Dialog `_CopyAddonsDialog`** `nvda/source/gui/addonStoreGui/controls/messageDialogs.py:638`. Port: copying extensions to an installed copy. Verbatim: not yet.
- [ ] **Dialog `InstallerDialog`** `nvda/source/gui/installerGui.py:325`. Port: installer. Verbatim: not yet.
- [ ] **Dialog `InstallingOverNewerVersionDialog`** `nvda/source/gui/installerGui.py:473`. Port: installer. Verbatim: not yet.
- [ ] **Dialog `PortableCopyOverNewerVersionDialog`** `nvda/source/gui/installerGui.py:546`. Port: installer. Verbatim: not yet.
- [ ] **Dialog `PortableCreaterDialog`** `nvda/source/gui/installerGui.py:685`. Port: portable copy. Verbatim: not yet.
- [ ] **Dialog `WelcomeDialog`** `nvda/source/gui/startupDialogs.py:22`. Port: first run. Verbatim: not yet.
- [ ] **Dialog `LauncherDialog`** `nvda/source/gui/startupDialogs.py:187`. Port: launcher. Verbatim: not yet.
- [ ] **Menu item "About"**: About NVDA. `nvda/source/gui/__init__.py:885`. Port: help shipped with the installed copy. Verbatim: not yet.
- [ ] **Menu item "Help"**: submenu. `nvda/source/gui/__init__.py:889`. Port: help shipped with the installed copy. Verbatim: not yet.
- [ ] **Menu item "Create portable copy"** `nvda/source/gui/__init__.py:715`. Port: installer and updater. Verbatim: not yet.
- [ ] **Menu item "Run System Accessibility Repair Tool"** `nvda/source/gui/__init__.py:722`. Port: installer and updater. Verbatim: not yet.
- [ ] **Menu item "User Guide"** `nvda/source/gui/__init__.py:848`. Port: help shipped with the installed copy. Verbatim: the User guide exists as `books/user/`.
- [ ] **Menu item "Commands Quick Reference"** `nvda/source/gui/__init__.py:851`. Port: help shipped with the installed copy. Verbatim: not yet.
- [ ] **Menu item "What's new"** `nvda/source/gui/__init__.py:854`. Port: help shipped with the installed copy. Verbatim: not yet.
- [ ] **Menu item "License"** `nvda/source/gui/__init__.py:872`. Port: help shipped with the installed copy. Verbatim: not yet.
- [ ] **Menu item "Welcome dialog"** `nvda/source/gui/__init__.py:876`. Port: help shipped with the installed copy. Verbatim: not yet.
- [ ] **Menu item "Install NVDA"** `nvda/source/gui/__init__.py:719`. Port: installer and updater. Verbatim: not yet.

### Updater

- [ ] **Setting `update.autoCheck`**: default boolean(default=true). `nvda/source/config/configSpec.py:322`. Port: updater setting. Verbatim: not yet.
- [ ] **Setting `update.startupNotification`**: default boolean(default=true). `nvda/source/config/configSpec.py:323`. Port: updater setting. Verbatim: not yet.
- [ ] **Setting `update.serverURL`**: default string(default=""). `nvda/source/config/configSpec.py:326`. Port: updater setting. Verbatim: not yet.
- [ ] **Dialog `_SetURLDialog`** `nvda/source/gui/_SetURLDialog.py:29`. Port: server URL for updates. Verbatim: not yet.
- [ ] **Dialog `UpdateResultDialog`** `nvda/source/updateCheck.py:488`. Port: updater. Verbatim: not yet.
- [ ] **Dialog `UpdateAskInstallDialog`** `nvda/source/updateCheck.py:623`. Port: updater. Verbatim: not yet.
- [ ] **Menu item "Install pending update"**: Execute a previously downloaded NVDA update. `nvda/source/gui/__init__.py:902`. Port: installer and updater. Verbatim: not yet.
- [ ] **Menu item "Check for update"** `nvda/source/gui/__init__.py:881`. Port: installer and updater. Verbatim: not yet.

### Ruled not applicable

- **`startWxInspectionTool`**: Opens the WX GUI inspection tool. `nvda/source/globalCommands.py:3261`. Not applicable: wxPython's inspection tool. Verbatim: not yet.
- **Setting `debugLog.gui`**: default boolean(default=false). `nvda/source/config/configSpec.py:340`. Not applicable: Python or wxPython log category. Verbatim: not yet.
- **Setting `debugLog.garbageHandler`**: default boolean(default=false). `nvda/source/config/configSpec.py:350`. Not applicable: Python or wxPython log category. Verbatim: not yet.
- **Setting `debugLog.externalPythonDependencies`**: default boolean(default=False). `nvda/source/config/configSpec.py:352`. Not applicable: Python or wxPython log category. Verbatim: not yet.
- **Dialog `DonateRequestDialog`** `nvda/source/updateCheck.py:939`. Not applicable: NV Access's donation request. Verbatim: not yet.
- **Menu item "Donate"** `nvda/source/gui/__init__.py:737`. Not applicable: NV Access's own links. Verbatim: not yet.
- **Menu item "NV Access web site"** `nvda/source/gui/__init__.py:860`. Not applicable: NV Access's own links. Verbatim: not yet.
- **Menu item "Help, training and support"** `nvda/source/gui/__init__.py:863`. Not applicable: NV Access's own links. Verbatim: not yet.
- **Menu item "NV Access shop"** `nvda/source/gui/__init__.py:866`. Not applicable: NV Access's own links. Verbatim: not yet.

## Verification

- Scenarios, each run live with NVDA for the reference speech and with Verbatim, which records its run, each on an installed, UIAccess copy: a UAC prompt read, an elevated console read and typed in with held caret keys, the installer run through, a portable copy made, an update found and installed from a test server, the log viewer opened and read, the speech viewer shown, and a reported error.
- Live applications: an elevated Windows Terminal and console host, Consent UI, and the installer itself; the sign-in screen once its placement is decided.
- The real-API matrix cells this phase fills: every reader's calls into a higher-integrity window with UIAccess, by UI Automation and MSAA.

## Exit

Every item above checked or ruled; a UAC prompt, an elevated console and, once placed, the sign-in screen are read in the VM; a user can reproduce a bug, open the log viewer and read what happened without developer tooling. Each area's NVDA reference runs are retired once all NVDA functionality in it is implemented.

## Progress

Parity: 0 of 81 NVDA items in scope done, with 6 more ruled not applicable.

Absorbed roadmap items: 0 of 24.

Out of scope: 3 rows (usage statistics sent to NV Access).
