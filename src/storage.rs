//! Windows-local history, preferences, and opt-in launch at sign-in.
use crate::capture::Client;
use crate::i18n::{tr, Language};
pub(crate) mod flclash;
use crate::Rows;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;
use std::{fs, io, ptr};
use windows_sys::Win32::Foundation::{
    FreeLibrary, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HMODULE, SYSTEMTIME,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

type Key = (String, String, String, String);
type Bytes = [u64; 2];
type Result<T> = std::result::Result<T, String>;

// Leave pre-device history in place. An empty device means a legacy record;
// the all-empty key represents core totals in both versions.
const LEGACY_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS usage (
    day TEXT, route TEXT, app TEXT, host TEXT, up INTEGER, down INTEGER,
    PRIMARY KEY(day,route,app,host)) WITHOUT ROWID";
const DEVICE_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS usage_by_device (
    day TEXT, route TEXT, app TEXT, host TEXT, device TEXT, up INTEGER, down INTEGER,
    PRIMARY KEY(day,route,app,host,device)) WITHOUT ROWID";
// Filter on each table's day index before combining. UNION ALL preserves
// independent increments, including equal core totals recorded the same day.
const SELECT: &str = "SELECT route,app,host,device,SUM(up),SUM(down) FROM (
        SELECT route,app,host,'' AS device,up,down FROM usage WHERE day BETWEEN ?1 AND ?2
        UNION ALL
        SELECT route,app,host,device,up,down FROM usage_by_device WHERE day BETWEEN ?1 AND ?2
    ) GROUP BY route,app,host,device";
// Each MIN(day) can use the first entry in its primary-key index. Opening the
// calendar never enumerates all of the saved traffic or all historical dates.
const FIRST_DAY: &str = "SELECT day FROM (
        SELECT MIN(day) AS day FROM usage
        UNION ALL
        SELECT MIN(day) AS day FROM usage_by_device
    ) WHERE day IS NOT NULL ORDER BY day LIMIT 1";
const UPSERT: &str = "INSERT INTO usage_by_device(day,route,app,host,device,up,down)
    VALUES(?,?,?,?,?,?,?)
    ON CONFLICT(day,route,app,host,device) DO UPDATE SET
    up=up+excluded.up, down=down+excluded.down";

// The system DLL provides the SQLite C ABI. Handles never leave this module.
type Handle = *mut c_void;
const SQLITE_ROW: c_int = 100;
const SQLITE_DONE: c_int = 101;
const SQLITE_TRANSIENT: isize = -1;

struct Library(HMODULE);

impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}

// Declare each SQLite function signature once. Every function pointer is
// resolved upfront, and the module outlives both the connection and statements.
macro_rules! sqlite_api {
    ($(fn $name:ident($($param:ident: $arg:ty),* $(,)?) -> $ret:ty;)*) => {
        struct Sqlite {
            _library: Library,
            $($name: unsafe extern "C" fn($($arg),*) -> $ret,)*
        }

        impl Sqlite {
            fn load() -> Result<Self> {
                let handle = unsafe {
                    LoadLibraryExW(wide("winsqlite3.dll").as_ptr(), ptr::null_mut(),
                                   LOAD_LIBRARY_SEARCH_SYSTEM32)
                };
                if handle.is_null() {
                    return Err(format!("{} {}", tr("Unable to load Windows SQLite.", "无法加载 Windows SQLite 组件。"), io::Error::last_os_error()));
                }
                let library = Library(handle);
                Ok(Self {
                    $($name: {
                        let symbol = unsafe {
                            GetProcAddress(handle, concat!(stringify!($name), "\0").as_ptr())
                        }.ok_or(tr(concat!("Windows SQLite is missing ",stringify!($name)),concat!("Windows SQLite 组件缺少 ", stringify!($name))))?;
                        // The C ABI and arguments below match the SQLite exports.
                        unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize,
                                                       unsafe extern "C" fn($($arg),*) -> $ret>(symbol) }
                    },)*
                    _library: library,
                })
            }
        }
    };
}

