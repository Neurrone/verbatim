# Secure screens

The lock and logon screens and the secure desktop, read by a secure instance once UIAccess is in place.

Rules: NVDA's behaviour in [secure mode](../nvda/secure-mode.md); [the security model](../design/security-model.md), B1 to B11.

Waiting for Dickson: the lock and logon screens' placement and the secure-desktop instance (`--secure`), a trust boundary.

## The work

### Own work

- [ ] The secure desktop and the lock screen are read once UIAccess is in place; their placement waits for Dickson.
- [ ] The UIAccess measurement first (B1), then the lock and secure-screen rules (B3 to B8), with the secure instance's menu and dialogs as an allowlist, no file choice, and the toolkit's dialogs routed to the log (G1, G2, G4); tested by a list of every window and command the secure instance can reach equalling the allowlist, and by each of NVDA's secure-screen advisories as a scenario.
- [ ] The administrator's copy for secure screens follows no links (X13), tested with a planted junction.
- [ ] The secure instance's children started without SYSTEM (B10), tested by reading their tokens.
- [x] "Secure Desktop" said when Windows switches to it (B11; `nvda/source/winAPI/secureDesktop.py:53`), after speech is cut. Built (`crates/deterministic/verbatim-core/src/machinery/focus/desktop.rs`); its difference from NVDA is in [focus events](../parity/focus-events.md), "The secure desktop".
- [ ] The sleeping focus: on a switch to the secure desktop Core commits a focus no reader read, so that every key passes to Windows ([ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md)).
- [ ] The secure instance's own screen curtain.
- [ ] A matrix test, large, of a switch to the secure desktop and back, `EVENT_SYSTEM_DESKTOPSWITCH`, across which the keyboard hook is given no release of a key held down and the input desktop does not open.

### Lock and logon screens

Four rules are drafted for them in `docs/porting/rules/apps-a-to-l.rules.toml`, and ship if an extension's rules may serve these screens: `lock-screen-is-content`, `frame-before-the-lock-screen`, `sign-in-window-is-a-dialog` and `sign-in-window-passes-its-focus`.

- [ ] **`event_foreground` on `AppModule`**: the window came to the front. `nvda/source/appModules/lockapp.py:75`. Legacy: the old product handles the secure desktop and the lock state.
- [ ] **`event_appModule_gainFocus` on `AppModule`**: the application comes to the front. `nvda/source/appModules/lockapp.py:94`. Legacy: the old product handles the secure desktop and the lock state.
- [ ] **`event_appModule_loseFocus` on `AppModule`**: the application leaves the front. `nvda/source/appModules/lockapp.py:102`. Legacy: the old product handles the secure desktop and the lock state.
- [ ] **`event_gainFocus` on `AppModule`**: what is said and done when it gains the focus. `nvda/source/appModules/lockapphost.py:10`. Legacy: the old product handles the secure desktop and the lock state.
- [ ] **`event_gainFocus` on `LogonDialog`**: what is said and done when it gains the focus. `nvda/source/appModules/logonui.py:27`. Legacy: the old product handles the secure desktop and the lock state.
- [ ] **`changeUser` (`XPPasswordField`)** `nvda/source/appModules/logonui.py:68`, `nvda/source/appModules/logonui.py:56`. Legacy: the old product handles the secure desktop and the lock state.
- [ ] **`event_NVDAObject_init` on `AppModule`**: adjusts each object of the application as it is made. `nvda/source/appModules/logonui.py:79`. Legacy: the old product handles the secure desktop and the lock state.
- [ ] **`event_gainFocus` on `AppModule`**: what is said and done when it gains the focus. `nvda/source/appModules/logonui.py:111`. Legacy: the old product handles the secure desktop and the lock state.
- [ ] **`LockAppContainer` in `lockapp`**: a kind of UIA. `nvda/source/appModules/lockapp.py:55`, `nvda/source/appModules/lockapp.py:44`. Legacy: the old product handles the secure desktop and the lock state.
- [ ] **`LockScreenObject` in `lockapp`** `nvda/source/appModules/lockapp.py:55`. Legacy: the old product handles the secure desktop and the lock state.
- [ ] **`Win8PasswordField` in `logonui`**: a kind of UIA. `nvda/source/appModules/logonui.py:85`, `nvda/source/appModules/logonui.py:43`. Legacy: the old product handles the secure desktop and the lock state.
- [ ] **`LogonDialog` in `logonui`**: a kind of Dialog. `nvda/source/appModules/logonui.py:85`, `nvda/source/appModules/logonui.py:23`. Legacy: the old product handles the secure desktop and the lock state.
- [ ] **`XPPasswordField` in `logonui`**: a kind of IAccessible. `nvda/source/appModules/logonui.py:85`, `nvda/source/appModules/logonui.py:53`. Legacy: the old product handles the secure desktop and the lock state.
- [ ] **Application module `lockapp`**: for the executables lockapp. `nvda/source/appModules/lockapp.py:49`, `nvda/source/appModules/lockapp.py:1`. Legacy: the old product handles the secure desktop and the lock state.
- [ ] **Application module `lockapphost`**: for the executables lockapphost. `nvda/source/appModules/lockapphost.py:9`, `nvda/source/appModules/lockapphost.py:1`. Legacy: the old product handles the secure desktop and the lock state.
- [ ] **Application module `logonui`**: for the executables logonui. `nvda/source/appModules/logonui.py:78`, `nvda/source/appModules/logonui.py:1`. Legacy: the old product handles the secure desktop and the lock state.
- [ ] **`LockScreenObject` in `lockscreen`**: a kind of NVDAObject. `nvda/source/NVDAObjects/lockscreen.py:10`. Legacy: the old product handles the secure desktop and the lock state.

## Exit

- The sign-in screen is read in the VM.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
