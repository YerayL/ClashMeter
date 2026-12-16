"""No real service or existing usage database required."""
import datetime as dt
from pathlib import Path
import queue
import tempfile
import tkinter as tk
import unittest
from unittest.mock import Mock

from meter import Dashboard, History, CounterEngine, grouped, totals
from preferences import read_settings, DEFAULTS, WakeEvent
from test_meter import TYPES, SOCKET, conn


GROUP = 'Gemini (Chrome) · #1a2b3c'


class GroupingTests(unittest.TestCase):
    def test_mode_switch_retains_byte_baseline_and_resolves_new_owner(self):
        engine = CounterEngine()
        def measure(amount):
            payload = dict(connections=[conn('a',amount,amount,process='chrome.exe')],
                           uploadTotal=amount,downloadTotal=amount)
            lookup = {k:GROUP for k in engine.needed(payload)}
            return engine.step(payload,TYPES,lookup)
        live,delta,_ = measure(100)
        self.assertEqual(next(iter(live))[1],GROUP)
        self.assertEqual(delta,{})
        engine.split_mode(False)
        _,delta,_ = measure(103)
        self.assertEqual(next(iter(delta))[1],'chrome.exe')
        self.assertEqual(totals(delta),(3,3))
        engine.split_mode(True)
        _,delta,_ = measure(110)
        self.assertEqual(next(iter(delta))[1],GROUP)
        self.assertEqual(totals(delta),(7,7))

    def test_collision_separate_and_merge(self):
        data = {('代理',GROUP,'example.org'):[10,20],
                ('代理','Gemini (Chrome) · #2b3c4d','example.org'):[1,2],
                ('代理','chrome.exe','example.org'):[100,200]}
        self.assertEqual(len(grouped(data,True)),3)
        self.assertEqual(grouped(data,False),{('代理','chrome.exe','example.org'):[111,222]})
        self.assertEqual(len(data),3)

    def test_empty_process_matches_socket(self):
        engine = CounterEngine()
        frame=dict(connections=[conn('b',1,2,process='')],uploadTotal=1,downloadTotal=2)
        live,_,_ = engine.step(frame,TYPES,{SOCKET:GROUP})
        self.assertEqual(next(iter(grouped(live,True)))[1],'Gemini (Chrome)')
        engine.split_mode(False)
        live,_,_ = engine.step(frame,TYPES,{SOCKET:'chrome.exe'})
        self.assertEqual(next(iter(live))[1],'chrome.exe')


class PreferencesTests(unittest.TestCase):
    def test_hidden_app_records_and_responds_to_settings(self):
        with tempfile.TemporaryDirectory() as temp:
            folder = Path(temp)
            path = folder/'settings.json'
            path.write_text('not json')
            self.assertEqual(read_settings(path),DEFAULTS)
            window=tk.Tk()
            window.withdraw()
            tray=Mock(active=True,events=queue.Queue())
            app=Dashboard(window,History(folder/'history.db'),run=False,folder=folder,tray=tray)
            try:
                app.on_window_close()
                self.assertTrue(app.hidden)
                self.assertFalse(app.stop.is_set())
                data = {('代理',GROUP,'example.org'):[3,5],('代理','chrome.exe','example.org'):[7,1]}
                app.q.put((dt.date.today().isoformat(),(data,data,(10,6)),2))
                app.receive()
                app.render()
                self.assertEqual(len(app.apps_map),2)
                app.menu.invoke(0)
                self.assertEqual(len(app.apps_map),1)
                self.assertFalse(app.split_event.is_set())
                self.assertFalse(read_settings(path)['split_profiles'])
                self.assertEqual(totals(app.current),(10,6))
                app.menu.invoke(0)
                self.assertEqual(len(app.apps_map),2)
                app.menu.invoke(1)
                app.menu.invoke(2)
                self.assertFalse(read_settings(path)['close_to_tray'])
                self.assertTrue(read_settings(path)['start_hidden'])
            finally:
                app.close()
            self.assertTrue(app.stop.is_set())
            tray.stop.assert_called()
            reopened=History(folder/'history.db')
            self.assertIn(('代理',GROUP,'example.org'),reopened.read())
            reopened.close()

    def test_second_launch_wakes_only_own_instance(self):
        with tempfile.TemporaryDirectory() as tmp:
            primary=WakeEvent(Path(tmp))
            other=WakeEvent(Path(tmp))
            try:
                self.assertFalse(primary.received())
                other.signal()
                self.assertTrue(primary.received())
                self.assertFalse(primary.received())
            finally:
                primary.close()
                other.close()


if __name__ == '__main__':
    unittest.main()
