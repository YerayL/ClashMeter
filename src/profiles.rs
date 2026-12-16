//! Windows socket owners and Chromium user-data directories.
//! Only short labels are cached. The full command line is parsed in memory and dropped.

use std::{
    collections::HashMap,
    ffi::c_void,
    path::{Component, Path, PathBuf},
    ptr::null_mut,
    time::{Duration, Instant},
};

const BROWSERS: &[(&str, &str, &[&str])] = &[
    (
        "chrome.exe",
        "Chrome",
        &[
            r"Google\Chrome",
            r"Google\Chrome Beta",
            r"Google\Chrome Dev",
            r"Google\Chrome SxS",
            "Chromium",
        ],
    ),
    (
        "msedge.exe",
        "Edge",
        &[
            r"Microsoft\Edge",
            r"Microsoft\Edge Beta",
            r"Microsoft\Edge Dev",
            r"Microsoft\Edge SxS",
        ],
    ),
    ("chromium.exe", "Chromium", &["Chromium"]),
    (
        "brave.exe",
        "Brave",
        &[
            r"BraveSoftware\Brave-Browser",
            r"BraveSoftware\Brave-Browser-Beta",
            r"BraveSoftware\Brave-Browser-Nightly",
        ],
    ),
    ("vivaldi.exe", "Vivaldi", &["Vivaldi"]),
];

pub(crate) fn is_browser(exe: &str) -> bool {
    BROWSERS
        .iter()
        .any(|(name, _, _)| exe.eq_ignore_ascii_case(name))
}

fn brand_exe(label: &str) -> Option<&'static str> {
    let brand = label
        .strip_prefix("Gemini (")
        .and_then(|s| s.strip_suffix(')'))
        .or_else(|| label.split_once(" · ").map(|(name, _)| name))?;
    BROWSERS
        .iter()
        .find(|(_, b, _)| *b == brand)
        .map(|(exe, _, _)| *exe)
}

/// Hide the folder disambiguator unless another folder has the same label.
pub fn display_label(label: &str) -> &str {
    if let Some((name, suffix)) = label.rsplit_once(" · #") {
        if suffix.len() == 6
            && suffix.bytes().all(|b| b.is_ascii_hexdigit())
            && brand_exe(name).is_some()
        {
            return name;
        }
    }
    label
}

pub fn browser_exe(label: &str) -> &str {
    brand_exe(display_label(label)).unwrap_or(label)
}

