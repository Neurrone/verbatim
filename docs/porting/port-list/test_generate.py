"""Tests of generate.py on small sources, one for each kind of item.

generate.py runs them before it writes anything.
"""
import sys, unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.dont_write_bytecode = True
from generate import extract  # noqa: E402

OBJECTS = {'NVDAObjects/__init__.py': 'class NVDAObject(Base):\n\tpass\n'}


class Fixtures(unittest.TestCase):
    maxDiff = None

    def check(self, kind, source, expected, path='example.py', others=None):
        """The items of one kind in `path`: each one's name, lines, form and detail."""
        rows = extract({path: source, **(others or {})})
        self.assertEqual([row[2:] for row in rows if row[:2] == (kind, path)], expected)

    def test_script(self):
        self.check('script', '''class Commands:
	@script(description=_("Reports the title"), gesture="kb:NVDA+t")
	def script_title(self, gesture):
		pass
	script_again = script_title
''', [('Commands.script_again', '5', '', 'the same as script_title'),
      ('Commands.script_title', '3', '', 'Reports the title')])

    def test_script_made_at_run_time(self):
        self.check('script', '''class Commands:
	@classmethod
	def add(cls, name):
		setattr(cls, "script_%s" % name, lambda self, gesture: None)
''', [("Commands.add: setattr(cls, 'script_%s' % name, lambda self, gesture: None)", '4', 'run time', '')])

    def test_quick_navigation(self):
        source = '''qn = Browse.addQuickNav
qn("table", key="t", nextDoc=_("next table"), nextError="", prevDoc=_("previous table"), prevError="")
qn(f"heading{i}", key=None, nextDoc="", nextError="", prevDoc="", prevError="")
'''
        self.check('script', source, [
            ("Browse.script_next f'heading{i}'", '3', 'computed', ''),
            ('Browse.script_nextTable', '2', '', 'next table'),
            ("Browse.script_previous f'heading{i}'", '3', 'computed', ''),
            ('Browse.script_previousTable', '2', '', 'previous table')])
        self.check('gesture', source, [
            ('Browse.script_nextTable: kb:t', '2', '', ''),
            ('Browse.script_previousTable: kb:shift+t', '2', '', '')])

    def test_maths_navigation_command(self):
        source = 'COMMANDS = [NavCommand(("kb:leftArrow",), "MovePrevious", "Move back")]\n'
        self.check('script', source, [('module.script_movePrevious', '1', '', 'Move back')])
        self.check('gesture', source, [('module.script_movePrevious: kb:leftArrow', '1', '', '')])

    def test_event_handler(self):
        self.check('event handler', '''class Edit:
	def event_caret(self):
		event_windowHandle = 1
	event_show = event_caret
def event_enterJavaWindow(hwnd):
	pass
''', [('Edit.event_caret', '2', '', ''), ('Edit.event_show', '4', '', 'the same as event_caret'),
      ('event_enterJavaWindow', '5', '', '')])

    def test_event_source(self):
        self.check('event source', '''idsToNVDAEventNames = {EVENT_SHOW: "show"}
idsToNVDAEventNames.update({EVENT_HIDE: hideName})
''', [('idsToNVDAEventNames: EVENT_HIDE', '2', 'computed', 'raises event_hideName'),
      ('idsToNVDAEventNames: EVENT_SHOW', '1', '', 'raises event_show')])

    def test_app_module(self):
        rows = extract({'appModules/__init__.py': 'EXECUTABLE_NAMES_TO_APP_MODS: dict[str, str] = {"calc-2": "calc"}\n',
                        'appModules/calc.py': 'pass\n'})
        self.assertEqual(rows, [
            ('app module', 'appModules/__init__.py', 'executable calc-2', '1', '', 'uses calc'),
            ('app module', 'appModules/calc.py', 'calc', '1', '', '')])

    def test_class(self):
        # `List` is an object through an imported class of its own name, `Mixin` through its use as a base.
        others = {**OBJECTS, 'NVDAObjects/native.py': 'from . import NVDAObject\nclass List(NVDAObject):\n\tpass\n'}
        self.check('class', '''from NVDAObjects.native import List
class Mixin:
	pass
class List(Mixin, List):
	pass
class Other:
	pass
Made = type("Made", (List,), {})
''', [('List', '4', '', 'bases: Mixin, List'), ('Mixin', '2', '', ''),
      ("module: type('Made', (List,), {})", '8', 'run time', '')], others=others)

    def test_class_of_text(self):
        self.check('class', '''import textInfos
class EditText(textInfos.TextInfo):
	pass
''', [('EditText', '2', '', 'bases: textInfos.TextInfo')], others={'textInfos/__init__.py': 'class TextInfo: pass'})

    def test_class_whose_base_is_not_resolved(self):
        # `Reply` is made from a class attribute, and `Draft` from `Reply`; `Window` is made from another package's class.
        self.check('class', '''import wx
class Document:
	treeInterceptorClass = choose()
class Reply(Document.treeInterceptorClass):
	pass
class Draft(Reply):
	pass
class Window(wx.Frame, object):
	pass
''', [('Draft', '6', '', 'bases: Reply'), ('Reply', '4', 'computed', 'bases: Document.treeInterceptorClass')])

    def test_class_whose_base_is_renamed_to_it(self):
        # Within the class statement `SynthDriver` is still the imported class.
        self.check('class', '''from handler import SynthDriver
class OneCore(SynthDriver):
	pass
SynthDriver = OneCore
''', [('OneCore', '2', '', 'bases: SynthDriver')], others={'handler.py': '''from driverHandler import Driver
class SynthDriver(Driver):
	pass
''', 'driverHandler.py': 'class Driver: pass'})

    def test_window_class_treated_as_another(self):
        self.check('class choice', 'windowClassMap = {"TEdit": "Edit"}',
                   [("windowClassMap: 'TEdit'", '1', '', 'treated as window class Edit')])

    def test_text_class_chosen_by_an_attribute(self):
        self.check('class choice', '''class Text:
	pass
class Edit:
	_TextInfo = Text
	InnerTextInfoClass = Text
	def _get_controlFieldNVDAObjectClass(self):
		return Text
''', [('Edit.InnerTextInfoClass: choose Text', '5', '', 'example.Text'),
      ('Edit._TextInfo: choose Text', '4', '', 'example.Text'),
      ('Edit._get_controlFieldNVDAObjectClass: choose Text', '7', '', 'example.Text')])

    def test_event_raised_by_a_call(self):
        self.check('event source', '''class Edit:
	def script_next(self, gesture):
		eventHandler.queueEvent("gainFocus", self)
		core.callLater(50, eventHandler.executeEvent, "caret", self)
		eventHandler.queueEvent(*event)
		eventHandler.requestEvents(eventName="alert")
''', [('Edit.script_next: executeEvent caret', '4', '', 'raises event_caret'),
      ('Edit.script_next: queueEvent *event', '5', 'computed', ''),
      ('Edit.script_next: queueEvent gainFocus', '3', '', 'raises event_gainFocus'),
      ('Edit.script_next: requestEvents alert', '6', '', 'asks for event_alert')])

    def test_class_chosen_by_an_attribute(self):
        self.check('class choice', '''class Pages:
	pass
class Edit:
	treeInterceptorClass = Pages
	TextInfo: type
	def _get_treeInterceptorClass(self):
		if self.ready:
			return Pages
		return super().treeInterceptorClass
def event_NVDAObject_init(self, obj):
	obj.treeInterceptorClass = Pages
class Plain:
	def _get_treeInterceptorClass(self):
		raise NotImplementedError
''', [('Edit._get_treeInterceptorClass: choose Pages', '8', '', 'example.Pages'),
      ('Edit._get_treeInterceptorClass: choose super().treeInterceptorClass', '9', 'computed', ''),
      ('Edit.treeInterceptorClass: choose Pages', '4', '', 'example.Pages'),
      ('Plain._get_treeInterceptorClass: choose nothing', '13', '', ''),
      ('event_NVDAObject_init.treeInterceptorClass: choose Pages', '11', '', 'example.Pages')])

    def test_a_name_holds_no_comment_and_no_layout(self):
        rows = [[row[2] for row in extract({'example.py': source}) if row[0] == 'class'] for source in (
            'Made = type("Made", (Base,), {"a": 1})\n',
            "Made = type(\n\t'Made',  # noqa: UP031\n\t(Base,),\n\t{'a': 1},\n)\n")]
        self.assertEqual(rows[0], rows[1])
        self.assertEqual(len(rows[0]), 1)

    WINDOWS = '''import wx
from gui import guiHelper, messageBox
class Base(wx.Dialog):
	pass
class General(Base):
	title = _("General")
	def makeSettings(self, sizer):
		# Translators: a comment in no name
		text = _("&Language:")
		self.language = sizer.addLabeledControl(text, wx.Choice, choices=[])
		self.ask = sizer.addItem(wx.CheckBox(self, label=_("As&k")))
		sizer.addItem(wx.StaticText(self, label=_("Explained")))
		for name in self.names:
			sizer.addItem(wx.CheckBox(self, label=name))
		self.path = wx.TextCtrl(self)
		self.close = wx.Button(self, id=wx.ID_CLOSE)
		buttons.addButton(self, label=_("Chan&ge..."))
	def onSave(self):
		config.conf["general"]["ask"] = self.ask.IsChecked()
		messageBox(_("Not saved"), _("Error"))
		wx.CallAfter(messageBox, _("Later"), _("Error"))
		wx.FileDialog(self, _("Choose"))
class Tray(wx.Menu):
	def fill(self, tools):
		item = self.Append(wx.ID_ANY, _("&Open..."), _("Opens it"))
		tools.AppendSubMenu(self, _("&Tools"))
		self.Insert(2, item)
		names.Append(text)
		item.SetItemLabel(_("Close"))
'''

    def test_dialog(self):
        self.check('dialog', self.WINDOWS, [('Base', '3', '', 'bases: wx.Dialog'),
                                            ('General', '5', '', 'title: General; bases: Base')])

    def test_message_dialog(self):
        self.check('message dialog', self.WINDOWS, [
            ('General.onSave: FileDialog Choose', '22', '', ''),
            ('General.onSave: messageBox Later', '21', '', 'title: Error'),
            ('General.onSave: messageBox Not saved', '20', '', 'title: Error')])

    def test_control_of_a_dialog(self):
        config = 'configSpecString = \"\"\"\n[general]\n\task = boolean(default=true)\n\"\"\"\n'
        self.check('control', self.WINDOWS, [
            ('General: Ask', '11', '', 'a CheckBox; saves general.ask'),
            ('General: Change', '17', '', 'a Button'),
            ('General: Language:', '10', '', 'a Choice'),
            ('General: name', '14', 'computed', 'a CheckBox'),
            ('General: path', '15', '', 'a TextCtrl')], others={'config/configSpec.py': config})

    def test_menu_item(self):
        self.check('menu item', self.WINDOWS, [
            ('Tray.fill: Close', '29', 'run time', ''),
            ('Tray.fill: Open', '25', '', 'Opens it'),
            ('Tray.fill: Tools', '26', '', 'a submenu')])

    def test_text_chosen_before_a_dialog_is_shown(self):
        self.check('message dialog', '''import wx
class Ask(wx.Dialog):
	pass
def save(failed):
	text = _("Unrelated")
	if failed:
		text = _("Not saved")
	else:
		text = _("Saved")
	gui.messageBox(text)
	Ask(None, _("Sure?"), title=_("Delete"))
	Ask(None)
	raise DisplayableError(displayMessage=_("Offline"))
''', [('save: Ask Delete: Sure?', '11', '', ''),
      ('save: DisplayableError Offline', '13', '', ''),
      ('save: messageBox Not saved or Saved', '10', '', '')])

    def test_button_and_menu_item_made_from_data(self):
        source = '''class About:
	def show(self):
		copy = Button(id=wx.ID_COPY, label=_("&Copy"))
		self.SetYesNoLabels(_("Connect"), _("Stop"))
		return [AddonActionVM(displayName=_("&Install"), actionHandler=self.install)]
'''
        self.check('control', source, [('About: Connect', '4', '', 'a Button'), ('About: Copy', '3', '', 'a Button'),
                                       ('About: Stop', '4', '', 'a Button')])
        self.check('menu item', source, [('About.show: Install', '5', '', '')])

    def test_setting_saved_through_names(self):
        settings = ('level', 'language', 'sound', 'mode', 'ducking', 'math', 'host')
        rules = ''.join(f'{name} = string()\n' for name in settings)
        config = f'configSpecString = """\n[general]\n{rules}"""'
        self.check('control', '''import wx
class Panel(wx.Panel):
	def makeSettings(self):
		self.config = config.conf["general"]
		self.level = wx.Choice(self, label="Level")
		self.language = wx.Choice(self, label="Language")
		self.mode = wx.Choice(self, label="Mode")
		self.ducking = wx.Choice(self, label="Ducking")
		self.sound = wx.CheckBox(self, label="Sound")
		host = wx.TextCtrl(self, label="Host")
		self.host = group.addItem(host)
		self.open = wx.Button(self, label="Open")
	def getLevel(self):
		selection = self.level.GetSelection()
		return list(Level)[selection]
	def onSave(self):
		level = self.getLevel()
		if level != self.saved:
			config.conf["general"]["level"] = getLevelName(level)
		section = config.conf["general"]
		section["language"] = self.languages[self.language.GetSelection()]
		index = self.mode.GetSelection()
		section["mode"] = index
		index = self.ducking.GetSelection()
		section["ducking"] = index
		if self.sound.GetValue():
			section["sound"] = "Beep"
		else:
			section["sound"] = "None"
		self.config["host"] = self.host.GetValue()
		changed = config.conf["general"]["host"] != self.open.GetValue()
''', [('Panel: Ducking', '8', '', 'a Choice; saves general.ducking'),
      ('Panel: Host', '10', '', 'a TextCtrl; saves general.host'),
      ('Panel: Language', '6', '', 'a Choice; saves general.language'),
      ('Panel: Level', '5', '', 'a Choice; saves general.level'),
      ('Panel: Mode', '7', '', 'a Choice; saves general.mode'),
      ('Panel: Open', '12', '', 'a Button'),
      ('Panel: Sound', '9', '', 'a CheckBox; saves general.sound')], others={'config/configSpec.py': config})

    def test_control_made_by_a_helper(self):
        config = 'configSpecString = """\n[general]\nask = boolean()\n"""'
        self.check('control', '''class Panel:
	def makeSettings(self, sizer):
		sizer.addLabeledControl(_("Ask"), FlagCombo, keyPath=["general", "ask"])
		guiHelper.PathSelectionHelper(self, _("Browse..."), _("Choose a folder"))
		self.count = sizer.addButton(self, label=_("Remove {count}").format(count=2))
		self.share = sizer.addButton(self, label=_("Share %s") % name)
	def onDone(self):
		self.share.Label = _("&Done")
''', [('Panel: Ask', '3', '', 'a FlagCombo; saves general.ask'),
      ('Panel: Browse', '4', '', 'a TextCtrl and its Button'),
      ('Panel: Done', '8', '', 'a Button'),
      ('Panel: Remove {count}', '5', 'computed', 'a Button'),
      ('Panel: Share %s', '6', 'computed', 'a Button')], others={'config/configSpec.py': config})

    def test_button_made_from_another(self):
        self.check('control', '''class Buttons:
	SAVE = (Default.NO.value._replace(label=_("Do&n't save")), Default.NO._replace(focus=True))
''', [("Buttons: Don't save", '2', '', 'a Button')])

    def test_dialog_of_wxpython_that_is_a_function(self):
        self.check('message dialog', '''import wx
def save():
	wx.FileSelector(_("Save As"), parent=None)
''', [('save: FileSelector Save As', '3', '', '')])

    def test_dialog_title_given_to_its_base(self):
        self.check('dialog', '''import wx
class Ask(wx.Dialog):
	def __init__(self, parent):
		super().__init__(parent, title=_("Sure?"))
''', [('Ask', '2', '', 'title: Sure?; bases: wx.Dialog')])

    def test_action_shown_in_a_menu(self):
        self.check('menu item', '''class ChannelActionVM(ActionVM):
	def __init__(self, channel):
		super().__init__(displayName=channel.name)
class Menu:
	def insert(self, action):
		self.menu.Insert(0, id=wx.ID_ANY, item=action.displayName)
''', [('ChannelActionVM.__init__: channel.name', '3', 'computed', '')])

    def test_class_of_quick_navigation_items(self):
        self.check('class choice', '''class Item:
	pass
class Page:
	quickNavItemClass = Item
''', [('Page.quickNavItemClass: choose Item', '4', '', 'example.Item')])

    def test_class_returned_by_a_helper(self):
        self.check('class choice', '''from NVDAObjects import NVDAObject
class Edit(NVDAObject):
	pass
class Other:
	pass
def choose(obj):
	return Edit if obj else None
def pick(obj):
	if obj:
		return Other
	return Edit
''', [('choose: choose Edit', '7', '', 'example.Edit'),
      ('pick: choose Edit', '11', '', 'example.Edit')], others={'NVDAObjects/__init__.py': 'class NVDAObject: pass'})

    def test_class_choice(self):
        self.check('class choice', '''class Edit:
	pass
def findOverlayClasses(self, clsList):
	clsList.insert(0, Edit)
	clsList.remove(Edit)
	clsList[0:0] = (Edit, found)
''', [('findOverlayClasses: insert Edit', '4 6', '', 'example.Edit'),
      ('findOverlayClasses: insert found', '6', 'computed', ''),
      ('findOverlayClasses: remove Edit', '5', '', 'example.Edit')])

    def test_class_map(self):
        self.check('class choice', '''from .. import NVDAObject
class Edit(NVDAObject):
	pass
byRole = {ROLE_EDIT: "Edit", ROLE_LIST: "native.List", ROLE_OTHER: "gone.Missing"}
''', [('byRole: ROLE_EDIT', '4', '', 'NVDAObjects.api.Edit'),
      ('byRole: ROLE_LIST', '4', '', 'NVDAObjects.api.native.List'),
      ('byRole: ROLE_OTHER', '4', 'computed', "'gone.Missing'")], path='NVDAObjects/api/__init__.py',
            others={'NVDAObjects/api/native.py': 'class List:\n\tpass\n', **OBJECTS})

    def test_gesture_of_the_decorator(self):
        self.check('gesture', '''class Commands:
	@script(gestures=["kb:a", "br(x):b"] + [f"kb:{i}" for i in range(2)])
	def script_title(self, gesture):
		pass
''', [("Commands.script_title: [f'kb:{i}' for i in range(2)]", '2', 'computed', ''),
      ('Commands.script_title: br(x):b', '2', '', ''), ('Commands.script_title: kb:a', '2', '', '')])

    def test_gesture_of_the_class(self):
        self.check('gesture', '''class Edit:
	__gestures = {"kb:a": "title", "kb:b": None, **Other.gestures}
''', [('Edit.nothing: kb:b', '2', '', ''), ('Edit.script_title: kb:a', '2', '', ''),
      ('Edit: the bindings of Other.gestures', '2', 'computed', '')])

    def test_gesture_of_a_braille_display(self):
        self.check('gesture', '''entries = {"globalCommands.GlobalCommands": {"title": ("br(x):a", "br(x):b"), "kb:tab": "br(x):c"}}
class Display:
	gestureMap = GlobalGestureMap(entries)
''', [('globalCommands.GlobalCommands.kb:tab: br(x):c', '1', '', ''),
      ('globalCommands.GlobalCommands.title: br(x):a', '1', '', ''),
      ('globalCommands.GlobalCommands.title: br(x):b', '1', '', '')])

    def test_gesture_bound_at_run_time(self):
        self.check('gesture', '''class Edit:
	moves = ("kb:upArrow",)
	def initOverlayClass(self):
		for gesture in self.moves:
			self.bindGesture(gesture, "move")
	def getScript(self, gesture):
		return f"kb({self.layout}):{gesture}"
''', [('Edit.getScript chooses the script', '6', 'run time', ''),
      ("Edit.getScript: f'kb({self.layout}):{gesture}'", '7', 'computed', ''),
      ("Edit.initOverlayClass: self.bindGesture(gesture, 'move')", '5', 'run time', ''),
      ('Edit: kb:upArrow', '2', 'literal', '')])

    def test_gesture_of_a_locale(self):
        self.check('gesture', '[globalCommands.GlobalCommands]\n# none = kb:b\n\ttitle = kb:a\n',
                   [('gestures.ini', '1', 'data file', '1 lines of bindings')], path='locale/de/gestures.ini')

    def test_setting(self):
        self.check('setting', '''configSpecString = f"""# Settings
schema = integer(default={latest})
[audio]
	volumeFollows = boolean(default=true)
	volume = option(\\
		"a", "b")
	[[__many__]]
		# a comment
		pitch = integer(default=1)
[mouse]
	on = boolean()
"""
''', [('audio.__many__.pitch', '9', '', 'integer(default=1)'), ('audio.volume', '5', '', 'option( "a", "b")'),
      ('audio.volumeFollows', '4', '', 'boolean(default=true)'), ('mouse.on', '11', '', 'boolean()'),
      ('schema', '2', '', 'integer(default={latest})')])

    def test_setting_of_a_feature_flag(self):
        flags = '''class UnitFlag(DisplayStringEnum):
	"""Units."""

	DEFAULT = enum.auto()
	LINE = enum.auto()

	@property
	def _displayStringLabels(self):
		label = "Line"
		return {self.LINE: label}
'''
        self.check('setting', '''configSpecString = """
unit = featureFlag(optionsEnum="UnitFlag", behaviorOfDefault="line")
"""
''', [('unit', '2', '', 'featureFlag(optionsEnum="UnitFlag", behaviorOfDefault="line", options=[DEFAULT, LINE])')],
                   others={'config/featureFlagEnums.py': flags})

    def test_setting_of_a_driver(self):
        self.check('setting', '''class Driver:
	supportedSettings = (Synth.RateSetting(), DriverSetting("mode", "Mode"), DriverSetting(**given))
''', [('Driver: DriverSetting', '2', 'computed', 'a DriverSetting'), ('Driver: RateSetting', '2', '', 'a RateSetting'),
      ('Driver: mode', '2', '', 'a DriverSetting')])


if __name__ == '__main__':
    unittest.main()