sqlite_api! {
    fn sqlite3_open_v2(
        file: *const c_char,
        db: *mut Handle,
        flags: c_int,
        vfs: *const c_char,
    ) -> c_int;
    fn sqlite3_close(db: Handle) -> c_int;
    fn sqlite3_busy_timeout(db: Handle, ms: c_int) -> c_int;
    fn sqlite3_errmsg(db: Handle) -> *const c_char;
    fn sqlite3_prepare_v2(
        db: Handle,
        sql: *const c_char,
        len: c_int,
        stmt: *mut Handle,
        tail: *mut *const c_char,
    ) -> c_int;
    fn sqlite3_finalize(stmt: Handle) -> c_int;
    fn sqlite3_bind_text(
        stmt: Handle,
        index: c_int,
        text: *const c_char,
        len: c_int,
        destructor: isize,
    ) -> c_int;
    fn sqlite3_bind_int64(stmt: Handle, index: c_int, value: i64) -> c_int;
    fn sqlite3_step(stmt: Handle) -> c_int;
    fn sqlite3_reset(stmt: Handle) -> c_int;
    fn sqlite3_column_text(stmt: Handle, index: c_int) -> *const u8;
    fn sqlite3_column_bytes(stmt: Handle, index: c_int) -> c_int;
    fn sqlite3_column_int64(stmt: Handle, index: c_int) -> i64;
}

struct Database {
    handle: Handle,
    api: Sqlite,
}

impl Drop for Database {
    fn drop(&mut self) {
        // Every statement borrows this connection and has already been finalized.
        unsafe {
            (self.api.sqlite3_close)(self.handle);
        }
    }
}

impl Database {
    fn open(path: &Path) -> Result<Self> {
        let db = Self::connect(path, 6, 1500)?; // SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE
        db.run(LEGACY_SCHEMA)?;
        db.run(DEVICE_SCHEMA)?;
        Ok(db)
    }

    fn connect(path: &Path, flags: c_int, timeout: c_int) -> Result<Self> {
        let file = CString::new(
            path.to_str()
                .ok_or(tr("Invalid database path", "数据库路径无效"))?,
        )
        .map_err(|_| tr("Invalid database path", "数据库路径无效"))?;
        let mut handle = ptr::null_mut();
        let api = Sqlite::load()?;
        let status =
            unsafe { (api.sqlite3_open_v2)(file.as_ptr(), &mut handle, flags, ptr::null()) };
        if handle.is_null() {
            return Err(tr("Could not open the local database", "无法打开本地数据库").into());
        }
        let db = Self { handle, api };
        db.check(status)?;
        db.check(unsafe { (db.api.sqlite3_busy_timeout)(handle, timeout) })?;
        Ok(db)
    }

    fn check(&self, code: c_int) -> Result<()> {
        if code == 0 {
            return Ok(());
        }
        let p = unsafe { (self.api.sqlite3_errmsg)(self.handle) };
        if p.is_null() {
            return Err(format!("{} {code}", tr("SQLite error", "SQLite 错误")));
        }
        Err(unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
    }

    fn prepare(&self, sql: &'static str) -> Result<Statement<'_>> {
        let mut stmt = ptr::null_mut();
        self.check(unsafe {
            (self.api.sqlite3_prepare_v2)(
                self.handle,
                sql.as_ptr().cast(),
                sql.len() as c_int,
                &mut stmt,
                ptr::null_mut(),
            )
        })?;
        if stmt.is_null() {
            return Err(tr("Empty SQL statement", "SQL 语句为空").into());
        }
        Ok(Statement { db: self, stmt })
    }

    fn run(&self, sql: &'static str) -> Result<()> {
        self.prepare(sql)?.next()?;
        Ok(())
    }

    fn read(&self, from: &str, to: &str) -> Result<Rows> {
        let stmt = self.prepare(SELECT)?;
        stmt.text(1, from)?;
        stmt.text(2, to)?;
        let mut rows = Rows::new();
        while stmt.next()? {
            let key = (
                stmt.string(0)?,
                stmt.string(1)?,
                stmt.string(2)?,
                stmt.string(3)?,
            );
            let bytes = [4, 5].map(|column| {
                unsafe { (self.api.sqlite3_column_int64)(stmt.stmt, column) }.max(0) as u64
            });
            rows.insert(key, bytes);
        }
        Ok(rows)
    }

    fn write(&self, pending: &BTreeMap<String, Rows>) -> Result<()> {
        self.run("BEGIN IMMEDIATE")?;
        let result = (|| {
            let insert = self.prepare(UPSERT)?;
            for (day, rows) in pending {
                insert.text(1, day)?;
                for ((route, app, host, device), [up, down]) in rows {
                    insert.text(2, route)?;
                    insert.text(3, app)?;
                    insert.text(4, host)?;
                    insert.text(5, device)?;
                    insert.number(6, *up)?;
                    insert.number(7, *down)?;
                    insert.next()?;
                    // Reset preserves the bound day for the next row.
                    self.check(unsafe { (self.api.sqlite3_reset)(insert.stmt) })?;
                }
            }
            self.run("COMMIT")
        })();
        if result.is_err() {
            let _ = self.run("ROLLBACK");
        }
        result
    }
}

struct Statement<'a> {
    db: &'a Database,
    stmt: Handle,
}

impl Drop for Statement<'_> {
    fn drop(&mut self) {
        unsafe {
            (self.db.api.sqlite3_finalize)(self.stmt);
        }
    }
}

