"""Local preferences and a per-user signal for bringing the running window back."""
from __future__ import annotations

import ctypes as C
from ctypes import wintypes as W
import hashlib
import json
from pathlib import Path

DEFAULTS = {'split_profiles': True, 'close_to_tray': True, 'start_hidden': False}


def read_settings(path: Path | None):
    result = DEFAULTS.copy()
    if path:
        try:
            values = json.loads(path.read_text(encoding='utf-8'))
            if isinstance(values, dict):
                for k in result:
                    if type(values.get(k)) is bool:
                        result[k] = values[k]
        except (OSError, ValueError):
            pass
    return result


def write_settings(path: Path, settings):
    data = {k:bool(settings[k]) for k in DEFAULTS}
    tmp = path.with_suffix('.json.tmp')
    tmp.write_text(json.dumps(data, indent=2)+'\n',encoding='utf-8')
    tmp.replace(path)


class WakeEvent:
    """A second launch signals the original GUI, including while hidden."""
    def __init__(self, folder):
        kernel = C.WinDLL('kernel32', use_last_error=True)
        make = kernel.CreateEventW
        make.argtypes = [W.LPVOID,W.BOOL,W.BOOL,W.LPCWSTR]
        make.restype = W.HANDLE
        self._set = kernel.SetEvent
        self._set.argtypes = [W.HANDLE]
        self._wait = kernel.WaitForSingleObject
        self._wait.argtypes = [W.HANDLE,W.DWORD]
        self._wait.restype = W.DWORD
        self._close = kernel.CloseHandle
        self._close.argtypes = [W.HANDLE]
        key = hashlib.sha256(str(folder.resolve()).lower().encode()).hexdigest()[:24]
        self.handle = make(None, False, False, 'Local\\ClashMeter-'+key)
        if not self.handle:
            raise C.WinError(C.get_last_error())

    def signal(self):
        self._set(self.handle)

    def received(self):
        return self._wait(self.handle,0)==0

    def close(self):
        self._close(self.handle)
