//! Local service overrides. Only a successful explicit save updates the caller.
use crate::{i18n::tr, services::Rules};
use std::{
    io,
    path::{Path, PathBuf},
    ptr::null,
};
use windows_sys::Win32::{
    Foundation::{GetLastError, SetLastError, HWND, LPARAM, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::{EM_SCROLLCARET, EM_SETLIMITTEXT, EM_SETSEL},
        Input::KeyboardAndMouse::SetFocus,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const INPUT: i32 = 101;
const STATUS: i32 = 102;
const LIMIT: usize = 8 * 1024 * 1024;

fn hint() -> &'static str {
    tr(
        "Clear the list and save to restore the built-in rules.",
        "清空后保存可恢复内置规则。",
    )
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Native EDIT selection offsets count UTF-16 code units, including both CR and LF.
fn draft(rules: &Rules, prefill: Option<&str>) -> (String, usize, usize) {
    let mut text = rules.text();
    let Some(host) = prefill.and_then(crate::services::domain) else {
        return (text, 0, 0);
    };
    let mut offset = 0;
    for line in text.split("\r\n") {
        let length = line.encode_utf16().count();
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == host {
                let end = offset + length;
                let start = end - value.trim_start().encode_utf16().count();
                return (text, start, end);
            }
        }
        offset += length + 2;
    }
    if !text.is_empty() {
        text.push_str("\r\n");
    }
    text.push_str(&host);
    text.push_str(" = ");
    let caret = text.encode_utf16().count();
    (text, caret, caret)
}

struct Editor {
    dir: PathBuf,
    initial: Vec<u16>,
    start: usize,
    end: usize,
    saved: Option<Rules>,
}

// Standard Win32 dialog units and DS_SETFONT let Windows scale at the owner's DPI.
fn template() -> Vec<u32> {
    let style = WS_POPUP
        | WS_CAPTION
        | WS_SYSMENU
        | (DS_MODALFRAME | DS_SETFONT | DS_CENTER | DS_NOIDLEMSG) as u32;
    let mut data = vec![
        style as u16,
        (style >> 16) as u16,
        0,
        0,
        6,
        0,
        0,
        372,
        232,
        0,
        0,
    ];
    data.extend(wide(tr("Service rules", "服务规则")));
    data.push(9);
    data.extend(wide(tr("Segoe UI", "Microsoft YaHei UI")));
    let mut item = |id: i32, class: u16, rect: [u16; 4], styles: u32, text: &str| {
        if data.len() % 2 != 0 {
            data.push(0);
        }
        let style = WS_CHILD | WS_VISIBLE | styles;
        data.extend([style as u16, (style >> 16) as u16, 0, 0]);
        data.extend(rect);
        data.extend([id as u16, 0xffff, class]);
        data.extend(wide(text));
        data.push(0);
    };
    item(
        -1,
        0x82,
        [12, 10, 348, 13],
        0,
        tr(
            "One rule per line. Each domain includes its subdomains. Custom rules take priority.",
            "每行一条，域名包含子域名。自定义规则优先。",
        ),
    );
    item(
        -1,
        0x82,
        [12, 25, 348, 13],
        0,
        tr(
            "Example  example.org = Sample service",
            "例如  example.org = 示例服务",
        ),
    );
    item(
        INPUT,
        0x81,
        [12, 42, 348, 126],
        WS_TABSTOP
            | WS_BORDER
            | WS_VSCROLL
            | WS_HSCROLL
            | (ES_MULTILINE | ES_WANTRETURN | ES_AUTOHSCROLL | ES_AUTOVSCROLL) as u32,
        "",
    );
    item(STATUS, 0x82, [12, 174, 348, 26], 0x80, hint()); // SS_NOPREFIX
    item(
        IDOK,
        0x80,
        [238, 201, 58, 20],
        WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
        tr("Save", "保存"),
    );
    item(
        IDCANCEL,
        0x80,
        [302, 201, 58, 20],
        WS_TABSTOP,
        tr("Cancel", "取消"),
    );
    data.push(0);
    data.chunks_exact(2)
        .map(|p| u32::from(p[0]) | (u32::from(p[1]) << 16))
        .collect()
}

// The classic multiline EDIT supports native copy, paste and undo. Add Ctrl+A
// for Windows versions where the standard control does not select all.
unsafe extern "system" fn input_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> isize {
    if msg == WM_CHAR && wp == 1 {
        SendMessageW(hwnd, EM_SETSEL, 0, -1);
        return 0;
    }
    if msg == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(input_proc), id);
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

unsafe fn save(hwnd: HWND, dir: &Path) -> Result<Rules, String> {
    let input = GetDlgItem(hwnd, INPUT);
    SetLastError(0);
    let len = GetWindowTextLengthW(input) as usize;
    if len == 0 && GetLastError() != 0 {
        return Err(tr(
            "Could not read the rules. Your saved rules are unchanged.",
            "无法读取规则，原规则已保留。",
        )
        .into());
    }
    let mut text = vec![0u16; len + 1];
    let n = GetWindowTextW(input, text.as_mut_ptr(), text.len() as i32) as usize;
    if n != len {
        return Err(tr(
            "Could not read all rules. Your saved rules are unchanged.",
            "无法完整读取规则，原规则已保留。",
        )
        .into());
    }
    let value = String::from_utf16(&text[..n]).map_err(|_| {
        tr(
            "Remove any invalid characters and save again.",
            "请删除无效字符后再保存。",
        )
    })?;
    let rules = Rules::parse(&value)?;
    rules.save(dir)?;
    Ok(rules)
}

unsafe extern "system" fn dialog(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        let state = lp as *const Editor;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp);
        let input = GetDlgItem(hwnd, INPUT);
        SendMessageW(input, EM_SETLIMITTEXT, LIMIT, 0);
        if SetWindowTextW(input, (*state).initial.as_ptr()) == 0 {
            EndDialog(hwnd, -2);
            return 1;
        }
        SetWindowSubclass(input, Some(input_proc), 1, 0);
        SetFocus(input);
        SendMessageW(input, EM_SETSEL, (*state).start, (*state).end as isize);
        SendMessageW(input, EM_SCROLLCARET, 0, 0);
        return 0; // Focus and the initial selection have already been set.
    }
    let id = wp as u16 as i32;
    match msg {
        WM_COMMAND if id == IDOK => {
            let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Editor;
            if state.is_null() {
                return 0;
            }
            match save(hwnd, &(*state).dir) {
                Ok(rules) => {
                    (*state).saved = Some(rules);
                    EndDialog(hwnd, IDOK as isize);
                }
                Err(why) => {
                    let prefix = tr("Changes not saved. ", "未保存。");
                    SetDlgItemTextW(hwnd, STATUS, wide(&format!("{prefix}{why}")).as_ptr());
                    SetFocus(GetDlgItem(hwnd, INPUT));
                }
            }
        }
        WM_COMMAND if id == INPUT && (wp >> 16) as u32 == EN_CHANGE => {
            SetDlgItemTextW(hwnd, STATUS, wide(hint()).as_ptr());
        }
        WM_COMMAND if id == IDCANCEL => {
            EndDialog(hwnd, IDCANCEL as isize);
        }
        WM_CLOSE => {
            EndDialog(hwnd, IDCANCEL as isize);
        }
        _ => return 0,
    }
    1
}

