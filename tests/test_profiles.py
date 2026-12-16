"""No live browsers or proxy required."""
from __future__ import annotations

import os
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from profiles import (
    BrowserProfiles, _make_label, _options, browser_exe, display_label, is_browser,
)


class Labels(unittest.TestCase):
    def test_default_and_shared_profiles_are_not_split(self):
        with patch.dict(os.environ, {'LOCALAPPDATA': r'C:\LocalAppData'}):
            for exe, args in [
                ('chrome.exe', ['--profile-directory=Profile 1', '--app=https://gemini.google.com']),
                ('chrome.exe', [r'--user-data-dir=C:\LOCALAPPDATA\Google\Chrome\User Data\\']),
                ('msedge.exe', [r'--user-data-dir=C:\LocalAppData\Microsoft\Edge\User Data']),
                ('brave.exe', ['--', r'--user-data-dir=C:\Temporary\Other']),
            ]:
                with self.subTest(exe=exe, args=args):
                    self.assertEqual(_make_label(exe, [_options(args)]), exe)

    def test_gemini_network_service_inherits_parent(self):
        network = _options(['--type=utility', '--utility-sub-type=network.mojom.NetworkService'])
        parent = _options([r'--user-data-dir=D:\Private\AI', '--app=https://gemini.google.com/app?x=secret'])
        key = _make_label('ChRoMe.EXE', [network, parent])
        self.assertRegex(key, r'^Gemini \(Chrome\) · #[a-f0-9]{6}$')
        self.assertEqual(display_label(key), 'Gemini (Chrome)')
        self.assertEqual(browser_exe(key), 'chrome.exe')
        self.assertEqual(browser_exe(display_label(key)), 'chrome.exe')
        self.assertNotIn('Private', key)
        self.assertNotIn('secret', key)

    def test_named_gemini_folder_without_parent(self):
        child = _options(['--type=utility', '--user-data-dir=D:/Apps/Gemini-Proxy-Chrome'])
        self.assertEqual(display_label(_make_label('chrome.exe', [child])), 'Gemini (Chrome)')

    def test_same_leaf_independent_keys_and_no_full_paths(self):
        def label(path):
            return _make_label('msedge.exe', [_options(['--user-data-dir', path])])
        first = label(r'D:\Private\Research Lab')
        second = label(r'D:\Other\Research Lab')
        self.assertNotEqual(first, second)
        self.assertEqual(first, label('d:/private/./Research Lab/'))
        self.assertEqual(display_label(first), 'Edge · Research Lab')
        self.assertEqual(display_label(first), display_label(second))
        self.assertNotIn('Private', first)
        self.assertEqual(browser_exe(first), 'msedge.exe')

    def test_lookalike_host_or_different_parent_not_gemini(self):
        child = _options(['--type=utility', '--user-data-dir=D:/Apps/Office'])
        for args in [
            ['--app=https://gemini.google.com.evil.example'],
            ['--app=https://gemini.google.com@evil.example'],
            ['--user-data-dir=D:/Other/Office', '--app=https://gemini.google.com'],
        ]:
            name = _make_label('chrome.exe', [child, _options(args)])
            self.assertEqual(display_label(name), 'Chrome · Office')

    def test_unrelated_names_unchanged(self):
        p = BrowserProfiles()
        for name in ('node.exe', 'Gemini.exe', 'other · #abcdef', ''):
            self.assertEqual(display_label(name), name)
            self.assertFalse(is_browser(name))
            self.assertEqual(p.label(1, name), name)
            self.assertEqual(browser_exe(name), name)
        self.assertTrue(is_browser('MSedge.exe'))
        self.assertIsNone(p._win)


class FakeWindows:
    def __init__(self):
        self.created_at = {120: 900, 100: 800}
        self.args = {120: (['--type=utility'], 100),
                     100: (['--user-data-dir=D:/Office', '--app=https://gemini.google.com'], 0)}
        self.inspections = []
        self.handles = set()

    def open(self, flags, inherit, pid):
        if pid not in self.created_at:
            return None
        self.handles.add(pid)
        return pid

    def close(self, handle):
        self.handles.remove(handle)

    def created(self, handle):
        return self.created_at[handle]

    def inspect(self, handle, exe):
        self.inspections.append(handle)
        args, parent = self.args[handle]
        return _options(args), parent


class ProcessResolution(unittest.TestCase):
    def setUp(self):
        self.meter = BrowserProfiles()
        self.fake = self.meter._win = FakeWindows()

    def tearDown(self):
        self.assertFalse(self.fake.handles)

    def test_cache_and_pid_reuse(self):
        for _ in range(2):
            self.assertEqual(display_label(self.meter.label(120, 'chrome.exe')), 'Gemini (Chrome)')
        self.assertEqual(self.fake.inspections, [120, 100])
        self.fake.created_at[120] += 1
        self.fake.args[120] = ([], 0)
        self.assertEqual(self.meter.label(120, 'chrome.exe'), 'chrome.exe')
        self.assertEqual(self.fake.inspections, [120, 100, 120])

    def test_newer_parent_is_not_consulted(self):
        self.fake.created_at[100] = 1000
        self.assertEqual(self.meter.label(120, 'chrome.exe'), 'chrome.exe')
        self.assertEqual(self.fake.inspections, [120])

    def test_inaccessible_browser_is_safe(self):
        self.assertEqual(self.meter.label(777, 'chrome.exe'), 'chrome.exe')
        with patch.object(self.fake, 'inspect', side_effect=PermissionError()):
            self.assertEqual(self.meter.label(120, 'chrome.exe'), 'chrome.exe')


if __name__ == '__main__':
    unittest.main()
