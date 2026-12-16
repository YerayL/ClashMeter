//! Read-only local Mihomo client and per-connection incremental accounting.
use crate::{
    pipe::LocalPipe,
    profiles::{browser_exe, is_browser, Profiles},
    Rows,
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    ffi::c_void,
    fs,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::PathBuf,
    ptr::{null, null_mut},
    time::{Duration, Instant, SystemTime},
};
use windows_sys::Win32::{
    NetworkManagement::IpHelper::{
        FreeMibTable, GetUnicastIpAddressTable, MIB_UNICASTIPADDRESS_ROW,
    },
    Networking::WinSock::{
        IpDadStateDeprecated, IpDadStatePreferred, AF_INET, AF_INET6, AF_UNSPEC,
    },
};

type Types = HashMap<String, String>;
type Endpoint = (IpAddr, u16, IpAddr, u16);
type Owners = HashMap<Endpoint, String>;
const UNKNOWN: &str = "未识别";
const LOCAL: &str = "local";
const UNKNOWN_DEVICE: &str = "unknown";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Offline,
    Invalid,
    NoPort,
    PipeOffline,
    PipeDenied,
    BadPipe,
    NoConfig,
    ReadConfig,
    BadKey,
    Http(u32),
}

impl Failure {
    // Translate on the UI thread so a language change also updates an
    // outstanding connection error before the next retry.
    pub fn label(self) -> String {
        use crate::i18n::tr;
        match self {
            Self::Offline => tr("Waiting for Clash", "等待 Clash 内核连接"),
            Self::Invalid => tr("Invalid Clash response", "Clash 返回的数据格式异常"),
            Self::NoPort => tr(
                "Enable local control in Clash",
                "请在 Clash 开启本机外部控制",
            ),
            Self::PipeOffline => tr("Waiting for Clash pipe", "等待 Clash 本机管道连接"),
            Self::PipeDenied => tr("Clash pipe access denied", "无权访问 Clash 本机管道"),
            Self::BadPipe => tr("Invalid local Clash pipe", "Clash 本机管道地址无效"),
            Self::NoConfig => tr("Clash Verge config not found", "未找到 Clash Verge 配置"),
            Self::ReadConfig => tr(
                "Cannot read Clash Verge config",
                "无法读取 Clash Verge 配置",
            ),
            Self::BadKey => tr("Invalid Clash secret", "Clash 控制密钥格式异常"),
            Self::Http(code) => {
                return format!("{} HTTP {code}", tr("Controller returned", "控制接口返回"))
            }
        }
        .into()
    }
}

pub struct Sample {
    pub live: Rows,
    pub delta: Rows,
    pub change: [u64; 2],
    pub count: usize,
}

#[derive(Default)]
pub struct Capture {
    client: Option<LocalClash>,
    profiles: Profiles,
    engine: Counter,
    last: Option<Instant>,
}

impl Capture {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn poll(&mut self) -> Result<Sample, Failure> {
        if self
            .last
            .is_some_and(|t| t.elapsed() > Duration::from_secs(8))
        {
            self.engine = Counter::default();
        }
        let result = self.read();
        if result.is_err() {
            self.client = None;
            self.engine = Counter::default();
        } else {
            self.last = Some(Instant::now());
        }
        result
    }

    fn read(&mut self) -> Result<Sample, Failure> {
        let root = std::env::var_os("APPDATA").ok_or(Failure::NoConfig)?;
        let path = PathBuf::from(root)
            .join("io.github.clash-verge-rev.clash-verge-rev")
            .join("clash-verge.yaml");
        let stamp = fs::metadata(&path)
            .and_then(|m| m.modified())
            .map_err(|_| Failure::NoConfig)?;
        if self.client.as_ref().map(|c| c.stamp) != Some(stamp) {
            let yaml = fs::read_to_string(path).map_err(|_| Failure::ReadConfig)?;
            self.client = Some(LocalClash::new(&yaml, stamp)?);
        }
        let client = self.client.as_mut().ok_or(Failure::Offline)?;
        client.refresh()?;
        let payload = client.get("/connections")?;
        self.engine.interfaces.update(&payload);
        let owners = socket_owners(&self.engine.needed(&payload), &mut self.profiles);
        self.engine.step(&payload, &client.types, &owners)
    }
}

// Read only top-level controller fields, never the subscription or node list.
fn field(yaml: &str, key: &str) -> Option<String> {
    let raw = yaml
        .trim_start_matches('\u{feff}')
        .lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))?
        .trim();
    if raw.starts_with('"') {
        return serde_json::Deserializer::from_str(raw)
            .into_iter::<String>()
            .next()?
            .ok();
    }
    if let Some(value) = raw.strip_prefix('\'') {
        let mut chars = value.chars().peekable();
        let mut out = String::new();
        while let Some(c) = chars.next() {
            if c == '\'' {
                if chars.peek() != Some(&'\'') {
                    return Some(out);
                }
                chars.next();
            }
            out.push(c);
        }
        return None;
    }
    let end = raw
        .match_indices('#')
        .find(|(i, _)| *i == 0 || raw[..*i].ends_with(char::is_whitespace))
        .map_or(raw.len(), |(i, _)| i);
    Some(raw[..end].trim().to_owned())
}

