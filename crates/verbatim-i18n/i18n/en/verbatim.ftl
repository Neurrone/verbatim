# English resources, compiled into the binary as the permanent fallback.
#
# Keep every message on a single line: the pseudo-locale test parses this
# file line by line and multiline patterns would evade it.

startup-message = Verbatim is starting.
# NVDA's wording, for Verbatim, when a running Verbatim could not be ended
# and this one does not start, and the title of the message box that says so and
# of the launch's other boxes. Each is followed by a line with the detail.
replace-failed = Couldn't end the running Verbatim, abandoning start.
replace-failed-title = Error
# The running Verbatim refused this launch.
replace-refused = Couldn't replace the running Verbatim, which has more rights than this one or belongs to another account. Abandoning start.
# The running Verbatim could not be asked to make way for this launch.
replace-unreached = Couldn't reach the running Verbatim, abandoning start.
# The running Verbatim answered that it would not make way, and runs on.
replace-declined = Couldn't replace the running Verbatim, which is still running. Abandoning start.
# A launch failed with no other Verbatim at fault.
start-failed = Couldn't start Verbatim.
# The box shown at start when the settings file failed to load, in NVDA's words.
config-error-title = Configuration File Error
config-error-text = Your configuration file contains errors. Your configuration has been reset to factory defaults. More details about the errors can be found in the log file.

## The Verbatim menu and tray icon.

tray-tooltip = Verbatim
menu-settings = &Settings...
menu-exit = E&xit

## The settings dialog.

settings-title = Verbatim Settings
settings-title-with-category = Verbatim Settings: { $category }
settings-categories-label = &Categories:
settings-category-speech = Speech
button-ok = OK
button-cancel = Cancel
button-apply = &Apply
# Shown where OK, Apply or the command that saves the settings could not write their
# file, in NVDA's words.
settings-not-saved-title = Error
settings-not-saved = Could not save configuration - probably read only file system
# The same box, for the command alone, where Windows gave another error than a denied write.
settings-not-saved-see-log = Could not save configuration; see the log for more details.
# Shown where OK or Apply could not take a change; $settings names each control
# whose setting could not be changed, with a comma between two.
settings-not-taken = Nothing was saved, since these settings could not be changed: { $settings }
# Shown as Verbatim starts where the settings file could not be used, in NVDA's words.
settings-file-failed-title = Configuration File Error
settings-file-failed = Your configuration file contains errors. Your configuration has been reset to factory defaults.
# The second line of the same box.
settings-file-failed-log = More details about the errors can be found in the log file.

# Shown, with NVDA's title and words, where OK or Apply is refused because the controls
# of a page break a rule: the rule, an empty line, then these two lines, which name the
# page and the control.
settings-invalid-title = Invalid configuration
settings-invalid-category = Category: "{ $category }"
settings-invalid-option = Option: "{ $option }"

## The General settings page, in NVDA's words.

settings-category-general = General
general-start-and-exit-sounds = &Play sounds when starting or exiting Verbatim
general-log-level = L&ogging level:
general-log-level-explained = The logging level takes effect the next time Verbatim starts.
# Asked, with Yes and No, before a level more detailed than info is kept.
general-log-level-question-title = Warning
general-log-level-question = Setting the logging level above info may record sensitive information such as typed input, speech output, or other private data in the log. Only enable higher logging levels temporarily while troubleshooting. Do you want to continue?
log-level-disabled = disabled
log-level-info = info
log-level-debug-warning = debug warning
log-level-input-output = input/output
log-level-debug = debug

## The Audio settings page, its controls in NVDA's words.

settings-category-audio = Audio
audio-about = The output device is for speech and for the sounds Verbatim plays. The volume here is of those sounds, as the volume of speech is a setting of each synthesizer.
audio-output-device = Audio output &device:
audio-output-device-default = Default output device
# Said after the page's paragraph, while the list of devices is unavailable.
audio-output-devices-not-listed = The audio output devices could not be listed. Open this dialog again to choose one.
audio-sound-volume-follows-voice = Volume of Verbatim sounds follows voice volume
audio-sound-volume = Volume of Verbatim sounds
audio-awake-seconds = Time to &keep audio device awake after speech (seconds)
# The boxes after a change of the output device.
audio-device-error-title = Audio Device Error
audio-device-not-opened = Switching to another output device failed, because the audio device could not be opened. The original choice remains.
audio-device-still-changing = The output device could not be changed, because an earlier change of it has not ended.

