"""Windows tray smoke tests. Only the test's own hidden window is messaged."""
import ctypes as C
from pathlib import Path
import sys
import threading
import unittest
from unittest.mock import patch

import tray


@unittest.skipUnless(sys.platform == 'win32', 'Windows shell required')
class ShellTests(unittest.TestCase):
    def test_icon_and_callbacks(self):
        icon = Path(tray.__file__).with_name('icon.ico')
        self.assertIn(C.sizeof(tray._IconData), (956, 976))
        self.assertFalse(tray.Tray(icon.with_suffix('.missing')).start())
        for px in (16, 20, 24, 28, 32, 40, 48, 64, 128, 256):
            handle = tray._load(None, str(icon), 1, px, px, 0x10)
            self.assertTrue(handle)
            self.assertTrue(tray._free(handle))
        state = tray.Tray(icon)
        try:
            self.assertTrue(state.start())
            self.assertTrue(state.active)
            self.assertTrue(state.start())
            self.assertTrue(tray._post(state._hwnd, tray.WM_TRAY, 0, tray.WM_LBUTTONUP))
            self.assertEqual(state.events.get(timeout=2), 'show')
            self.assertTrue(tray._notify(tray.NIM_DELETE, C.byref(state._data)))
            self.assertTrue(tray._post(state._hwnd, state._taskbar, 0, 0))
            # Intercept the popup before display to leave focus and cursor untouched.
            with patch.object(tray, '_display', side_effect=[2, 3]), patch.object(tray, '_foreground'):
                for name in ('settings', 'quit'):
                    code = tray.WM_CONTEXTMENU if state._modern else tray.WM_RBUTTONUP
                    self.assertTrue(tray._post(state._hwnd, tray.WM_TRAY, 0, code))
                    self.assertEqual(state.events.get(timeout=2), name)
            self.assertTrue(tray._notify(tray.NIM_MODIFY, C.byref(state._data)))
        finally:
            state.stop()
            state.stop()
        self.assertFalse(state.active)
        self.assertIsNone(state._hwnd)
        self.assertFalse(state._thread.is_alive())
        try:
            self.assertTrue(state.start())
        finally:
            state.stop()
        self.assertFalse(state.active)


if __name__ == '__main__':
    unittest.main()