fn controller(yaml: &str) -> Result<(&'static str, u16, String), Failure> {
    let address = field(yaml, "external-controller").ok_or(Failure::NoPort)?;
    let (host, port) = address.trim().rsplit_once(':').ok_or(Failure::NoPort)?;
    let host = match host {
        "" | "127.0.0.1" | "0.0.0.0" => "127.0.0.1",
        s if s.eq_ignore_ascii_case("localhost") => "127.0.0.1",
        "[::1]" | "[::]" => "[::1]",
        _ => return Err(Failure::NoPort),
    };
    let port = port
        .parse::<u16>()
        .ok()
        .filter(|v| *v > 0)
        .ok_or(Failure::NoPort)?;
    let secret = field(yaml, "secret").unwrap_or_default();
    if secret.chars().any(char::is_control) {
        return Err(Failure::BadKey);
    }
    Ok((host, port, secret))
}

type Internet = *mut c_void;
#[link(name = "winhttp")]
unsafe extern "system" {
    fn WinHttpOpen(
        agent: *const u16,
        access: u32,
        proxy: *const u16,
        bypass: *const u16,
        flags: u32,
    ) -> Internet;
    fn WinHttpConnect(session: Internet, host: *const u16, port: u16, reserved: u32) -> Internet;
    fn WinHttpOpenRequest(
        connection: Internet,
        verb: *const u16,
        path: *const u16,
        version: *const u16,
        referer: *const u16,
        accept: *const *const u16,
        flags: u32,
    ) -> Internet;
    fn WinHttpSetTimeouts(h: Internet, resolve: i32, connect: i32, send: i32, recv: i32) -> i32;
    fn WinHttpSetOption(h: Internet, option: u32, value: *mut c_void, size: u32) -> i32;
    fn WinHttpSendRequest(
        h: Internet,
        headers: *const u16,
        len: u32,
        data: *mut c_void,
        bytes: u32,
        total: u32,
        ctx: usize,
    ) -> i32;
    fn WinHttpReceiveResponse(h: Internet, reserved: *mut c_void) -> i32;
    fn WinHttpQueryHeaders(
        h: Internet,
        what: u32,
        name: *const u16,
        out: *mut c_void,
        size: *mut u32,
        index: *mut u32,
    ) -> i32;
    fn WinHttpReadData(h: Internet, out: *mut c_void, size: u32, read: *mut u32) -> i32;
    fn WinHttpCloseHandle(h: Internet) -> i32;
}

struct Http(Internet);
impl Http {
    fn new(raw: Internet) -> Result<Self, Failure> {
        if raw.is_null() {
            Err(Failure::Offline)
        } else {
            Ok(Self(raw))
        }
    }
}
impl Drop for Http {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

struct ControllerHttp {
    // Field order closes the connection before its parent session.
    connection: Http,
    _session: Http,
    headers: Vec<u16>,
}

impl ControllerHttp {
    fn new(host: &str, port: u16, secret: &str) -> Result<Self, Failure> {
        let headers = if secret.is_empty() {
            vec![0]
        } else {
            wide(&format!("Authorization: Bearer {secret}\r\n"))
        };
        // WINHTTP_ACCESS_TYPE_NO_PROXY, numeric loopback host only.
        let session =
            Http::new(unsafe { WinHttpOpen(wide("ClashMeter").as_ptr(), 1, null(), null(), 0) })?;
        if unsafe { WinHttpSetTimeouts(session.0, 2000, 2000, 2000, 2000) } == 0 {
            return Err(Failure::Offline);
        }
        let connection =
            Http::new(unsafe { WinHttpConnect(session.0, wide(host).as_ptr(), port, 0) })?;
        Ok(Self {
            connection,
            _session: session,
            headers,
        })
    }

