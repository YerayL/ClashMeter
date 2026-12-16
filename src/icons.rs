//! Supply icons at the Shell's actual target size instead of letting the taskbar
//! stretch the title-bar bitmap or downsample the window class's 32 px icon.
//! https://learn.microsoft.com/windows/apps/design/iconography/app-icon-construction
use std::{cell::RefCell, collections::BTreeMap, ptr::null};
use windows_sys::Win32::{
    Foundation::HWND, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*,
};

struct OwnedIcon(HICON);

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        unsafe {
            DestroyIcon(self.0);
        }
    }
}

// WM_GETICON can arrive while the main window is being created or while
// another handler borrows App. Keep the handles alive for the UI thread.
thread_local! {
    static CACHE: RefCell<BTreeMap<i32,OwnedIcon>> = const { RefCell::new(BTreeMap::new()) };
}

fn pixels(kind: u32, dpi: u32) -> Option<i32> {
    let base = match kind {
        ICON_BIG => 24,
        ICON_SMALL | ICON_SMALL2 => 16,
        _ => return None,
    };
    Some(((base * dpi.clamp(96, 384) + 48) / 96) as i32)
}

pub fn at_dpi(kind: u32, dpi: u32) -> Option<HICON> {
    let n = pixels(kind, dpi)?;
    CACHE.with(|cache| {
        if let Some(icon) = cache.borrow().get(&n) {
            return Some(icon.0);
        }
        // LR_SHARED can reuse an image previously loaded at a different size.
        let handle = unsafe {
            LoadImageW(
                GetModuleHandleW(null()),
                1 as *const u16,
                IMAGE_ICON,
                n,
                n,
                LR_DEFAULTCOLOR,
            )
        };
        if handle.is_null() {
            return None;
        }
        cache.borrow_mut().insert(n, OwnedIcon(handle));
        Some(handle)
    })
}

pub unsafe fn attach(hwnd: HWND, dpi: u32) {
    for kind in [ICON_BIG, ICON_SMALL] {
        if let Some(icon) = at_dpi(kind, dpi) {
            SendMessageW(hwnd, WM_SETICON, kind as usize, icon as isize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::Graphics::Gdi::{DeleteObject, GetObjectW, BITMAP};

    #[test]
    fn taskbar_and_caption_have_independent_sizes() {
        for (dpi, big, small) in [
            (96, 24, 16),
            (120, 30, 20),
            (144, 36, 24),
            (168, 42, 28),
            (192, 48, 32),
            (240, 60, 40),
            (288, 72, 48),
            (384, 96, 64),
        ] {
            assert_eq!(pixels(ICON_BIG, dpi), Some(big));
            for role in [ICON_SMALL, ICON_SMALL2] {
                assert_eq!(pixels(role, dpi), Some(small));
            }
        }
        assert_eq!(pixels(ICON_BIG, u32::MAX), Some(96));
        assert_eq!(pixels(99, 96), None);
    }

    #[test]
    fn load_native_bitmaps_and_reuse_handles() {
        for dpi in [96, 120, 144, 168, 192, 240, 288, 384] {
            for kind in [ICON_BIG, ICON_SMALL] {
                let handle = at_dpi(kind, dpi).expect("embedded icon");
                assert_eq!(Some(handle), at_dpi(kind, dpi));
                unsafe {
                    let mut info: ICONINFO = zeroed();
                    assert_ne!(GetIconInfo(handle, &mut info), 0);
                    let mut bmp: BITMAP = zeroed();
                    let got = GetObjectW(
                        info.hbmColor,
                        size_of::<BITMAP>() as i32,
                        (&mut bmp as *mut BITMAP).cast(),
                    );
                    DeleteObject(info.hbmColor);
                    DeleteObject(info.hbmMask);
                    assert_ne!(got, 0);
                    let n = pixels(kind, dpi).unwrap();
                    assert_eq!((bmp.bmWidth, bmp.bmHeight, bmp.bmBitsPixel), (n, n, 32));
                }
            }
        }
    }
}
