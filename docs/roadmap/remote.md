# Remote

Remote lets one Verbatim control another across a network: the controlling machine's keys go to the controlled one, and the controlled machine's speech, sounds and braille come back. It also carries Verbatim inside a Remote Desktop or Citrix session through the product's own virtual channel. It depends on the skeleton's keyboard hook, Core's queue and the speech reducer; its braille forwarding waits for the braille phase.

NVDA's behaviour is described in [Remote access](../nvda/remote-access.md).

## Rules that apply

- [The porting guide](../porting/readme.md): how each NVDA pattern is written in Verbatim, the planned records, and the rules every port follows; read it before porting any item.
- [The state plan](../porting/state.md): the planned records this phase builds (`Leading` and `Link`; the transport's reducer is not yet shaped); a record the plan lacks is shaped there first.
- [The rewrite's design](../design/rewrite/design.md): "Core's state", "Core's queue and its async rules", "What Core may ask", "Verification, end to end", "What lives in Core and what in extensions", "Source organization" and "How the port is run".
- [ADR 0007: The rewrite](../../books/dev/src/reference/adr/0007-the-rewrite.md): "What lives in Core and what in extensions", "How the source is organized" and "Verification".
- CLAUDE.md, "Who decides": the items below marked as waiting for Dickson are his; work on everything else goes on.

## Designs needed before building

- The Remote design. It must decide:
  - where a remote key enters: injected as NVDA does on its main thread (`nvda/source/_remoteClient/localMachine.py:336`, `nvda/source/_remoteClient/input.py`), then held and echoed through the keyboard hook like a local key;
  - where the controlling side's key is forwarded from, and whether a captured key, which neither cuts speech nor joins the queue, is forwarded from the inbox (NVDA's decider runs before the cut, `nvda/source/keyboardHandler.py:214`), with a view part for the capture mode that swallows every key;
  - the speech tap after the speech manager's fence (NVDA taps `pre_speechQueued`, `nvda/source/_remoteClient/session.py:346`);
  - the session as a record in Core's `Features` and its transport as a shell thread of its own, as [the rewrite's design](../design/rewrite/design.md), "The remote phase", gives it;
  - the transport: synchronous `tungstenite` and `rustls` on a thread of their own, handing messages on as the control plane does, with no async runtime (Dickson, 2026-10-31);
  - the channel plug-in for Remote Desktop, Citrix and similar products (Dickson, 2026-11-02), built into Verbatim, loaded by the product's client and carrying the Remote protocol over its virtual channel with no relay or pairing, as NVDA's rdAccess add-on does; the design states its trust boundary, since it runs in another vendor's client process, and Citrix registration needs administrator rights.
- Decided:
  - Verbatim does not speak NVDA's Remote protocol (`nvda/source/_remoteClient/protocol.py:12`): it neither controls nor is controlled by NVDA (Dickson, 2026-12-03);
  - Remote crosses the secure desktop (Dickson, 2026-12-03).
- Waiting for Dickson:
  - the Remote protocol, a public contract;
  - whether Remote shares the control plane's vocabulary;
  - whether an injected key's origin can be proven (a trust boundary);
  - the lock and logon screens, a trust boundary whose placement is his;
  - the channel plug-in's trust boundary.

## NVDA's items

Every row of the port list in this phase (30 rows), one item per behaviour, with key bindings grouped onto their command. A disposition names where the behaviour goes; "Verbatim: not yet" is replaced by the feature's home once built.

### Commands

- [ ] Command `activateRemoteAccessSettings`: Shows the Remote Access settings. NVDA: `nvda/source/globalCommands.py:3619`. Disposition: port to Core; Remote. Verbatim: not yet.
- [ ] Command `toggleRemoteMute`: Mutes or unmutes the speech coming from the remote computer. NVDA: `nvda/source/globalCommands.py:5468`. Disposition: port to Core; Remote. Verbatim: not yet.
- [ ] Command `pushClipboard`: Sends the contents of the clipboard to the remote computer. NVDA: `nvda/source/globalCommands.py:5477`. Disposition: port to Core; Remote. Verbatim: not yet.
- [ ] Command `copyRemoteLink`: Copies a link to the current Remote Access session to the clipboard. NVDA: `nvda/source/globalCommands.py:5486`. Disposition: port to Core; Remote. Verbatim: not yet.
- [ ] Command `disconnectFromRemote`: Disconnects from the current Remote Access session. NVDA: `nvda/source/globalCommands.py:5495`. Disposition: port to Core; Remote. Verbatim: not yet.
- [ ] Command `connectToRemote`: Connects to a remote computer. NVDA: `nvda/source/globalCommands.py:5512`. Disposition: port to Core; Remote. Verbatim: not yet.
- [ ] Command `toggleRemoteConnection`: Toggles whether Remote Access is connected (NVDA: `kb:NVDA+alt+r`). NVDA: `nvda/source/globalCommands.py:5526`. Disposition: port to Core; Remote. Verbatim: not yet.
- [ ] Command `sendKeys`: Switches whether the keyboard controls the local or remote computer (NVDA: `kb:NVDA+alt+tab`). NVDA: `nvda/source/globalCommands.py:5542`. Disposition: port to Core; Remote. Verbatim: not yet.
- [ ] Command `sendSAS`: Sends control+alt+delete to the controlled computer. NVDA: `nvda/source/globalCommands.py:5554`. Disposition: port to Core; Remote. Verbatim: not yet.