## The Keyboard settings page, in NVDA's words but for sharing the Verbatim key and what is explained.

settings-category-keyboard = Keyboard
keyboard-layout = &Keyboard layout:
keyboard-layout-explained = The laptop layout also makes Caps Lock a Verbatim key, unless you have changed which keys are checked below.
keyboard-layout-desktop = desktop
keyboard-layout-laptop = laptop
keyboard-verbatim-keys = &Select Verbatim Modifier Keys
keyboard-key-caps-lock = caps lock
keyboard-key-numpad-insert = numpad insert
keyboard-key-insert = insert
# Said where OK or Apply is pressed with none of the three keys checked.
keyboard-no-verbatim-key = At least one key must be used as the Verbatim key.
keyboard-share-verbatim-key = S&hare the Verbatim key with another screen reader
keyboard-share-verbatim-key-explained = Check this only while another screen reader is running. With none running, a Verbatim key also does its usual action, such as turning Caps Lock on or off.
keyboard-interrupt-for-characters = Speech &interrupt for typed characters
keyboard-interrupt-for-enter = Speech i&nterrupt for Enter key
keyboard-multi-press-timeout = &Multiple key press timeout (ms):

## The Speech settings page, its controls in NVDA's words, and Select Synthesizer.

speech-synthesizer-group = Synthesizer
speech-change-synth = C&hange...
speech-delayed-descriptions = &Delayed descriptions for characters on cursor movement
speech-capital-pitch-change = Capital pitch change percentage
speech-say-cap = Say &cap before capitals
speech-use-spelling = Use &spelling functionality if supported

## The Theme settings page. The
## dialog's own Categories and Apply take C and A, so the page avoids them.

settings-category-theme = Theme
theme-label = &Theme:
theme-description-label = &Description:
theme-sound-volume = Sound vol&ume:
theme-sounds-during-say-all = Play sounds during say a&ll
theme-speak-sounded = Also &speak indications that play a sound
theme-find = &Find:
theme-indications = &Indications:
theme-report-as = &Report as:
theme-sound = S&ound:
theme-words = &Words:
theme-voice = &Voice:
theme-preview = &Preview
theme-reset = R&eset
theme-new = &New theme based on this...
theme-rename = Rena&me...
theme-import = Import...
theme-export = E&xport...
theme-remove = Remove
theme-sound-none = none
theme-sound-browse = Browse...
theme-sound-tone = tone, { $frequency } hertz, { $duration } milliseconds
theme-voice-default = default
theme-setting-with-sound = { $presentation } ({ $sound })
theme-indication-summary = { $indication }: { $setting }
theme-indication-changed = { $summary }, changed
theme-author = Author: { $author }
theme-problems = Problems:
theme-no-problems = No problems found.
theme-preview-sample = Sample
theme-preview-description = a sample description
theme-preview-font = Arial
theme-preview-font-size = 12 point
theme-preview-color = dark red
theme-new-title = New Theme
theme-new-prompt = Name of the new theme, based on { $name }:
theme-copy-prompt = { $name } is built in and cannot be changed. Name of the new theme, based on it, to make the change in:
theme-copy-name = { $name } copy
theme-rename-title = Rename Theme
theme-rename-prompt = New name for { $name }:
theme-import-title = Import a Theme
theme-export-title = Export { $name }
theme-package-filter = Theme packages (*.zip)|*.zip
theme-sound-file-title = Add a Sound
theme-sound-file-filter = Sound files (*.wav)|*.wav
theme-remove-title = Remove Theme
theme-remove-question = Remove the theme { $name }? This cannot be undone.
theme-error-title = Theme
# A theme file operation's failure, shown under the error title.
theme-error-io = theme I/O error at { $path }: { $error }
theme-error-parse = theme parse error in { $path }: { $error }
theme-error-serialize = theme serialize error: { $error }
theme-error-invalid-id = `{ $id }` is not a valid theme id
theme-error-builtin = the built-in default theme cannot be changed
theme-error-already-exists = a theme with the id `{ $id }` is installed
theme-error-not-found = no theme with the id `{ $id }` is installed
theme-error-not-a-wav = { $path } is not a WAV file
theme-error-package = theme package { $path }: { $error }
theme-in-use = The configuration uses { $name }, so it cannot be removed.
# OK or Apply could not save a theme; each reason follows on its own line.
theme-save-failed = Failed to save theme
# The theme list's entry for the configured theme when it is not installed,
# and the first line of the description while it is selected.
theme-not-installed = { $id } (not installed)
theme-not-installed-description = The configured theme { $id } is not installed, so the default theme is used in its place.

