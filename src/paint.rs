use super::*;
use report::{human, ratio, size, ROUTES};
use windows_sys::Win32::Graphics::Gdi::*;

const BG: u32 = 0xf3f3f3;
const PAPER: u32 = 0xffffff;
const SURFACE: u32 = 0xfbfbfb;
const TEXT: u32 = 0x1b1b1b;
const MUTED: u32 = 0x606060;
const BORDER: u32 = 0xdedede;
const HEAD: u32 = 0xf6f6f6;
const ACCENT: u32 = 0xc2410c;
const TINT: u32 = 0xffefe5;
const HOVER: u32 = 0xeeeeee;
const OK: u32 = 0x107c10;
const WARN: u32 = 0xb1400b;
const R: u32 = DT_RIGHT;
const L: u32 = DT_LEFT;
pub const TOP: i32 = 170;
pub const LIST: i32 = 250;
pub const STEP: i32 = 36;
pub const PANELS: [Panel; 3] = [Panel::Software, Panel::Devices, Panel::Services];

pub fn tab(i: usize) -> std::ops::Range<i32> {
    let edges = if Language::current() == Language::English {
        [18, 99, 201, 306]
    } else {
        [18, 96, 174, 252]
    };
    edges[i]..edges[i + 1] - 2
}

pub unsafe fn caption(hwnd: HWND) {
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR,
    };
    // Older versions of Windows keep the system caption when unsupported.
    for (attr, color) in [
        (DWMWA_CAPTION_COLOR, rgb(BG)),
        (DWMWA_TEXT_COLOR, rgb(TEXT)),
    ] {
        DwmSetWindowAttribute(hwnd, attr as u32, (&color as *const u32).cast(), 4);
    }
}

pub fn rgb(c: u32) -> u32 {
    c.swap_bytes() >> 8
}
pub fn scale(v: i32, d: i32) -> i32 {
    (v * d + 48) / 96
}
pub fn units(v: i32, d: i32) -> i32 {
    (v * 96 + d / 2) / d
}

#[derive(Clone, Copy, PartialEq)]
pub enum Hover {
    Tab(usize),
    Route(usize),
    Row(usize, usize),
}

#[derive(Clone, Copy)]
pub struct Layout {
    pub w: i32,
    pub h: i32,
    pub mid: i32,
    pub pagesize: usize,
}
impl Layout {
    pub fn hover(self, x: i32, y: i32) -> Option<Hover> {
        if (16..51).contains(&y) {
            return (0..PANELS.len())
                .find(|&i| tab(i).contains(&x))
                .map(Hover::Tab);
        }
        if (65..157).contains(&y) {
            return (0..ROUTES.len())
                .find(|&i| {
                    let (l, r) = self.card(i);
                    (l..r).contains(&x)
                })
                .map(Hover::Route);
        }
        if (LIST..LIST + STEP * self.pagesize as i32).contains(&y) {
            let i = ((y - LIST) / STEP) as usize;
            if (18..self.mid - 6).contains(&x) {
                return Some(Hover::Row(0, i));
            }
            if (self.mid + 6..self.w - 18).contains(&x) {
                return Some(Hover::Row(1, i));
            }
        }
        None
    }
    pub fn scrollbar(self, offset: usize, n: usize) -> Option<(i32, i32, i32)> {
        if n <= self.pagesize {
            return None;
        }
        let height = self.h - LIST - 24;
        let len = (height * self.pagesize as i32 / n as i32).max(15);
        let travel = (height - len).max(1);
        let y = LIST + 2 + (travel as usize * offset / (n - self.pagesize)) as i32;
        Some((y, len, travel))
    }
    pub fn new(hwnd: HWND, dpi: i32) -> Self {
        let mut r: RECT = unsafe { zeroed() };
        unsafe { GetClientRect(hwnd, &mut r) };
        let (w, h) = (units(r.right, dpi), units(r.bottom, dpi));
        Self {
            w,
            h,
            mid: ((w * 36) / 100).max(310),
            pagesize: ((h - 16 - LIST) / STEP).max(1) as usize,
        }
    }
    pub fn card(&self, i: usize) -> (i32, i32) {
        (
            18 + (self.w - 36) * i as i32 / 4,
            18 + (self.w - 36) * (i as i32 + 1) / 4,
        )
    }
    pub fn columns(&self) -> [i32; 6] {
        let e = self.w - 33;
        let col = ((self.w - self.mid - 145) / 4).clamp(78, 110);
        [
            self.mid + 20,
            e - col * 3 - 70,
            e - col * 2 - 70,
            e - col - 70,
            e - 70,
            e,
        ]
    }
    pub fn settings(&self) -> std::ops::Range<i32> {
        let width = if Language::current() == Language::English {
            96
        } else {
            72
        };
        self.w - 18 - width..self.w - 18
    }
    pub fn dates(&self) -> std::ops::Range<i32> {
        let width = if Language::current() == Language::English {
            160
        } else {
            132
        };
        let right = self.settings().start - 10;
        right - width..right
    }
    pub fn action(&self) -> std::ops::Range<i32> {
        let right = self.mid
            - if Language::current() == Language::English {
                102
            } else {
                88
            };
        right - 55..right
    }
    pub fn edit(&self) -> (i32, i32) {
        let r = self.dates().start - 10;
        // Leave room for the client and its capture mode at minimum width.
        let status = if Language::current() == Language::Chinese {
            144
        } else {
            126
        };
        ((r - 235).max(tab(2).end + status), r)
    }
}