    fn get(&self, path: &str) -> Result<Vec<u8>, Failure> {
        let request = Http::new(unsafe {
            WinHttpOpenRequest(
                self.connection.0,
                wide("GET").as_ptr(),
                wide(path).as_ptr(),
                wide("HTTP/1.1").as_ptr(),
                null(),
                null(),
                0,
            )
        })?;
        // Disable cookies, redirects and automatic authentication. Fail closed.
        let mut disabled = 1u32 | 2 | 4;
        let mut status = 0u32;
        let mut size = 4;
        unsafe {
            if WinHttpSetOption(request.0, 63, (&mut disabled as *mut u32).cast(), 4) == 0
                || WinHttpSendRequest(
                    request.0,
                    self.headers.as_ptr(),
                    (self.headers.len() - 1) as u32,
                    null_mut(),
                    0,
                    0,
                    0,
                ) == 0
                || WinHttpReceiveResponse(request.0, null_mut()) == 0
                || WinHttpQueryHeaders(
                    request.0,
                    19 | 0x20000000,
                    null(),
                    (&mut status as *mut u32).cast(),
                    &mut size,
                    null_mut(),
                ) == 0
            {
                return Err(Failure::Offline);
            }
        }
        if status != 200 {
            return Err(Failure::Http(status));
        }
        let mut body = Vec::new();
        let mut buf = [0u8; 16384];
        loop {
            let mut read = 0;
            if unsafe {
                WinHttpReadData(
                    request.0,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &mut read,
                )
            } == 0
            {
                return Err(Failure::Offline);
            }
            if read == 0 {
                break;
            }
            if body.len() + read as usize > 64 * 1024 * 1024 {
                return Err(Failure::Invalid);
            }
            body.extend_from_slice(&buf[..read as usize]);
        }
        Ok(body)
    }
}

struct LocalClash {
    http: Option<ControllerHttp>,
    pipe: Option<LocalPipe>,
    stamp: SystemTime,
    refreshed: Option<Instant>,
    types: Types,
}

impl LocalClash {
    fn new(yaml: &str, stamp: SystemTime) -> Result<Self, Failure> {
        let path = field(yaml, "external-controller-pipe").unwrap_or_default();
        let pipe = LocalPipe::parse(&path);
        let http = match controller(yaml) {
            Ok((host, port, secret)) => Some(ControllerHttp::new(host, port, &secret)?),
            Err(Failure::NoPort) if pipe.is_some() => None,
            Err(Failure::NoPort) if !path.is_empty() => return Err(Failure::BadPipe),
            Err(error) => return Err(error),
        };
        Ok(Self {
            http,
            pipe,
            stamp,
            refreshed: None,
            types: Types::new(),
        })
    }

    fn get(&mut self, path: &str) -> Result<Value, Failure> {
        // A configured TCP listener may be disabled. Only switch transports
        // when it is unreachable, never on a rejection or invalid response.
        let body = match &self.http {
            Some(client) => match (client.get(path), &mut self.pipe) {
                (Err(Failure::Offline), Some(pipe)) => {
                    self.http = None;
                    pipe.get(path)?
                }
                (result, _) => result?,
            },
            None => self.pipe.as_mut().ok_or(Failure::NoPort)?.get(path)?,
        };
        serde_json::from_slice(&body).map_err(|_| Failure::Invalid)
    }

