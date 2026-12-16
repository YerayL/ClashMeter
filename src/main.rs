#![windows_subsystem = "windows"]
#![allow(non_snake_case)]

mod aliases;
mod calendar;
mod capture;
mod i18n;
mod icons;
mod paint;
mod pipe;
mod pipe_http;
mod profiles;
mod report;
mod rule_editor;
mod services;
mod storage;
mod tray;

use capture::{Client, Status};
use i18n::{tr, Language};
use paint::{scale, units, Fonts, Layout, LIST, STEP};
use report::{Panel, Report, View, PERIODS};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    mem::zeroed,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use storage::{Book, Settings};
use tray::{Action, Instance, Tray};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::{InvalidateRect, ScreenToClient},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{EM_SETCUEBANNER, EM_SETSEL, WM_MOUSELEAVE},
            HiDpi::*,
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
};

/// Outbound class, application, destination and source device, in that order.
pub type Rows = BTreeMap<(String, String, String, String), [u64; 2]>;
type Frame = Result<capture::Sample, capture::Failure>;
const MENU: u32 = WM_APP + 50;
const SHOW: u32 = WM_APP + 51;
const EXIT: u32 = WM_APP + 52;
const RESIZE: u32 = WM_APP + 53;
const CLEAR: u32 = WM_APP + 54;
const SEARCH: u32 = WM_APP + 55;
const RENAME: u32 = WM_APP + 56;
const EDIT_RULES: u32 = WM_APP + 57;
const SETTINGS: usize = 1;
const DATES: usize = 2;
const SOURCES: usize = 3;
const PICK_DATE: usize = 100 + PERIODS.len();
const SET_ENGLISH: usize = 9;
const SET_CHINESE: usize = 10;
const SET_AUTO: usize = 11;
const SET_VERGE: usize = 12;
const SET_FLCLASH: usize = 13;
const TIMER: usize = 7;

thread_local! {static APP:RefCell<Option<App>>=const{RefCell::new(None)};}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn post(hwnd: HWND, msg: u32, id: usize) {
    unsafe {
        PostMessageW(hwnd, msg, id, 0);
    }
}
fn alert(hwnd: HWND, s: &str) {
    unsafe {
        MessageBoxW(
            hwnd,
            wide(s).as_ptr(),
            w!("ClashMeter"),
            MB_OK | MB_ICONERROR,
        );
    }
}

fn sampler(client: Client) -> mpsc::Receiver<Frame> {
    let (tx, rx) = mpsc::sync_channel(8);
    thread::spawn(move || {
        let mut cap = capture::Capture::new(client);
        loop {
            let start = Instant::now();
            let result = cap.poll();
            let delay = Duration::from_millis(match &result {
                Ok(s) if s.status == Status::FlStats => 1500,
                Ok(_) => 500,
                Err(_) => 3000,
            });
            if tx.send(result).is_err() {
                break;
            }
            thread::sleep(delay.saturating_sub(start.elapsed()));
        }
    });
    rx
}

enum HistoryError {
    Read,
    Write,
}

struct App {
    hwnd: HWND,
    edit: HWND,
    pending_host: Option<String>,
    layout: Layout,
    dpi: i32,
    fonts: Fonts,
    instance: Instance,
    tray: Tray,
    dir: PathBuf,
    prefs: Settings,
    book: Book,
    rx: mpsc::Receiver<Frame>,
    last_save: Instant,
    status: Option<Result<Status, capture::Failure>>,
    error: Option<HistoryError>,
    period: String,
    view: View,
    report: Report,
    offset: [usize; 2],
    dragging: Option<(usize, i32)>,
    hover: Option<paint::Hover>,
    dirty: bool,
}

