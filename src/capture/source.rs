//! Discover one local client. A single active reader avoids double counting
//! when both apps are installed, or FlClash also keeps its own usage log.
use super::{socket_owners, Config, Counter, Failure, LocalClash, Profiles, Sample};
use crate::storage::flclash::Usage;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
    System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    },
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Client {
    #[default]
    Auto,
    Verge,
    FlClash,
}

impl Client {
    pub fn code(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Verge => "verge",
            Self::FlClash => "flclash",
        }
    }

    pub fn from_code(value: Option<&str>) -> Self {
        match value {
            Some("verge") => Self::Verge,
            Some("flclash") => Self::FlClash,
            _ => Self::Auto,
        }
    }
}

// Rank the clients by their running cores without reading any command lines.
fn running() -> (bool, bool) {
    let (mut verge, mut fl) = (false, false);
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot != INVALID_HANDLE_VALUE {
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut ok = Process32FirstW(snapshot, &mut entry);
            while ok != 0 {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let named = |exe: &str| {
                    len == exe.len()
                        && entry.szExeFile[..len]
                            .iter()
                            .zip(exe.bytes())
                            .all(|(&ch, ascii)| ch < 128 && (ch as u8).eq_ignore_ascii_case(&ascii))
                };
                if named("verge-mihomo.exe") || named("verge-mihomo-alpha.exe") {
                    verge = true;
                } else if named("FlClashCore.exe") {
                    fl = true;
                }
                if verge && fl {
                    break;
                }
                ok = Process32NextW(snapshot, &mut entry);
            }
            CloseHandle(snapshot);
        }
    }
    (verge, fl)
}

#[derive(Clone, PartialEq, Eq)]
struct Location {
    client: Client,
    dir: PathBuf,
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

impl Location {
    fn candidates(root: &Path, pref: Client) -> Vec<Self> {
        let mut result = Vec::new();
        if pref != Client::FlClash {
            let dir = root.join("io.github.clash-verge-rev.clash-verge-rev");
            if dir.join("clash-verge.yaml").is_file() {
                result.push(Self {
                    client: Client::Verge,
                    dir,
                });
            }
        }
        if pref != Client::Verge {
            for folder in ["clash", "flclash"] {
                let dir = root.join("com.follow").join(folder);
                if ["shared_preferences.json", "config.yaml", "usage.sqlite"]
                    .iter()
                    .any(|n| dir.join(n).is_file())
                {
                    result.push(Self {
                        client: Client::FlClash,
                        dir,
                    });
                }
            }
        }
        if pref == Client::Auto && result.len() > 1 && running() == (false, true) {
            result.sort_by_key(|s| s.client != Client::FlClash);
        }
        result
    }

    fn yaml(&self) -> PathBuf {
        self.dir.join(if self.client == Client::Verge {
            "clash-verge.yaml"
        } else {
            "config.yaml"
        })
    }

    fn stamp(&self) -> [Option<SystemTime>; 2] {
        [
            modified(&self.yaml()),
            if self.client == Client::FlClash {
                modified(&self.dir.join("shared_preferences.json"))
            } else {
                None
            },
        ]
    }

    fn config(&self) -> Result<Config, Failure> {
        let mut stats = None;
        if self.client == Client::FlClash {
            let prefs = self.dir.join("shared_preferences.json");
            if prefs.is_file() {
                let text = fs::read_to_string(prefs).map_err(|_| Failure::ReadConfig)?;
                // FlClash stores the current toggle and secret in the same
                // preference, while its generated YAML can have empty values.
                let (config, enabled) = preferences(&text)?;
                if let Some(config) = config {
                    return Ok(config);
                }
                stats = enabled;
            }
        }
        let path = self.yaml();
        let mut config = if self.client == Client::FlClash && !path.exists() {
            Config::default()
        } else {
            let text = fs::read_to_string(path).map_err(|_| Failure::ReadConfig)?;
            if self.client == Client::FlClash
                && text
                    .trim_start_matches('\u{feff}')
                    .trim_start()
                    .starts_with('{')
            {
                let json = parse(&text)?;
                json_controller(&json).unwrap_or_default()
            } else {
                Config::yaml(&text)
            }
        };
        config.stats = stats;
        Ok(config)
    }
}

fn parse(text: &str) -> Result<Value, Failure> {
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| Failure::ReadConfig)
}