impl Statement<'_> {
    fn text(&self, index: c_int, value: &str) -> Result<()> {
        let len = c_int::try_from(value.len()).map_err(|_| tr("Field is too long", "字段过长"))?;
        // SQLITE_TRANSIENT requests a private SQLite copy before this call returns.
        self.db.check(unsafe {
            (self.db.api.sqlite3_bind_text)(
                self.stmt,
                index,
                value.as_ptr().cast(),
                len,
                SQLITE_TRANSIENT,
            )
        })
    }

    fn number(&self, index: c_int, value: u64) -> Result<()> {
        let value =
            i64::try_from(value).map_err(|_| tr("Byte count out of range", "字节计数超出范围"))?;
        self.db
            .check(unsafe { (self.db.api.sqlite3_bind_int64)(self.stmt, index, value) })
    }

    fn next(&self) -> Result<bool> {
        match unsafe { (self.db.api.sqlite3_step)(self.stmt) } {
            SQLITE_ROW => Ok(true),
            SQLITE_DONE => Ok(false),
            error => self.db.check(error).map(|_| false),
        }
    }

    fn string(&self, column: c_int) -> Result<String> {
        let p = unsafe { (self.db.api.sqlite3_column_text)(self.stmt, column) };
        if p.is_null() {
            return Err(tr("Could not read history", "读取历史记录失败").into());
        }
        // The borrowed buffer is copied before stepping or resetting the statement.
        let len = unsafe { (self.db.api.sqlite3_column_bytes)(self.stmt, column) };
        let text = unsafe { std::slice::from_raw_parts(p, len as usize) };
        Ok(String::from_utf8_lossy(text).into_owned())
    }
}

#[derive(Clone, Copy)]
struct Date(u16, u16, u16);

impl Date {
    fn today() -> Self {
        let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
        unsafe {
            GetLocalTime(&mut st);
        }
        Self(st.wYear, st.wMonth, st.wDay)
    }

    fn iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.0, self.1, self.2)
    }

    // Calendar days rather than 24-hour intervals, including at DST boundaries.
    fn earlier(self, count: usize) -> String {
        let Self(mut y, mut m, mut d) = self;
        for _ in 0..count {
            if d > 1 {
                d -= 1;
                continue;
            }
            if m == 1 {
                y -= 1;
                m = 12;
            } else {
                m -= 1;
            }
            d = match m {
                4 | 6 | 9 | 11 => 30,
                2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
                2 => 28,
                _ => 31,
            };
        }
        Self(y, m, d).iso()
    }

    fn range(self, period: &str) -> (String, String) {
        let from = match period {
            "今天" => self.iso(),
            "近 7 天" => self.earlier(6),
            "近 30 天" => self.earlier(29),
            "本月" => Self(self.0, self.1, 1).iso(),
            "全部记录" => String::new(),
            _ => return (period.to_owned(), period.to_owned()),
        };
        (from, self.iso())
    }
}

fn add(rows: &mut Rows, key: Key, bytes: Bytes) {
    let pair = rows.entry(key).or_default();
    pair[0] = pair[0].saturating_add(bytes[0]);
    pair[1] = pair[1].saturating_add(bytes[1]);
}

