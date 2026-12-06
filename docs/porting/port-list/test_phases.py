"""Tests of phases.py, which runs them before it writes anything."""
import sys, tempfile, unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.dont_write_bytecode = True
from phases import COLUMNS, entries, match, rulings_by_item  # noqa: E402


def row(*columns):
    return '\t'.join(columns)


class Phases(unittest.TestCase):
    def test_a_choice_of_an_application_module_goes_with_the_module(self):
        choice = ('class choice', 'appModules/settings.py', 'AppModule.choose: remove ProgressBar')
        items = [('app module', 'appModules/settings.py', 'settings', '1', ''),
                 ('class', 'NVDAObjects/behaviors.py', 'ProgressBar', '9', ''),
                 (*choice, '26', 'NVDAObjects.behaviors.ProgressBar')]
        found = [('extensions', set(), {'appModules/settings.py': {'1'}}, False),
                 ('product', {'ProgressBar'}, {'NVDAObjects/behaviors.py': {'9'}}, False)]
        self.assertEqual(match(items, found, True)[choice], {'extensions'})

    def test_a_choice_elsewhere_goes_with_the_class(self):
        choice = ('class choice', 'NVDAObjects/UIA.py', 'UIA.findOverlayClasses: insert ProgressBar')
        items = [('class', 'NVDAObjects/behaviors.py', 'ProgressBar', '9', ''),
                 (*choice, '26', 'NVDAObjects.behaviors.ProgressBar')]
        found = [('product', {'ProgressBar'}, {'NVDAObjects/behaviors.py': {'9'}}, False)]
        self.assertEqual(match(items, found, True)[choice], {'product'})

    def test_an_event_goes_with_the_script_that_raises_it(self):
        source = ('event source', 'excel.py', 'Cell.script_next: queueEvent gainFocus')
        items = [('script', 'excel.py', 'Cell.script_next', '3', ''), (*source, '5', 'raises event_gainFocus')]
        # The second entry names the event, which many places raise, and not this place.
        found = [('office', {'Cell', 'next'}, {'excel.py': {'3'}}, False),
                 ('product', {'gainFocus'}, {'excel.py': {'8'}}, False)]
        self.assertEqual(match(items, found, True)[source], {'office'})

    def test_windows(self):
        panel = ('dialog', 'gui.py', 'General')
        saved = ('control', 'gui.py', 'General: Ask')
        other = ('control', 'gui.py', 'General: Change')
        shown = ('message dialog', 'gui.py', 'General.onSave: messageBox Not saved')
        in_frame = ('message dialog', 'gui.py', 'MainFrame.onRepair: messageBox Done')
        menu = ('menu item', 'gui.py', 'Tray.__init__: Save as...')
        items = [('setting', 'config/configSpec.py', 'update.ask', '1', ''),
                 (*panel, '3', ''), ('dialog', 'gui.py', 'MainFrame', '20', 'bases: wx.Frame'),
                 (*saved, '5', 'a CheckBox; saves update.ask'), (*other, '6', 'a Button'), (*shown, '9', ''),
                 (*in_frame, '25', ''), (*menu, '30', '')]
        found = [('installation', {'update', 'ask'}, {'config/configSpec.py': {'1'}}, False),
                 ('product', {'General'}, {'gui.py': {'3'}}, False),
                 ('product', {'MainFrame'}, {'gui.py': {'20'}}, False),
                 ('configurability', {'Save as'}, {'gui.py': {'99'}}, False)]
        phases = match(items, found, True)
        self.assertEqual([phases[item] for item in (panel, saved, other, shown, in_frame, menu)],
                         [{'product'}, {'installation'}, {'product'}, {'product'}, set(), {'configurability'}])

    def test_a_control_whose_setting_has_no_phase_has_none(self):
        control = ('control', 'gui.py', 'Privacy: Send')
        items = [('setting', 'config/configSpec.py', 'update.send', '1', ''), ('dialog', 'gui.py', 'Privacy', '3', ''),
                 (*control, '5', 'a CheckBox; saves update.send')]
        found = [('curtain', {'Privacy'}, {'gui.py': {'3'}}, False)]
        self.assertEqual(match(items, found, True)[control], set())

    def test_a_file_whose_dialogs_are_in_one_phase(self):
        shown = [('message dialog', path, 'start: messageBox Failed') for path in ('one.py', 'two.py')]
        panel = ('dialog', 'one.py', 'OptionsPanel')
        items = [('dialog', 'one.py', 'Ask', '3', ''), ('dialog', 'one.py', 'Tell', '5', ''), (*panel, '7', ''),
                 ('dialog', 'two.py', 'Ask', '3', ''), ('dialog', 'two.py', 'Tell', '5', ''),
                 *((*item, '9', '') for item in shown)]
        found = [('remote', {'Ask', 'Tell'}, {'one.py': {'3', '5'}}, False),
                 ('remote', {'Ask'}, {'two.py': {'3'}}, False), ('product', {'Tell'}, {'two.py': {'5'}}, False)]
        phases = match(items, found, True)
        self.assertEqual([phases[item] for item in (panel, *shown)], [{'remote'}, {'remote'}, set()])

    def test_a_package_whose_dialogs_are_in_one_phase(self):
        shown = [('message dialog', path, 'start: messageBox Failed') for path in ('remote/client.py', 'core.py')]
        items = [('dialog', 'remote/dialogs.py', 'Ask', '3', ''), *((*item, '9', '') for item in shown)]
        found = [('remote', {'Ask'}, {'remote/dialogs.py': {'3'}}, False)]
        phases = match(items, found, True)
        self.assertEqual([phases[item] for item in shown], [{'remote'}, set()])

    def test_menu_item_is_named_by_its_label(self):
        page = ('- [ ] **Menu item "Save as Ctrl+S"** `nvda/source/a.py:5`.\n'
                '- [ ] Menu item `Settings...` (NVDA settings). `nvda/source/a.py:9`.\n')
        with tempfile.TemporaryDirectory() as folder:
            (Path(folder) / 'product.md').write_text(page, encoding='utf-8')
            names = [entry[1] for entry in entries(Path(folder))]
        self.assertIn('Save as Ctrl+S', names[0])
        self.assertIn('Settings', names[1])

    def test_rulings_are_read_by_item(self):
        ruled = row('script', 'a.py', 'A.script_x', 'browse', 'core', '')
        self.assertEqual(rulings_by_item([row(*COLUMNS), ruled]),
                         {('script', 'a.py', 'A.script_x'): ruled.split('\t')})

    def test_an_item_ruled_on_twice_is_refused(self):
        ruled = [row('script', 'a.py', 'A.script_x', 'browse', ruling, '') for ruling in ('core', 'extension')]
        with self.assertRaisesRegex(SystemExit, 'lines 2 and 3 .*A.script_x'):
            rulings_by_item([row(*COLUMNS), *ruled])


if __name__ == '__main__':
    unittest.main()
