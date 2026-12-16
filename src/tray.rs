//! Native shell notification icon and the single-instance handoff.
use crate::i18n::tr;
use std::{
    fs::File,
    io,
    mem::{size_of, zeroed},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{ERROR_LOCK_VIOLATION, HWND, LPARAM, POINT, WAIT_OBJECT_0, WPARAM},
        Security::Cryptography::{
            BCryptCloseAlgorithmProvider, BCryptHash, BCryptOpenAlgorithmProvider,
            BCRYPT_SHA256_ALGORITHM,
        },
        Storage::FileSystem::LockFile,
        System::Threading::{CreateEventW, SetEvent, WaitForSingleObject},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
};

pub struct Instance {
    _lock: File,
    event: OwnedHandle,
}

impl Instance {
    pub fn requested(&self) -> bool {
        unsafe { WaitForSingleObject(self.event.as_raw_handle(), 0) == WAIT_OBJECT_0 }
    }
}

// Match the Python version's Local\ClashMeter-<first 24 SHA256 digits>.
fn event_name(dir: &Path) -> Result<Vec<u16>, String> {
    let path = dir.canonicalize().map_err(|e| {
        let reason = tr("Could not resolve the data folder.", "无法定位数据目录。");
        format!("{reason} {e}")
    })?;
    let raw = path.to_string_lossy();
    let path = if let Some(tail) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{tail}")
    } else {
        raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_owned()
    };
    let key = path.to_lowercase();
    let mut hash = [0u8; 32];
    unsafe {
        let mut provider = null_mut();
        if BCryptOpenAlgorithmProvider(&mut provider, BCRYPT_SHA256_ALGORITHM, null(), 0) < 0 {
            return Err(tr("Could not initialize SHA-256.", "无法初始化 SHA-256。").into());
        }
        let result = BCryptHash(
            provider,
            null(),
            0,
            key.as_ptr(),
            key.len() as u32,
            hash.as_mut_ptr(),
            hash.len() as u32,
        );
        BCryptCloseAlgorithmProvider(provider, 0);
        if result < 0 {
            return Err(tr(
                "Could not create the window activation ID.",
                "无法创建窗口唤醒标识。",
            )
            .into());
        }
    }
    let suffix: String = hash[..12]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(format!("Local\\ClashMeter-{suffix}\0")
        .encode_utf16()
        .collect())
}

pub fn acquire(dir: &Path) -> Result<Option<Instance>, String> {
    std::fs::create_dir_all(dir).map_err(|e| {
        let reason = tr("Could not create the data folder.", "无法创建数据目录。");
        format!("{reason} {e}")
    })?;
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("traffic.lock"))
        .map_err(|e| {
            let reason = tr("Could not open the lock file.", "无法打开锁文件。");
            format!("{reason} {e}")
        })?;
    let name = event_name(dir)?;
    // Both contenders open the same auto-reset event before taking the lock,
    // so a very fast second launch is not lost during window creation.
    let raw = unsafe { CreateEventW(null(), 0, 0, name.as_ptr()) };
    if raw.is_null() {
        let err = io::Error::last_os_error();
        let reason = tr(
            "Could not create the window activation event.",
            "无法创建唤醒事件。",
        );
        return Err(format!("{reason} {err}"));
    }
    let event = unsafe { OwnedHandle::from_raw_handle(raw) };
    // Python opens this file in append mode, then locks one byte at EOF.
    let offset = file
        .metadata()
        .map_err(|e| {
            let reason = tr("Could not read the lock file size.", "无法读取锁文件大小。");
            format!("{reason} {e}")
        })?
        .len();
    if unsafe {
        LockFile(
            file.as_raw_handle(),
            offset as u32,
            (offset >> 32) as u32,
            1,
            0,
        )
    } != 0
    {
        return Ok(Some(Instance { _lock: file, event }));
    }
    let err = io::Error::last_os_error();
    if err.raw_os_error() != Some(ERROR_LOCK_VIOLATION as i32) {
        let reason = tr("Could not lock the data folder.", "无法锁定数据目录。");
        return Err(format!("{reason} {err}"));
    }
    if unsafe { SetEvent(event.as_raw_handle()) } == 0 {
        let err = io::Error::last_os_error();
        let reason = tr(
            "Could not show the running ClashMeter window.",
            "无法唤醒已运行的窗口。",
        );
        return Err(format!("{reason} {err}"));
    }
    Ok(None)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Show,
    Settings,
    Quit,
}

const CALLBACK: u32 = WM_APP + 0x4d0;
const POPUP: u32 = CALLBACK + 1;
const COMMAND: u32 = CALLBACK + 2;
const REINSTALL: u32 = CALLBACK + 3;
const STATUS: u32 = CALLBACK + 4;
const RETRY: usize = 0x4d45;
const ICON_PROP: *const u16 = w!("ClashMeter.TrayIcon");

pub struct Tray {
    hwnd: HWND,
    taskbar_created: u32,
    version: usize,
    last_show: Option<Instant>,
}

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut d: NOTIFYICONDATAW = unsafe { zeroed() };
    d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = hwnd;
    d.uID = 1;
    d
}