impl App {
    fn status_label(&self) -> String {
        match self.error {
            Some(HistoryError::Read) => {
                return tr("Cannot read history", "无法读取历史记录").into()
            }
            Some(HistoryError::Write) => {
                return tr("Cannot save history", "历史记录写入失败").into()
            }
            None => (),
        }
        match self.status {
            None => tr("Connecting…", "正在连接").into(),
            Some(Err(e)) => e.label(),
            Some(Ok(Status::FlStats)) => tr("FlClash · Stats", "FlClash · 本地统计").into(),
            Some(Ok(Status::FlLive(count))) => {
                if self.layout.w < 980 {
                    format!("FlClash · {count}")
                } else {
                    format!("FlClash · {count} {}", tr("active", "条活动连接"))
                }
            }
            Some(Ok(Status::Verge(count))) => {
                let en = if self.layout.w < 980 {
                    "active"
                } else if count == 1 {
                    "active connection"
                } else {
                    "active connections"
                };
                format!("{count} {}", tr(en, "条活动连接"))
            }
        }
    }
    fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd) != 0 && IsIconic(self.hwnd) == 0 }
    }
    fn redraw(&self) {
        unsafe {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }
    fn clamp(&mut self) {
        for (i, n) in [self.report.apps.len(), self.report.hosts.len()]
            .into_iter()
            .enumerate()
        {
            self.offset[i] = self.offset[i].min(n.saturating_sub(self.layout.pagesize));
        }
    }
    fn render(&mut self) {
        match self.book.get(&self.period) {
            Ok(rows) => {
                self.report = self.view.report(&rows);
                self.clamp();
                self.dirty = false;
            }
            Err(_) => self.error = Some(HistoryError::Read),
        }
        self.redraw();
    }
    fn reset(&mut self) {
        self.offset = [0, 0];
        self.view.selected = None;
        self.render();
    }
    fn change_scope(&mut self) {
        self.offset = [0, 0];
        if self.view.panel != Panel::Devices {
            self.view.selected = None;
        }
        self.render();
    }
    fn resize(&mut self) {
        let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96) as i32;
        if self.dpi != dpi {
            self.fonts = Fonts::new(dpi);
            self.dpi = dpi;
        }
        self.layout = Layout::new(self.hwnd, dpi);
        let (l, r) = self.layout.edit();
        unsafe {
            let cue = tr(
                if r - l < 166 {
                    "Search"
                } else {
                    "Search  (Ctrl+F)"
                },
                "搜索  (Ctrl+F)",
            );
            SendMessageW(self.edit, EM_SETCUEBANNER, 1, wide(cue).as_ptr() as isize);
            SendMessageW(self.edit, WM_SETFONT, self.fonts.0[6] as usize, 1);
            MoveWindow(
                self.edit,
                scale(l + 33, dpi),
                scale(24, dpi),
                scale(r - l - 61, dpi),
                scale(21, dpi),
                1,
            );
        }
        self.clamp();
        self.redraw();
    }
    fn tick(&mut self) {
        if self.instance.requested() {
            post(self.hwnd, SHOW, 0);
        }
        while let Ok(frame) = self.rx.try_recv() {
            let local_only = match &frame {
                Ok(s) => s.status == Status::FlStats,
                Err(e) => matches!(
                    e,
                    capture::Failure::FlDisabled
                        | capture::Failure::FlDatabase
                        | capture::Failure::FlNoController
                        | capture::Failure::FlOffline
                ),
            };
            if self.view.local_only != local_only {
                self.view.set_local_only(local_only);
                self.offset = [0, 0];
            }
            if local_only && self.period == PERIODS[1] {
                self.period = PERIODS[0].into();
                self.view.selected = None;
                self.offset = [0, 0];
                self.dirty = true;
            }
            match frame {
                Ok(s) => {
                    self.dirty |= self.status != Some(Ok(s.status))
                        || self.period == PERIODS[1]
                        || !s.delta.is_empty()
                        || s.change != [0, 0];
                    self.status = Some(Ok(s.status));
                    self.book.accept(s.live, s.delta, s.change);
                }
                Err(e) => {
                    self.dirty |= self.status != Some(Err(e));
                    self.status = Some(Err(e));
                    self.book.accept(Rows::new(), Rows::new(), [0, 0]);
                }
            }
        }
        if self.last_save.elapsed() >= Duration::from_secs(10) {
            self.dirty = true;
            self.error = self.book.flush().err().map(|_| HistoryError::Write);
            self.last_save = Instant::now();
        }
        if self.dirty && self.visible() {
            self.render();
        }
    }
    fn wheel(&mut self, x: i32, amount: i32) {
        let i = usize::from(x >= self.layout.mid);
        self.offset[i] = self.offset[i].saturating_add_signed(-3 * amount.signum() as isize);
        self.clamp();
        self.redraw();
    }
    fn drag(&mut self, y: i32) {
        let Some((i, grab)) = self.dragging else {
            return;
        };
        let n = [self.report.apps.len(), self.report.hosts.len()][i];
        if let Some((_, _, travel)) = self.layout.scrollbar(self.offset[i], n) {
            let pos = (y - LIST - 2 - grab).clamp(0, travel) as usize;
            self.offset[i] =
                (pos * (n - self.layout.pagesize) + travel as usize / 2) / travel as usize;
            self.redraw();
        }
    }
    fn pick(&mut self, index: usize, arrow: bool) {
        if self.view.local_only && self.view.panel == Panel::Devices {
            return;
        }
        if let Some(r) = self.report.apps.get(index) {
            if arrow && r.branch && r.open && !self.view.search.is_empty() {
                // Matches stay expanded while searching.
                self.view.selected = Some(r.key.clone());
            } else {
                self.view.select(r, arrow);
            }
            self.offset[1] = 0;
            self.render();
        }
    }
    fn selected_ip(&self) -> Option<&str> {
        self.view.selected.as_ref().and_then(report::remote_ip)
    }
    fn rename_selected(&self) {
        if self.selected_ip().is_some() {
            post(self.hwnd, RENAME, 0);
        }
    }
    fn click(&mut self, x: i32, y: i32) {
        let m = self.layout;
        if (LIST..m.h - 18).contains(&y) {
            for (i, end) in [m.mid - 6, m.w - 18].into_iter().enumerate() {
                let n = [self.report.apps.len(), self.report.hosts.len()][i];
                if (end - 11..=end).contains(&x) {
                    if let Some((top, len, _)) = m.scrollbar(self.offset[i], n) {
                        let grab = if (top..top + len).contains(&y) {
                            y - top
                        } else {
                            len / 2
                        };
                        self.dragging = Some((i, grab));
                        unsafe {
                            SetCapture(self.hwnd);
                        }
                        self.drag(y);
                        return;
                    }
                }
            }
        }
        let (l, r) = m.edit();
        if (13..55).contains(&y) && (l..r).contains(&x) {
            if x >= r - 32 {
                post(self.hwnd, CLEAR, 0);
            } else {
                unsafe {
                    SetFocus(self.edit);
                }
            }
            return;
        }
        unsafe {
            SetFocus(self.hwnd);
        }
        if (13..55).contains(&y) {
            for (i, panel) in paint::PANELS.iter().enumerate() {
                if paint::tab(i).contains(&x) && self.view.panel != *panel {
                    self.view.switch(*panel);
                    self.reset();
                    return;
                }
            }
            if m.settings().contains(&x) {
                post(self.hwnd, MENU, SETTINGS);
            }
            if m.dates().contains(&x) {
                post(self.hwnd, MENU, DATES);
            }
        } else if (65..157).contains(&y) {
            for i in 0..4 {
                let (l, r) = m.card(i);
                if (l..r).contains(&x) {
                    self.view.route = i;
                    self.change_scope();
                    break;
                }
            }
        } else if (170..218).contains(&y) && x < m.mid {
            match x {
                _ if (28..m.action().start).contains(&x)
                    && self.view.panel == Panel::Services
                    && !self.view.local_only =>
                {
                    post(self.hwnd, MENU, SOURCES);
                }
                _ if x >= m.action().end && x < m.mid - 6 => {
                    self.view.selected = None;
                    self.offset[1] = 0;
                    self.render();
                }
                _ if m.action().contains(&x) => {
                    if self.view.panel == Panel::Services {
                        post(self.hwnd, EDIT_RULES, 0);
                    } else {
                        self.rename_selected();
                    }
                }
                _ => (),
            }
        } else if (218..LIST).contains(&y) && x > m.mid {
            let cols = m.columns();
            for i in 0..5 {
                if (cols[i]..cols[i + 1]).contains(&x) {
                    self.view.asc = if self.view.sort == i {
                        !self.view.asc
                    } else {
                        i == 0
                    };
                    self.view.sort = i;
                    self.offset[1] = 0;
                    self.render();
                    break;
                }
            }
        } else if y >= LIST && y < LIST + STEP * m.pagesize as i32 && (18..m.mid - 6).contains(&x) {
            self.pick(self.offset[0] + ((y - LIST) / STEP) as usize, x < 52);
        }
    }
    fn key(&mut self, key: u16) {
        if key == VK_F2 {
            self.rename_selected();
            return;
        }
        if self.report.apps.is_empty() {
            return;
        }
        let current = self
            .report
            .apps
            .iter()
            .position(|a| self.view.selected.as_ref() == Some(&a.key));
        let mut i = current.unwrap_or(0);
        match key {
            VK_DOWN if current.is_some() => i = (i + 1).min(self.report.apps.len() - 1),
            VK_UP => i = i.saturating_sub(1),
            VK_LEFT if self.report.apps[i].key.1.is_some() => {
                while i > 0 && self.report.apps[i].key.1.is_some() {
                    i -= 1;
                }
            }
            VK_LEFT if self.report.apps[i].open => {
                self.pick(i, true);
                return;
            }
            VK_RIGHT if self.report.apps[i].open => i += 1,
            VK_DOWN | VK_RIGHT | VK_RETURN => (),
            _ => return,
        }
        self.pick(i, false);
        if i < self.offset[0] {
            self.offset[0] = i;
        } else if i >= self.offset[0] + self.layout.pagesize {
            self.offset[0] = i + 1 - self.layout.pagesize;
        }
    }
    fn choose(&mut self, command: usize) -> Result<(), String> {
        let mut prefs = self.prefs;
        match command {
            1 => prefs.split_profiles = !prefs.split_profiles,
            2 => prefs.close_to_tray = !prefs.close_to_tray,
            3 => prefs.start_hidden = !prefs.start_hidden,
            4 => return storage::set_startup(!storage::startup_enabled()),
            5 => {
                unsafe {
                    ShowWindow(self.hwnd, SW_HIDE);
                }
                return Ok(());
            }
            6 => {
                std::process::Command::new("explorer.exe")
                    .arg(&self.dir)
                    .spawn()
                    .map_err(|e| e.to_string())?;
                return Ok(());
            }
            7 => {
                post(self.hwnd, EXIT, 0);
                return Ok(());
            }
            8 => {
                post(self.hwnd, EDIT_RULES, 0);
                return Ok(());
            }
            SET_ENGLISH => prefs.language = Language::English,
            SET_CHINESE => prefs.language = Language::Chinese,
            SET_AUTO => prefs.client = Client::Auto,
            SET_VERGE => prefs.client = Client::Verge,
            SET_FLCLASH => prefs.client = Client::FlClash,
            _ => return Ok(()),
        }
        if prefs == self.prefs {
            return Ok(());
        }
        prefs.save(&self.dir)?;
        if prefs.client != self.prefs.client {
            // Drop the old receiver, including any in-flight snapshots. The new
            // sampler takes its own baseline and never replays the other core.
            self.rx = sampler(prefs.client);
            self.status = None;
            self.view.set_local_only(false);
            self.book.accept(Rows::new(), Rows::new(), [0, 0]);
            self.reset();
        }
        self.prefs = prefs;
        if matches!(command, SET_ENGLISH | SET_CHINESE) {
            prefs.language.apply();
            self.fonts = Fonts::new(self.dpi);
            self.hover = None;
            self.resize();
            self.render();
        }
        if command == 1 {
            self.view.split = prefs.split_profiles;
            self.view.opened.clear();
            self.reset();
        }
        Ok(())
    }
    fn event(&mut self, msg: u32, wp: usize, lp: isize) -> Option<isize> {
        if let Some(event) = self.tray.handle(msg, wp, lp) {
            match event {
                Action::Show => post(self.hwnd, SHOW, 0),
                Action::Settings => post(self.hwnd, SHOW, SETTINGS),
                Action::Quit => post(self.hwnd, EXIT, 0),
            }
            return Some(0);
        }
        let x = units(lp as i16 as i32, self.dpi);
        let y = units((lp >> 16) as i16 as i32, self.dpi);
        match msg {
            WM_PAINT => paint::draw(self, self.hwnd),
            WM_TIMER if wp == TIMER => self.tick(),
            WM_SIZE if wp != SIZE_MINIMIZED as usize => self.resize(),
            RESIZE => {
                self.resize();
                self.render();
            }
            WM_KEYDOWN => self.key(wp as u16),
            WM_MOUSEWHEEL => {
                let mut pt = POINT {
                    x: lp as i16 as i32,
                    y: (lp >> 16) as i16 as i32,
                };
                unsafe {
                    ScreenToClient(self.hwnd, &mut pt);
                }
                self.wheel(units(pt.x, self.dpi), (wp >> 16) as i16 as i32);
            }
            WM_LBUTTONDOWN => self.click(x, y),
            WM_RBUTTONUP
                if (self.layout.mid + 6..self.layout.w - 26).contains(&x)
                    && (LIST..LIST + STEP * self.layout.pagesize as i32).contains(&y) =>
            {
                let i = self.offset[1] + ((y - LIST) / STEP) as usize;
                if let Some((host, _)) = self.report.hosts.get(i) {
                    if services::domain(host).is_some() {
                        self.pending_host = Some(host.clone());
                        post(self.hwnd, EDIT_RULES, 0);
                    }
                }
            }
            WM_RBUTTONUP
                if self.view.panel == Panel::Devices
                    && x >= 18
                    && x < self.layout.mid - 6
                    && y >= LIST
                    && y < LIST + STEP * self.layout.pagesize as i32 =>
            {
                let i = self.offset[0] + ((y - LIST) / STEP) as usize;
                if self
                    .report
                    .apps
                    .get(i)
                    .is_some_and(|r| report::remote_ip(&r.key).is_some())
                {
                    self.pick(i, false);
                    self.rename_selected();
                }
            }
            WM_MOUSEMOVE if self.dragging.is_some() => self.drag(y),
            WM_MOUSEMOVE => {
                let next = self.layout.hover(x, y);
                if self.hover != next {
                    if self.hover.is_none() {
                        unsafe {
                            TrackMouseEvent(&mut TRACKMOUSEEVENT {
                                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: self.hwnd,
                                dwHoverTime: 0,
                            });
                        }
                    }
                    self.hover = next;
                    self.redraw();
                }
            }
            WM_MOUSELEAVE => {
                if self.hover.take().is_some() {
                    self.redraw();
                }
            }
            WM_CAPTURECHANGED => self.dragging = None,
            WM_LBUTTONUP if self.dragging.is_some() => {
                self.dragging = None;
                unsafe {
                    ReleaseCapture();
                }
            }
            WM_COMMAND if (wp >> 16) as u32 == EN_CHANGE => post(self.hwnd, SEARCH, 0),
            SEARCH => {
                let mut text = [0u16; 512];
                let n = unsafe { GetWindowTextW(self.edit, text.as_mut_ptr(), 512) };
                self.view.search = String::from_utf16_lossy(&text[..n.max(0) as usize]);
                self.reset();
            }
            WM_CLOSE => {
                if self.prefs.close_to_tray && self.tray.active() {
                    unsafe {
                        ShowWindow(self.hwnd, SW_HIDE);
                    }
                } else {
                    post(self.hwnd, EXIT, 0);
                }
            }
            WM_QUERYENDSESSION => {
                let _ = self.book.flush();
                return Some(1);
            }
            _ => return None,
        }
        Some(0)
    }
}