pub struct Fonts(pub [HFONT; 8]);
impl Fonts {
    pub fn new(dpi: i32) -> Self {
        Self(
            [
                (13, 400),
                (13, 600),
                (15, 600),
                (15, 0),
                (24, 600),
                (12, 400),
                (14, 400),
                (14, 0),
            ]
            .map(|(h, b)| unsafe {
                CreateFontW(
                    -scale(h, dpi),
                    0,
                    0,
                    0,
                    if b == 0 { 400 } else { b },
                    0,
                    0,
                    0,
                    1,
                    0,
                    0,
                    5,
                    0,
                    if b == 0 {
                        w!("Segoe MDL2 Assets")
                    } else if Language::current() == Language::English {
                        w!("Segoe UI")
                    } else {
                        w!("Microsoft YaHei UI")
                    },
                )
            }),
        )
    }
}
impl Drop for Fonts {
    fn drop(&mut self) {
        for f in self.0 {
            unsafe {
                DeleteObject(f);
            }
        }
    }
}

struct Canvas<'a> {
    dc: HDC,
    d: i32,
    fonts: &'a Fonts,
}
impl Canvas<'_> {
    fn p(&self, x: i32) -> i32 {
        scale(x, self.d)
    }
    fn rect(&self, l: i32, t: i32, r: i32, b: i32) -> RECT {
        RECT {
            left: self.p(l),
            top: self.p(t),
            right: self.p(r),
            bottom: self.p(b),
        }
    }
    fn fill(&self, l: i32, t: i32, r: i32, b: i32, color: u32) {
        unsafe {
            SetDCBrushColor(self.dc, rgb(color));
            FillRect(self.dc, &self.rect(l, t, r, b), GetStockObject(DC_BRUSH));
        }
    }
    fn round(&self, l: i32, t: i32, r: i32, b: i32, color: u32, border: u32, radius: i32) {
        unsafe {
            SetDCBrushColor(self.dc, rgb(color));
            SetDCPenColor(self.dc, rgb(border));
            RoundRect(
                self.dc,
                self.p(l),
                self.p(t),
                self.p(r),
                self.p(b),
                self.p(radius * 2),
                self.p(radius * 2),
            );
        }
    }
    fn text(&self, t: &str, l: i32, r: i32, y: i32, h: i32, f: usize, color: u32, align: u32) {
        if r <= l || t.is_empty() {
            return;
        }
        let s: Vec<u16> = t.encode_utf16().collect();
        unsafe {
            SelectObject(self.dc, self.fonts.0[f]);
            SetTextColor(self.dc, rgb(color));
            DrawTextW(
                self.dc,
                s.as_ptr(),
                s.len() as i32,
                &mut self.rect(l, y, r, y + h),
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS | align,
            );
        }
    }
    fn arrow(&self, x: i32, y: i32, open: bool, color: u32) {
        let mut ps = if open {
            [(-4, -2), (0, 2), (4, -2)]
        } else {
            [(-2, -4), (2, 0), (-2, 4)]
        };
        let p = ps
            .iter_mut()
            .map(|(a, b)| POINT {
                x: self.p(x + *a),
                y: self.p(y + *b),
            })
            .collect::<Vec<_>>();
        unsafe {
            let pen = CreatePen(PS_SOLID, self.p(2), rgb(color));
            let old = SelectObject(self.dc, pen);
            Polyline(self.dc, p.as_ptr(), 3);
            SelectObject(self.dc, old);
            DeleteObject(pen);
        }
    }
    fn scroll(&self, end: i32, layout: Layout, offset: usize, n: usize) {
        if let Some((y, len, _)) = layout.scrollbar(offset, n) {
            self.round(end - 7, y, end - 2, y + len, 0xc0c0c0, 0xc0c0c0, 2);
        }
    }

    fn draw(&self, a: &App) {
        let m = a.layout;
        let w = m.w;
        let mid = m.mid;
        let report = &a.report;
        self.fill(0, 0, w + 1, m.h + 1, BG);
        let panel = a.view.panel;
        for (i, (glyph, name)) in [
            ("\u{e71d}", tr("Apps", "软件")),
            ("\u{e772}", tr("Devices", "设备")),
            ("\u{e774}", tr("Services", "服务")),
        ]
        .iter()
        .enumerate()
        {
            let bounds = tab(i);
            let (l, r) = (bounds.start, bounds.end);
            let active = panel == PANELS[i];
            if active {
                self.round(l, 16, r, 51, PAPER, BORDER, 6);
                let center = (l + r) / 2;
                self.round(center - 12, 48, center + 12, 51, ACCENT, ACCENT, 2);
            } else if a.hover == Some(Hover::Tab(i)) {
                self.round(l, 16, r, 51, SURFACE, SURFACE, 6);
            }
            self.text(
                glyph,
                l + 8,
                l + 32,
                16,
                34,
                3,
                if active { ACCENT } else { MUTED },
                DT_CENTER,
            );
            self.text(
                name,
                l + 35,
                r - 5,
                16,
                34,
                if active { 1 } else { 0 },
                TEXT,
                L,
            );
        }
        let (x1, x2) = m.edit();
        let color = if a.error.is_none() && matches!(a.status, Some(Ok(_))) {
            OK
        } else {
            WARN
        };
        let dot = tab(2).end + 17;
        self.round(dot, 30, dot + 7, 37, color, color, 4);
        self.text(
            &a.status_label(),
            dot + 14,
            x1 - 5,
            11,
            45,
            5,
            if color == OK { MUTED } else { WARN },
            L,
        );
        self.round(x1, 16, x2, 51, PAPER, BORDER, 6);
        self.text("\u{e721}", x1 + 5, x1 + 31, 16, 35, 7, MUTED, DT_CENTER);
        if !a.view.search.is_empty() {
            self.text("×", x2 - 28, x2 - 3, 16, 35, 2, MUTED, DT_CENTER);
        }
        let dates = m.dates();
        self.round(dates.start, 16, dates.end, 51, PAPER, BORDER, 6);
        self.text(
            report::period_label(&a.period),
            dates.start + 14,
            dates.end - 25,
            16,
            35,
            0,
            TEXT,
            L,
        );
        self.arrow(dates.end - 16, 33, true, MUTED);
        let settings = m.settings();
        self.round(settings.start, 16, settings.end, 51, SURFACE, BORDER, 6);
        self.text(
            "\u{e713}",
            settings.start + 7,
            settings.start + 29,
            16,
            35,
            3,
            TEXT,
            DT_CENTER,
        );
        self.text(
            tr("Settings", "设置"),
            settings.start + 35,
            settings.end - 3,
            16,
            35,
            0,
            TEXT,
            L,
        );

        self.round(18, 65, w - 18, 157, SURFACE, BORDER, 8);
        for i in 0..ROUTES.len() {
            let label = report::route_label(i);
            let (l, r) = m.card(i);
            let [up, down] = report.sums[i];
            let on = a.view.route == i;
            if i > 0 {
                self.fill(l, 82, l + 1, 140, BORDER);
            }
            if on {
                self.round(l + 5, 70, r - 5, 152, 0xfff3eb, 0xfff3eb, 6);
                self.round(l + 5, 91, l + 8, 131, ACCENT, ACCENT, 2);
            } else if a.hover == Some(Hover::Route(i)) {
                self.round(l + 5, 70, r - 5, 152, HOVER, HOVER, 6);
            }
            self.text(
                label,
                l + 20,
                r - 10,
                74,
                20,
                1,
                if on { ACCENT } else { MUTED },
                L,
            );
            self.text(
                &human(up + down),
                l + 19,
                r - 10,
                92,
                34,
                4,
                if on { ACCENT } else { TEXT },
                L,
            );
            self.text(
                &format!("↑ {}    ↓ {}", human(up), human(down)),
                l + 20,
                r - 6,
                125,
                23,
                5,
                MUTED,
                L,
            );
        }
        for (l, r) in [(18, mid - 6), (mid + 6, w - 18)] {
            self.round(l, TOP, r, m.h - 16, PAPER, BORDER, 8);
            self.fill(l + 1, 218, r - 1, LIST, HEAD);
        }
        let services = panel == Panel::Services;
        let local_devices = panel == Panel::Devices && a.view.local_only;
        let action = m.action();
        if services && !a.view.local_only {
            self.round(28, 179, action.start - 2, 209, SURFACE, BORDER, 5);
            self.text(
                &report.device_label,
                39,
                action.start - 29,
                179,
                30,
                0,
                TEXT,
                L,
            );
            self.arrow(action.start - 18, 194, true, MUTED);
        } else {
            let title = if panel == Panel::Devices {
                tr("Device usage", "设备用量")
            } else if services {
                tr("Service usage", "服务用量")
            } else {
                tr("App usage", "软件用量")
            };
            self.text(title, 34, action.start - 2, TOP, 48, 2, TEXT, L);
        }
        if services || a.selected_ip().is_some() {
            self.text(
                if services {
                    tr("Rules", "规则")
                } else {
                    tr("Label", "备注")
                },
                action.start,
                action.end,
                TOP,
                48,
                0,
                ACCENT,
                DT_CENTER,
            );
            self.fill(action.end, 187, action.end + 1, 201, BORDER);
        }
        if !local_devices {
            self.text(
                panel.all(),
                action.end + 3,
                mid - 22,
                TOP,
                48,
                0,
                if a.view.selected.is_some() {
                    ACCENT
                } else {
                    MUTED
                },
                R,
            );
        }
        let [u, d] = report.selected_sum;
        let summary = format!(
            "↑ {}    ↓ {}    {} {}",
            human(u),
            human(d),
            tr("Total", "合计"),
            human(u + d)
        );
        let room = if w < 1020 { 250 } else { 300 };
        self.text(
            if a.view.selected.is_some() {
                &report.selected_name
            } else {
                tr("Destinations", "域名明细")
            },
            mid + 21,
            w - 34 - room,
            TOP,
            48,
            2,
            TEXT,
            L,
        );
        self.text(
            &summary,
            w - 33 - room,
            w - 33,
            TOP,
            48,
            if w < 1020 { 5 } else { 0 },
            MUTED,
            R,
        );
        let title = match panel {
            Panel::Devices => tr("Device / IP", "设备 / IP"),
            Panel::Software => tr("App", "软件名称"),
            Panel::Services => tr("Service", "服务名称"),
        };
        self.text(
            &format!("{title}  ·  {}", report.count),
            34,
            mid - 167,
            218,
            32,
            5,
            MUTED,
            L,
        );
        self.text(
            tr("Total ↓", "合计 ↓"),
            mid - 167,
            mid - 88,
            218,
            32,
            5,
            MUTED,
            R,
        );
        self.text(
            tr("Share", "占比"),
            mid - 84,
            mid - 22,
            218,
            32,
            5,
            MUTED,
            R,
        );
        let columns = m.columns();
        for (i, head) in [
            tr("Domain or IP", "域名或 IP"),
            tr("Upload", "上传"),
            tr("Download", "下载"),
            tr("Total", "合计"),
            tr("Share", "占比"),
        ]
        .iter()
        .enumerate()
        {
            let order = if a.view.sort == i {
                if a.view.asc {
                    " ↑"
                } else {
                    " ↓"
                }
            } else {
                ""
            };
            self.text(
                &format!("{head}{order}"),
                columns[i] + if i == 0 { 0 } else { 3 },
                columns[i + 1],
                218,
                32,
                5,
                MUTED,
                if i == 0 { L } else { R },
            );
        }
        for (i, row) in report
            .apps
            .iter()
            .skip(a.offset[0])
            .take(m.pagesize)
            .enumerate()
        {
            let y = LIST + i as i32 * STEP;
            let selected = a.view.selected.as_ref() == Some(&row.key);
            let child = row.key.1.is_some();
            let colour = if selected {
                ACCENT
            } else if child {
                MUTED
            } else {
                TEXT
            };
            if selected {
                self.round(23, y + 1, mid - 12, y + STEP - 1, TINT, TINT, 5);
                self.round(23, y + 8, 26, y + STEP - 8, ACCENT, ACCENT, 2);
            } else if a.hover == Some(Hover::Row(0, i)) {
                self.round(23, y + 1, mid - 12, y + STEP - 1, HOVER, HOVER, 5);
            } else if child {
                self.fill(19, y, mid - 7, y + STEP, SURFACE);
            }
            if row.branch {
                self.arrow(35, y + 18, row.open, colour);
            }
            if child {
                self.fill(35, y, 36, y + STEP, BORDER);
                self.fill(35, y + 18, 44, y + 19, BORDER);
            }
            let ip = report::remote_ip(&row.key).filter(|&s| s != row.name);
            if let Some(address) = ip {
                self.text(
                    address,
                    53,
                    mid - 165,
                    y + 18,
                    17,
                    5,
                    if selected { ACCENT } else { MUTED },
                    L,
                );
            }
            self.text(
                &row.name,
                if child {
                    53
                } else if row.branch {
                    48
                } else {
                    34
                },
                mid - 167,
                y,
                if ip.is_some() { 20 } else { STEP },
                if selected || row.branch { 1 } else { 0 },
                colour,
                L,
            );
            self.text(
                &human(size(row.value)),
                mid - 166,
                mid - 88,
                y,
                STEP,
                0,
                colour,
                R,
            );
            self.text(
                &ratio(size(row.value), report.total),
                mid - 84,
                mid - 22,
                y,
                STEP,
                0,
                colour,
                R,
            );
        }
        for (i, (host, v)) in report
            .hosts
            .iter()
            .skip(a.offset[1])
            .take(m.pagesize)
            .enumerate()
        {
            let y = LIST + i as i32 * STEP;
            if a.hover == Some(Hover::Row(1, i)) {
                self.round(mid + 11, y + 1, w - 23, y + STEP - 1, HOVER, HOVER, 5);
            } else if i % 2 == 1 {
                self.fill(mid + 7, y, w - 19, y + STEP, SURFACE);
            }
            let values = [
                human(v[0]),
                human(v[1]),
                human(size(*v)),
                ratio(size(*v), size(report.selected_sum)),
            ];
            self.text(host, columns[0], columns[1] - 4, y, STEP, 0, TEXT, L);
            for (j, val) in values.iter().enumerate() {
                self.text(
                    val,
                    columns[1 + j] + 2,
                    columns[2 + j],
                    y,
                    STEP,
                    if j == 2 { 1 } else { 0 },
                    if j == 3 { MUTED } else { TEXT },
                    R,
                );
            }
        }
        self.scroll(mid - 6, m, a.offset[0], report.apps.len());
        self.scroll(w - 18, m, a.offset[1], report.hosts.len());
        if local_devices {
            let y = LIST + STEP + 12;
            self.fill(34, y, mid - 22, y + 1, BORDER);
            self.text("\u{e946}", 34, 52, y + 11, 20, 7, MUTED, L);
            self.text(
                tr(
                    "FlClash external controller is off.",
                    "FlClash 外部控制器未开启",
                ),
                56,
                mid - 18,
                y + 11,
                20,
                0,
                TEXT,
                L,
            );
            self.text(
                tr(
                    "Per-device statistics are unavailable.",
                    "暂不支持按设备统计。",
                ),
                56,
                mid - 18,
                y + 33,
                19,
                5,
                MUTED,
                L,
            );
        }
        if report.apps.is_empty() {
            let msg = if a.view.search.is_empty() {
                tr("No data yet", "暂无数据")
            } else {
                tr("No matches", "没有匹配项")
            };
            self.text(
                msg,
                20,
                mid - 7,
                if local_devices { LIST } else { LIST + 20 },
                35,
                0,
                MUTED,
                DT_CENTER,
            );
        }
    }
}

pub fn draw(app: &App, hwnd: HWND) {
    unsafe {
        let mut ps: PAINTSTRUCT = zeroed();
        let window = BeginPaint(hwnd, &mut ps);
        let mut r: RECT = zeroed();
        GetClientRect(hwnd, &mut r);
        if r.right > 0 && r.bottom > 0 {
            let dc = CreateCompatibleDC(window);
            let image = CreateCompatibleBitmap(window, r.right, r.bottom);
            let old = SelectObject(dc, image);
            SetBkMode(dc, TRANSPARENT as i32);
            SelectObject(dc, GetStockObject(DC_BRUSH));
            SelectObject(dc, GetStockObject(DC_PEN));
            Canvas {
                dc,
                d: app.dpi,
                fonts: &app.fonts,
            }
            .draw(app);
            BitBlt(window, 0, 0, r.right, r.bottom, dc, 0, 0, SRCCOPY);
            SelectObject(dc, old);
            DeleteObject(image);
            DeleteDC(dc);
        }
        EndPaint(hwnd, &ps);
    }
}
