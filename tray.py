"""Native Windows notification icon. All Tk operations stay on the main thread."""

import ctypes as C
from ctypes import wintypes as W
import os
from pathlib import Path
import queue
import threading
import time


WM_DESTROY, WM_CLOSE, WM_CANCELMODE = 0x02, 0x10, 0x1F
WM_CONTEXTMENU, WM_TIMER = 0x7B, 0x113
WM_LBUTTONUP, WM_LBUTTONDBLCLK, WM_RBUTTONUP = 0x202, 0x203, 0x205
NIN_SELECT, NIN_KEYSELECT = 0x400, 0x401
WM_TRAY = 0x8001
NIM_ADD, NIM_MODIFY, NIM_DELETE, NIM_SETFOCUS, NIM_SETVERSION = range(5)


if os.name == 'nt':
    _window_proc = C.WINFUNCTYPE(W.LPARAM, W.HWND, W.UINT, W.WPARAM, W.LPARAM)

    class _WindowClass(C.Structure):
        _fields_ = [
            ('style', W.UINT), ('lpfnWndProc', _window_proc),
            ('cbClsExtra', C.c_int), ('cbWndExtra', C.c_int),
            ('hInstance', W.HINSTANCE), ('hIcon', W.HICON), ('hCursor', W.HANDLE),
            ('hbrBackground', W.HBRUSH), ('lpszMenuName', W.LPCWSTR),
            ('lpszClassName', W.LPCWSTR),
        ]

    class _IconData(C.Structure):
        _fields_ = [
            ('cbSize', W.DWORD), ('hWnd', W.HWND), ('uID', W.UINT),
            ('uFlags', W.UINT), ('uCallbackMessage', W.UINT), ('hIcon', W.HICON),
            ('szTip', W.WCHAR * 128), ('dwState', W.DWORD), ('dwStateMask', W.DWORD),
            ('szInfo', W.WCHAR * 256), ('uVersion', W.UINT),
            ('szInfoTitle', W.WCHAR * 64), ('dwInfoFlags', W.DWORD),
            ('guidItem', W.DWORD * 4), ('hBalloonIcon', W.HICON),
        ]

    def _bind(dll, name, result, *args):
        fn = getattr(dll, name)
        fn.restype, fn.argtypes = result, args
        return fn

    _user = C.WinDLL('user32', use_last_error=True)
    _module = _bind(C.WinDLL('kernel32'), 'GetModuleHandleW', W.HINSTANCE, W.LPCWSTR)
    _notify = _bind(C.WinDLL('shell32'), 'Shell_NotifyIconW', W.BOOL, W.DWORD, C.POINTER(_IconData))
    _register_message = _bind(_user, 'RegisterWindowMessageW', W.UINT, W.LPCWSTR)
    _register_class = _bind(_user, 'RegisterClassW', W.ATOM, C.POINTER(_WindowClass))
    _unregister_class = _bind(_user, 'UnregisterClassW', W.BOOL, W.LPCWSTR, W.HINSTANCE)
    _create = _bind(_user, 'CreateWindowExW', W.HWND, W.DWORD, W.LPCWSTR, W.LPCWSTR,
                    W.DWORD, C.c_int, C.c_int, C.c_int, C.c_int, W.HWND, W.HMENU,
                    W.HINSTANCE, W.LPVOID)
    _destroy = _bind(_user, 'DestroyWindow', W.BOOL, W.HWND)
    _default = _bind(_user, 'DefWindowProcW', W.LPARAM, W.HWND, W.UINT, W.WPARAM, W.LPARAM)
    _get = _bind(_user, 'GetMessageW', C.c_int, C.POINTER(W.MSG), W.HWND, W.UINT, W.UINT)
    _dispatch = _bind(_user, 'DispatchMessageW', W.LPARAM, C.POINTER(W.MSG))
    _post = _bind(_user, 'PostMessageW', W.BOOL, W.HWND, W.UINT, W.WPARAM, W.LPARAM)
    _quit = _bind(_user, 'PostQuitMessage', None, C.c_int)
    _set_timer = _bind(_user, 'SetTimer', C.c_size_t, W.HWND, C.c_size_t, W.UINT, W.LPVOID)
    _kill_timer = _bind(_user, 'KillTimer', W.BOOL, W.HWND, C.c_size_t)
    _metric = _bind(_user, 'GetSystemMetrics', C.c_int, C.c_int)
    _load = _bind(_user, 'LoadImageW', W.HANDLE, W.HINSTANCE, W.LPCWSTR,
                  W.UINT, C.c_int, C.c_int, W.UINT)
    _free = _bind(_user, 'DestroyIcon', W.BOOL, W.HICON)
    _new_menu = _bind(_user, 'CreatePopupMenu', W.HMENU)
    _append = _bind(_user, 'AppendMenuW', W.BOOL, W.HMENU, W.UINT, C.c_size_t, W.LPCWSTR)
    _display = _bind(_user, 'TrackPopupMenu', W.UINT, W.HMENU, W.UINT,
                     C.c_int, C.c_int, C.c_int, W.HWND, W.LPVOID)
    _free_menu = _bind(_user, 'DestroyMenu', W.BOOL, W.HMENU)
    _cursor = _bind(_user, 'GetCursorPos', W.BOOL, C.POINTER(W.POINT))
    _foreground = _bind(_user, 'SetForegroundWindow', W.BOOL, W.HWND)