## The Terminal settings page. The dialog's own
## Categories and Apply take C and A.

settings-category-terminal = Terminal
terminal-report-output = Report &new output
terminal-full-lines = &Lines spoken in full:
terminal-last-lines = Last lines to s&peak:
terminal-speak-passwords = Speak passwords typed in &terminals
select-synth-title = Select Synthesizer
select-synth-label = &Synthesizer:
# Shown in the Select Synthesizer dialog while the chosen synthesizer starts.
select-synth-switching = Switching synthesizer
# NVDA's wording, when the chosen synthesizer could not start, and the
# title of the message box that says so.
synth-error = Could not load the { $name } synthesizer.
synth-error-title = Synthesizer Error
# Spoken once as Verbatim starts when the synthesizer chosen in the settings,
# $chosen, failed or took too long to start, so another, $used, speaks.
synth-not-started = { $chosen } could not be started. Using { $used }.

## The system tray and taskbar list dialogs (the systrayList replica).

tray-list-title = System Tray Icons
tray-list-label = &Icons
taskbar-list-title = Taskbar Buttons
taskbar-list-label = &Buttons
tray-list-left-click = &Left Click
tray-list-left-double-click = Left &Double Click
tray-list-right-click = &Right Click
# Spoken when the chosen item is not there any more as the click is made,
# or has gone off the screen since the list was made.
tray-list-gone = { $name } is no longer there
# Spoken when the chosen item is there as the click is made but has no
# rectangle or an empty one, so there is no point to click.
tray-list-unclickable = { $name } cannot be clicked
# Spoken when the request for where the chosen item is failed, so whether
# it is there is not known.
tray-list-failed = Could not click { $name }, try again

## Synthesizer display names.

synth-name-onecore = Windows OneCore voices
synth-name-espeak = eSpeak NG

## Synthesizer setting labels, referenced by setting descriptors.

setting-voice = &Voice
setting-variant = V&ariant
setting-rate = &Rate
setting-rate-boost = Rate boos&t
setting-pitch = &Pitch
setting-inflection = &Inflection
setting-volume = V&olume

## The synthesizer settings ring, whose commands say a setting with its value,
## as "Rate 55": NVDA's own names there, which are not the dialog's labels.

phrase-synth-setting = { $name } { $value }
synth-ring-voice = Voice
synth-ring-variant = Variant
synth-ring-rate = Rate
synth-ring-rate-boost = Rate boost
synth-ring-pitch = Pitch
synth-ring-inflection = Inflection
synth-ring-volume = Volume
synth-ring-on = on
synth-ring-off = off
# Said by the ring's commands when there is no setting to change.
message-no-settings = No settings
message-delayed-character-descriptions-on = delayed character descriptions on
message-delayed-character-descriptions-off = delayed character descriptions off

## Spoken role names.