fn with_gap(mut rows: Rows) -> Rows {
    if let Some(mut gap) = rows.remove(&Key::default()) {
        for bytes in rows.values() {
            gap[0] = gap[0].saturating_sub(bytes[0]);
            gap[1] = gap[1].saturating_sub(bytes[1]);
        }
        if gap != [0, 0] {
            add(
                &mut rows,
                (
                    "未知".into(),
                    "未分摊".into(),
                    "短连接或断开前的流量等".into(),
                    "unassigned".into(),
                ),
                gap,
            );
        }
    }
    rows
}

pub struct Book {
    db: Database,
    session: Rows,
    live: Rows,
    pending: BTreeMap<String, Rows>,
    cache: Option<((String, String), Rows)>,
}

impl Book {
    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        Ok(Self {
            db: Database::open(&dir.join("traffic.sqlite3"))?,
            session: Rows::new(),
            live: Rows::new(),
            pending: BTreeMap::new(),
            cache: None,
        })
    }

    pub fn accept(&mut self, live: Rows, delta: Rows, change: Bytes) {
        self.live = live;
        if delta.is_empty() && change == [0, 0] {
            return;
        }
        let day = self.pending.entry(Date::today().iso()).or_default();
        for (key, bytes) in delta
            .into_iter()
            .chain(std::iter::once((Key::default(), change)))
        {
            add(&mut self.session, key.clone(), bytes);
            add(day, key, bytes);
        }
    }

    pub fn get(&mut self, period: &str) -> Result<Rows> {
        match period {
            "当前连接" => return Ok(self.live.clone()),
            "本次统计" => return Ok(with_gap(self.session.clone())),
            _ => {}
        }
        let range = Date::today().range(period);
        if self.cache.as_ref().map(|c| &c.0) != Some(&range) {
            let rows = self.db.read(&range.0, &range.1)?;
            self.cache = Some((range.clone(), rows));
        }
        let mut rows = self.cache.as_ref().unwrap().1.clone();
        for (_, pending) in self.pending.range(range.0..=range.1) {
            for (key, bytes) in pending {
                add(&mut rows, key.clone(), *bytes);
            }
        }
        Ok(with_gap(rows))
    }

    pub fn first_day(&self) -> Result<Option<String>> {
        let stmt = self.db.prepare(FIRST_DAY)?;
        let stored = if stmt.next()? {
            Some(stmt.string(0)?)
        } else {
            None
        };
        Ok(stored
            .iter()
            .chain(self.pending.keys().next())
            .min()
            .cloned())
    }

    pub fn flush(&mut self) -> Result<()> {
        if !self.pending.is_empty() {
            self.db.write(&self.pending)?;
            self.pending.clear();
            self.cache = None;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub language: Language,
    pub client: Client,
    pub split_profiles: bool,
    pub close_to_tray: bool,
    pub start_hidden: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::default(),
            client: Client::Auto,
            split_profiles: false,
            close_to_tray: true,
            start_hidden: false,
        }
    }
}

impl Settings {
    pub fn load(dir: &Path) -> Self {
        let json: Value = fs::read(dir.join("settings.json"))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        let defaults = Self::default();
        Self {
            language: Language::from_code(json["language"].as_str()),
            client: Client::from_code(json["client"].as_str()),
            split_profiles: json["split_profiles"]
                .as_bool()
                .unwrap_or(defaults.split_profiles),
            close_to_tray: json["close_to_tray"]
                .as_bool()
                .unwrap_or(defaults.close_to_tray),
            start_hidden: json["start_hidden"]
                .as_bool()
                .unwrap_or(defaults.start_hidden),
        }
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        let data = json!({
            "language": self.language.code(),
            "client": self.client.code(),
            "split_profiles": self.split_profiles,
            "close_to_tray": self.close_to_tray,
            "start_hidden": self.start_hidden,
        });
        let temp = dir.join("settings.json.tmp");
        fs::create_dir_all(dir)
            .and_then(|_| fs::write(&temp, format!("{data:#}\n")))
            .and_then(|_| fs::rename(temp, dir.join("settings.json")))
            .map_err(|e| e.to_string())
    }
}

