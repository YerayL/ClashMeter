//! Optional, local device names keyed by canonical IP address.
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    net::IpAddr,
    path::Path,
    ptr::null,
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{EM_SETLIMITTEXT, EM_SETSEL},
            WindowsAndMessaging::*,
        },
    },
};

pub type Aliases = BTreeMap<String, String>;
const FILE: &str = "devices.json";
const MAX_CHARS: usize = 32;
const INPUT: i32 = 101;

fn address(value: &str) -> Option<String> {
    Some(
        value
            .trim()
            .parse::<IpAddr>()
            .ok()?
            .to_canonical()
            .to_string(),
    )
}

fn note(value: &str) -> Result<&str, String> {
    if value.chars().any(char::is_control) {
        return Err("备注不能包含换行或控制字符。".into());
    }
    let text = value.trim();
    if text.chars().count() > MAX_CHARS {
        return Err(format!("请将备注缩短至 {MAX_CHARS} 个字符以内。"));
    }
    Ok(text)
}

pub fn load(dir: &Path) -> Aliases {
    let Ok(bytes) = fs::read(dir.join(FILE)) else {
        return Aliases::new();
    };
    let Ok(serde_json::Value::Object(entries)) = serde_json::from_slice(&bytes) else {
        return Aliases::new();
    };
    entries
        .into_iter()
        .filter_map(|(ip, value)| {
            let name = note(value.as_str()?).ok()?;
            if name.is_empty() {
                return None;
            }
            Some((address(&ip)?, name.to_owned()))
        })
        .collect()
}

pub fn save(dir: &Path, aliases: &Aliases) -> Result<(), String> {
    let mut data = Aliases::new();
    for (ip, value) in aliases {
        let key = address(ip).ok_or("设备 IP 地址无效。")?;
        let name = note(value)?;
        if !name.is_empty() {
            data.insert(key, name.to_owned());
        }
    }
    let json = serde_json::to_string_pretty(&data).map_err(|e| e.to_string())?;
    // A sibling file keeps the final replacement on the same volume. Never
    // truncate the current copy if creating, writing or flushing the new one fails.
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("devices.{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&tmp).map_err(|e| e.to_string())?;
    let result = writeln!(file, "{json}").and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| fs::rename(&tmp, dir.join(FILE)));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result.map_err(|e| e.to_string())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

// Standard DLGTEMPLATE, followed by five DWORD-aligned DLGITEMTEMPLATEs.
// Sizes are in dialog units so Windows scales the controls with the font/DPI.
fn template(ip: &str, existing: &str) -> Vec<u32> {
    let style = WS_POPUP
        | WS_CAPTION
        | WS_SYSMENU
        | (DS_MODALFRAME | DS_SETFONT | DS_CENTER | DS_NOIDLEMSG) as u32;
    let mut data = vec![
        style as u16,
        (style >> 16) as u16,
        0,
        0,
        5,
        0,
        0,
        258,
        112,
        0,
        0,
    ];
    data.extend(wide("设备备注"));
    data.push(9);
    data.extend(wide("Microsoft YaHei UI"));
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
    // Predefined Win32 dialog class atoms: STATIC, EDIT and BUTTON.
    item(-1, 0x82, [12, 11, 234, 14], 0, &format!("设备 IP   {ip}"));
    item(
        INPUT,
        0x81,
        [12, 30, 234, 19],
        WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
        existing,
    );
    item(-1, 0x82, [12, 55, 234, 14], 0, "留空可清除备注");
    item(
        IDOK,
        0x80,
        [124, 80, 58, 20],
        WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
        "确定",
    );
    item(IDCANCEL, 0x80, [188, 80, 58, 20], WS_TABSTOP, "取消");
    data.push(0);
    data.chunks_exact(2)
        .map(|p| u32::from(p[0]) | (u32::from(p[1]) << 16))
        .collect()
}

unsafe extern "system" fn dialog(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp);
            // A Unicode scalar can occupy two UTF-16 code units.
            SendDlgItemMessageW(hwnd, INPUT, EM_SETLIMITTEXT, MAX_CHARS * 2, 0);
            SendDlgItemMessageW(hwnd, INPUT, EM_SETSEL, 0, -1);
        }
        WM_COMMAND if wp as u16 as i32 == IDOK => {
            let mut text = [0u16; MAX_CHARS * 2 + 1];
            let n = GetDlgItemTextW(hwnd, INPUT, text.as_mut_ptr(), text.len() as i32);
            let value = String::from_utf16(&text[..n as usize])
                .map_err(|_| "备注中包含无效字符。".to_string())
                .and_then(|s| note(&s).map(str::to_owned));
            match value {
                Ok(name) => {
                    let out = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Option<String>;
                    if !out.is_null() {
                        *out = Some(name);
                        EndDialog(hwnd, IDOK as isize);
                    }
                }
                Err(message) => {
                    MessageBoxW(
                        hwnd,
                        wide(&message).as_ptr(),
                        w!("设备备注"),
                        MB_OK | MB_ICONWARNING,
                    );
                }
            }
        }
        WM_CLOSE => {
            EndDialog(hwnd, IDCANCEL as isize);
        }
        WM_COMMAND if wp as u16 as i32 == IDCANCEL => {
            EndDialog(hwnd, IDCANCEL as isize);
        }
        _ => return 0,
    }
    1
}

pub fn edit(hwnd: HWND, ip: &str, existing: &str) -> Result<Option<String>, String> {
    let ip = address(ip).ok_or("设备 IP 地址无效。")?;
    let data = template(&ip, note(existing)?);
    let mut output: Option<String> = None;
    // The call is modal. The buffer and output pointer stay live on this thread
    // until Windows returns after destroying the dialog.
    let status = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(null()),
            data.as_ptr().cast(),
            hwnd,
            Some(dialog),
            &mut output as *mut Option<String> as LPARAM,
        )
    };
    if status <= 0 {
        return Err(format!("无法打开备注窗口：{}", io::Error::last_os_error()));
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_and_ip_keys() {
        assert_eq!(address(" ::ffff:192.0.2.3 ").as_deref(), Some("192.0.2.3"));
        assert_eq!(address("2001:0db8::01").as_deref(), Some("2001:db8::1"));
        assert!(address("unknown").is_none());
        assert_eq!(note(" 书房电脑 ").unwrap(), "书房电脑");
        assert_eq!(note("   ").unwrap(), "");
        assert!(note("手机\n").is_err());
        assert!(note(&"家".repeat(MAX_CHARS + 1)).is_err());
    }

    #[test]
    fn roundtrip_replace_and_clear() {
        let dir = std::env::temp_dir().join(format!("ClashMeter-devices-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut map = Aliases::from([("::ffff:192.0.2.1".into(), " 手机 ".into())]);
        save(&dir, &map).unwrap();
        assert_eq!(load(&dir)["192.0.2.1"], "手机");
        map.insert("::ffff:192.0.2.1".into(), "\0".into());
        assert!(save(&dir, &map).is_err());
        assert_eq!(load(&dir)["192.0.2.1"], "手机");
        save(&dir, &Aliases::new()).unwrap();
        assert!(load(&dir).is_empty());
        fs::remove_file(dir.join(FILE)).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