pub fn edit(
    parent: HWND,
    dir: &Path,
    current: &Rules,
    prefill: Option<&str>,
) -> Result<Option<Rules>, String> {
    let (draft, start, end) = draft(current, prefill);
    let mut state = Editor {
        dir: dir.into(),
        initial: wide(&draft),
        start,
        end,
        saved: None,
    };
    if state.initial.len() > LIMIT + 1 {
        return Err(tr(
            "The rules file is too large to edit here.",
            "规则文件过大，无法在此编辑。",
        )
        .into());
    }
    let data = template();
    // DialogBoxIndirectParamW destroys the modal window and all its controls
    // before returning. Both buffers therefore live for the whole callback.
    let status = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(null()),
            data.as_ptr().cast(),
            parent,
            Some(dialog),
            &mut state as *mut Editor as LPARAM,
        )
    };
    match status {
        -2 => Err(tr(
            "Could not load the rules. Your saved rules are unchanged.",
            "无法载入规则，原规则已保留。",
        )
        .into()),
        -1 | 0 => {
            let err = io::Error::last_os_error();
            let reason = tr(
                "Could not open the service rules editor.",
                "无法打开服务规则窗口。",
            );
            Err(format!("{reason} {err}"))
        }
        _ => Ok(state.saved),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_uses_the_current_language_each_time_it_opens() {
        fn includes(text: &str) -> bool {
            let words: Vec<u16> = template()
                .into_iter()
                .flat_map(|x| [x as u16, (x >> 16) as u16])
                .collect();
            let label = wide(text);
            words.windows(label.len()).any(|s| s == label.as_slice())
        }
        assert!(includes("Service rules") && includes("Save") && includes("Cancel"));
        let _lang = crate::i18n::test_language(crate::i18n::Language::Chinese);
        assert!(includes("服务规则") && includes("保存") && includes("取消"));
    }

    #[test]
    fn prefill_targets_existing_value_or_appends_one_line() {
        let rules = Rules::parse("a.example = 一个🍊\nb.example = 旧名称").unwrap();
        let (body, start, end) = draft(&rules, Some("B.EXAMPLE."));
        let units: Vec<u16> = body.encode_utf16().collect();
        assert_eq!(String::from_utf16(&units[start..end]).unwrap(), "旧名称");
        let (body, start, end) = draft(&rules, Some("c.example"));
        assert!(body.ends_with("\r\nc.example = "));
        assert_eq!(
            (start, end),
            (body.encode_utf16().count(), body.encode_utf16().count())
        );
    }

    #[test]
    fn prefill_excludes_unusable_destinations() {
        let rules = Rules::parse("").unwrap();
        for value in [
            "",
            "域名未知",
            "未识别",
            "127.0.0.1",
            "::1",
            "a.org\nb.org",
            "x.org = 示例",
        ] {
            assert!(draft(&rules, Some(value)).0.is_empty());
        }
    }
}
