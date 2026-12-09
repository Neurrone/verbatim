# Extension console and scripted modules

The console takes the place of NVDA's Python console: an interactive interpreter that is itself an extension, compiled to Wasm and evaluating against exactly the extension API every extension uses, so anything the console can do an extension can. Convenience aliases in NVDA's console style (the focused object, the navigator object) are pre-bound over the same calls. A scripted module is the same interpreter loaded with a module's script, with TypeScript by type erasure, and sits in a module folder as a component does. It depends on the extensions phase.

NVDA's behaviour is described in [The Python console](../nvda/python-console.md).

## Rules that apply

- [The porting guide](../porting/readme.md): how each NVDA pattern is written in Verbatim, the planned records, and the rules every port follows; read it before porting any item.
- [The state plan](../porting/state.md): the planned records this phase builds (the console's extension instance and its host lane); a record the plan lacks is shaped there first.
- [The rewrite's design](../design/rewrite/design.md): "Core's state", "Core's queue and its async rules", "What Core may ask", "Verification, end to end", "What lives in Core and what in extensions", "Source organization" and "How the port is run".
- [ADR 0007: The rewrite](../../books/dev/src/reference/adr/0007-the-rewrite.md): "What lives in Core and what in extensions", "How the source is organized" and "Verification".
- CLAUDE.md, "Who decides": the items below marked as waiting for Dickson are his; work on everything else goes on.

## Designs needed before building

- The console design. It must decide:
  - the interpreter, compiled to a component: QuickJS, RustPython or similar; componentize-py, which compiles Python into a component, may matter to NVDA add-on authors;
  - how epoch preemption treats a long evaluation;
  - whether the console's window lives in the Verbatim GUI, in `verbatim-inspect`, or both.
- Decided:
  - an interpreter is adopted as a dependency (Dickson, 2026-12-03); the design above picks which.
- Waiting for Dickson:
  - the broad capabilities the console is granted (what extensions may do).

## NVDA's items

Every row of the port list in this phase (14 rows), one item per behaviour, with key bindings grouped onto their command. A disposition names where the behaviour goes; "Verbatim: not yet" is replaced by the feature's home once built.

### The console

- [ ] Command `clearOutput`: Clear the output pane (NVDA: `kb:control+l`). NVDA: `nvda/source/appModules/nvda.py:71`. Disposition: port to the console extension; the extension console's window keeps the commands of NVDA's console window. Verbatim: not yet.
- [ ] Command `moveToNextResult`: Move to the next result (NVDA: `kb:alt+downArrow`). NVDA: `nvda/source/appModules/nvda.py:89`. Disposition: port to the console extension; the extension console's window keeps the commands of NVDA's console window. Verbatim: not yet.
- [ ] Command `moveToPrevResult`: Move to the previous result (NVDA: `kb:alt+upArrow`). NVDA: `nvda/source/appModules/nvda.py:99`. Disposition: port to the console extension; the extension console's window keeps the commands of NVDA's console window. Verbatim: not yet.
- [ ] Command `selectToResultEnd`: Select until the end of the current result (NVDA: `kb:alt+downArrow+shift`). NVDA: `nvda/source/appModules/nvda.py:109`. Disposition: port to the console extension; the extension console's window keeps the commands of NVDA's console window. Verbatim: not yet.
- [ ] Command `selectToResultStart`: Select until the start of the current result (NVDA: `kb:alt+shift+upArrow`). NVDA: `nvda/source/appModules/nvda.py:119`. Disposition: port to the console extension; the extension console's window keeps the commands of NVDA's console window. Verbatim: not yet.
- [ ] Command `activatePythonConsole`: Activates the NVDA Python Console, primarily useful for development (NVDA: `kb:NVDA+control+z`). NVDA: `nvda/source/globalCommands.py:3759`. Disposition: port to the console extension; opens the extension console, which takes the Python console's place. Verbatim: not yet.
- [ ] `nvda` chooses `NvdaPythonConsoleUIOutputClear` (selected when: (self.isNvdaPythonConsoleUIInputCtrl(obj))). NVDA: `nvda/source/appModules/nvda.py:247`. Disposition: port to the console extension; the extension console's window keeps the commands of NVDA's console window. Verbatim: not yet.
- [ ] `nvda` chooses `NvdaPythonConsoleUIOutputClear` (selected when: (self.isNvdaPythonConsoleUIOutputCtrl(obj))). NVDA: `nvda/source/appModules/nvda.py:247`. Disposition: port to the console extension; the extension console's window keeps the commands of NVDA's console window. Verbatim: not yet.
- [ ] `nvda` chooses `NvdaPythonConsoleUIOutputCtrl` (selected when: (self.isNvdaPythonConsoleUIOutputCtrl(obj))). NVDA: `nvda/source/appModules/nvda.py:247`. Disposition: port to the console extension; the extension console's window keeps the commands of NVDA's console window. Verbatim: not yet.
- [ ] Class `nvda.NvdaPythonConsoleUIOutputClear` (bases: ScriptableObject; selected by: (self.isNvdaPythonConsoleUIInputCtrl(obj)) [appModules/nvda.py:247 chooseNVDAObjectOverlayClasses] ; (). NVDA: `nvda/source/appModules/nvda.py:61`. Disposition: port to the console extension; the extension console's window keeps the commands of NVDA's console window. Verbatim: not yet.
- [ ] Class `nvda.NvdaPythonConsoleUIOutputCtrl` (bases: ScriptableObject; selected by: (self.isNvdaPythonConsoleUIOutputCtrl(obj)) [appModules/nvda.py:247 chooseNVDAObjectOverlayClasses]). NVDA: `nvda/source/appModules/nvda.py:79`. Disposition: port to the console extension; the extension console's window keeps the commands of NVDA's console window. Verbatim: not yet.
- [ ] Setting `development.enableScratchpadDir`, `boolean(default=false)`. NVDA: `nvda/source/config/configSpec.py:366`. Disposition: port to the console extension; scratchpad: the scripted modules. Verbatim: not yet.
- [ ] Window `ConsoleUI`. NVDA: `nvda/source/pythonConsole.py:299`. Disposition: port to the console extension; opens the extension console, which takes the Python console's place. Verbatim: not yet.
- [ ] Menu item "Python console". NVDA: `nvda/source/gui/__init__.py:710`. Disposition: port to the console extension; opens the extension console, which takes the Python console's place. Verbatim: not yet.

## Verbatim's own work

- [ ] The console as an extension with broad capabilities, evaluating against the extension API.
- [ ] Convenience aliases for the focused object and the navigator object, as bindings over the same calls.
- [ ] Scripted modules: the interpreter loaded with a module's script, TypeScript by type erasure, in a module folder.

## Verification

- The console's own tests: evaluate, inspect, speak and bind a gesture over a replayed recording.
- Live end-to-end: from the console, inspect the focused object, walk its tree, speak and bind a gesture against a live Verbatim, without restarting anything.
- Matrix cells: none of its own; it calls the same steps as every extension.

## Exit

- Every item above is checked, or ruled out with its reason written on the item.
- Each difference from NVDA's speech in this phase's recordings has its parity ledger entry.
- Once all of NVDA's functionality in this area is implemented, the area's NVDA reference runs are retired.
- From the console, a user inspects the focused object, walks its tree, speaks and binds a gesture against a live Verbatim, without restarting anything.

## Progress

Parity: 0 of 14 NVDA items in scope done.

Verbatim's own: 0 of 3 done.

Out of scope: 0 rows of this phase (no discontinued application, add-on store or usage statistics row falls in it).
