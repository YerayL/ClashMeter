use crate::{
    aliases::Aliases,
    profiles::{browser_exe, display_label},
    Rows,
};
use std::collections::{BTreeMap, BTreeSet};

const REMOTE: &str = "\0devices";

/// Only a source IP may be renamed. Local, legacy and gap buckets are not devices.
pub fn remote_ip(key: &Key) -> Option<&str> {
    (key.0 == REMOTE).then_some(key.1.as_deref()).flatten()
}

fn source_name<'a>(id: &'a str, aliases: &'a Aliases) -> &'a str {
    match id {
        "local" => "本机",
        "unknown" => "来源未知",
        "unassigned" => "未分摊",
        "" => "历史未区分",
        REMOTE => "其他设备",
        ip => aliases.get(ip).map(String::as_str).unwrap_or(ip),
    }
}

pub type Bytes = [u64; 2];
pub const ROUTES: [&str; 4] = ["代理估算", "直连", "其他与未分摊", "全部流量"];
pub const PERIODS: [&str; 7] = [
    "本次统计",
    "当前连接",
    "今天",
    "近 7 天",
    "近 30 天",
    "本月",
    "全部记录",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key(pub String, pub Option<String>);

#[derive(Clone, Debug)]
pub struct Line {
    pub key: Key,
    pub name: String,
    pub value: Bytes,
    pub branch: bool,
    pub open: bool,
}

#[derive(Default, Debug)]
pub struct Report {
    pub sums: [Bytes; 4],
    pub total: u64,
    pub count: usize,
    pub apps: Vec<Line>,
    pub hosts: Vec<(String, Bytes)>,
    pub selected_sum: Bytes,
    pub selected_name: String,
}

#[derive(Default)]
pub struct View {
    pub devices: bool,
    pub aliases: Aliases,
    pub(crate) remote_collapsed: bool,
    pub split: bool,
    pub route: usize,
    pub search: String,
    pub opened: BTreeSet<String>,
    pub selected: Option<Key>,
    pub sort: usize,
    pub asc: bool,
}

pub fn size([u, d]: Bytes) -> u64 {
    u + d
}
fn add(a: &mut Bytes, b: Bytes) {
    a[0] += b[0];
    a[1] += b[1];
}

fn browser(app: &str) -> &str {
    match app {
        "chrome.exe" => "Chrome",
        "msedge.exe" => "Edge",
        "brave.exe" => "Brave",
        "chromium.exe" => "Chromium",
        "vivaldi.exe" => "Vivaldi",
        _ => app,
    }
}

pub fn human(n: u64) -> String {
    for (unit, scale) in [
        ("TB", 1_000_000_000_000),
        ("GB", 1_000_000_000),
        ("MB", 1_000_000),
        ("KB", 1000),
    ] {
        if n >= scale {
            let v = n as f64 / scale as f64;
            let decimals = if v >= 100. {
                0
            } else if v >= 10. {
                1
            } else {
                2
            };
            return format!("{v:.decimals$} {unit}");
        }
    }
    format!("{n} B")
}

pub fn ratio(n: u64, total: u64) -> String {
    if total == 0 || n == 0 {
        return "0%".into();
    }
    let v = 100. * n as f64 / total as f64;
    if v < 0.1 {
        "<0.1%".into()
    } else {
        format!("{v:.1}%")
    }
}

fn rank(a: &(&str, Bytes), b: &(&str, Bytes)) -> std::cmp::Ordering {
    size(b.1).cmp(&size(a.1)).then(a.0.cmp(b.0))
}

impl View {
    pub fn select(&mut self, row: &Line, arrow: bool) {
        if row.branch && (!row.open || arrow) {
            if row.key.0 == REMOTE {
                self.remote_collapsed = row.open;
            } else if row.open {
                self.opened.remove(&row.key.0);
            } else {
                self.opened.insert(row.key.0.clone());
            }
        }
        self.selected = Some(row.key.clone());
    }
    pub fn report(&mut self, rows: &Rows) -> Report {
        let mut result = Report::default();
        // Store each matched connection exactly once, including when a parent is expanded.
        let mut parents: BTreeMap<&str, Bytes> = BTreeMap::new();
        let mut children: BTreeMap<&str, BTreeMap<&str, Bytes>> = BTreeMap::new();
        let mut matches = Vec::new();
        let mut names = BTreeMap::<&str, BTreeSet<&str>>::new();
        let q = self.search.trim().to_lowercase();
        for ((route, app, host, device), &v) in rows {
            let index = match route.as_str() {
                "代理" => 0,
                "直连" => 1,
                _ => 2,
            };
            add(&mut result.sums[index], v);
            add(&mut result.sums[3], v);
            if self.route != 3 && index != self.route {
                // Switching routes must not silently replace a selected client
                // with the combined usage of all the other clients.
                if self.devices
                    && self.selected.as_ref().and_then(remote_ip) == Some(device.as_str())
                {
                    parents.entry(REMOTE).or_default();
                    children
                        .entry(REMOTE)
                        .or_default()
                        .entry(device.as_str())
                        .or_default();
                }
                continue;
            }
            let remote = !matches!(device.as_str(), "" | "local" | "unknown" | "unassigned");
            let (root, member) = if self.devices {
                if remote {
                    (REMOTE, device.as_str())
                } else {
                    (device.as_str(), device.as_str())
                }
            } else if remote {
                (REMOTE, REMOTE)
            } else if self.split {
                (app.as_str(), app.as_str())
            } else {
                (browser_exe(app), app.as_str())
            };
            if !q.is_empty()
                && !app.to_lowercase().contains(&q)
                && !root.to_lowercase().contains(&q)
                && !host.to_lowercase().contains(&q)
                && !device.to_lowercase().contains(&q)
                && !source_name(device, &self.aliases)
                    .to_lowercase()
                    .contains(&q)
                && !(remote && "其他设备".contains(&q))
            {
                continue;
            }
            if !self.devices {
                names.entry(display_label(app)).or_default().insert(app);
            }
            add(parents.entry(root).or_default(), v);
            add(
                children.entry(root).or_default().entry(member).or_default(),
                v,
            );
            matches.push((root, member, host, v));
            result.total += size(v);
        }
        let label = |a: &str| -> String {
            if self.devices || a == REMOTE {
                return source_name(a, &self.aliases).to_owned();
            }
            let short = display_label(a);
            if names.get(short).is_some_and(|s| s.len() > 1) {
                a.to_owned()
            } else {
                browser(short).to_owned()
            }
        };
        let mut roots: Vec<_> = parents.into_iter().collect();
        roots.sort_by(rank);
        result.count = if self.devices {
            usize::from(children.contains_key("local"))
                + children.get(REMOTE).map_or(0, BTreeMap::len)
        } else {
            roots.len()
        };
        for (a, value) in roots {
            let mut parts: Vec<_> = children.remove(a).unwrap().into_iter().collect();
            let branch = parts.iter().any(|(s, _)| *s != a);
            let open = branch
                && (!q.is_empty()
                    || if a == REMOTE {
                        !self.remote_collapsed
                    } else {
                        self.opened.contains(a)
                    });
            result.apps.push(Line {
                key: Key(a.into(), None),
                name: label(a),
                value,
                branch,
                open,
            });
            if open {
                parts.sort_by(rank);
                for (app, value) in parts {
                    let name = if self.devices {
                        label(app)
                    } else if app == a {
                        "默认及未区分".to_owned()
                    } else {
                        let long = label(app);
                        let brand = browser(a);
                        long.strip_suffix(&format!(" ({brand})"))
                            .or_else(|| long.strip_prefix(&format!("{brand} · ")))
                            .unwrap_or(&long)
                            .to_owned()
                    };
                    result.apps.push(Line {
                        key: Key(a.into(), Some(app.into())),
                        name,
                        value,
                        branch: false,
                        open: false,
                    });
                }
            }
        }
        if let Some(sel) = &self.selected {
            if let Some(row) = result.apps.iter().find(|r| &r.key == sel) {
                result.selected_name = row.name.clone();
            } else {
                self.selected = None;
            }
        }
        if self.selected.is_none() {
            result.selected_name = if self.devices {
                "全部设备"
            } else {
                "全部软件"
            }
            .into();
        }
        let mut hosts = BTreeMap::new();
        for (parent, app, host, v) in matches {
            if let Some(Key(root, sub)) = &self.selected {
                if root != parent || sub.as_ref().is_some_and(|s| s != app) {
                    continue;
                }
            }
            add(hosts.entry(host.clone()).or_default(), v);
            add(&mut result.selected_sum, v);
        }
        result.hosts = hosts.into_iter().collect();
        let key = |v: Bytes| match self.sort {
            1 => v[0],
            2 => v[1],
            _ => size(v),
        };
        result.hosts.sort_by(|a, b| {
            let ord = if self.sort == 0 {
                a.0.cmp(&b.0)
            } else {
                key(a.1).cmp(&key(b.1))
            };
            (if self.asc { ord } else { ord.reverse() }).then(a.0.cmp(&b.0))
        });
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn data() -> Rows {
        [
            ("chrome.exe", "example.org", [10, 50]),
            ("Gemini (Chrome) · #ac201a", "gemini.google.com", [200, 100]),
            ("Gemini (Chrome) · #ac201a", "example.org", [50, 50]),
            ("Code.exe", "other.test", [15, 15]),
        ]
        .into_iter()
        .map(|(a, h, v)| (("代理".into(), a.into(), h.into(), "local".into()), v))
        .collect()
    }
    #[test]
    fn expand_select_collapse() {
        let src = data();
        let mut v = View::default();
        let r = v.report(&src);
        assert_eq!(r.apps.len(), 2);
        assert_eq!(r.total, 490);
        assert_eq!(r.apps[0].name, "Chrome");
        v.select(&r.apps[0], true);
        let r = v.report(&src);
        assert_eq!(r.apps.len(), 4);
        assert_eq!(r.selected_sum, [260, 200]);
        assert_eq!(r.total, 490);
        assert_eq!(r.apps[1].name, "Gemini");
        v.select(&r.apps[1], false);
        let r = v.report(&src);
        assert_eq!(r.hosts.len(), 2);
        assert_eq!(r.selected_sum, [250, 150]);
        assert_eq!(r.sums[3], [275, 215]);
        v.select(&r.apps[2], false);
        let r = v.report(&src);
        assert_eq!(r.selected_sum, [10, 50]);
        v.select(&r.apps[0], true);
        assert_eq!(v.report(&src).apps.len(), 2);
    }
    #[test]
    fn search_switch_split_and_preserve_totals() {
        let mut view = View::default();
        view.search = "Gemini".into();
        let r = view.report(&data());
        assert_eq!(r.apps.len(), 2);
        assert_eq!(r.total, 400);
        assert_eq!(r.hosts.len(), 2);
        view.search.clear();
        view.split = true;
        let r = view.report(&data());
        assert_eq!(r.apps.len(), 3);
        assert_eq!(r.total, 490);
        assert_eq!(r.apps[0].name, "Gemini (Chrome)");
    }
    #[test]
    fn duplicate_names_do_not_merge() {
        let mut src = data();
        src.insert(
            (
                "代理".into(),
                "Gemini (Chrome) · #111111".into(),
                "example.org".into(),
                "local".into(),
            ),
            [0, 5],
        );
        let mut v = View::default();
        v.opened.insert("chrome.exe".into());
        let r = v.report(&src);
        assert_eq!(r.apps.len(), 5);
        assert_ne!(r.apps[1].name, r.apps[3].name);
        assert_eq!(r.total, 495);
    }
    fn devices() -> Rows {
        [
            ("代理", "chrome.exe", "local", [1, 9]),
            ("代理", "未识别", "192.0.2.10", [4, 20]),
            ("代理", "未识别", "192.0.2.11", [3, 7]),
            ("直连", "未识别", "192.0.2.10", [3, 30]),
            ("代理", "chrome.exe", "", [1, 1]),
            ("代理", "未识别", "unknown", [2, 1]),
            ("未知", "未分摊", "unassigned", [4, 0]),
        ]
        .into_iter()
        .map(|(r, a, ip, p)| ((r.into(), a.into(), "example.org".into(), ip.into()), p))
        .collect()
    }
    #[test]
    fn remote_total_is_not_a_third_device_or_local_app() {
        let rows = devices();
        let mut view = View::default();
        let apps = view.report(&rows);
        assert_eq!(apps.sums, [[11, 38], [3, 30], [4, 0], [18, 68]]);
        assert_eq!(
            apps.apps
                .iter()
                .find(|x| x.name == "其他设备")
                .unwrap()
                .value,
            [7, 27]
        );
        assert_eq!(
            apps.apps.iter().find(|x| x.name == "未识别").unwrap().value,
            [2, 1]
        );
        view.devices = true;
        let d = view.report(&rows);
        assert_eq!(d.count, 3);
        assert_eq!(d.total, 49);
        assert_eq!(d.hosts, vec![("example.org".to_owned(), [11, 38])]);
        assert_eq!(
            d.apps
                .iter()
                .find(|x| x.name == "历史未区分")
                .unwrap()
                .value,
            [1, 1]
        );
        assert_eq!(
            d.apps.iter().find(|x| x.name == "本机").unwrap().value,
            [1, 9]
        );
        let group = d.apps.iter().find(|x| x.branch).unwrap();
        view.select(group, true);
        let collapsed = view.report(&rows);
        assert_eq!(collapsed.selected_sum, [7, 27]);
        assert_eq!(collapsed.total, d.total);
        assert!(collapsed.apps.iter().all(|x| x.key.1.is_none()));
    }
    #[test]
    fn identical_aliases_and_hosts_stay_separate_across_routes() {
        let mut v = View {
            devices: true,
            route: 3,
            ..View::default()
        };
        for ip in ["192.0.2.10", "192.0.2.11"] {
            v.aliases.insert(ip.into(), "手机".into());
        }
        let mut r = v.report(&devices());
        let app = r
            .apps
            .iter()
            .find(|l| remote_ip(&l.key) == Some("192.0.2.10"))
            .unwrap();
        v.select(app, false);
        r = v.report(&devices());
        assert_eq!(r.selected_name, "手机");
        assert_eq!(r.selected_sum, [7, 50]);
        assert_eq!(r.total, 86);
        v.route = 1;
        assert_eq!(v.report(&devices()).selected_sum, [3, 30]);
        v.selected = None;
        v.route = 0;
        v.search = "手机".into();
        assert_eq!(v.report(&devices()).total, 34);
        v.search = "192.0.2.11".into();
        assert_eq!(v.report(&devices()).hosts[0].1, [3, 7]);
        v.search = "历史未区分".into();
        assert_eq!(v.report(&devices()).selected_sum, [1, 1]);
    }
    #[test]
    fn device_without_direct_traffic_stays_selected() {
        let mut v = View {
            devices: true,
            route: 1,
            selected: Some(Key(REMOTE.into(), Some("192.0.2.11".into()))),
            ..View::default()
        };
        let r = v.report(&devices());
        assert_eq!(r.selected_sum, [0, 0]);
        assert_eq!(r.selected_name, "192.0.2.11");
        assert!(r.hosts.is_empty());
    }
}