fn json_controller(data: &Value) -> Option<Config> {
    Some(Config {
        address: data.get("external-controller")?.as_str()?.to_owned(),
        secret: data["secret"].as_str().unwrap_or_default().to_owned(),
        pipe: data["external-controller-pipe"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        stats: None,
    })
}

fn preferences(text: &str) -> Result<(Option<Config>, Option<bool>), Failure> {
    let prefs = parse(text)?;
    let nested;
    let config = match &prefs["flutter.config"] {
        Value::String(s) => {
            nested = parse(s)?;
            &nested
        }
        v => v,
    };
    let stats = config["appSettingProps"]["trafficStatistics"].as_bool();
    let mut fields = json_controller(&config["patchClashConfig"]);
    if let Some(fields) = fields.as_mut() {
        fields.stats = stats;
    }
    Ok((fields, stats))
}

enum Reader {
    Live(LocalClash),
    Stats(Usage),
}

struct Active {
    location: Location,
    stamp: [Option<SystemTime>; 2],
    reader: Reader,
    counter: Counter,
    endpoint: (String, String),
    checked: Instant,
}

impl Active {
    fn open(location: Location) -> Result<Self, Failure> {
        let stamp = location.stamp();
        let config = location.config()?;
        let client = location.client;
        let reader = if client == Client::FlClash
            && config.address.trim().is_empty()
            && config.pipe.is_empty()
        {
            let path = location.dir.join("usage.sqlite");
            if config.stats == Some(false) {
                return Err(Failure::FlDisabled);
            }
            if !path.is_file() {
                return Err(if config.stats == Some(true) {
                    Failure::FlOffline
                } else {
                    Failure::FlNoController
                });
            }
            Reader::Stats(Usage::open(&path).map_err(|_| Failure::FlDatabase)?)
        } else {
            Reader::Live(LocalClash::new(&config)?)
        };
        Ok(Self {
            location,
            stamp,
            reader,
            endpoint: (config.address, config.pipe),
            counter: Counter {
                client,
                ..Counter::default()
            },
            checked: Instant::now(),
        })
    }

    fn read(&mut self, profiles: &mut Profiles) -> Result<Sample, Failure> {
        match &mut self.reader {
            Reader::Stats(db) => db.poll().map_err(|_| Failure::FlDatabase),
            Reader::Live(client) => {
                client.refresh()?;
                let payload = client.get("/connections")?;
                self.counter.interfaces.update(&payload);
                let owners = socket_owners(&self.counter.needed(&payload), profiles);
                self.counter.step(&payload, &client.types, &owners)
            }
        }
    }

    fn needs_discovery(&mut self, pref: Client) -> bool {
        if self.stamp != self.location.stamp() {
            return true;
        }
        // A disconnected controller reports an error itself. An idle SQLite
        // file remains readable even after the user switches clients.
        if matches!(self.reader, Reader::Stats(_))
            && self.checked.elapsed() >= Duration::from_secs(6)
        {
            self.checked = Instant::now();
            if !self.location.dir.join("usage.sqlite").is_file() {
                return true;
            }
            if pref == Client::Auto && running() == (true, false) {
                return true;
            }
        }
        false
    }
}

pub struct Capture {
    pref: Client,
    active: Option<Active>,
    profiles: Profiles,
    last: Option<Instant>,
}

impl Capture {
    pub fn new(pref: Client) -> Self {
        Self {
            pref,
            active: None,
            profiles: Profiles::default(),
            last: None,
        }
    }

    pub fn poll(&mut self) -> Result<Sample, Failure> {
        let result = self.read();
        if result.is_err() {
            self.active = None;
        } else {
            self.last = Some(Instant::now());
        }
        result
    }

    fn read(&mut self) -> Result<Sample, Failure> {
        if self
            .last
            .is_some_and(|t| t.elapsed() > Duration::from_secs(8))
        {
            self.active = None;
        }
        if let Some(active) = &mut self.active {
            if !active.needs_discovery(self.pref) {
                return active.read(&mut self.profiles);
            }
        }

        let root = std::env::var_os("APPDATA").ok_or(Failure::NoConfig)?;
        let mut first = None;
        for location in Location::candidates(Path::new(&root), self.pref) {
            let result = Active::open(location).and_then(|mut source| {
                // Preference files are also rewritten for unrelated UI settings.
                // Keep the baseline if the same client and transport are still used.
                if let Some(previous) = self
                    .active
                    .take()
                    .filter(|a| a.location == source.location && a.endpoint == source.endpoint)
                {
                    match (&mut source.reader, previous.reader) {
                        (Reader::Stats(new), Reader::Stats(old)) => *new = old,
                        (Reader::Live(_), Reader::Live(_)) => source.counter = previous.counter,
                        _ => (),
                    }
                }
                let sample = source.read(&mut self.profiles)?;
                self.active = Some(source);
                Ok(sample)
            });
            match result {
                Ok(sample) => return Ok(sample),
                Err(error) => {
                    first.get_or_insert(error);
                }
            }
        }
        Err(first.unwrap_or(Failure::NoConfig))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn persisted_flclash_config_uses_its_own_secret_and_explicit_toggle() {
        for addr in ["127.0.0.1:9090", ""] {
            let config = json!({"appSettingProps":{"trafficStatistics":true},
                "patchClashConfig":{"external-controller":addr,"secret":"test-only"}});
            for value in [json!(config.to_string()), config] {
                let prefs = json!({"flutter.config":value,"secret":"ignore"});
                let (parsed, enabled) = preferences(&prefs.to_string()).unwrap();
                let fields = parsed.unwrap();
                assert_eq!(fields.address, addr);
                assert_eq!(fields.secret, "test-only");
                assert_eq!(enabled, Some(true));
            }
        }
        assert!(preferences(r#"{"flutter.config":"bad"}"#).is_err());
        assert!(preferences("{}").unwrap().0.is_none());
    }

    #[test]
    fn flclash_never_sends_a_secret_to_a_remote_host() {
        let config =
            json_controller(&json!({"external-controller":"198.51.100.1:9090","secret":"test"}))
                .unwrap();
        assert!(matches!(LocalClash::new(&config), Err(Failure::NoPort)));
    }

    #[test]
    fn disabled_external_control_takes_precedence_over_old_yaml() {
        let root = std::env::temp_dir().join(format!("cm-flconfig-{}", std::process::id()));
        let dir = root.join("com.follow").join("clash");
        fs::create_dir_all(&dir).unwrap();
        let yaml = dir.join("config.yaml");
        let prefs = dir.join("shared_preferences.json");
        fs::write(&yaml, "external-controller: 127.0.0.1:9090\nsecret: old").unwrap();
        assert!(Location::candidates(&root, Client::Verge).is_empty());
        let location = Location::candidates(&root, Client::Auto).pop().unwrap();
        assert_eq!(location.config().unwrap().address, "127.0.0.1:9090");
        let saved = json!({"patchClashConfig": {"external-controller":""},
                            "appSettingProps":{"trafficStatistics":false}});
        fs::write(
            &prefs,
            json!({"flutter.config":saved.to_string()}).to_string(),
        )
        .unwrap();
        let fields = location.config().unwrap();
        assert!(fields.address.is_empty() && fields.secret.is_empty());
        assert!(matches!(Active::open(location), Err(Failure::FlDisabled)));
        assert!(!dir.join("usage.sqlite").exists());
        fs::remove_file(prefs).unwrap();
        fs::remove_file(yaml).unwrap();
        fs::remove_dir(dir).unwrap();
        fs::remove_dir(root.join("com.follow")).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn client_codes_roundtrip_and_default_to_auto() {
        for client in [Client::Auto, Client::Verge, Client::FlClash] {
            assert_eq!(Client::from_code(Some(client.code())), client);
        }
        assert_eq!(Client::from_code(None), Client::Auto);
        assert_eq!(Client::from_code(Some("unknown")), Client::Auto);
    }
}