role-window = window
role-dialog = dialog
role-pane = pane
role-property-page = property page
role-group = grouping
role-menu-bar = menu bar
role-menu = menu
role-menu-item = menu item
role-button = button
role-toggle-button = toggle button
role-check-box = check box
role-radio-button = radio button
role-combo-box = combo box
role-list = list
role-list-item = list item
role-slider = slider
role-spin-button = spin button
role-tab-control = tab control
role-tab = tab
role-static-text = text
role-editable-text = edit
role-link = link
role-tool-bar = tool bar
role-status-bar = status bar
role-tree = tree view
role-tree-item = tree view item
role-split-button = split button
role-drop-down-button = drop down button
role-menu-button = menu button
role-graphic = graphic
role-progress-bar = progress bar
role-scroll-bar = scroll bar
role-table = table
role-row = row
role-cell = cell
role-column-header = column header
role-row-header = row header
role-header = header
role-header-item = header item
role-data-grid = data grid
role-data-item = data item
role-calendar = calendar
role-tool-tip = tool tip
role-title-bar = title bar
role-separator = separator
role-document = document
role-application = application
role-alert = alert
role-hotkey-field = hot key field
role-thumb = thumb control
role-terminal = terminal
role-ip-address = IP address
role-animation = animation
role-clock = clock
role-drop-list = drop list
role-dial = dial
role-grip = grip
role-indicator = indicator
role-border = border
role-whitespace = white space
role-math = math
role-chart = chart
role-diagram = diagram
role-column = column
role-character = character
role-sound = sound
role-tree-view-button = tree view button
role-drop-down-button-grid = drop down button grid
role-help-balloon = help balloon
role-caret = caret
role-cursor = cursor
role-busy-indicator = busy indicator
role-heading = heading
role-paragraph = paragraph
role-block-quote = block quote
role-section = section
role-article = article
role-region = region
role-landmark = landmark
role-figure = figure
role-caption = caption
role-footnote = foot note
role-endnote = end note
role-note = note
role-comment = comment
role-suggestion = suggestion
role-definition = definition
role-marked-content = highlighted
role-inserted-content = inserted
role-deleted-content = deleted
role-page = page
role-footer = footer
role-form = form
role-frame = frame
role-internal-frame = frame
role-text-frame = text frame
role-embedded-object = embedded object
role-icon = icon
role-desktop-icon = desktop icon
role-image-map = image map
role-canvas = canvas
role-shape = shape
role-chart-element = chart element
role-video = video
role-audio = audio
role-switch = switch
role-label = label
role-box = box
role-panel = panel
role-filler = filler
role-line = line
role-ruler = ruler
role-viewport = view port
role-layered-pane = layered pane
role-root-pane = root pane
role-scroll-pane = scroll pane
role-split-pane = split pane
role-glass-pane = glass pane
role-option-pane = option pane
role-desktop-pane = desktop pane
role-directory-pane = directory pane
role-input-window = input window
role-edit-bar = edit bar
role-rich-edit = rich edit
role-password-edit = password edit
role-date-editor = date edit
role-check-menu-item = check menu item
role-radio-menu-item = radio menu item
role-tear-off-menu = tear off menu
role-color-chooser = color chooser
role-file-chooser = file chooser
role-font-chooser = font chooser
role-table-body = table body
role-table-footer = table footer
role-redundant-object = redundant object
role-unknown = unknown

## Reader messages: fixed announcements that describe the reader's own
## outcome rather than any node's property. Wording matches NVDA's.