// The Run value itself is the setting. A normal launch never creates or
// repairs it, so removing the entry outside the app is respected.
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "ClashMeter";
const START_MARKER: &str = "\" --autostart";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn startup_command(path: &Path) -> Result<String> {
    let executable = path
        .to_str()
        .ok_or(tr("Invalid executable path", "程序路径无效"))?;
    let executable = executable.strip_prefix(r"\\?\").unwrap_or(executable);
    let executable = if let Some(share) = executable.strip_prefix(r"UNC\") {
        format!(r"\\{share}")
    } else {
        executable.to_owned()
    };
    Ok(format!("\"{executable}{START_MARKER}"))
}

fn owns_startup(existing: &str, current: &str) -> bool {
    if existing == current {
        return true;
    }
    // Let the user turn off a previous copy after moving the executable,
    // but never modify a foreign command that happens to use the same name.
    existing
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix(START_MARKER))
        .filter(|s| !s.contains('"') && Path::new(s).is_absolute())
        .and_then(|s| Path::new(s).file_name())
        .is_some_and(|name| name.eq_ignore_ascii_case("ClashMeter.exe"))
}

fn registry_status(code: u32) -> Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32).to_string())
    }
}

struct RunKey(HKEY);

impl Drop for RunKey {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

impl RunKey {
    fn open(write: bool, create: bool) -> Result<Option<Self>> {
        let name = wide(RUN_KEY);
        let access = KEY_QUERY_VALUE | if write { KEY_SET_VALUE } else { 0 };
        let mut handle = ptr::null_mut();
        let code = unsafe {
            if create {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    name.as_ptr(),
                    0,
                    ptr::null_mut(),
                    REG_OPTION_NON_VOLATILE,
                    access,
                    ptr::null(),
                    &mut handle,
                    ptr::null_mut(),
                )
            } else {
                RegOpenKeyExW(HKEY_CURRENT_USER, name.as_ptr(), 0, access, &mut handle)
            }
        };
        if code == ERROR_FILE_NOT_FOUND && !create {
            return Ok(None);
        }
        registry_status(code)?;
        Ok(Some(Self(handle)))
    }

    fn read(&self) -> Result<Option<String>> {
        let mut text = [0_u16; 512];
        let mut bytes = std::mem::size_of_val(&text) as u32;
        let mut kind = 0;
        let status = unsafe {
            RegQueryValueExW(
                self.0,
                wide(VALUE_NAME).as_ptr(),
                ptr::null_mut(),
                &mut kind,
                text.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        registry_status(status)?;
        if kind != REG_SZ || bytes % 2 != 0 {
            return Err(tr(
                "Another startup entry has the same name. No changes were made.",
                "已存在其他同名启动项，未作修改。",
            )
            .into());
        }
        let value = &text[..bytes as usize / 2];
        let value = value.strip_suffix(&[0]).unwrap_or(value);
        String::from_utf16(value)
            .map(Some)
            .map_err(|_| tr("Could not read the startup entry.", "无法读取启动项。").into())
    }
}

pub fn startup_enabled() -> bool {
    let Ok(Some(key)) = RunKey::open(false, false) else {
        return false;
    };
    let Ok(Some(value)) = key.read() else {
        return false;
    };
    let Ok(path) = std::env::current_exe() else {
        return false;
    };
    startup_command(&path).is_ok_and(|command| owns_startup(&value, &command))
}

pub fn set_startup(enable: bool) -> Result<()> {
    let command = startup_command(&std::env::current_exe().map_err(|e| e.to_string())?)?;
    if enable && command.encode_utf16().count() > 260 {
        return Err(tr(
            "The startup command is too long. Move the app to a shorter path.",
            "启动命令过长，请将程序移至较短的路径。",
        )
        .into());
    }
    let Some(key) = RunKey::open(true, enable)? else {
        return Ok(());
    };
    let existing = key.read()?;
    if existing
        .as_ref()
        .is_some_and(|old| !owns_startup(old, &command))
    {
        return Err(tr(
            "Another startup entry has the same name. No changes were made.",
            "已存在其他同名启动项，未作修改。",
        )
        .into());
    }
    if enable && existing.as_ref() != Some(&command) {
        let value = wide(&command);
        registry_status(unsafe {
            RegSetValueExW(
                key.0,
                wide(VALUE_NAME).as_ptr(),
                0,
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            )
        })?;
    } else if !enable && existing.is_some() {
        registry_status(unsafe { RegDeleteValueW(key.0, wide(VALUE_NAME).as_ptr()) })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!(
                "ClashMeter-test-{}-{}-本地数据",
                std::process::id(),
                name
            ));
            fs::create_dir(&folder).unwrap();
            Self(folder)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            for file in ["traffic.sqlite3", "settings.json"] {
                let _ = fs::remove_file(self.0.join(file));
            }
            let _ = fs::remove_dir(&self.0);
        }
    }

