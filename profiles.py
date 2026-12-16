"""Attribute local TCP sockets to Chromium user-data directories on Windows.

No arguments or absolute directory paths are logged or cached. Browser profiles
inside a shared user-data directory normally share a network process.
"""
from __future__ import annotations

import ctypes as C
from ctypes import wintypes as W
from dataclasses import dataclass
import hashlib
import ntpath
import os
import re
import time
from urllib.parse import urlsplit


_BROWSERS = {
    'chrome.exe': ('Chrome', ('Google\\Chrome', 'Google\\Chrome Beta',
                              'Google\\Chrome Dev', 'Google\\Chrome SxS', 'Chromium')),
    'msedge.exe': ('Edge', ('Microsoft\\Edge', 'Microsoft\\Edge Beta',
                            'Microsoft\\Edge Dev', 'Microsoft\\Edge SxS')),
    'chromium.exe': ('Chromium', ('Chromium',)),
    'brave.exe': ('Brave', ('BraveSoftware\\Brave-Browser',
                            'BraveSoftware\\Brave-Browser-Beta',
                            'BraveSoftware\\Brave-Browser-Nightly')),
    'vivaldi.exe': ('Vivaldi', ('Vivaldi',)),
}


def is_browser(exe: str) -> bool:
    return exe.casefold() in _BROWSERS


def _brand_exe(label: str) -> str:
    for exe, (brand, _) in _BROWSERS.items():
        if label.startswith(brand + ' · ') or label == f'Gemini ({brand})':
            return exe
    return ''


def display_label(label: str) -> str:
    """Hide the stable path disambiguator in the UI when names are unique."""
    name, sep, suffix = label.rpartition(' · #')
    if sep and re.fullmatch('[0-9a-f]{6}', suffix) and _brand_exe(name):
        return name
    return label


def browser_exe(label: str) -> str:
    """Fold a generated label into its original executable name for display."""
    return _brand_exe(display_label(label)) or label


def _directory(value: str) -> str:
    if not value:
        return ''
    return ntpath.normcase(ntpath.normpath(value.removeprefix('\\\\?\\')))


@dataclass(frozen=True, repr=False)
class _Options:
    folder: str = ''
    gemini: bool = False
    child: bool = False


def _options(args: list[str]) -> _Options:
    """Ignore profile-directory: it does not identify a distinct network service."""
    folder = app = ''
    child = False
    for i, arg in enumerate(args):
        if arg == '--':
            break
        key, sep, value = arg.partition('=')
        if not sep and i+1 < len(args) and not args[i+1].startswith('--'):
            value = args[i+1]
        key = key.casefold()
        if key == '--user-data-dir':
            folder = value
        elif key == '--app':
            app = value
        elif key == '--type':
            child = bool(value)
    try:
        url = urlsplit(app)
        gemini = url.scheme in ('https', 'http') and url.hostname == 'gemini.google.com'
    except ValueError:
        gemini = False
    return _Options(folder, gemini, child)


def _make_label(exe: str, chain: list[_Options]) -> str:
    """Chain starts at the socket owner and ends at the browser process."""
    brand, defaults = _BROWSERS[exe.casefold()]
    folder = ''
    gemini = False
    for opts in chain:
        if opts.folder:
            if folder and _directory(opts.folder) != _directory(folder):
                break  # Do not inherit an unrelated launcher's identity.
            folder = opts.folder
        gemini = gemini or opts.gemini
        if not opts.child:
            break
    if not folder:
        return exe
    key = _directory(folder)
    local = os.environ.get('LOCALAPPDATA')
    if local and any(key == _directory(ntpath.join(local, d, 'User Data')) for d in defaults):
        return exe
    leaf = ntpath.basename(ntpath.normpath(folder))
    if not leaf or leaf in ('.', '..'):
        return exe
    leaf = re.sub(r'[\x00-\x1f\x7f\u202a-\u202e\u2066-\u2069]', '', leaf).strip()
    if not leaf:
        return exe
    name = f'{brand} · {leaf[:42]}'
    if gemini or leaf.casefold() == f'gemini-proxy-{brand.casefold()}':
        name = f'Gemini ({brand})'
    # Distinguish similarly named folders without retaining their full paths.
    suffix = hashlib.blake2s(key.encode('utf-8', 'replace'), digest_size=3).hexdigest()
    return f'{name} · #{suffix}'


class _UnicodeString(C.Structure):
    _fields_ = [('length', W.USHORT), ('capacity', W.USHORT), ('data', C.c_void_p)]