// 0 means unavailable, 1 is the legacy callback protocol, 4 is Vista+.
fn install(hwnd: HWND, icon: HICON) -> usize {
    let mut d = data(hwnd);
    d.hIcon = icon;
    d.uCallbackMessage = CALLBACK;
    d.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE | NIF_SHOWTIP;
    let mut tip = [0u16; 128];
    for (out, ch) in tip.iter_mut().zip("ClashMeter".encode_utf16()) {
        *out = ch;
    }
    d.szTip = tip;
    unsafe {
        if Shell_NotifyIconW(NIM_ADD, &d) == 0 && Shell_NotifyIconW(NIM_MODIFY, &d) == 0 {
            SetTimer(hwnd, RETRY, 2000, None);
            return 0;
        }
        KillTimer(hwnd, RETRY);
        d.Anonymous.uVersion = 4;
        if Shell_NotifyIconW(NIM_SETVERSION, &d) != 0 {
            4
        } else {
            1
        }
    }
}

impl Tray {
    /// The window owns the icon handle and must keep it alive until Tray drops.
    pub fn new(hwnd: HWND, icon: HICON) -> Self {
        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let version = if !icon.is_null() && unsafe { SetPropW(hwnd, ICON_PROP, icon) } != 0 {
            install(hwnd, icon)
        } else {
            0
        };
        Self {
            hwnd,
            taskbar_created,
            version,
            last_show: None,
        }
    }

    pub fn active(&self) -> bool {
        self.version != 0
    }

    pub fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<Action> {
        if (self.taskbar_created != 0 && msg == self.taskbar_created)
            || (msg == WM_TIMER && wp == RETRY)
        {
            self.version = 0;
            unsafe {
                PostMessageW(self.hwnd, REINSTALL, 0, 0);
            }
        } else if msg == STATUS {
            self.version = wp;
        } else if msg == COMMAND {
            return match wp {
                1 => Some(Action::Show),
                2 => Some(Action::Settings),
                3 => Some(Action::Quit),
                _ => None,
            };
        } else if msg == CALLBACK {
            let event = (lp & 0xffff) as u32;
            let context = if self.version == 4 {
                WM_CONTEXTMENU
            } else {
                WM_RBUTTONUP
            };
            if event == context {
                unsafe {
                    PostMessageW(self.hwnd, POPUP, 0, 0);
                }
            } else if matches!(event, WM_LBUTTONUP | WM_LBUTTONDBLCLK | 0x400 | 0x401) {
                // Windows may send both the mouse event and NIN_(KEY)SELECT.
                if self
                    .last_show
                    .is_none_or(|last| last.elapsed() >= Duration::from_millis(300))
                {
                    self.last_show = Some(Instant::now());
                    return Some(Action::Show);
                }
            }
        }
        None
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            KillTimer(self.hwnd, RETRY);
            RemovePropW(self.hwnd, ICON_PROP);
            Shell_NotifyIconW(NIM_DELETE, &data(self.hwnd));
        }
    }
}

/// Call before borrowing the window's mutable state. TrackPopupMenu runs a
/// nested message loop; only OS handles, never a Rust reference, cross it.
pub fn dispatch_popup(hwnd: HWND, msg: u32) -> bool {
    if msg != POPUP && msg != REINSTALL {
        return false;
    }
    unsafe {
        let icon = GetPropW(hwnd, ICON_PROP);
        if icon.is_null() {
            return true;
        }
        if msg == REINSTALL {
            let version = install(hwnd, icon);
            PostMessageW(hwnd, STATUS, version, 0);
            return true;
        }
        let menu = CreatePopupMenu();
        if menu.is_null() {
            PostMessageW(hwnd, COMMAND, 1, 0);
            return true;
        }
        let item = |id, label: &str| {
            let text: Vec<u16> = label.encode_utf16().chain([0]).collect();
            AppendMenuW(menu, MF_STRING, id, text.as_ptr());
        };
        item(1, tr("Show window", "显示窗口"));
        item(2, tr("Settings", "设置"));
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        item(3, tr("Exit", "退出"));
        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        SetForegroundWindow(hwnd);
        let result = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
        if !GetPropW(hwnd, ICON_PROP).is_null() {
            PostMessageW(hwnd, WM_NULL, 0, 0);
            if (1..=3).contains(&result) {
                PostMessageW(hwnd, COMMAND, result as usize, 0);
            } else {
                Shell_NotifyIconW(NIM_SETFOCUS, &data(hwnd));
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_launch_signals_exactly_once_and_releases_the_lock() {
        let dir = std::env::temp_dir().join(format!("ClashMeter-lock-test-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let first = acquire(&dir).unwrap().unwrap();
        assert!(!first.requested());
        assert!(acquire(&dir).unwrap().is_none());
        assert!(first.requested());
        assert!(!first.requested());
        drop(first);
        assert!(acquire(&dir).unwrap().is_some());
        std::fs::remove_file(dir.join("traffic.lock")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn decode_v4_callback_and_menu_commands_without_opening_a_window() {
        let mut tray = std::mem::ManuallyDrop::new(Tray {
            hwnd: null_mut(),
            taskbar_created: 0,
            version: 4,
            last_show: None,
        });
        assert!(tray.active());
        let click = (1 << 16) | WM_LBUTTONUP as LPARAM;
        assert_eq!(tray.handle(CALLBACK, 0, click), Some(Action::Show));
        assert_eq!(tray.handle(CALLBACK, 0, 0x400), None);
        assert_eq!(tray.handle(COMMAND, 1, 0), Some(Action::Show));
        assert_eq!(tray.handle(COMMAND, 2, 0), Some(Action::Settings));
        assert_eq!(tray.handle(COMMAND, 3, 0), Some(Action::Quit));
        assert_eq!(tray.handle(COMMAND, 4, 0), None);
    }
}