    fn on(device: &str) -> Key {
        (
            "代理".into(),
            "Chrome · 示例".into(),
            "example.org".into(),
            device.into(),
        )
    }

    fn example() -> Key {
        on("local")
    }

    fn gap_key() -> Key {
        (
            "未知".into(),
            "未分摊".into(),
            "短连接或断开前的流量等".into(),
            "unassigned".into(),
        )
    }

    #[test]
    fn pending_and_stored_totals_match_after_reopen() {
        let dir = TempDir::new("records");
        let mut book = Book::open(&dir.0).unwrap();
        let rows = Rows::from([(example(), [3, 4])]);
        let gap = gap_key();
        book.accept(rows.clone(), Rows::new(), [0, 0]);
        assert_eq!(book.get("当前连接").unwrap(), rows);
        assert_eq!(book.first_day().unwrap(), None);
        book.accept(Rows::new(), rows.clone(), [2, 6]);
        assert_eq!(book.get("本次统计").unwrap()[&gap], [0, 2]);
        let first = book.get("今天").unwrap();
        assert_eq!(first[&example()], [3, 4]);
        assert_eq!(book.first_day().unwrap(), Some(Date::today().iso()));
        book.flush().unwrap();
        assert_eq!(book.get("今天").unwrap(), first);
        book.accept(Rows::new(), rows, [6, 7]);
        let combined = book.get("今天").unwrap();
        assert_eq!(combined[&example()], [6, 8]);
        assert_eq!(combined[&gap], [2, 5]);
        book.flush().unwrap();
        book.flush().unwrap();
        drop(book);
        let mut reopened = Book::open(&dir.0).unwrap();
        assert!(reopened.get("本次统计").unwrap().is_empty());
        for period in [
            "今天",
            "本月",
            "近 7 天",
            "近 30 天",
            "全部记录",
            &Date::today().iso(),
        ] {
            assert_eq!(reopened.get(period).unwrap(), combined);
        }
    }

    #[test]
    fn calendar_bounds_include_device_history_and_pending_days() {
        let dir = TempDir::new("calendar");
        let mut book = Book::open(&dir.0).unwrap();
        book.db
            .run("INSERT INTO usage VALUES('2025-04-01','代理','a','b',1,2)")
            .unwrap();
        let row = Rows::from([(example(), [11, 23])]);
        book.pending.insert("2024-02-29".into(), row.clone());
        assert_eq!(book.first_day().unwrap().as_deref(), Some("2024-02-29"));
        book.flush().unwrap();
        assert_eq!(book.first_day().unwrap().as_deref(), Some("2024-02-29"));
        assert_eq!(book.get("2024-02-29").unwrap(), row);
        assert!(book.get("2024-03-01").unwrap().is_empty());
    }

    #[test]
    fn legacy_schema_is_read_without_replacing_data() {
        let dir = TempDir::new("legacy");
        let mut book = Book::open(&dir.0).unwrap();
        book.db
            .run("INSERT INTO usage VALUES('2000-01-01','代理','chrome.exe','example.org',1,2)")
            .unwrap();
        book.db
            .run("INSERT INTO usage VALUES('2000-01-01','','','',2,3)")
            .unwrap();
        let old = book.get("2000-01-01").unwrap();
        assert_eq!(old.len(), 2);
        assert_eq!(
            old[&(
                "代理".into(),
                "chrome.exe".into(),
                "example.org".into(),
                String::new()
            )],
            [1, 2]
        );
        assert_eq!(book.get("全部记录").unwrap(), old);
        assert!(book.get("2000-01-02").unwrap().is_empty());
    }