### Settings

- [ ] Setting `debugLog.remoteClient`, `boolean(default=False)`. NVDA: `nvda/source/config/configSpec.py:351`. Disposition: port to Core; logging category. Verbatim: not yet.
- [ ] Setting `remote.enabled`, `boolean(default=False)`. NVDA: `nvda/source/config/configSpec.py:385`. Disposition: port to Core; Remote setting. Verbatim: not yet.
- [ ] Setting `remote.connections.lastConnected`, `string_list(default=list())`. NVDA: `nvda/source/config/configSpec.py:387`. Disposition: port to Core; Remote setting. Verbatim: not yet.
- [ ] Setting `remote.controlServer.autoconnect`, `boolean(default=False)`. NVDA: `nvda/source/config/configSpec.py:389`. Disposition: port to Core; Remote setting. Verbatim: not yet.
- [ ] Setting `remote.controlServer.selfHosted`, `boolean(default=False)`. NVDA: `nvda/source/config/configSpec.py:390`. Disposition: port to Core; Remote setting. Verbatim: not yet.
- [ ] Setting `remote.controlServer.connectionMode`, `integer(default=0, min=0, max=1)`. NVDA: `nvda/source/config/configSpec.py:392`. Disposition: port to Core; Remote setting. Verbatim: not yet.
- [ ] Setting `remote.controlServer.host`, `string(default="")`. NVDA: `nvda/source/config/configSpec.py:393`. Disposition: port to Core; Remote setting. Verbatim: not yet.
- [ ] Setting `remote.controlServer.port`, `integer(default=6837)`. NVDA: `nvda/source/config/configSpec.py:394`. Disposition: port to Core; Remote setting. Verbatim: not yet.
- [ ] Setting `remote.controlServer.key`, `string(default="")`. NVDA: `nvda/source/config/configSpec.py:395`. Disposition: port to Core; Remote setting. Verbatim: not yet.
- [ ] Setting `remote.seenMOTDs.__many__`, `string(default="")`. NVDA: `nvda/source/config/configSpec.py:397`. Disposition: port to Core; Remote setting. Verbatim: not yet.
- [ ] Setting `remote.trustedCertificates.__many__`, `string(default="")`. NVDA: `nvda/source/config/configSpec.py:399`. Disposition: port to Core; Remote setting. Verbatim: not yet.
- [ ] Setting `remote.ui.confirmDisconnectAsFollower`, `boolean(default=True)`. NVDA: `nvda/source/config/configSpec.py:401`. Disposition: port to Core; Remote setting. Verbatim: not yet.
- [ ] Setting `remote.ui.muteOnLocalControl`, `boolean(default=False)`. NVDA: `nvda/source/config/configSpec.py:402`. Disposition: port to Core; Remote setting. Verbatim: not yet.

### Windows and menus

- [ ] Window `DirectConnectDialog`. NVDA: `nvda/source/_remoteClient/dialogs.py:314`. Disposition: port to Core; Remote. Verbatim: not yet.
- [ ] Window `CertificateUnauthorizedDialog`. NVDA: `nvda/source/_remoteClient/dialogs.py:477`. Disposition: port to Core; Remote. Verbatim: not yet.
- [ ] Settings panel `RemoteSettingsPanel`, titled "Remote Access". NVDA: `nvda/source/gui/settingsDialogs.py:3966`. Disposition: port to Core; settings panel. Verbatim: not yet.
- [ ] Menu item "Mute remote": Mute speech and sounds from the remote computer. NVDA: `nvda/source/_remoteClient/menu.py:29`. Disposition: port to Core; Remote. Verbatim: not yet.
- [ ] Menu item "Send clipboard": Send the clipboard text to the remote computer. NVDA: `nvda/source/_remoteClient/menu.py:39`. Disposition: port to Core; Remote. Verbatim: not yet.
- [ ] Menu item "Copy link": Copy a link to the current Remote Access session to the clipboard. NVDA: `nvda/source/_remoteClient/menu.py:52`. Disposition: port to Core; Remote. Verbatim: not yet.
- [ ] Menu item "Send control+alt+delete": Send control+alt+delete to the controlled computer. NVDA: `nvda/source/_remoteClient/menu.py:65`. Disposition: port to Core; Remote. Verbatim: not yet.
- [ ] Menu item "Remote Access": Allow someone to control this computer from elsewhere, or control another computer running NVDA with this one.; submenu. NVDA: `nvda/source/_remoteClient/menu.py:78`. Disposition: port to Core; Remote. Verbatim: not yet.

