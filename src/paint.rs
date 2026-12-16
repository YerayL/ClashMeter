use super::*;
use report::{human, ratio, size, ROUTES};
use windows_sys::Win32::Graphics::Gdi::*;

const BG: u32 = 0xf3f6f8;
const PAPER: u32 = 0xffffff;
const TEXT: u32 = 0x122a37;
const MUTED: u32 = 0x536b76;
const BORDER: u32 = 0xdce5e9;
const HEAD: u32 = 0xf5f8fa;
const ACCENT: u32 = 0x00786b;
const MINT: u32 = 0xe1f5ef;
const WARN: u32 = 0xac4920;
const R: u32 = DT_RIGHT;
const L: u32 = DT_LEFT;
pub const TOP: i32 = 170;
pub const LIST: i32 = 250;
pub const STEP: i32 = 36;

pub fn rgb(c: u32) -> u32 {
    c.swap_bytes() >> 8
}
pub fn scale(v: i32, d: i32) -> i32 {
    (v * d + 48) / 96
}
pub fn units(v: i32, d: i32) -> i32 {
    (v * 96 + d / 2) / d
}

#[derive(Clone, Copy)]
pub struct Layout {
    pub w: i32,
    pub h: i32,
    pub mid: i32,
    pub pagesize: usize,
}
impl Layout {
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
            18 + (self.w - 24) * i as i32 / 4,
            6 + (self.w - 24) * (i as i32 + 1) / 4,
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
    pub fn edit(&self) -> (i32, i32) {
        (self.w - 477, self.w - 242)
    }
}

pub struct Fonts(pub [HFONT; 7]);
impl Fonts {
    pub fn new(dpi: i32) -> Self {
        Self(
            [
                (13, 400),
                (13, 600),
                (15, 600),
                (21, 700),
                (25, 700),
                (12, 400),
                (14, 400),
            ]
            .map(|(h, b)| unsafe {
                CreateFontW(
                    -scale(h, dpi),
                    0,
                    0,
                    0,
                    b,
                    0,
                    0,
                    0,
                    1,
                    0,
                    0,
                    5,
                    0,
                    w!("Microsoft YaHei UI"),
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
            self.round(end - 7, y, end - 2, y + len, 0xc6d3d9, 0xc6d3d9, 2);
        }
    }

    fn draw(&self, a: &App) {
        let m = a.layout;
        let w = m.w;
        let mid = m.mid;
        let report = &a.report;
        self.fill(0, 0, w + 1, m.h + 1, BG);
        unsafe {
            DrawIconEx(
                self.dc,
                self.p(19),
                self.p(19),
                a.icon,
                self.p(28),
                self.p(28),
                0,
                null_mut(),
                DI_NORMAL,
            );
        }
        self.text("ClashMeter", 56, 191, 10, 45, 3, TEXT, L);
        let (x1, x2) = m.edit();
        let status = if a.error.is_empty() {
            &a.status
        } else {
            &a.error
        };
        let color = if a.error.is_empty() && a.connected {
            ACCENT
        } else {
            WARN
        };
        self.round(202, 30, 209, 37, color, color, 4);
        self.text(status, 217, x1 - 9, 11, 45, 0, color, L);
        self.round(x1, 16, x2, 51, PAPER, BORDER, 7);
        if !a.view.search.is_empty() {
            self.text("×", x2 - 28, x2 - 3, 16, 35, 2, MUTED, DT_CENTER);
        }
        self.round(w - 232, 16, w - 100, 51, PAPER, BORDER, 7);
        self.text(&a.period, w - 220, w - 120, 16, 35, 1, TEXT, L);
        self.arrow(w - 116, 33, true, MUTED);
        self.round(w - 90, 16, w - 18, 51, PAPER, BORDER, 7);
        self.text("设置", w - 76, w - 38, 16, 35, 1, TEXT, L);
        self.arrow(w - 34, 33, true, MUTED);

        for (i, label) in ROUTES.iter().enumerate() {
            let (l, r) = m.card(i);
            let [up, down] = report.sums[i];
            let on = a.view.route == i;
            let (paper, line, title, num) = if on {
                (ACCENT, ACCENT, 0xcaf3e9, PAPER)
            } else {
                (PAPER, BORDER, MUTED, TEXT)
            };
            self.round(l, 65, r, 157, paper, line, 10);
            self.text(label, l + 16, r - 10, 73, 20, 1, title, L);
            self.text(&human(up + down), l + 15, r - 10, 92, 34, 4, num, L);
            self.text(
                &format!("↑ {}    ↓ {}", human(up), human(down)),
                l + 16,
                r - 6,
                126,
                23,
                5,
                title,
                L,
            );
        }
        for (l, r) in [(18, mid - 6), (mid + 6, w - 18)] {
            self.round(l, TOP, r, m.h - 16, PAPER, BORDER, 10);
            self.fill(l + 1, 218, r - 1, LIST, HEAD);
        }
        let devices = a.view.devices;
        self.round(28, 178, 146, 210, BG, BG, 7);
        for (label, left, active) in [("软件", 30, !devices), ("设备", 87, devices)] {
            if active {
                self.round(left, 180, left + 57, 208, PAPER, BORDER, 6);
            }
            self.text(
                label,
                left,
                left + 57,
                180,
                28,
                1,
                if active { ACCENT } else { MUTED },
                DT_CENTER,
            );
        }
        if a.selected_ip().is_some() {
            self.text("备注", mid - 143, mid - 88, TOP, 48, 1, ACCENT, DT_CENTER);
            self.fill(mid - 88, 187, mid - 87, 201, BORDER);
        }
        self.text(
            if devices {
                "全部设备"
            } else {
                "全部软件"
            },
            mid - 85,
            mid - 22,
            TOP,
            48,
            1,
            ACCENT,
            R,
        );
        let [u, d] = report.selected_sum;
        let summary = format!("↑ {}    ↓ {}    合计 {}", human(u), human(d), human(u + d));
        let room = if w < 1020 { 250 } else { 300 };
        self.text(
            &report.selected_name,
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
            if w < 1020 { 5 } else { 1 },
            ACCENT,
            R,
        );
        let title = if devices {
            "设备 / IP"
        } else {
            "软件名称"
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
        self.text("合计 ↓", mid - 167, mid - 88, 218, 32, 5, MUTED, R);
        self.text("占比", mid - 84, mid - 22, 218, 32, 5, MUTED, R);
        let columns = m.columns();
        for (i, head) in ["域名或 IP", "上传", "下载", "合计", "占比"]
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
                self.fill(19, y, mid - 7, y + STEP, MINT);
                self.fill(19, y, 22, y + STEP, ACCENT);
            } else if child {
                self.fill(19, y, mid - 7, y + STEP, 0xf7fafb);
            }
            if row.branch {
                self.arrow(35, y + 18, row.open, colour);
            }
            if child {
                self.fill(35, y, 36, y + STEP, 0xcadadd);
                self.fill(35, y + 18, 44, y + 19, 0xcadadd);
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
            if i % 2 == 1 {
                self.fill(mid + 7, y, w - 19, y + STEP, 0xf8fafc);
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
        if report.apps.is_empty() {
            let msg = if a.view.search.is_empty() {
                "暂无数据"
            } else {
                "没有匹配项"
            };
            self.text(msg, 20, mid - 7, LIST + 20, 35, 0, MUTED, DT_CENTER);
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