    #[test]
    fn mixed_history_adds_equal_core_increments_once_and_preserves_old_rows() {
        let dir = TempDir::new("mixed");
        // Simulate an upgrade from a database that predates device tracking.
        {
            let db = Database::open(&dir.0.join("traffic.sqlite3")).unwrap();
            db.run("DROP TABLE usage_by_device").unwrap();
            db.run(
                "INSERT INTO usage VALUES
                ('2000-01-01','代理','Chrome · 示例','example.org',1,2),
                ('2000-01-01','','','',10,20),
                ('2000-01-02','代理','Chrome · 示例','example.org',1,2),
                ('2000-01-02','','','',10,20)",
            )
            .unwrap();
        }
        let mut book = Book::open(&dir.0).unwrap();
        let old = Rows::from([(on(""), [1, 2]), (gap_key(), [9, 18])]);
        assert_eq!(book.get("2000-01-01").unwrap(), old);
        assert_eq!(book.get("2000-01-02").unwrap(), old);
        book.pending.insert(
            "2000-01-02".into(),
            Rows::from([
                (on("local"), [2, 3]),
                (on("192.0.2.1"), [4, 7]),
                (Key::default(), [10, 20]),
            ]),
        );
        book.pending.insert(
            "2000-01-03".into(),
            Rows::from([(on("unknown"), [6, 8]), (Key::default(), [10, 20])]),
        );
        let mixed = Rows::from([
            (on(""), [1, 2]),
            (on("local"), [2, 3]),
            (on("192.0.2.1"), [4, 7]),
            (gap_key(), [13, 28]),
        ]);
        let all = Rows::from([
            (on(""), [2, 4]),
            (on("local"), [2, 3]),
            (on("192.0.2.1"), [4, 7]),
            (on("unknown"), [6, 8]),
            (gap_key(), [26, 58]),
        ]);
        assert_eq!(book.get("2000-01-02").unwrap(), mixed);
        assert_eq!(book.get("全部记录").unwrap(), all);
        assert_eq!(book.first_day().unwrap().as_deref(), Some("2000-01-01"));
        book.flush().unwrap();
        assert_eq!(book.get("全部记录").unwrap(), all);
        drop(book);

        let mut reopened = Book::open(&dir.0).unwrap();
        assert_eq!(reopened.first_day().unwrap().as_deref(), Some("2000-01-01"));
        assert_eq!(reopened.get("2000-01-01").unwrap(), old);
        assert_eq!(reopened.get("2000-01-02").unwrap(), mixed);
        assert_eq!(reopened.get("全部记录").unwrap(), all);
        let rows = reopened.db.read("2000-01-01", "2000-01-03").unwrap();
        assert_eq!(rows[&Key::default()], [40, 80]);
        let original = reopened
            .db
            .prepare("SELECT COUNT(*),SUM(up),SUM(down) FROM usage")
            .unwrap();
        assert!(original.next().unwrap());
        assert_eq!(
            [0, 1, 2].map(|i| original.string(i).unwrap()),
            ["4", "22", "44"]
        );
    }

    #[test]
    fn device_totals_survive_cache_flush_and_restart_without_splitting_the_gap() {
        let dir = TempDir::new("devices");
        let mut book = Book::open(&dir.0).unwrap();
        assert!(book.get("今天").unwrap().is_empty());
        let first = Rows::from([
            (on("local"), [2, 4]),
            (on("192.0.2.1"), [3, 5]),
            (on("2001:db8::1"), [7, 11]),
            (on("unknown"), [13, 17]),
        ]);
        book.accept(first.clone(), first.clone(), [30, 42]);
        assert_eq!(book.get("当前连接").unwrap(), first);
        assert_eq!(book.get("今天").unwrap()[&gap_key()], [5, 5]);
        book.flush().unwrap();
        assert_eq!(book.get("今天").unwrap()[&gap_key()], [5, 5]);
        let next = Rows::from([(on("local"), [3, 6]), (on("192.0.2.1"), [5, 9])]);
        book.accept(next.clone(), next.clone(), [8, 16]);
        assert_eq!(book.get("当前连接").unwrap(), next);
        let expected = Rows::from([
            (on("local"), [5, 10]),
            (on("192.0.2.1"), [8, 14]),
            (on("2001:db8::1"), [7, 11]),
            (on("unknown"), [13, 17]),
            (gap_key(), [5, 6]),
        ]);
        assert_eq!(book.get("今天").unwrap(), expected);
        assert_eq!(book.get("本次统计").unwrap(), expected);
        book.flush().unwrap();
        drop(book);
        let mut reopened = Book::open(&dir.0).unwrap();
        assert!(reopened.get("本次统计").unwrap().is_empty());
        assert!(reopened.get("当前连接").unwrap().is_empty());
        assert_eq!(reopened.get("今天").unwrap(), expected);
        assert_eq!(reopened.get("全部记录").unwrap(), expected);
        let raw = reopened.db.read("", "9999-12-31").unwrap();
        assert!(!raw.contains_key(&gap_key()));
        assert_eq!(raw[&Key::default()], [38, 58]);
    }