message-no-next-object = No next
message-no-previous-object = No previous
message-no-containing-object = No containing object
message-no-objects-inside = No objects inside
message-desktop = Desktop
landmark-banner = banner
landmark-complementary = complementary
landmark-content-info = content info
landmark-main = main
landmark-navigation = navigation
landmark-search = search
landmark-form = form
message-top = Top
message-bottom = Bottom
message-left = Left
message-right = Right
message-blank = blank
message-move-to-focus = Move to focus
message-no-navigator-object = No navigator object
message-no-focus = No focus
# Said as a recording starts or stops, and at Core's start while the run is recorded (books/dev/src/explanation/design/recording.md, "Enabling a recording").
recording-enabled = Recording enabled
recording-video-enabled = Recording with screen and audio capture enabled
recording-video-failed = Screen and audio capture failed; recording without video
recording-failed = Recording failed to start
recording-stopped = Recording stopped
# Said as a recording that was asked for stops, or Verbatim quits during one: first that it is being saved, then what came of it, or that Verbatim quits before that is known.
recording-saving = Saving recording
recording-saved = Recording saved
recording-partly-saved = Recording saved, but part of it is missing
recording-not-saved = Recording could not be saved
recording-still-saving = The recording is still being saved
message-activate = Activate
message-no-action = No action
message-invoke = invoke
message-space = space
message-start-marked = Start marked
message-no-start-marker = No start marker set
message-no-status-bar-information = no status bar information
message-no-status-line-found = No status line found
message-configuration-saved = Configuration saved
message-dialog-requires-response = Action unavailable while a dialog requires a response
message-press-twice-to-copy = Press twice to copy or reset the start marker
message-caret-moves-review = caret moves review cursor on
message-caret-does-not-move-review = caret moves review cursor off
message-not-supported = Not supported in this document
message-cannot-select = Can't select text, press twice to copy
message-no-caret = No caret
message-secure-desktop = Secure Desktop
message-report-new-output-on = report new output on
message-report-new-output-off = report new output off
message-terminal-line-cut = line cut
message-selection-removed = selection removed

## Reader messages with values in them. Wording matches NVDA's.

# A capital letter said on its own, where the user has "cap" said for one.
capital-letter = cap { $letter }
phrase-selected = { $text } selected
phrase-unselected = { $text } unselected
phrase-selected-instead = { $text } selected instead
phrase-preselected = selected { $text }
# Used only for 512 characters or more, so always plural.
phrase-characters = { $count } characters
phrase-positioned = Positioned at { $x }, { $y }
# A place in text measured by character offsets, as a percentage of the
# text's length, with and without its place on the screen.
phrase-offset-percent = { $percent }%
phrase-offset-percent-at = { $percent }%, at { $x }, { $y }
phrase-speak-typed-characters = speak typed characters { $mode }
phrase-speak-typed-words = speak typed words { $mode }
phrase-skipped-line = skipped { $count } line
phrase-table-row = 1 row
phrase-table-rows = { $count } rows
phrase-table-column = 1 column
phrase-table-columns = { $count } columns
phrase-table-counts-one = with { $counts }
phrase-table-counts = with { $rows } and { $columns }
phrase-skipped-lines = skipped { $count } lines
phrase-skipped-uncounted-lines = skipped lines
phrase-skipped-more-than-line = skipped more than { $count } line
phrase-skipped-more-than-lines = skipped more than { $count } lines
phrase-skipped-about-line = skipped about { $count } line
phrase-skipped-about-lines = skipped about { $count } lines
phrase-item = { $count } item
phrase-items = { $count } items
typing-echo-off = off
typing-echo-edit-controls = only in edit controls
typing-echo-always = always

## A lock key's new state, as NVDA announces it: the key, then on or off.

toggle-caps-lock = caps lock
toggle-num-lock = num lock
toggle-scroll-lock = scroll lock
toggle-state-on = { $key } on
toggle-state-off = { $key } off

## Themes (books/dev/src/reference/settings-format.md, "Themes"): the indication catalogue's
## categories and entries as the theme
## panel lists them, how each is reported, the words for formatting and
## events, and the problems found loading a theme.