    fn refresh(&mut self) -> Result<(), Failure> {
        if self
            .refreshed
            .is_some_and(|t| t.elapsed() < Duration::from_secs(60))
        {
            return Ok(());
        }
        let data = self.get("/proxies")?;
        self.types = data["proxies"]
            .as_object()
            .ok_or(Failure::Invalid)?
            .iter()
            .map(|(name, item)| {
                (
                    name.clone(),
                    item["type"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect();
        self.refreshed = Some(Instant::now());
        Ok(())
    }
}

// Windows owner table follows.

#[link(name = "iphlpapi")]
unsafe extern "system" {
    fn GetExtendedTcpTable(
        buffer: *mut c_void,
        size: *mut u32,
        sort: i32,
        family: u32,
        class: i32,
        reserved: u32,
    ) -> u32;
}

fn canonical(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v) => v.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        _ => ip,
    }
}

// This is Windows' own unicast address table, not a list of peers or routes.
// No packets are sent. An unavailable table must not imply that every IP is remote.
fn interface_addresses() -> Option<HashSet<IpAddr>> {
    let mut table = null_mut();
    if unsafe { GetUnicastIpAddressTable(AF_UNSPEC, &mut table) } != 0 || table.is_null() {
        return None;
    }
    let mut addresses = HashSet::new();
    // The OS allocates NumEntries rows starting at the variable-length Table field.
    // Read only the union member indicated by si_family and copy out the address.
    unsafe {
        let start = std::ptr::addr_of!((*table).Table).cast::<MIB_UNICASTIPADDRESS_ROW>();
        for row in std::slice::from_raw_parts(start, (*table).NumEntries as usize) {
            if row.DadState != IpDadStatePreferred && row.DadState != IpDadStateDeprecated {
                continue;
            }
            let ip = match row.Address.si_family {
                AF_INET => IpAddr::V4(Ipv4Addr::from(
                    row.Address.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes(),
                )),
                AF_INET6 => IpAddr::V6(Ipv6Addr::from(row.Address.Ipv6.sin6_addr.u.Byte)),
                _ => continue,
            };
            addresses.insert(canonical(ip));
        }
        FreeMibTable(table.cast());
    }
    Some(addresses)
}

fn parse_ip(raw: &str) -> Option<IpAddr> {
    // A link-local IPv6 source may include a zone ID. Do not record adapter names.
    let raw = raw.trim();
    let raw = raw
        .strip_prefix('[')
        .and_then(|x| x.strip_suffix(']'))
        .unwrap_or(raw);
    let addr = match raw.split_once('%') {
        Some((addr, zone)) if !zone.is_empty() && !zone.contains('%') => {
            IpAddr::V6(addr.parse().ok()?)
        }
        _ => raw.parse().ok()?,
    };
    let ip = canonical(addr);
    if ip.is_unspecified()
        || ip.is_multicast()
        || matches!(ip, IpAddr::V4(v4) if v4.is_broadcast() || v4.octets()[0] == 0)
    {
        return None;
    }
    Some(ip)
}

fn source_ip(md: &Value) -> Option<IpAddr> {
    parse_ip(md["sourceIP"].as_str()?)
}

#[derive(Default)]
struct Interfaces {
    addresses: Option<HashSet<IpAddr>>,
    checked: Option<Instant>,
}

impl Interfaces {
    fn update(&mut self, data: &Value) {
        if self
            .checked
            .is_some_and(|t| t.elapsed() < Duration::from_secs(10))
        {
            return;
        }
        let needed = data["connections"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| source_ip(&c["metadata"]))
            .any(|ip| !ip.is_loopback());
        if needed {
            self.addresses = interface_addresses();
            self.checked = Some(Instant::now());
        }
    }

    fn local(&self, ip: IpAddr) -> bool {
        ip.is_loopback() || self.addresses.as_ref().is_some_and(|ips| ips.contains(&ip))
    }

    fn device(&self, md: &Value) -> String {
        match source_ip(md) {
            Some(ip) if self.local(ip) => LOCAL.into(),
            Some(ip) if self.addresses.is_some() => ip.to_string(),
            _ => UNKNOWN_DEVICE.into(),
        }
    }
}

fn port(v: &Value) -> Option<u16> {
    v.as_u64()
        .and_then(|p| u16::try_from(p).ok())
        .or_else(|| v.as_str()?.parse().ok())
}

fn endpoint(md: &Value, interfaces: &Interfaces) -> Option<Endpoint> {
    if !md["network"]
        .as_str()
        .unwrap_or("tcp")
        .eq_ignore_ascii_case("tcp")
    {
        return None;
    }
    let src = source_ip(md)?;
    let dst = parse_ip(md["inboundIP"].as_str()?)?;
    if !interfaces.local(src) || !interfaces.local(dst) {
        return None;
    }
    Some((
        src,
        port(&md["sourcePort"])?,
        dst,
        port(&md["inboundPort"])?,
    ))
}

fn ipv6(words: &[u32]) -> IpAddr {
    let mut bytes = [0u8; 16];
    for (chunk, word) in bytes.chunks_exact_mut(4).zip(words) {
        chunk.copy_from_slice(&word.to_ne_bytes());
    }
    canonical(IpAddr::V6(Ipv6Addr::from(bytes)))
}

fn socket_owners(wanted: &HashSet<Endpoint>, profiles: &mut Profiles) -> Owners {
    let mut out = Owners::new();
    if wanted.is_empty() {
        return out;
    }
    let mut names = HashMap::new();
    for (family, width) in [(2, 6), (23, 14)] {
        // DWORD count followed by MIB_TCPROW_OWNER_PID or MIB_TCP6ROW_OWNER_PID.
        let mut buf = vec![0u32; 4096];
        for _ in 0..3 {
            let mut size = (buf.len() * 4) as u32;
            let rc =
                unsafe { GetExtendedTcpTable(buf.as_mut_ptr().cast(), &mut size, 0, family, 5, 0) };
            if rc == 122 && size < 64 * 1024 * 1024 {
                buf.resize((size as usize).div_ceil(4) + 1024, 0);
                continue;
            }
            if rc != 0 {
                break;
            }
            for row in buf[1..].chunks_exact(width).take(buf[0] as usize) {
                let pid = row[width - 1];
                let state = if family == 2 { row[0] } else { row[12] };
                if pid == 0 || !(5..=10).contains(&state) {
                    continue;
                }
                let ip4 = |word: u32| IpAddr::V4(Ipv4Addr::from(word.to_ne_bytes()));
                let port = |word: u32| u16::from_be(word as u16);
                let key = if family == 2 {
                    (ip4(row[1]), port(row[2]), ip4(row[3]), port(row[4]))
                } else {
                    (
                        ipv6(&row[..4]),
                        port(row[5]),
                        ipv6(&row[6..10]),
                        port(row[11]),
                    )
                };
                if !wanted.contains(&key) {
                    continue;
                }
                if let Some(name) = names
                    .entry(pid)
                    .or_insert_with(|| profiles.owner(pid))
                    .as_ref()
                {
                    out.insert(key, name.to_owned());
                }
            }
            break;
        }
    }
    out
}

fn route(conn: &Value, types: &Types) -> &'static str {
    let Some(name) = conn["chains"][0].as_str() else {
        return "未知";
    };
    let kind = match types.get(name) {
        Some(t) => t.as_str(),
        None if matches!(
            name,
            "DIRECT" | "REJECT" | "REJECT-DROP" | "PASS" | "COMPATIBLE"
        ) =>
        {
            name
        }
        _ => return "未知",
    };
    match kind.to_ascii_lowercase().replace('-', "").as_str() {
        "direct" => "直连",
        "reject" | "rejectdrop" | "pass" | "compatible" => "其他",
        "anytls" | "vmess" | "vless" | "trojan" | "ss" | "ssr" | "shadowsocks" | "shadowsocksr"
        | "snell" | "socks5" | "http" | "https" | "hysteria" | "hysteria2" | "wireguard"
        | "tuic" | "ssh" | "mieru" | "masque" | "trusttunnel" | "sudoku" | "shadowquic"
        | "tailscale" => "代理",
        _ => "未知",
    }
}

fn nonempty<'a>(md: &'a Value, fields: &[&str]) -> &'a str {
    fields
        .iter()
        .find_map(|key| md[*key].as_str().filter(|s| !s.is_empty()))
        .unwrap_or("")
}

