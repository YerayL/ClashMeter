use crate::{
    aliases::Aliases,
    profiles::{browser_exe, display_label},
    services::Rules,
    Rows,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const REMOTE: &str = "\0devices";
const GAP: &str = "\0unassigned";

#[derive(Default, Copy, Clone, Debug, PartialEq, Eq)]
pub enum Panel {
    #[default]
    Software,
    Devices,
    Services,
}

impl Panel {
    pub fn all(self) -> &'static str {
        match self {
            Self::Software => "全部软件",
            Self::Devices => "全部设备",
            Self::Services => "全部服务",
        }
    }
}

fn is_remote(id: &str) -> bool {
    !matches!(id, "" | "local" | "unknown" | "unassigned" | REMOTE)
}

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
    pub device_choices: Vec<(Option<String>, String)>,
    pub device_label: String,
}

#[derive(Default)]
pub struct View {
    pub panel: Panel,
    pub rules: Rules,
    pub device_filter: Option<String>,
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
    pub fn switch(&mut self, panel: Panel) {
        if self.panel == Panel::Devices && panel == Panel::Services {
            // Preserve the device key, not the editable (and possibly non-unique) alias.
            self.device_filter = self
                .selected
                .as_ref()
                .map(|Key(group, member)| member.as_ref().unwrap_or(group).clone());
        }
        self.panel = panel;
        self.selected = None;
    }