    #[test]
    fn failed_batch_is_rolled_back_for_retry() {
        let dir = TempDir::new("retry");
        let mut book = Book::open(&dir.0).unwrap();
        book.accept(
            Rows::new(),
            Rows::from([(example(), [u64::MAX, 2])]),
            [1, 2],
        );
        assert!(book.flush().is_err());
        assert!(!book.pending.is_empty());
        assert!(book.db.read("", "9999-12-31").unwrap().is_empty());
        book.pending
            .values_mut()
            .next()
            .unwrap()
            .insert(example(), [1, 2]);
        book.flush().unwrap();
        assert_eq!(book.get("全部记录").unwrap()[&example()], [1, 2]);
    }

    #[test]
    fn periods_are_inclusive_across_calendar_boundaries() {
        assert_eq!(Date(2024, 3, 1).range("近 7 天").0, "2024-02-24");
        assert_eq!(Date(2025, 3, 1).range("近 7 天").0, "2025-02-23");
        assert_eq!(Date(2025, 1, 5).range("近 30 天").0, "2024-12-07");
        assert_eq!(Date(2024, 12, 31).range("本月").0, "2024-12-01");
    }

    #[test]
    fn language_survives_restart_and_defaults_to_english_on_upgrade() {
        let dir = TempDir::new("locale");
        let path = dir.0.join("settings.json");
        assert_eq!(Settings::load(&dir.0).language, Language::English);
        for raw in [
            r#"{"start_hidden":true}"#,
            r#"{"start_hidden":true,"language":"unknown"}"#,
        ] {
            fs::write(&path, raw).unwrap();
            let mut prefs = Settings::load(&dir.0);
            assert_eq!(prefs.language, Language::English);
            assert!(prefs.start_hidden);
            for language in [Language::Chinese, Language::English] {
                prefs.language = language;
                prefs.save(&dir.0).unwrap();
                assert_eq!(Settings::load(&dir.0), prefs);
            }
        }
    }

    #[test]
    fn settings_preserve_valid_existing_values_and_default_to_merged() {
        let dir = TempDir::new("settings");
        let initial = Settings::load(&dir.0);
        assert!(!initial.split_profiles && initial.close_to_tray && !initial.start_hidden);
        let path = dir.0.join("settings.json");
        fs::write(&path, r#"{"split_profiles":true,"close_to_tray":123}"#).unwrap();
        let mut prefs = Settings::load(&dir.0);
        assert!(prefs.split_profiles && prefs.close_to_tray);
        prefs.close_to_tray = false;
        prefs.start_hidden = true;
        prefs.save(&dir.0).unwrap();
        assert_eq!(Settings::load(&dir.0), prefs);
        fs::write(path, "not JSON").unwrap();
        assert_eq!(Settings::load(&dir.0), initial);
    }

    #[test]
    fn startup_uses_only_quoted_app_path_and_rejects_foreign_commands() {
        // No registry I/O in tests.
        let app = startup_command(Path::new(r"\\?\D:\My Apps\流量\ClashMeter.exe")).unwrap();
        assert_eq!(app, r#""D:\My Apps\流量\ClashMeter.exe" --autostart"#);
        assert!(owns_startup(&app, &app));
        assert!(owns_startup(r#""C:\Old\ClashMeter.exe" --autostart"#, &app));
        assert!(!owns_startup(r#""D:\Other.exe" --autostart"#, &app));
        assert!(!owns_startup(r#""C:\Old\ClashMeter.exe" --extra"#, &app));
    }
}