class _Windows:
    """Limited query access only. No shell process, WMI query or memory scan."""
    def __init__(self):
        kernel = C.WinDLL('kernel32', use_last_error=True)
        shell = C.WinDLL('shell32', use_last_error=True)
        ntdll = C.WinDLL('ntdll')
        self.open = kernel.OpenProcess
        self.open.argtypes = [W.DWORD, W.BOOL, W.DWORD]
        self.open.restype = W.HANDLE
        self.close = kernel.CloseHandle
        self.close.argtypes = [W.HANDLE]
        self.close.restype = W.BOOL
        self.image = kernel.QueryFullProcessImageNameW
        self.image.argtypes = [W.HANDLE, W.DWORD, W.LPWSTR, C.POINTER(W.DWORD)]
        self.image.restype = W.BOOL
        self.times = kernel.GetProcessTimes
        self.times.argtypes = [W.HANDLE] + [C.POINTER(W.FILETIME)] * 4
        self.times.restype = W.BOOL
        self.query = ntdll.NtQueryInformationProcess
        self.query.argtypes = [W.HANDLE, W.ULONG, C.c_void_p, W.ULONG, C.POINTER(W.ULONG)]
        self.query.restype = W.LONG
        self.split = shell.CommandLineToArgvW
        self.split.argtypes = [W.LPCWSTR, C.POINTER(C.c_int)]
        self.split.restype = C.POINTER(W.LPWSTR)
        self.free = kernel.LocalFree
        self.free.argtypes = [C.c_void_p]
        self.free.restype = C.c_void_p

    def _arguments(self, handle) -> _Options:
        # ProcessCommandLineInformation returns a UNICODE_STRING in our own buffer.
        size = W.ULONG()
        self.query(handle, 60, None, 0, C.byref(size))
        if not C.sizeof(_UnicodeString) <= size.value <= 131072:
            return _Options()
        buf = C.create_string_buffer(size.value)
        if self.query(handle, 60, buf, size.value, None) < 0:
            return _Options()
        string = _UnicodeString.from_buffer(buf)
        ptr, n = string.data, string.length
        if not ptr or not n or n % 2 or ptr < C.addressof(buf) or ptr+n > C.addressof(buf)+len(buf):
            return _Options()
        count = C.c_int()
        argv = self.split(C.wstring_at(ptr, n // C.sizeof(C.c_wchar)), C.byref(count))
        if not argv:
            return _Options()
        try:
            return _options(argv[1:count.value])
        finally:
            self.free(argv)

    def created(self, handle) -> int:
        stamps = [W.FILETIME() for _ in range(4)]
        if self.times(handle, *map(C.byref, stamps)):
            return (stamps[0].dwHighDateTime << 32) | stamps[0].dwLowDateTime
        return 0

    def inspect(self, handle, exe):
        size = W.DWORD(32768)
        buf = C.create_unicode_buffer(size.value)
        if not self.image(handle, 0, buf, C.byref(size)):
            return None, 0
        if ntpath.basename(buf.value).casefold() != exe.casefold():
            return None, 0
        opts = self._arguments(handle)
        basic = (C.c_size_t * 6)()
        if opts.child and self.query(handle, 0, basic, C.sizeof(basic), None) >= 0:
            return opts, basic[5]  # InheritedFromUniqueProcessId
        return opts, 0


class BrowserProfiles:
    """Resolve known browser PIDs only. Fall back to the original image on failure."""
    def __init__(self):
        self._win = None
        self._cache = {}

    def label(self, pid: int, exe: str) -> str:
        if not is_browser(exe) or not pid:
            return exe
        try:
            if self._win is None:
                self._win = _Windows()
            return self._resolve(pid, exe)
        except (OSError, AttributeError, ValueError, OverflowError, C.ArgumentError):
            return exe

    def _resolve(self, pid: int, exe: str) -> str:
        now = time.monotonic()
        key = pid, exe.casefold()
        win = self._win
        chain = []
        born = previous = 0
        for depth in range(4):
            handle = win.open(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
            if not handle:
                break
            try:
                created = win.created(handle)
                if not created or (previous and created > previous):
                    break  # Parent PID was reused.
                if depth == 0:
                    born = created
                    cached = self._cache.get(key)
                    if cached and cached[0] == born and now < cached[1]:
                        return cached[2]
                previous = created
                opts, pid = win.inspect(handle, exe)
            finally:
                win.close(handle)
            if opts is None:
                break
            chain.append(opts)
            if not pid:
                break
        label = _make_label(exe, chain)
        if born:
            if len(self._cache) >= 128:
                self._cache.clear()
            self._cache[key] = (born, now+30, label)
        return label