fn with_app<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(f))
}

// Native menus and modal dialogs pump messages. Never keep a mutable
// application borrow while tracking a menu, showing a dialog or exiting.
unsafe fn popup(hwnd: HWND, kind: usize) {
    let Some((prefs, m, dpi, tray, period, choices, filter)) = with_app(|a| {
        (
            a.prefs,
            a.layout,
            a.dpi,
            a.tray.active(),
            a.period.clone(),
            a.report.device_choices.clone(),
            a.view.device_filter.clone(),
        )
    }) else {
        return;
    };
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    let item = |id, txt: &str, checked: bool, enabled: bool| {
        let flags = if checked { MF_CHECKED } else { 0 } | if enabled { 0 } else { MF_GRAYED };
        AppendMenuW(menu, flags, id, wide(txt).as_ptr());
    };
    let separator = || {
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
    };
    if kind == SETTINGS {
        let languages = CreatePopupMenu();
        if !languages.is_null() {
            // Each language keeps its own name, even when the other is active.
            for (id, lang, name) in [
                (SET_ENGLISH, Language::English, "English"),
                (SET_CHINESE, Language::Chinese, "简体中文"),
            ] {
                let flags = if prefs.language == lang {
                    MF_CHECKED
                } else {
                    MF_STRING
                };
                AppendMenuW(languages, flags, id, wide(name).as_ptr());
            }
            if AppendMenuW(
                menu,
                MF_POPUP,
                languages as usize,
                wide(tr("Language", "语言")).as_ptr(),
            ) == 0
            {
                DestroyMenu(languages);
            }
        }
        let clients = CreatePopupMenu();
        if !clients.is_null() {
            for (id, client, name) in [
                (SET_AUTO, Client::Auto, tr("Auto-detect", "自动识别")),
                (SET_VERGE, Client::Verge, "Clash Verge Rev"),
                (SET_FLCLASH, Client::FlClash, "FlClash"),
            ] {
                let flags = if prefs.client == client {
                    MF_CHECKED
                } else {
                    MF_STRING
                };
                AppendMenuW(clients, flags, id, wide(name).as_ptr());
            }
            if AppendMenuW(
                menu,
                MF_POPUP,
                clients as usize,
                wide(tr("Proxy client", "代理客户端")).as_ptr(),
            ) == 0
            {
                DestroyMenu(clients);
            }
        }
        item(8, tr("Service rules…", "服务规则…"), false, true);
        item(
            1,
            tr("Show browser profiles separately", "分开显示浏览器独立目录"),
            prefs.split_profiles,
            true,
        );
        separator();
        item(
            4,
            tr("Start at sign-in", "开机自启"),
            storage::startup_enabled(),
            true,
        );
        item(
            3,
            tr("Start in tray", "启动时隐藏到托盘"),
            prefs.start_hidden,
            tray,
        );
        item(
            2,
            tr("Minimize to tray on close", "关闭窗口时隐藏到托盘"),
            prefs.close_to_tray,
            tray,
        );
        separator();
        item(5, tr("Hide to tray", "隐藏到托盘"), false, tray);
        item(6, tr("Open data folder", "打开数据目录"), false, true);
        separator();
        item(7, tr("Exit", "退出"), false, true);
    } else if kind == SOURCES {
        // A live refresh may reorder devices while the native menu is open.
        // Resolve the command against this menu's snapshot, never the new report.
        for (i, (key, name)) in choices.iter().enumerate() {
            if i == 1 {
                separator();
            }
            item(100 + i, &name.replace('&', "&&"), *key == filter, true);
        }
    } else {
        let stats_only = with_app(|a| a.view.local_only).unwrap_or(false);
        for (i, &d) in PERIODS.iter().enumerate() {
            let needs_api = i == 1 && stats_only;
            let label = if needs_api {
                tr(
                    "Active connections (requires API)",
                    "当前连接（需开启外部控制器）",
                )
            } else {
                report::period_label(d)
            };
            item(100 + i, label, d == period, !needs_api);
        }
        separator();
        item(
            PICK_DATE,
            tr("Choose date…", "选择日期…"),
            !PERIODS.contains(&period.as_str()),
            true,
        );
    }
    let (x, y, align) = match kind {
        SOURCES => (28, 212, TPM_LEFTALIGN),
        SETTINGS => (m.w - 18, 54, TPM_RIGHTALIGN),
        _ => (m.dates().end, 54, TPM_RIGHTALIGN),
    };
    let mut pt = POINT {
        x: scale(x, dpi),
        y: scale(y, dpi),
    };
    windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut pt);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | align | TPM_NONOTIFY,
        pt.x,
        pt.y,
        0,
        hwnd,
        null(),
    );
    DestroyMenu(menu);
    if kind == SOURCES {
        if cmd >= 100 {
            if let Some((id, _)) = choices.get(cmd as usize - 100) {
                with_app(|a| {
                    if a.view.local_only {
                        return;
                    }
                    a.view.device_filter = id.clone();
                    a.reset();
                });
            }
        }
    } else if kind == DATES {
        if cmd as usize == PICK_DATE {
            if let Some(first) = with_app(|a| a.book.first_day()) {
                if let Err(e) =
                    first.and_then(|day| calendar::show(hwnd, pt, &period, day.as_deref()))
                {
                    alert(hwnd, &e);
                }
            }
        } else if cmd >= 100 {
            if let Some(&day) = PERIODS.get(cmd as usize - 100) {
                with_app(|a| {
                    a.period = day.to_owned();
                    a.change_scope();
                });
            }
        }
    } else if cmd != 0 {
        if let Some(Err(e)) = with_app(|a| a.choose(cmd as usize)) {
            alert(hwnd, &e);
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if tray::dispatch_popup(hwnd, msg) {
        return 0;
    }
    match msg {
        WM_ERASEBKGND => return 1,
        WM_GETICON if lp > 0 => {
            if let Some(icon) = icons::at_dpi(wp as u32, lp as u32) {
                return icon as isize;
            }
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return 0;
        }
        WM_GETMINMAXINFO => {
            let dpi = GetDpiForWindow(hwnd).max(96) as i32;
            let mi = &mut *(lp as *mut MINMAXINFO);
            mi.ptMinTrackSize = POINT {
                x: scale(875, dpi),
                y: scale(475, dpi),
            };
            return 0;
        }
        WM_DPICHANGED => {
            icons::attach(hwnd, (wp & 0xffff) as u32);
            let r = *(lp as *const RECT);
            SetWindowPos(
                hwnd,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            post(hwnd, RESIZE, 0);
            return 0;
        }
        MENU => {
            popup(hwnd, wp);
            return 0;
        }
        EDIT_RULES => {
            if let Some((dir, host)) = with_app(|a| (a.dir.clone(), a.pending_host.take())) {
                // Re-read before editing so malformed or externally changed rules
                // are never silently overwritten by the in-memory fallback.
                match services::Rules::load(&dir)
                    .and_then(|current| rule_editor::edit(hwnd, &dir, &current, host.as_deref()))
                {
                    Ok(Some(rules)) => {
                        with_app(|a| {
                            a.view.rules = rules;
                            a.reset();
                        });
                    }
                    Ok(None) => (),
                    Err(error) => alert(hwnd, &error),
                }
            }
            return 0;
        }
        RENAME => {
            let current = with_app(|a| {
                let ip = a.selected_ip()?;
                Some((
                    ip.to_owned(),
                    a.view.aliases.get(ip).cloned().unwrap_or_default(),
                ))
            })
            .flatten();
            if let Some((ip, old)) = current {
                // The modal editor pumps timer events. Keep the IP, not the moving row index.
                match aliases::edit(hwnd, &ip, &old) {
                    Ok(Some(name)) if name != old => {
                        if let Some(Err(err)) = with_app(|a| -> Result<(), String> {
                            let mut updated = a.view.aliases.clone();
                            if name.is_empty() {
                                updated.remove(&ip);
                            } else {
                                updated.insert(ip, name);
                            }
                            aliases::save(&a.dir, &updated)?;
                            a.view.aliases = updated;
                            a.render();
                            Ok(())
                        }) {
                            alert(hwnd, &err);
                        }
                    }
                    Err(err) => alert(hwnd, &err),
                    _ => (),
                }
            }
            return 0;
        }
        SHOW => {
            ShowWindow(
                hwnd,
                if IsIconic(hwnd) != 0 {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            SetForegroundWindow(hwnd);
            post(hwnd, RESIZE, 0);
            if wp == SETTINGS {
                post(hwnd, MENU, SETTINGS);
            }
            return 0;
        }
        CLEAR => {
            if let Some(edit) = with_app(|a| a.edit) {
                SetWindowTextW(edit, w!(""));
                SetFocus(hwnd);
            }
            return 0;
        }
        EXIT => {
            if let Some(Err(_)) = with_app(|a| {
                a.tick();
                a.book.flush()
            }) {
                if MessageBoxW(
                    hwnd,
                    wide(tr(
                        "Some traffic data has not been saved. Exit anyway?",
                        "当前统计尚未写入磁盘，仍要退出吗？",
                    ))
                    .as_ptr(),
                    w!("ClashMeter"),
                    MB_ICONWARNING | MB_YESNO,
                ) != IDYES
                {
                    return 0;
                }
            }
            KillTimer(hwnd, TIMER);
            APP.with(|c| {
                drop(c.borrow_mut().take());
            });
            DestroyWindow(hwnd);
            return 0;
        }
        _ => (),
    }
    if let Some(Some(result)) = with_app(|a| a.event(msg, wp, lp)) {
        return result;
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

unsafe fn run() -> Result<(), String> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(tr(
        "Could not locate the user data folder",
        "无法定位用户数据目录",
    ))?)
    .join("ClashMeter");
    let prefs = Settings::load(&dir);
    prefs.language.apply();
    let Some(instance) = tray::acquire(&dir)? else {
        return Ok(());
    };
    let book = Book::open(&dir)?;
    let module = GetModuleHandleW(null());
    let icon = LoadIconW(module, 1 as *const u16);
    let class = w!("ClashMeterWindow");
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(proc),
        hInstance: module,
        hIcon: icon,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: class,
        ..zeroed()
    };
    if RegisterClassW(&wc) == 0 {
        return Err(tr("Could not register the window class", "无法注册窗口类").into());
    }
    let dpi = GetDpiForSystem().max(96) as i32;
    let width = scale(1140, dpi).min(GetSystemMetrics(SM_CXSCREEN) - 32);
    let height = scale(710, dpi).min(GetSystemMetrics(SM_CYSCREEN) - 75);
    let hwnd = CreateWindowExW(
        0,
        class,
        w!("ClashMeter"),
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        (GetSystemMetrics(SM_CXSCREEN) - width) / 2,
        (GetSystemMetrics(SM_CYSCREEN) - height) / 2,
        width,
        height,
        null_mut(),
        null_mut(),
        module,
        null(),
    );
    if hwnd.is_null() {
        return Err(tr("Could not create the main window", "无法创建主窗口").into());
    }
    icons::attach(hwnd, GetDpiForWindow(hwnd));
    let tray_icon = icons::at_dpi(ICON_SMALL, GetDpiForSystem()).unwrap_or(icon);
    paint::caption(hwnd);
    let edit = CreateWindowExW(
        0,
        w!("EDIT"),
        null(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
        0,
        0,
        10,
        10,
        hwnd,
        null_mut(),
        module,
        null(),
    );
    if edit.is_null() {
        return Err(tr("Could not create the search field", "无法创建搜索框").into());
    }
    let tray = Tray::new(hwnd, tray_icon);
    let aliases = aliases::load(&dir);
    let rules = services::Rules::load(&dir).unwrap_or_else(|err| {
        alert(
            hwnd,
            &format!(
                "{err}\n{}",
                tr(
                    "Only built-in rules are active for this session.",
                    "本次仅使用内置服务规则。"
                )
            ),
        );
        services::Rules::default()
    });
    let background =
        tray.active() && (prefs.start_hidden || std::env::args_os().any(|x| x == "--background"));
    let mut app = App {
        hwnd,
        edit,
        pending_host: None,
        layout: Layout::new(hwnd, dpi),
        dpi,
        fonts: Fonts::new(dpi),
        instance,
        tray,
        dir,
        prefs,
        book,
        rx: sampler(prefs.client),
        last_save: Instant::now(),
        status: None,
        error: None,
        period: PERIODS[0].into(),
        view: View {
            aliases,
            rules,
            split: prefs.split_profiles,
            sort: 3,
            ..View::default()
        },
        report: Report::default(),
        offset: [0, 0],
        dragging: None,
        hover: None,
        dirty: true,
    };
    app.resize();
    if !background {
        app.render();
    }
    APP.with(|cell| *cell.borrow_mut() = Some(app));
    SetTimer(hwnd, TIMER, 250, None);
    if !background {
        ShowWindow(hwnd, SW_SHOWNORMAL);
    }
    let mut m: MSG = zeroed();
    while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
        if m.message == WM_KEYDOWN && (m.hwnd == hwnd || m.hwnd == edit) {
            if m.wParam == b'F' as usize && GetKeyState(VK_CONTROL as i32) < 0 {
                SetFocus(edit);
                SendMessageW(edit, EM_SETSEL, 0, -1);
                continue;
            }
            if m.wParam == VK_ESCAPE as usize {
                post(hwnd, CLEAR, 0);
                continue;
            }
            if m.hwnd == edit && m.wParam == VK_RETURN as usize {
                SetFocus(hwnd);
                continue;
            }
        }
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    Ok(())
}

fn main() {
    unsafe {
        if let Err(e) = run() {
            alert(null_mut(), &e);
        }
    }
}