### NVDA mechanisms behind the items

- [ ] The controlled side (follower) sends speech, cancels, pauses, tones and wave files to the controlling side, with unsupported speech commands filtered out. NVDA: `nvda/source/_remoteClient/session.py:275`, `nvda/source/_remoteClient/session.py:427`. Disposition: port to Core. Verbatim: not yet.
- [ ] The controlling side (leader) decides per gesture whether it runs locally or is sent, and plays the received speech and sounds. NVDA: `nvda/source/_remoteClient/session.py:609`, `nvda/source/_remoteClient/localMachine.py:209`. Disposition: port to Core. Verbatim: not yet.
- [ ] Mute on local control: the controlled side's speech is muted while the local machine has the keyboard. NVDA: `nvda/source/_remoteClient/localMachine.py:188`. Disposition: port to Core. Verbatim: not yet.
- [ ] Clipboard received from the other side is set locally, with its cue. NVDA: `nvda/source/_remoteClient/localMachine.py:350`. Disposition: port to Core. Verbatim: not yet.
- [ ] Control+Alt+Delete sent to the controlled machine through software SAS generation when policy allows it. NVDA: `nvda/source/_remoteClient/localMachine.py:358`, `nvda/source/_remoteClient/localMachine.py:370`. Disposition: port to Core. Verbatim: not yet.
- [ ] Connection cues: connected, disconnected, server connected, client connected and disconnected, clipboard pushed and received. NVDA: `nvda/source/_remoteClient/cues.py:54`. Disposition: port to Core, as theme indications. Verbatim: not yet.
- [ ] Version mismatch and message-of-the-day handling, each message shown once. NVDA: `nvda/source/_remoteClient/session.py:160`, `nvda/source/_remoteClient/session.py:178`. Disposition: port to Core. Verbatim: not yet.
- [ ] TLS connection to a relay or a peer, with certificate fingerprints the user trusts kept in settings. NVDA: `nvda/source/_remoteClient/transport.py:252`, `nvda/source/_remoteClient/transport.py:376`. Disposition: port to Core's shell. Verbatim: not yet.
- [ ] A self-hosted relay server on a local port with its own certificate. NVDA: `nvda/source/_remoteClient/server.py:52`, `nvda/source/_remoteClient/server.py:276`. Disposition: port to Core's shell. Verbatim: not yet.
- [ ] The `nvdaremote://` link handler, registered per user, that opens a connection from a link. NVDA: `nvda/source/_remoteClient/urlHandler.py:57`. Disposition: port. Verbatim: not yet.
- [ ] A controlled session continues on the secure desktop through a second instance there. NVDA: `nvda/source/_remoteClient/secureDesktop.py:75`. Disposition: port; Remote crosses the secure desktop (Dickson, 2026-12-03). Verbatim: not yet.
- [ ] Braille forwarded both ways: display size exchange, cells written to the leader's display, braille input sent back. NVDA: `nvda/source/_remoteClient/session.py:408`, `nvda/source/_remoteClient/session.py:456`, `nvda/source/_remoteClient/localMachine.py:229`. Disposition: built in the braille phase. Verbatim: not yet.

## Verbatim's own work

- [ ] Pairing and authentication through the control plane's user interface.
- [ ] The secure-desktop and permission rules applied to remote sessions, as the security model gives them.
- [ ] The channel plug-in for Remote Desktop, Citrix and similar products, as designed above.
- [ ] Remote built for a world of support scams ([security model](../design/security-model.md), C8, B9): traffic encrypted end to end, an active session announced when it starts and at intervals, one local gesture that ends it, and a secure screen reached only with the local user's consent; tested with a relay that tries to read and alter traffic and with a session that locks.

## Verification

- Unit tests: remote keys enter as key inputs, and mirrored speech equals local speech.
- Scenarios: the follower's and the leader's speech for a short session (connect, a few keys, disconnect), run live with NVDA on both ends for the reference speech and with Verbatim on both ends, which records its runs, since Verbatim does not speak NVDA's protocol (Dickson, 2026-12-03).
- Live end-to-end: one Verbatim controlling a second instance between the VM and the host.
- Matrix cells: none; Remote makes no accessibility API calls of its own.

## Exit

- Every item above is checked, or ruled out with its reason written on the item.
- Each difference from NVDA's speech in this phase's recordings has its parity ledger entry.
- Once all of NVDA's functionality in this area is implemented, the area's NVDA reference runs are retired.
- One Verbatim controls a second instance between the VM and the host end to end.

## Progress

Parity: 0 of 42 NVDA items in scope done.

Verbatim's own: 0 of 4 done.

Out of scope: 0 rows of this phase (no discontinued application, add-on store or usage statistics row falls in it).
