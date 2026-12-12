# Braille: dedicated drivers

The dedicated display drivers as extensions in their own hosts, with their own commands and gesture maps.

## The work

### Drivers' own commands

- [ ] Command `toggleHidKeyboardInput`: Toggles HID keyboard simulation:t1+spEnter`). `nvda/source/brailleDisplayDrivers/alva.py:448`.
- [ ] Command `toggleHidKeyboardInput`: Toggle HID keyboard simulation:l1+joystick1Down`, `br(eurobraille):switch1Left+joystick1Down`, `br(eurobraille.esytime):l8+joystick1Down`, `br(eurobraille):switch1Right+joystick1Down`). `nvda/source/brailleDisplayDrivers/eurobraille/driver.py:373`.
- [ ] Command `toggleLeftWizWheelAction`: the `toggleLeftWizWheelAction` command, which NVDA leaves undescribed:leftWizWheelPress`). `nvda/source/brailleDisplayDrivers/freedomScientific.py:628`.
- [ ] Command `toggleRightWizWheelAction`: the `toggleRightWizWheelAction` command, which NVDA leaves undescribed:rightWizWheelPress`). `nvda/source/brailleDisplayDrivers/freedomScientific.py:634`.
- [ ] Command `toggleBrailleInput`: Toggle braille input:space+b1+b3+b4`, `br(handytech):leftSpace+b1+b3+b4`, `br(handytech):rightSpace+b1+b3+b4`, `br(handytech.easybraille):left+b1+b3+b4`, `br(handytech.easybraille):right+b1+b3+b4`, `br(handytech):space+dot1+dot2+dot7`). `nvda/source/brailleDisplayDrivers/handyTech.py:1225`.

### Display drivers

- [ ] Driver `albatross`: Caiku Albatross 46/80. `nvda/source/brailleDisplayDrivers/albatross/driver.py:66`.
- [ ] Driver `alva`: Optelec ALVA 6 series/protocol converter. `nvda/source/brailleDisplayDrivers/alva.py:149`.
- [ ] Driver `baum`: Baum/HumanWare/APH/Orbit braille displays. `nvda/source/brailleDisplayDrivers/baum.py:76`.
- [ ] Driver `brailleNote`: HumanWare BrailleNote. `nvda/source/brailleDisplayDrivers/brailleNote.py:124`.
- [ ] Driver `brailliantB`: HumanWare Brailliant BI/B series / BrailleNote Touch. `nvda/source/brailleDisplayDrivers/brailliantB.py:84`.
- [ ] Driver `dotPad`: DotPad Braille / Tactile Graphic display. `nvda/source/brailleDisplayDrivers/dotPad/driver.py:80`.
- [ ] Driver `ecoBraille`: EcoBraille displays. `nvda/source/brailleDisplayDrivers/ecoBraille.py:384`.
- [ ] Driver `eurobraille`: Eurobraille displays. `nvda/source/brailleDisplayDrivers/eurobraille/driver.py:35`.
- [ ] Driver `freedomScientific`: Freedom Scientific Focus/PAC Mate series. `nvda/source/brailleDisplayDrivers/freedomScientific.py:170`.
- [ ] Driver `handyTech`: Handy Tech braille displays. `nvda/source/brailleDisplayDrivers/handyTech.py:777`.
- [ ] Driver `hedoMobilLine`: hedo MobilLine USB. `nvda/source/brailleDisplayDrivers/hedoMobilLine.py:35`.
- [ ] Driver `hedoProfiLine`: hedo ProfiLine USB. `nvda/source/brailleDisplayDrivers/hedoProfiLine.py:55`.
- [ ] Driver `hims`: HIMS Braille Sense/Braille EDGE/Smart Beetle/Sync Braille series. `nvda/source/brailleDisplayDrivers/hims.py:564`.
- [ ] Driver `lilli`: MDV Lilli. `nvda/source/brailleDisplayDrivers/lilli.py:110`.
- [ ] Driver `nattiqbraille`: Nattiq nBraille. `nvda/source/brailleDisplayDrivers/nattiqbraille.py:35`.
- [ ] Driver `nlseReaderZoomax`: NLS eReader Zoomax. `nvda/source/brailleDisplayDrivers/nlseReaderZoomax.py:90`.
- [ ] Driver `papenmeier`: Papenmeier BRAILLEX newer models. `nvda/source/brailleDisplayDrivers/papenmeier.py:134`.
- [ ] Driver `papenmeier_serial`: Papenmeier BRAILLEX older models. `nvda/source/brailleDisplayDrivers/papenmeier_serial.py:65`.
- [ ] Driver `seika`: Seika Braille Displays. `nvda/source/brailleDisplayDrivers/seika.py:26`.
- [ ] Driver `seikantk`: Seika Notetaker. `nvda/source/brailleDisplayDrivers/seikantk.py:102`.
- [ ] Driver `superBrl`: SuperBraille. `nvda/source/brailleDisplayDrivers/superBrl.py:28`.

### The drivers' gesture maps

One item per driver: its display's keys bound to NVDA's global commands, carried in the driver extension's gesture map. The commands bound live in their own phases; a binding works once its command and its driver both exist.

- [ ] The `albatross` driver's gesture map: 48 bindings. `nvda/source/brailleDisplayDrivers/albatross/gestures.py:19`. Generated.
- [ ] The `alva` driver's gesture map: 35 bindings. `nvda/source/brailleDisplayDrivers/alva.py:468`. Generated.
- [ ] The `baum` driver's gesture map: 20 bindings. `nvda/source/brailleDisplayDrivers/baum.py:338`. Generated.
- [ ] The `brailleNote` driver's gesture map: 24 bindings. `nvda/source/brailleDisplayDrivers/brailleNote.py:256`. Generated.
- [ ] The `brailliantB` driver's gesture map: 21 bindings. `nvda/source/brailleDisplayDrivers/brailliantB.py:344`. Generated.
- [ ] The `dotPad` driver's gesture map: 2 bindings. `nvda/source/brailleDisplayDrivers/dotPad/driver.py:498`. Generated.
- [ ] The `ecoBraille` driver's gesture map: 17 bindings. `nvda/source/brailleDisplayDrivers/ecoBraille.py:478`. Generated.
- [ ] The `eurobraille` driver's gesture map: 72 bindings. `nvda/source/brailleDisplayDrivers/eurobraille/gestures.py:158`. Generated.
- [ ] The `freedomScientific` driver's gesture map: 39 bindings. `nvda/source/brailleDisplayDrivers/freedomScientific.py:645`. Generated.
- [ ] The `handyTech` driver's gesture map: 29 bindings. `nvda/source/brailleDisplayDrivers/handyTech.py:1246`. Generated.
- [ ] The `hedoMobilLine` driver's gesture map: 7 bindings. `nvda/source/brailleDisplayDrivers/hedoMobilLine.py:186`. Generated.
- [ ] The `hedoProfiLine` driver's gesture map: 7 bindings. `nvda/source/brailleDisplayDrivers/hedoProfiLine.py:182`. Generated.
- [ ] The `hims` driver's gesture map: 61 bindings. `nvda/source/brailleDisplayDrivers/hims.py:982`. Generated.
- [ ] The `lilli` driver's gesture map: 9 bindings. `nvda/source/brailleDisplayDrivers/lilli.py:168`. Generated.
- [ ] The `nattiqbraille` driver's gesture map: 5 bindings. `nvda/source/brailleDisplayDrivers/nattiqbraille.py:128`. Generated.
- [ ] The `nlseReaderZoomax` driver's gesture map: 11 bindings. `nvda/source/brailleDisplayDrivers/nlseReaderZoomax.py:232`. Generated.
- [ ] The `papenmeier` driver's gesture map: 70 bindings. `nvda/source/brailleDisplayDrivers/papenmeier.py:449`. Generated.
- [ ] The `papenmeier_serial` driver's gesture map: 16 bindings. `nvda/source/brailleDisplayDrivers/papenmeier_serial.py:225`. Generated.
- [ ] The `seika` driver's gesture map: 11 bindings. `nvda/source/brailleDisplayDrivers/seika.py:189`. Generated.
- [ ] The `seikantk` driver's gesture map: 29 bindings. `nvda/source/brailleDisplayDrivers/seikantk.py:333`. Generated.
- [ ] The `superBrl` driver's gesture map: 2 bindings. `nvda/source/brailleDisplayDrivers/superBrl.py:106`. Generated.

## Verification

- Each driver's contract suite: a stand-in device sending its protocol's frames, malformed reports included.

## Exit

- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Parity: 0 of 47 NVDA items in scope done.

Out of scope: 0 rows.