class Tray:
    """Start from Tk, poll events for show/settings/quit, and stop before exit."""

    def __init__(self, icon_path, tooltip='Clash 流量统计'):
        self.path = str(Path(icon_path).resolve())
        self.tooltip = tooltip[:63]
        self.events = queue.Queue()
        self._thread = None
        self._ready = threading.Event()
        self._halt = threading.Event()
        self._installed = False
        self._hwnd = None
        self._last_show = 0
        self._modern = False

    @property
    def active(self):
        return bool(self._installed and self._thread and self._thread.is_alive())

    def start(self):
        if os.name != 'nt' or not os.path.isfile(self.path):
            return False
        if self._thread and self._thread.is_alive():
            return self.active
        self._ready.clear()
        self._halt.clear()
        self._thread = threading.Thread(target=self._run, name='WindowsTray', daemon=True)
        self._thread.start()
        if self._ready.wait(3) and self.active:
            return True
        self.stop()
        return False

    def stop(self):
        self._halt.set()
        hwnd = self._hwnd
        if hwnd:
            _post(hwnd, WM_CANCELMODE, 0, 0)
            _post(hwnd, WM_CLOSE, 0, 0)
        if self._thread and self._thread is not threading.current_thread():
            self._thread.join(timeout=2)

    def _install(self):
        data = C.byref(self._data)
        self._installed = bool(_notify(NIM_ADD, data) or _notify(NIM_MODIFY, data))
        if self._installed:
            self._data.uVersion = 4
            self._modern = bool(_notify(NIM_SETVERSION, data))
        return self._installed

    def _send(self, action):
        if self._halt.is_set():
            return
        if action == 'show':
            now = time.monotonic()
            if now - self._last_show < .35:
                return
            self._last_show = now
        self.events.put(action)

    def _popup(self, hwnd):
        point = W.POINT()
        _cursor(C.byref(point))
        menu = _new_menu()
        if not menu:
            self._send('show')
            return
        try:
            _append(menu, 0, 1, '显示窗口')
            _append(menu, 0, 2, '设置')
            _append(menu, 0x800, 0, None)  # MF_SEPARATOR
            _append(menu, 0, 3, '退出')
            _foreground(hwnd)
            # Return the menu ID directly. Do not synthesize WM_COMMAND.
            choice = _display(menu, 0x100 | 0x80 | 2, point.x, point.y, 0, hwnd, None)
            _post(hwnd, 0, 0, 0)  # WM_NULL lets the taskbar dismiss the menu.
            if choice in (1, 2, 3):
                self._send({1:'show', 2:'settings', 3:'quit'}[choice])
            else:
                _notify(NIM_SETFOCUS, C.byref(self._data))
        finally:
            _free_menu(menu)

    def _handle(self, hwnd, msg, wp, lp):
        if msg == WM_TRAY:
            event = lp & 0xFFFF
            if event in (WM_LBUTTONUP, WM_LBUTTONDBLCLK, NIN_SELECT, NIN_KEYSELECT):
                self._send('show')
            elif event == (WM_CONTEXTMENU if self._modern else WM_RBUTTONUP):
                self._popup(hwnd)
            return 0
        if (self._taskbar and msg == self._taskbar) or (msg == WM_TIMER and wp == 1):
            if self._install():
                _kill_timer(hwnd, 1)
            else:
                _set_timer(hwnd, 1, 2000, None)
            return 0
        if msg == WM_CLOSE:
            _quit(0)
            return 0
        return _default(hwnd, msg, wp, lp)

    def _run(self):
        module = _module(None)
        name = f'ClashTrafficTray-{os.getpid()}-{id(self)}'
        self._taskbar = _register_message('TaskbarCreated')
        # Keep the callback alive until after the class is unregistered.
        wc = _WindowClass(lpfnWndProc=_window_proc(self._handle),
                          hInstance=module, lpszClassName=name)
        icon = None
        registered = False
        try:
            # IMAGE_ICON, SM_CXSMICON/SM_CYSMICON, LR_LOADFROMFILE
            icon = _load(None, self.path, 1, _metric(49), _metric(50), 0x10)
            if not icon:
                return
            registered = bool(_register_class(C.byref(wc)))
            if not registered:
                return
            # Hidden top-level windows receive Explorer's TaskbarCreated
            # broadcast. Message-only HWNDs do not.
            hwnd = _create(0x80, name, '', 0, 0, 0, 0, 0, None, None, module, None)
            self._hwnd = hwnd
            if not hwnd or self._halt.is_set():
                return
            self._data = _IconData(cbSize=C.sizeof(_IconData), hWnd=hwnd, uID=1,
                                  uFlags=1|2|4|0x80, uCallbackMessage=WM_TRAY,
                                  hIcon=icon, szTip=self.tooltip)
            if not self._install():
                return
            self._ready.set()
            msg = W.MSG()
            while not self._halt.is_set() and _get(C.byref(msg), None, 0, 0) > 0:
                _dispatch(C.byref(msg))
        finally:
            hwnd, self._hwnd = self._hwnd, None
            if hwnd:
                if self._installed:
                    _notify(NIM_DELETE, C.byref(self._data))
                self._installed = False
                _destroy(hwnd)
            if registered:
                _unregister_class(name, module)
            if icon:
                _free(icon)
            self._ready.set()