// Keep existing history keys byte-compatible with hashlib.blake2s(digest_size=3).
// BLAKE2s, unkeyed, 3-byte digest, as specified in RFC 7693.
fn directory_id(input: &[u8]) -> String {
    const IV: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    const SIGMA: [[usize; 16]; 10] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
        [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
        [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
        [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
        [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
        [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
        [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
        [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
        [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
    ];
    fn mix(v: &mut [u32; 16], [a, b, c, d]: [usize; 4], x: u32, y: u32) {
        v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
        v[d] = (v[d] ^ v[a]).rotate_right(16);
        v[c] = v[c].wrapping_add(v[d]);
        v[b] = (v[b] ^ v[c]).rotate_right(12);
        v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
        v[d] = (v[d] ^ v[a]).rotate_right(8);
        v[c] = v[c].wrapping_add(v[d]);
        v[b] = (v[b] ^ v[c]).rotate_right(7);
    }
    let mut h = IV;
    h[0] ^= 0x01010003;
    for index in 0..input.len().div_ceil(64).max(1) {
        let start = index * 64;
        let end = (start + 64).min(input.len());
        let mut block = [0u8; 64];
        block[..end - start].copy_from_slice(&input[start..end]);
        let m: [u32; 16] = std::array::from_fn(|i| {
            u32::from_le_bytes(block[i * 4..i * 4 + 4].try_into().unwrap())
        });
        let mut v = [0; 16];
        v[..8].copy_from_slice(&h);
        v[8..].copy_from_slice(&IV);
        v[12] ^= end as u32;
        v[13] ^= ((end as u64) >> 32) as u32;
        if end == input.len() {
            v[14] = !v[14];
        }
        for s in SIGMA {
            for (i, indices) in [
                [0, 4, 8, 12],
                [1, 5, 9, 13],
                [2, 6, 10, 14],
                [3, 7, 11, 15],
                [0, 5, 10, 15],
                [1, 6, 11, 12],
                [2, 7, 8, 13],
                [3, 4, 9, 14],
            ]
            .into_iter()
            .enumerate()
            {
                mix(&mut v, indices, m[s[i * 2]], m[s[i * 2 + 1]]);
            }
        }
        for i in 0..8 {
            h[i] ^= v[i] ^ v[i + 8];
        }
    }
    let [a, b, c, _] = h[0].to_le_bytes();
    format!("{a:02x}{b:02x}{c:02x}")
}

fn normalize(value: &str) -> PathBuf {
    let mut path = PathBuf::new();
    for c in Path::new(value.trim_start_matches(r"\\?\")).components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir if path.file_name().is_some() => {
                path.pop();
            }
            _ => path.push(c),
        }
    }
    path
}

#[derive(Default)]
struct Options {
    folder: Option<PathBuf>,
    gemini: bool,
    child: bool,
}

fn options(args: &[String]) -> Options {
    let mut opts = Options::default();
    for (i, arg) in args.iter().enumerate() {
        if arg == "--" {
            break;
        }
        let (key, value) = arg.split_once('=').unwrap_or_else(|| {
            (
                arg.as_str(),
                args.get(i + 1)
                    .map(String::as_str)
                    .filter(|s| !s.starts_with("--"))
                    .unwrap_or(""),
            )
        });
        if key.eq_ignore_ascii_case("--user-data-dir") && !value.is_empty() {
            opts.folder = Some(normalize(value));
        } else if key.eq_ignore_ascii_case("--app") {
            opts.gemini = value.split_once("://").is_some_and(|(scheme, rest)| {
                (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
                    && rest
                        .split(['/', '?', '#'])
                        .next()
                        .unwrap_or("")
                        .eq_ignore_ascii_case("gemini.google.com")
            });
        } else if key.eq_ignore_ascii_case("--type") {
            opts.child = !value.is_empty();
        }
        // --profile-directory alone shares a network service and cannot be split.
    }
    opts
}

fn profile_label(exe: &str, chain: &[Options]) -> Option<String> {
    let (_, brand, defaults) = BROWSERS
        .iter()
        .find(|(name, _, _)| exe.eq_ignore_ascii_case(name))?;
    let mut folder: Option<&PathBuf> = None;
    let mut gemini = false;
    for part in chain {
        if let Some(path) = part.folder.as_ref() {
            if folder.is_some_and(|p| {
                !p.to_string_lossy()
                    .eq_ignore_ascii_case(&path.to_string_lossy())
            }) {
                break; // A different browser instance launched this one.
            }
            folder = Some(path);
        }
        gemini |= part.gemini;
        if !part.child {
            break;
        }
    }
    let path = folder?;
    let key = path.to_string_lossy().to_lowercase();
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        if defaults.iter().any(|d| {
            local
                .join(d)
                .join("User Data")
                .to_string_lossy()
                .to_lowercase()
                == key
        }) {
            return None;
        }
    }
    let leaf: String = path
        .file_name()?
        .to_str()?
        .chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .collect();
    let short: String = leaf.trim().chars().take(42).collect();
    if short.is_empty() {
        return None;
    }
    let name = if gemini || short.eq_ignore_ascii_case(&format!("Gemini-Proxy-{brand}")) {
        format!("Gemini ({brand})")
    } else {
        format!("{brand} · {short}")
    };
    Some(format!("{name} · #{}", directory_id(key.as_bytes())))
}

use windows_sys::Win32::{
    Foundation::{CloseHandle, LocalFree, FILETIME, HANDLE},
    System::Threading::{
        GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    },
    UI::Shell::CommandLineToArgvW,
};

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationProcess(
        handle: HANDLE,
        class: u32,
        output: *mut c_void,
        size: u32,
        written: *mut u32,
    ) -> i32;
}

struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

impl Process {
    fn open(pid: u32) -> Option<Self> {
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if raw.is_null() {
            None
        } else {
            Some(Self(raw))
        }
    }

    fn created(&self) -> Option<u64> {
        let [mut born, mut end, mut kernel, mut user]: [FILETIME; 4] =
            unsafe { std::mem::zeroed() };
        if unsafe { GetProcessTimes(self.0, &mut born, &mut end, &mut kernel, &mut user) } == 0 {
            return None;
        }
        Some((born.dwHighDateTime as u64) << 32 | born.dwLowDateTime as u64)
    }

    fn image(&self) -> Option<String> {
        let mut buf = vec![0u16; 32768];
        let mut len = buf.len() as u32;
        if unsafe { QueryFullProcessImageNameW(self.0, 0, buf.as_mut_ptr(), &mut len) } == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(buf.get(..len as usize)?);
        Some(path.rsplit(['\\', '/']).next()?.to_owned())
    }

    fn parent(&self) -> Option<u32> {
        let mut basic = [0usize; 6]; // PROCESS_BASIC_INFORMATION
        let rc = unsafe {
            NtQueryInformationProcess(
                self.0,
                0,
                basic.as_mut_ptr().cast(),
                std::mem::size_of_val(&basic) as u32,
                null_mut(),
            )
        };
        if rc < 0 || basic[5] == 0 {
            return None;
        }
        u32::try_from(basic[5]).ok()
    }

    fn options(&self) -> Option<Options> {
        // ProcessCommandLineInformation returns a UNICODE_STRING in our own buffer.
        // No remote process memory is read directly. Reject out-of-buffer pointers.
        let mut size = 0;
        unsafe {
            NtQueryInformationProcess(self.0, 60, null_mut(), 0, &mut size);
        }
        let word = std::mem::size_of::<usize>();
        if !(2 * word..=131072).contains(&(size as usize)) {
            return None;
        }
        let mut raw = vec![0u8; size as usize];
        if unsafe {
            NtQueryInformationProcess(self.0, 60, raw.as_mut_ptr().cast(), size, null_mut())
        } < 0
        {
            return None;
        }
        let len = u16::from_ne_bytes([raw[0], raw[1]]) as usize;
        if len == 0 || len % 2 != 0 {
            return None;
        }
        let ptr = usize::from_ne_bytes(raw[word..word * 2].try_into().ok()?);
        let start = ptr.checked_sub(raw.as_ptr() as usize)?;
        let mut wide: Vec<u16> = raw
            .get(start..start.checked_add(len)?)?
            .chunks_exact(2)
            .map(|b| u16::from_ne_bytes([b[0], b[1]]))
            .collect();
        wide.push(0);
        let mut count = 0;
        let argv = unsafe { CommandLineToArgvW(wide.as_ptr(), &mut count) };
        if argv.is_null() {
            return None;
        }
        let mut args = Vec::new();
        // CommandLineToArgvW returns count NUL-terminated strings in one allocation.
        unsafe {
            for i in 1..count {
                let arg = *argv.add(i as usize);
                let mut size = 0;
                while *arg.add(size) != 0 {
                    size += 1;
                }
                args.push(String::from_utf16_lossy(std::slice::from_raw_parts(
                    arg, size,
                )));
            }
            LocalFree(argv.cast());
        }
        Some(options(&args))
    }
}

#[derive(Default)]
pub(crate) struct Profiles {
    cache: HashMap<u32, (u64, Instant, String)>,
}

impl Profiles {
    pub(crate) fn owner(&mut self, pid: u32) -> Option<String> {
        let mut process = Process::open(pid)?;
        let exe = process.image()?;
        if !is_browser(&exe) {
            return Some(exe);
        }
        let Some(created) = process.created() else {
            return Some(exe);
        };
        if let Some((born, cached, label)) = self.cache.get(&pid) {
            if *born == created && cached.elapsed() < Duration::from_secs(30) {
                return Some(label.clone());
            }
        }
        let mut previous = created;
        let mut chain = Vec::new();
        for _ in 0..4 {
            let Some(part) = process.options() else {
                break;
            };
            let child = part.child;
            chain.push(part);
            if !child {
                break;
            }
            let Some(parent) = process.parent().and_then(Process::open) else {
                break;
            };
            let Some(time) = parent.created() else {
                break;
            };
            // Only inspect the same browser and skip stale, reused parent PIDs.
            if time > previous || !parent.image().is_some_and(|s| s.eq_ignore_ascii_case(&exe)) {
                break;
            }
            previous = time;
            process = parent;
        }
        let label = profile_label(&exe, &chain).unwrap_or(exe);
        if self.cache.len() >= 128 {
            self.cache.clear();
        }
        self.cache
            .insert(pid, (created, Instant::now(), label.clone()));
        Some(label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(args: &[&str]) -> Options {
        options(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn legacy_directory_ids() {
        assert_eq!(directory_id(b"abc"), "9d3283");
        assert_eq!(directory_id(&[b'x'; 64]), "89b3b4");
        assert_eq!(directory_id(&[b'x'; 130]), "a866b1");
    }

    #[test]
    fn distinct_folders_and_display() {
        let a = profile_label(
            "msedge.exe",
            &[parse(&["--user-data-dir", r"D:\Private\Research Lab"])],
        )
        .unwrap();
        let b = profile_label(
            "msedge.exe",
            &[parse(&[r"--user-data-dir=D:\Other\Research Lab"])],
        )
        .unwrap();
        assert_eq!(a, "Edge · Research Lab · #4ffe7b");
        assert_ne!(a, b);
        assert_eq!(display_label(&a), display_label(&b));
        assert_eq!(browser_exe(&a), "msedge.exe");
        assert_eq!(display_label("other · #abcdef"), "other · #abcdef");
    }

    #[test]
    fn app_owner_and_shared_network() {
        let chain = [
            parse(&["--type=utility"]),
            parse(&[
                r"--user-data-dir=D:\Apps\AI",
                "--app=https://gemini.google.com/app",
            ]),
        ];
        let label = profile_label("chrome.exe", &chain).unwrap();
        assert_eq!(display_label(&label), "Gemini (Chrome)");
        assert_eq!(browser_exe(&label), "chrome.exe");
        assert_eq!(browser_exe("Gemini (Chrome)"), "chrome.exe");
        assert!(
            profile_label("chrome.exe", &[parse(&["--profile-directory=Profile 1"])]).is_none()
        );
        if let Ok(root) = std::env::var("LOCALAPPDATA") {
            let arg = format!(r"--user-data-dir={root}\Google\Chrome\User Data");
            assert!(profile_label("chrome.exe", &[parse(&[&arg])]).is_none());
        }
    }
}