fn process(md: &Value) -> &str {
    nonempty(md, &["process", "processPath"])
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .trim()
}

fn destination(md: &Value) -> String {
    let raw = nonempty(md, &["host", "sniffHost", "destinationIP"]);
    let raw = raw.split_once("://").map_or(raw, |(_, v)| v);
    let domain = raw
        .split(|c: char| c.is_whitespace() || matches!(c, '/' | '\\' | '?' | '#'))
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("")
        .trim_end_matches('.');
    if domain.is_empty() {
        "域名未知".into()
    } else {
        domain.chars().take(255).collect::<String>().to_lowercase()
    }
}

struct Previous {
    start: String,
    bytes: [u64; 2],
    app: String,
    resolved: bool,
}

#[derive(Default)]
struct Counter {
    previous: HashMap<String, Previous>,
    last: Option<[u64; 2]>,
    interfaces: Interfaces,
}

fn add(rows: &mut Rows, key: (String, String, String, String), bytes: [u64; 2]) {
    let total = rows.entry(key).or_default();
    for i in 0..2 {
        total[i] = total[i].saturating_add(bytes[i]);
    }
}

impl Counter {
    fn prior(&self, conn: &Value) -> Option<&Previous> {
        let prev = self.previous.get(conn["id"].as_str()?)?;
        (prev.start == conn["start"].as_str().unwrap_or("")).then_some(prev)
    }

    fn needed(&self, data: &Value) -> HashSet<Endpoint> {
        data["connections"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|conn| {
                let md = &conn["metadata"];
                let exe = process(md);
                if !exe.is_empty() && !is_browser(exe) {
                    return None;
                }
                if self.prior(conn).is_some_and(|old| old.resolved) {
                    return None;
                }
                endpoint(md, &self.interfaces)
            })
            .collect()
    }