    fn device_menu<'a>(&'a self, mut ids: BTreeSet<&'a str>, report: &mut Report) {
        report
            .device_choices
            .push((None, Panel::Devices.all().into()));
        report.device_label = match self.device_filter.as_deref() {
            None => Panel::Devices.all().into(),
            Some(id) => {
                ids.insert(id); // Keep a filter visible even in a period with no matches.
                source_name(id, &self.aliases).to_owned()
            }
        };
        let mut append = |id: &str| {
            let name = source_name(id, &self.aliases);
            let label = if is_remote(id) && name != id {
                format!("{name}（{id}）")
            } else {
                name.to_owned()
            };
            report.device_choices.push((Some(id.into()), label));
        };
        if ids.contains("local") {
            append("local");
        }
        if ids.contains(REMOTE) || ids.iter().any(|id| is_remote(id)) {
            append(REMOTE);
            for id in ids.iter().filter(|id| is_remote(id)) {
                append(id);
            }
        }
        for id in ["", "unknown", "unassigned"] {
            if ids.contains(id) {
                append(id);
            }
        }
    }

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
        let mut device_ids = BTreeSet::new();
        let mut services = HashMap::<&str, &str>::new();
        let q = self.search.trim().to_lowercase();
        // Seed the selected device even when a route or period is empty.
        // Switching to Services must never broaden a selection implicitly.
        if self.panel == Panel::Devices {
            if let Some(Key(group, member)) = &self.selected {
                parents.entry(group).or_default();
                let parts = children.entry(group).or_default();
                if let Some(ip) = member {
                    parts.entry(ip).or_default();
                }
            }
        }
        for ((route, app, host, device), &v) in rows {
            let device = device.as_str();
            let remote = is_remote(device);
            // Build the menu before any filter. The summary cards are scoped
            // to the selected device, but span every route and search result.
            if self.panel == Panel::Services {
                device_ids.insert(device);
                let include = match self.device_filter.as_deref() {
                    None => true,
                    Some(REMOTE) => remote,
                    Some(id) => id == device,
                };
                if !include {
                    continue;
                }
            }
            let index = match route.as_str() {
                "代理" => 0,
                "直连" => 1,
                _ => 2,
            };
            add(&mut result.sums[index], v);
            add(&mut result.sums[3], v);
            if self.route != 3 && index != self.route {
                continue;
            }
            let service = if device == "unassigned" {
                GAP
            } else if self.panel == Panel::Services || !q.is_empty() {
                // Resolve historical rows with the current rules and classify a
                // shared host only once per report. Never persist inferred names.
                *services
                    .entry(host)
                    .or_insert_with(|| self.rules.classify(host))
            } else {
                ""
            };
            let (root, member) = match self.panel {
                Panel::Devices if remote => (REMOTE, device),
                Panel::Devices => (device, device),
                Panel::Services => (service, service),
                Panel::Software if remote => (REMOTE, REMOTE),
                Panel::Software if self.split => (app.as_str(), app.as_str()),
                Panel::Software => (browser_exe(app), app.as_str()),
            };
            if !q.is_empty()
                && !app.to_lowercase().contains(&q)
                && !root.to_lowercase().contains(&q)
                && !(self.panel != Panel::Services && service.to_lowercase().contains(&q))
                && !host.to_lowercase().contains(&q)
                && !device.to_lowercase().contains(&q)
                && !source_name(device, &self.aliases)
                    .to_lowercase()
                    .contains(&q)
                && !(remote && "其他设备".contains(&q))
            {
                continue;
            }
            if self.panel == Panel::Software {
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
        if self.panel == Panel::Services {
            self.device_menu(device_ids, &mut result);
        }
        let label = |a: &str| -> String {
            if self.panel == Panel::Services {
                return match a {
                    GAP => "未分摊".to_owned(),
                    "未分摊" => "未分摊（自定义）".to_owned(),
                    _ => a.to_owned(),
                };
            }
            if self.panel == Panel::Devices || a == REMOTE {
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
        result.count = if self.panel == Panel::Devices {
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
                    let name = if self.panel == Panel::Devices {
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
            result.selected_name = self.panel.all().into();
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
        view.switch(Panel::Devices);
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
            panel: Panel::Devices,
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
            panel: Panel::Devices,
            route: 1,
            selected: Some(Key(REMOTE.into(), Some("192.0.2.11".into()))),
            ..View::default()
        };
        let r = v.report(&devices());
        assert_eq!(r.selected_sum, [0, 0]);
        assert_eq!(r.selected_name, "192.0.2.11");
        assert!(r.hosts.is_empty());
    }

    #[test]
    fn services_group_across_routes_without_counting_gap_as_a_host_match() {
        let mut v = View {
            panel: Panel::Services,
            route: 3,
            rules: Rules::parse("example.org = 自建项目").unwrap(),
            ..View::default()
        };
        let rows = devices();
        let r = v.report(&rows);
        assert_eq!(r.selected_name, "全部服务");
        assert_eq!(r.device_label, "全部设备");
        assert_eq!(r.sums, [[11, 38], [3, 30], [4, 0], [18, 68]]);
        assert_eq!(r.total, 86);
        assert_eq!(r.apps.len(), 2);
        assert_eq!(r.apps[0].name, "自建项目");
        assert_eq!(r.apps[0].value, [14, 68]);
        assert!(!r.apps[0].branch);
        assert_eq!(r.apps[1].name, "未分摊");
        assert_eq!(r.apps[1].value, [4, 0]);
        v.select(&r.apps[0], false);
        let selected = v.report(&rows);
        assert_eq!(selected.selected_sum, [14, 68]);
        assert_eq!(selected.hosts, vec![("example.org".to_owned(), [14, 68])]);
        v.route = 1;
        let direct = v.report(&rows);
        assert_eq!(direct.selected_sum, [3, 30]);
        assert_eq!(direct.sums, r.sums);
    }

    #[test]
    fn device_switch_keeps_client_or_remote_group_and_clears_selection() {
        let rows = devices();
        let mut v = View {
            panel: Panel::Devices,
            route: 3,
            ..View::default()
        };
        for ip in ["192.0.2.10", "192.0.2.11"] {
            v.aliases.insert(ip.into(), "手机".into());
        }
        let r = v.report(&rows);
        v.select(
            r.apps
                .iter()
                .find(|a| remote_ip(&a.key) == Some("192.0.2.10"))
                .unwrap(),
            false,
        );
        v.switch(Panel::Services);
        assert!(v.selected.is_none());
        assert_eq!(v.device_filter.as_deref(), Some("192.0.2.10"));
        let one = v.report(&rows);
        assert_eq!(one.device_label, "手机");
        assert_eq!(one.sums, [[4, 20], [3, 30], [0, 0], [7, 50]]);
        assert_eq!(one.hosts, vec![("example.org".into(), [7, 50])]);
        assert_eq!(
            one.device_choices,
            vec![
                (None, "全部设备".into()),
                (Some("local".into()), "本机".into()),
                (Some(REMOTE.into()), "其他设备".into()),
                (Some("192.0.2.10".into()), "手机（192.0.2.10）".into()),
                (Some("192.0.2.11".into()), "手机（192.0.2.11）".into()),
                (Some("".into()), "历史未区分".into()),
                (Some("unknown".into()), "来源未知".into()),
                (Some("unassigned".into()), "未分摊".into()),
            ]
        );
        v.switch(Panel::Software);
        assert_eq!(v.report(&rows).total, 86);
        v.switch(Panel::Services);
        assert_eq!(v.report(&rows).total, 57);
        v.switch(Panel::Devices);
        v.select(r.apps.iter().find(|a| a.branch).unwrap(), false);
        v.switch(Panel::Services);
        assert_eq!(v.device_filter.as_deref(), Some(REMOTE));
        let group = v.report(&rows);
        assert_eq!(group.sums, [[7, 27], [3, 30], [0, 0], [10, 57]]);
        assert_eq!(group.total, 67);
        v.switch(Panel::Devices);
        v.switch(Panel::Services);
        assert_eq!(v.device_filter, None);
        assert_eq!(v.report(&rows).total, 86);
    }

    #[test]
    fn local_selection_survives_missing_route_and_period() {
        let mut view = View {
            panel: Panel::Devices,
            route: 1,
            selected: Some(Key("local".into(), None)),
            ..View::default()
        };
        for rows in [devices(), Rows::new()] {
            let r = view.report(&rows);
            assert_eq!(r.selected_name, "本机");
            assert_eq!(r.selected_sum, [0, 0]);
            assert!(r.hosts.is_empty());
        }
        view.switch(Panel::Services);
        assert_eq!(view.device_filter.as_deref(), Some("local"));
        assert_eq!(view.report(&devices()).total, 0);
    }

    #[test]
    fn empty_device_period_never_falls_back_to_all_devices() {
        let mut v = View {
            panel: Panel::Services,
            device_filter: Some("192.0.2.11".into()),
            route: 1,
            ..View::default()
        };
        let direct = v.report(&devices());
        assert_eq!(direct.total, 0);
        assert_eq!(direct.sums[3], [3, 7]);
        let absent = v.report(&data());
        assert_eq!(absent.sums, [[0, 0]; 4]);
        assert!(absent.apps.is_empty());
        assert!(absent
            .device_choices
            .contains(&(Some("192.0.2.11".into()), "192.0.2.11".into())));
        assert_eq!(absent.device_label, "192.0.2.11");
        v.route = 0;
        assert_eq!(v.report(&devices()).selected_sum, [3, 7]);
    }

    #[test]
    fn legacy_unknown_local_and_unassigned_filters_are_distinct() {
        for (id, expected, name) in [
            ("", [1, 1], "未分类"),
            ("unknown", [2, 1], "未分类"),
            ("local", [1, 9], "未分类"),
            ("unassigned", [4, 0], "未分摊"),
        ] {
            let mut v = View {
                panel: Panel::Devices,
                route: 3,
                selected: Some(Key(id.to_owned(), None)),
                ..View::default()
            };
            v.switch(Panel::Services);
            let r = v.report(&devices());
            assert_eq!(r.sums[3], expected);
            assert_eq!(r.apps.len(), 1);
            assert_eq!(r.apps[0].name, name);
        }
    }

    #[test]
    fn edits_reclassify_existing_history_and_search_works_in_each_panel() {
        let mut rows = devices();
        rows.insert(
            (
                "代理".into(),
                "browser.exe".into(),
                "ws.chatgpt.com".into(),
                "".into(),
            ),
            [37, 8],
        );
        rows.insert(
            (
                "直连".into(),
                "未识别".into(),
                "api.openai.com".into(),
                "192.0.2.10".into(),
            ),
            [5, 6],
        );
        let mut v = View {
            panel: Panel::Services,
            route: 3,
            ..View::default()
        };
        assert!(v
            .report(&rows)
            .apps
            .iter()
            .any(|a| a.name == "ChatGPT" && a.value == [37, 8]));
        v.rules = Rules::parse("chatgpt.com=项目助手\napi.openai.com=项目助手").unwrap();
        v.aliases.insert("192.0.2.10".into(), "测试手机".into());
        v.search = "项目助手".into();
        for panel in [Panel::Software, Panel::Devices, Panel::Services] {
            v.switch(panel);
            let r = v.report(&rows);
            assert_eq!(r.selected_sum, [42, 14]);
            assert_eq!(r.hosts.len(), 2);
            assert_eq!(r.sums[3], [60, 82]);
        }
        v.search = "测试手机".into();
        assert_eq!(v.report(&rows).selected_sum, [12, 56]);
        v.search = "ws.CHATGPT.com".into();
        assert_eq!(v.report(&rows).selected_sum, [37, 8]);
        v.search = "历史未区分".into();
        assert_eq!(v.report(&rows).selected_sum, [38, 9]);
    }
}
