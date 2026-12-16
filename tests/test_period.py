"""Run on Windows with Tk available."""
import tkinter as tk
import unittest

from meter import Dashboard, History, PERIODS


class PeriodSelectorTests(unittest.TestCase):
    def test_focused_readonly_period_remains_legible(self):
        root = tk.Tk()
        root.withdraw()
        self.addCleanup(root.destroy)
        history = History(':memory:')
        self.addCleanup(history.close)
        app = Dashboard(root, history, run=False)
        combo = app.combo
        style = combo.cget('style') or combo.winfo_class()
        for state in (('readonly',), ('readonly','focus'), ('readonly','focus','active')):
            with self.subTest(state=state):
                fg = app.style.lookup(style,'foreground',state=state)
                bg = app.style.lookup(style,'fieldbackground',state=state)
                self.assertNotEqual(root.winfo_rgb(fg), root.winfo_rgb(bg))
        periods = (*PERIODS, '2026-01-01')
        combo.configure(values=periods)
        for i, period in enumerate(periods):
            with self.subTest(period=period):
                root.tk.call('ttk::combobox::SelectEntry',str(combo),i)
                root.update()
                self.assertEqual(app.period.get(),period)
                self.assertEqual(combo.get(),period)


if __name__ == '__main__':
    unittest.main()
