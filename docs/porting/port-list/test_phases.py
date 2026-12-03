"""Tests of phases.py, which runs them before it writes anything."""
import sys, unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.dont_write_bytecode = True
from phases import COLUMNS, match, rulings_by_item  # noqa: E402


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