theme-default-name = Default
theme-default-description = Matches NVDA's speech and sounds.
indication-category-roles = Roles
indication-category-states = States
indication-category-properties = Properties
indication-category-text-formatting = Text formatting
indication-category-structure = Structure
indication-category-events = Events
presentation-off = off
presentation-speech = speech
presentation-sound = sound
presentation-speech-and-sound = speech and sound
indication-description = description
indication-shortcut = shortcut key
indication-position = position
indication-level = level
indication-cell-coordinates = cell coordinates
indication-spelling-error = spelling error
indication-grammar-error = grammar error
indication-font-name = font name
indication-font-size = font size
indication-color = color
indication-background-color = background color
indication-font-attributes = font attributes
indication-strikethrough = strikethrough
indication-underline-style = underline style
indication-bullet-style = bullet style
indication-link = link in text
indication-capital = capital letter
indication-blank = blank
indication-skipped-lines = skipped lines
indication-app-not-responding = application not responding
indication-start = start
indication-exit = exit
indication-error = error
indication-browse-mode = browse mode
indication-focus-mode = focus mode
indication-suggestions-opened = suggestions opened
indication-suggestions-closed = suggestions closed
indication-progress = progress bar
format-spelling-error = spelling error
format-not-spelling-error = out of spelling error
format-grammar-error = grammar error
format-not-grammar-error = out of grammar error
format-bold = bold
format-not-bold = no bold
format-italic = italic
format-not-italic = no italic
format-underline = underlined
format-not-underline = not underlined
format-background-color = { $color } background
format-on-background-color = on { $color }
format-strikethrough = strikethrough
format-double-strikethrough = double strikethrough
format-not-strikethrough = no strikethrough
format-underline-words-only = words only underline
format-underline-double = double underline
format-underline-dotted = dotted underline
format-underline-dashed = dash underline
format-underline-dot-dash = dot dash underline
format-underline-dot-dot-dash = dot dot dash underline
format-underline-wavy = wave underline
format-underline-thick = thick underline
format-underline-double-wavy = wave double underline
format-underline-thick-wavy = wave heavy underline
format-underline-long-dash = dashed long underline
format-underline-thick-dashed = dashed heavy underline
format-underline-thick-dot-dash = dot dash heavy underline
format-underline-thick-dot-dot-dash = dot dot dash heavy underline
format-underline-thick-dotted = dotted heavy underline
format-underline-thick-long-dash = dashed long heavy underline
format-bullet = bullet
format-bullet-hollow-round = white bullet
format-bullet-hollow-square = white square
format-bullet-filled-square = black square
format-bullet-dash = dash
format-link = link
format-not-link = out of link
earcon-app-not-responding = not responding
earcon-start = Verbatim started
earcon-exit = Exiting Verbatim
earcon-error = error
earcon-browse-mode = browse mode
earcon-focus-mode = focus mode
earcon-suggestions-opened = suggestions
earcon-suggestions-closed = suggestions closed
earcon-progress = { $percent } percent
theme-problem-unknown-indication = Unknown indication { $id }
theme-problem-sound-only-without-sound = { $indication } is reported by sound, but has no sound
theme-problem-missing-sound = { $indication }: the sound { $file } is missing
theme-problem-unreadable-sound = { $indication }: the sound { $file } cannot be played: { $reason }
theme-problem-invalid-sound-name = { $indication }: { $file } is not a sound file name
theme-problem-unknown-voice-style = { $indication }: there is no voice style named { $style }
theme-problem-gain-too-high = { $indication }: the gain is above the most allowed
theme-problem-theme-gain-too-high = The theme's gain is above the most allowed

## Spoken state names.

state-focused = focused
state-offscreen = off screen
state-selected = selected
state-not-selected = not selected
state-checked = checked
state-not-checked = not checked
state-mixed = half checked
state-half-pressed = half pressed
state-disabled = unavailable
state-read-only = read only
state-multi-line = multi line
state-expanded = expanded
state-collapsed = collapsed
state-invisible = invisible
state-pressed = pressed
state-not-pressed = not pressed
state-on = on
state-not-on = off
state-has-popup = submenu
state-busy = busy
state-protected = protected
state-required = required
state-invalid-entry = invalid entry
state-autocomplete = has auto complete
state-iconified = iconified
state-editable = editable
state-pinned = pinned
state-visited = visited
state-linked = linked

## Spoken object details.

object-position-in-set = { $position } of { $set_size }
object-level = level { $level }
object-row = row { $row }
object-column = column { $column }

## Clipboard.

clipboard-copied = Copied to clipboard: { $text }
clipboard-copy-failed = Unable to copy
# Used only for 1024 characters or more, so always plural.
clipboard-characters = { $count } characters

## The character table: how one character is named when it is spoken on its
## own (caret and review movement by character, spelling), keyed by its
## code point in lowercase hexadecimal. NVDA's English symbol names, with
## its corrected ones ("superscript minus", "three eighths"). The
## bidirectional formatting characters other than the two marks, which
## NVDA does not name, have their Unicode names, so text read by character
## names them rather than saying nothing.