    fn step(&mut self, data: &Value, types: &Types, owners: &Owners) -> Result<Sample, Failure> {
        let now = [
            data["uploadTotal"].as_u64().ok_or(Failure::Invalid)?,
            data["downloadTotal"].as_u64().ok_or(Failure::Invalid)?,
        ];
        let reset = match self.last {
            None => true,
            Some(last) => now[0] < last[0] || now[1] < last[1],
        };
        let mut change = [0, 0];
        if reset {
            self.previous.clear();
        } else if let Some(last) = self.last {
            change = [now[0] - last[0], now[1] - last[1]];
        }
        let mut current = HashMap::new();
        let mut live = Rows::new();
        let mut delta = Rows::new();
        let conns = match data.get("connections") {
            Some(Value::Array(xs)) => xs.as_slice(),
            Some(Value::Null) => &[],
            _ => return Err(Failure::Invalid),
        };
        for conn in conns {
            let id = conn["id"].as_str().ok_or(Failure::Invalid)?;
            if current.contains_key(id) {
                continue;
            }
            let start = conn["start"].as_str().unwrap_or("");
            let md = &conn["metadata"];
            let prev = self.prior(conn);
            // For remote or indeterminate clients, even a process reported by
            // Mihomo can describe a local intermediary rather than the source.
            let device = self.interfaces.device(md);
            let local = device == LOCAL;
            let exe = if local { process(md) } else { "" };
            let mut app = exe;
            let mut resolved = local;
            if local && (exe.is_empty() || is_browser(exe)) {
                // An initial owner lookup can race Windows' socket table. Keep the
                // first sample but retry until a browser's actual PID is known.
                resolved = false;
                let cached = prev.filter(|p| p.resolved).map(|p| p.app.as_str());
                let matched = cached.or_else(|| {
                    endpoint(md, &self.interfaces)
                        .and_then(|ep| owners.get(&ep))
                        .map(String::as_str)
                });
                if let Some(label) = matched {
                    if exe.is_empty() || browser_exe(label).eq_ignore_ascii_case(exe) {
                        app = label;
                        resolved = true;
                    }
                }
            }
            let app: String = if app.is_empty() {
                UNKNOWN.into()
            } else {
                app.chars().take(260).collect()
            };
            let bytes = [
                conn["upload"].as_u64().ok_or(Failure::Invalid)?,
                conn["download"].as_u64().ok_or(Failure::Invalid)?,
            ];
            let key = (
                route(conn, types).to_owned(),
                app.clone(),
                destination(md),
                device,
            );
            add(&mut live, key.clone(), bytes);
            if !reset {
                let old = prev.map_or([0, 0], |p| p.bytes);
                if bytes != old && bytes[0] >= old[0] && bytes[1] >= old[1] {
                    add(&mut delta, key, [bytes[0] - old[0], bytes[1] - old[1]]);
                }
            }
            current.insert(
                id.to_owned(),
                Previous {
                    start: start.to_owned(),
                    bytes,
                    app,
                    resolved,
                },
            );
        }
        self.previous = current;
        self.last = Some(now);
        Ok(Sample {
            live,
            delta,
            change,
            count: conns.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn payload(up: u64, down: u64) -> Value {
        json!({
            "uploadTotal":up+100, "downloadTotal":down+100,
            "connections":[{"id":"a","start":"t1","chains":["node","group"],
                "upload":up,"download":down,
                "metadata":{"network":"tcp","sourceIP":"127.0.0.1","sourcePort":"50001",
                    "inboundIP":"127.0.0.1","inboundPort":7897,"process":"chrome.exe","host":"example.org"}}]
        })
    }

    #[test]
    fn loopback_config_only() {
        let (host, port, secret) =
            controller("\u{feff}external-controller: '0.0.0.0:9090'\nsecret: \"a b#c\" # note")
                .unwrap();
        assert_eq!((host, port, secret.as_str()), ("127.0.0.1", 9090, "a b#c"));
        assert!(controller("external-controller: 192.0.2.3:9090").is_err());
        assert!(controller("  external-controller: 127.0.0.1:9090").is_err());
        assert!(
            controller("external-controller: localhost:9090\nsecret: \"injected\\nheader\"")
                .is_err()
        );
        assert_eq!(
            controller("external-controller: '[::1]:9999'\nsecret: 'a''b'")
                .unwrap()
                .2,
            "a'b"
        );
    }

    #[test]
    fn verge_pipe_only_configs() {
        for yaml in [
            "external-controller: ''\nexternal-controller-pipe: \\\\.\\pipe\\verge-mihomo-sidecar-release-fe01\nsecret: test",
            "\u{feff}external-controller-pipe: '\\\\.\\pipe\\verge-mihomo' # local",
            r#"external-controller-pipe: "\\\\.\\pipe\\verge-mihomo""#,
        ] {
            let client = LocalClash::new(yaml, SystemTime::UNIX_EPOCH).unwrap();
            assert!(client.pipe.is_some() && client.http.is_none());
        }
        for yaml in [
            "mixed-port: 7897\nexternal-controller: ''",
            "external-controller: 0.0.0.0:0",
            "  external-controller-pipe: \\\\.\\pipe\\fake",
            "external-controller-pipe: \\\\host\\pipe\\remote",
        ] {
            assert!(LocalClash::new(yaml, SystemTime::UNIX_EPOCH).is_err());
        }
        assert_eq!(
            controller("external-controller: ':9097'").unwrap(),
            ("127.0.0.1", 9097, String::new())
        );
    }

    #[test]
    fn route_and_destination_privacy() {
        let types = Types::from([
            ("node".into(), "AnyTLS".into()),
            ("local".into(), "Direct".into()),
        ]);
        for (name, expected) in [
            ("node", "代理"),
            ("DIRECT", "直连"),
            ("local", "直连"),
            ("REJECT", "其他"),
            ("group", "未知"),
        ] {
            assert_eq!(route(&json!({"chains":[name,"group"]}), &types), expected);
        }
        assert_eq!(
            destination(&json!({"host":"https://name@Example.ORG/path?q=secret"})),
            "example.org"
        );
        assert_eq!(
            process(&json!({"processPath":r"C:\Private\app.exe"})),
            "app.exe"
        );
        assert_eq!(
            canonical("::ffff:127.0.0.1".parse().unwrap()),
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        );
    }

    #[test]
    fn delayed_owner_and_full_endpoint_match() {
        let mut c = Counter::default();
        let types = Types::new();
        let data = payload(10, 20);
        let ep = endpoint(&data["connections"][0]["metadata"], &c.interfaces).unwrap();
        let wrong_port = (ep.0, ep.1, ep.2, 9000);
        let first = c
            .step(
                &data,
                &types,
                &Owners::from([(wrong_port, "other.exe".into())]),
            )
            .unwrap();
        assert_eq!(first.live.keys().next().unwrap().1, "chrome.exe");
        assert!(c.needed(&data).contains(&ep));
        let label = "Gemini (Chrome) · #654321";
        let second = c
            .step(
                &payload(21, 22),
                &types,
                &Owners::from([(ep, label.into())]),
            )
            .unwrap();
        assert_eq!(
            second.delta[&(
                "未知".into(),
                label.into(),
                "example.org".into(),
                LOCAL.into()
            )],
            [11, 2]
        );
        assert!(c.needed(&data).is_empty());
    }

    #[test]
    fn nonlocal_or_udp_connections_do_not_get_tcp_owners() {
        let mut data = payload(10, 20);
        let interfaces = Interfaces::default();
        let md = &mut data["connections"][0]["metadata"];
        md["network"] = json!("udp");
        assert!(endpoint(md, &interfaces).is_none());
        md["network"] = json!("tcp");
        md["sourceIP"] = json!("192.0.2.1");
        assert!(endpoint(md, &interfaces).is_none());
    }

    fn known_interfaces() -> Interfaces {
        Interfaces {
            addresses: Some(HashSet::from([
                "192.0.2.10".parse().unwrap(),
                "2001:db8::1".parse().unwrap(),
            ])),
            checked: Some(Instant::now()),
        }
    }

    #[test]
    fn device_normalization_and_unknown_sources() {
        let interfaces = known_interfaces();
        for (raw, expected) in [
            ("127.0.0.2", LOCAL),
            ("::1", LOCAL),
            ("::ffff:127.0.0.1", LOCAL),
            ("::ffff:192.0.2.10", LOCAL),
            ("2001:0DB8::0001", LOCAL),
            ("::ffff:192.0.2.27", "192.0.2.27"),
            ("2001:0DB8::0027", "2001:db8::27"),
            ("[fe80::003%14]", "fe80::3"),
            ("0.0.0.0", UNKNOWN_DEVICE),
            ("::ffff:0.0.0.0", UNKNOWN_DEVICE),
            ("::", UNKNOWN_DEVICE),
            ("224.0.0.1", UNKNOWN_DEVICE),
            ("255.255.255.255", UNKNOWN_DEVICE),
            ("ff02::1", UNKNOWN_DEVICE),
            ("not-an-ip", UNKNOWN_DEVICE),
        ] {
            assert_eq!(interfaces.device(&json!({"sourceIP":raw})), expected);
        }
        assert_eq!(interfaces.device(&json!({})), UNKNOWN_DEVICE);
        assert_eq!(
            Interfaces::default().device(&json!({"sourceIP":"192.0.2.10"})),
            UNKNOWN_DEVICE
        );
    }

    #[test]
    fn only_local_tcp_clients_can_borrow_owners() {
        let mut data = payload(10, 20);
        let md = &mut data["connections"][0]["metadata"];
        md["sourceIP"] = json!("::ffff:192.0.2.10");
        md["inboundIP"] = json!("192.0.2.10");
        let interfaces = known_interfaces();
        let ep = endpoint(md, &interfaces).unwrap();
        assert_eq!(ep.0.to_string(), "192.0.2.10");
        let mut c = Counter {
            interfaces,
            ..Counter::default()
        };
        let owners = Owners::from([(ep, "Gemini (Chrome) · #123456".into())]);
        let first = c.step(&data, &Types::new(), &owners).unwrap();
        assert_eq!(
            first.live.keys().next().unwrap().1,
            "Gemini (Chrome) · #123456"
        );
        for raw in ["192.0.2.11", "invalid"] {
            data["connections"][0]["metadata"]["sourceIP"] = json!(raw);
            assert!(c.needed(&data).is_empty());
            let sample = c.step(&data, &Types::new(), &owners).unwrap();
            assert_eq!(sample.live.keys().next().unwrap().1, UNKNOWN);
        }
    }

    #[test]
    fn per_device_domain_and_route_deltas_survive_resets() {
        let mut c = Counter {
            interfaces: known_interfaces(),
            ..Counter::default()
        };
        let types = Types::from([("node".into(), "AnyTLS".into())]);
        let mut data = json!({"connections":[], "uploadTotal":0,"downloadTotal":0});
        c.step(&data, &types, &Owners::new()).unwrap();
        for (n, (ip, network, chain)) in [
            ("192.0.2.10", "tcp", "node"),
            ("192.0.2.11", "tcp", "node"),
            ("::ffff:192.0.2.11", "udp", "node"),
            ("192.0.2.11", "udp", "DIRECT"),
            ("2001:DB8::33", "udp", "node"),
            ("", "tcp", "node"),
        ]
        .iter()
        .enumerate()
        {
            data["connections"].as_array_mut().unwrap().push(json!({
                "id":n.to_string(), "start":"t", "chains":[chain,"selector"],
                "upload":n+1, "download":1,
                "metadata":{"sourceIP":ip,"network":network,"process":"chrome.exe","host":"same.example"}
            }));
        }
        data["uploadTotal"] = json!(21);
        data["downloadTotal"] = json!(6);
        let first = c.step(&data, &types, &Owners::new()).unwrap();
        assert_eq!(first.change, [21, 6]);
        assert_eq!(first.delta, first.live);
        assert_eq!(first.live.len(), 5);
        let key = |route: &str, app: &str, ip: &str| {
            (
                route.to_string(),
                app.to_string(),
                "same.example".to_owned(),
                ip.to_string(),
            )
        };
        assert_eq!(first.live[&key("代理", "chrome.exe", LOCAL)], [1, 1]);
        assert_eq!(first.live[&key("代理", UNKNOWN, "192.0.2.11")], [5, 2]);
        assert_eq!(first.live[&key("直连", UNKNOWN, "192.0.2.11")], [4, 1]);
        assert_eq!(first.live[&key("代理", UNKNOWN, "2001:db8::33")], [5, 1]);
        assert_eq!(first.live[&key("代理", UNKNOWN, UNKNOWN_DEVICE)], [6, 1]);
        data["uploadTotal"] = json!(20);
        let reset = c.step(&data, &types, &Owners::new()).unwrap();
        assert!(reset.delta.is_empty());
        assert_eq!(reset.change, [0, 0]);
        data["connections"][4]["upload"] = json!(7);
        data["uploadTotal"] = json!(22);
        let next = c.step(&data, &types, &Owners::new()).unwrap();
        assert_eq!(next.delta.len(), 1);
        assert_eq!(next.delta[&key("代理", UNKNOWN, "2001:db8::33")], [2, 0]);
    }

    #[test]
    fn loopback_only_does_not_require_interface_listing() {
        let mut interfaces = Interfaces::default();
        interfaces.update(&payload(10, 20));
        assert!(interfaces.checked.is_none());
        assert_eq!(interfaces.device(&json!({"sourceIP":"::1"})), LOCAL);
    }

    #[test]
    fn baseline_owner_reuse_rollbacks_and_reconnections() {
        let mut c = Counter::default();
        let types = Types::from([("node".into(), "Vless".into())]);
        let data = payload(10, 20);
        let ep = endpoint(&data["connections"][0]["metadata"], &c.interfaces).unwrap();
        let label = "Gemini (Chrome) · #123456";
        let key = (
            "代理".into(),
            label.into(),
            "example.org".into(),
            LOCAL.into(),
        );
        assert!(c.needed(&data).contains(&ep));
        let sample = c
            .step(&data, &types, &Owners::from([(ep, label.into())]))
            .unwrap();
        assert_eq!(sample.count, 1);
        assert_eq!(sample.live[&key], [10, 20]);
        assert_eq!(sample.change, [0, 0]);
        assert!(sample.delta.is_empty());
        assert!(c.needed(&data).is_empty());
        let sample = c.step(&payload(12, 25), &types, &Owners::new()).unwrap();
        assert_eq!(sample.delta[&key], [2, 5]);
        assert_eq!(sample.change, [2, 5]);
        let closed = json!({"uploadTotal":120,"downloadTotal":131,"connections":null});
        let sample = c.step(&closed, &types, &Owners::new()).unwrap();
        assert!(sample.delta.is_empty());
        assert_eq!(sample.change, [8, 6]);
        let mut reopened = payload(21, 32);
        reopened["uploadTotal"] = json!(141);
        reopened["downloadTotal"] = json!(163);
        let sample = c.step(&reopened, &types, &Owners::new()).unwrap();
        assert!(!sample.delta.contains_key(&key));
        assert_eq!(sample.delta.values().next(), Some(&[21, 32]));
        let sample = c.step(&payload(1, 37), &types, &Owners::new()).unwrap();
        assert_eq!(sample.change, [0, 0]);
        assert!(sample.delta.is_empty());
    }
}
