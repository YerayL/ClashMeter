//! Modeless month picker anchored to the period button. The control owns
//! keyboard navigation, month/year browsing, and Windows regional formatting.
use super::{post, tr, with_app};
use std::{
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, SystemInformation::GetLocalTime},
        UI::{
            Controls::*,
            HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow},
            Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE, VK_RETURN},
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
};

fn parse_iso(date: &str) -> Option<SYSTEMTIME> {
    let mut parts = date.split('-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(SYSTEMTIME {
        wYear: year,
        wMonth: month,
        wDay: day,
        ..unsafe { zeroed() }
    })
}

unsafe fn commit(popup: HWND, control: HWND) {
    let mut day: SYSTEMTIME = zeroed();
    if SendMessageW(control, MCM_GETCURSEL, 0, &mut day as *mut _ as LPARAM) != 0 {
        with_app(|a| {
            a.period = format!("{:04}-{:02}-{:02}", day.wYear, day.wMonth, day.wDay);
            a.change_scope();
        });
    }
    // Do not destroy the calendar from inside its own selection notification.
    post(popup, WM_CLOSE, 0);
}

unsafe extern "system" fn keys(
    control: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_KEYDOWN if wp == VK_ESCAPE as usize => {
            post(GetParent(control), WM_CLOSE, 0);
            return 0;
        }
        WM_KEYDOWN
            if wp == VK_RETURN as usize
                && SendMessageW(control, MCM_GETCURRENTVIEW, 0, 0) == MCMV_MONTH as isize =>
        {
            commit(GetParent(control), control);
            return 0;
        }
        WM_NCDESTROY => {
            RemoveWindowSubclass(control, Some(keys), id);
        }
        _ => (),
    }
    DefSubclassProc(control, msg, wp, lp)
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ACTIVATE if wp as u16 == WA_INACTIVE as u16 => post(hwnd, WM_CLOSE, 0),
        WM_NOTIFY if lp != 0 => {
            let header = &*(lp as *const NMHDR);
            // MCN_SELCHANGE also fires on arrow keys. Only commit a final pick.
            if header.code == MCN_SELECT {
                commit(hwnd, header.hwndFrom);
                return 0;
            }
        }
        _ => (),
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

pub unsafe fn show(
    owner: HWND,
    anchor: POINT,
    period: &str,
    first: Option<&str>,
) -> Result<(), String> {
    let error = tr("Could not open the calendar.", "无法打开日历。");
    let class = WNDCLASSW {
        style: CS_DROPSHADOW,
        lpfnWndProc: Some(proc),
        hInstance: GetModuleHandleW(null()),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: w!("ClashMeterCalendar"),
        ..zeroed()
    };
    let init = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_DATE_CLASSES,
    };
    if InitCommonControlsEx(&init) == 0
        || (RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS)
    {
        return Err(error.into());
    }
    let style = WS_POPUP | WS_BORDER | WS_CLIPCHILDREN;
    let popup = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        class.lpszClassName,
        null(),
        style,
        anchor.x,
        anchor.y,
        0,
        0,
        owner,
        null_mut(),
        class.hInstance,
        null(),
    );
    if popup.is_null() {
        return Err(error.into());
    }
    let control = CreateWindowExW(
        0,
        MONTHCAL_CLASSW,
        null(),
        WS_CHILD | WS_VISIBLE | MCS_NOTODAY | MCS_NOTRAILINGDATES,
        0,
        0,
        0,
        0,
        popup,
        null_mut(),
        class.hInstance,
        null(),
    );
    let mut rect: RECT = zeroed();
    if control.is_null()
        || SetWindowSubclass(control, Some(keys), 1, 0) == 0
        || SendMessageW(control, MCM_GETMINREQRECT, 0, &mut rect as *mut _ as LPARAM) == 0
    {
        DestroyWindow(popup);
        return Err(error.into());
    }
    let mut today: SYSTEMTIME = zeroed();
    GetLocalTime(&mut today);
    let bounds = [first.and_then(parse_iso).unwrap_or(today), today];
    SendMessageW(
        control,
        MCM_SETRANGE,
        (GDTR_MIN | GDTR_MAX) as usize,
        bounds.as_ptr() as LPARAM,
    );
    let selected = parse_iso(period).unwrap_or(today);
    SendMessageW(control, MCM_SETCURSEL, 0, &selected as *const _ as LPARAM);

    // Use the control's own DPI-aware minimum size and the monitor's work area.
    MoveWindow(
        control,
        0,
        0,
        rect.right - rect.left,
        rect.bottom - rect.top,
        0,
    );
    AdjustWindowRectExForDpi(
        &mut rect,
        style,
        0,
        WS_EX_TOOLWINDOW,
        GetDpiForWindow(popup),
    );
    let size = SIZE {
        cx: rect.right - rect.left,
        cy: rect.bottom - rect.top,
    };
    if CalculatePopupWindowPosition(
        &anchor,
        &size,
        TPM_RIGHTALIGN | TPM_WORKAREA,
        null(),
        &mut rect,
    ) == 0
        || SetWindowPos(
            popup,
            HWND_TOP,
            rect.left,
            rect.top,
            size.cx,
            size.cy,
            SWP_SHOWWINDOW,
        ) == 0
    {
        DestroyWindow(popup);
        return Err(error.into());
    }
    SetFocus(control);
    Ok(())
}