character-name-0009 = tab
character-name-000a = line feed
character-name-000d = carriage return
character-name-0020 = space
character-name-0021 = bang
character-name-0022 = quote
character-name-0023 = number
character-name-0024 = dollar
character-name-0025 = percent
character-name-0026 = and
character-name-0027 = tick
character-name-0028 = left paren
character-name-0029 = right paren
character-name-002a = star
character-name-002b = plus
character-name-002c = comma
character-name-002d = dash
character-name-002e = dot
character-name-002f = slash
character-name-003a = colon
character-name-003b = semi
character-name-003c = less
character-name-003d = equals
character-name-003e = greater
character-name-003f = question
character-name-0040 = at
character-name-005b = left bracket
character-name-005c = backslash
character-name-005d = right bracket
character-name-005e = caret
character-name-005f = line
character-name-0060 = graav
character-name-007b = left brace
character-name-007c = bar
character-name-007d = right brace
character-name-007e = tilda
character-name-00a0 = space
character-name-00a1 = inverted bang
character-name-00a2 = cents
character-name-00a3 = pound
character-name-00a5 = yen
character-name-00a6 = broken bar
character-name-00a7 = section
character-name-00a9 = copyright
character-name-00ab = double left pointing angle bracket
character-name-00ac = not
character-name-00ae = registered
character-name-00b0 = degrees
character-name-00b1 = plus or minus
character-name-00b2 = superscript 2
character-name-00b3 = superscript 3
character-name-00b5 = micro
character-name-00b6 = pilcrow
character-name-00b7 = middle dot
character-name-00b9 = superscript 1
character-name-00bb = double right pointing angle bracket
character-name-00bc = one quarter
character-name-00bd = one half
character-name-00be = three quarters
character-name-00bf = inverted question
character-name-00d7 = times
character-name-00f7 = divide by
character-name-200e = left to right mark
character-name-200f = right to left mark
character-name-2013 = en dash
character-name-2014 = em dash
character-name-2018 = left tick
character-name-2019 = right tick
character-name-201c = left quote
character-name-201d = right quote
character-name-2022 = bullet
character-name-2026 = dot dot dot
character-name-2028 = line separator
character-name-2029 = paragraph separator
character-name-202a = left to right embedding
character-name-202b = right to left embedding
character-name-202c = pop directional formatting
character-name-202d = left to right override
character-name-202e = right to left override
character-name-2030 = per mille
character-name-2066 = left to right isolate
character-name-2067 = right to left isolate
character-name-2068 = first strong isolate
character-name-2069 = pop directional isolate
character-name-207b = superscript minus
character-name-20ac = euro
character-name-2122 = trademark
character-name-215b = one eighth
character-name-215c = three eighths
character-name-215d = five eighths
character-name-215e = seven eighths
character-name-2190 = left arrow
character-name-2191 = up arrow
character-name-2192 = right arrow
character-name-2193 = down arrow
character-name-25cf = circle
character-name-2713 = check
character-name-2714 = check
character-name-3000 = ideographic space

## Character descriptions, spoken when the current character is asked for
## twice and when text is spelled with descriptions; keyed like the names.
## A capital letter uses its small letter's description.

character-description-0061 = Alfa
character-description-0062 = Bravo
character-description-0063 = Charlie
character-description-0064 = Delta
character-description-0065 = Echo
character-description-0066 = Foxtrot
character-description-0067 = Golf
character-description-0068 = Hotel
character-description-0069 = India
character-description-006a = Juliet
character-description-006b = Kilo
character-description-006c = Lima
character-description-006d = Mike
character-description-006e = November
character-description-006f = Oscar
character-description-0070 = Papa
character-description-0071 = Quebec
character-description-0072 = Romeo
character-description-0073 = Sierra
character-description-0074 = Tango
character-description-0075 = Uniform
character-description-0076 = Victor
character-description-0077 = Whiskey
character-description-0078 = Xray
character-description-0079 = Yankee
character-description-007a = Zulu
