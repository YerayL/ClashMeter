//! Offline host classification. Rules affect presentation, never captured bytes.
use std::{
    borrow::Cow,
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

const FILE: &str = "services.json";
const UNKNOWN: &str = "未分类";

// Sorted by domain for allocation-free binary search. Deliberately exclude
// shared infrastructure (googleapis.com, googlevideo.com, cloudfront.net,
// microsoft.com, qq.com, etc.) unless a product owns a narrower subdomain.
const BUILTINS: &[(&str, &str)] = &[
    ("1drv.ms", "OneDrive"),
    ("360buyimg.com", "京东"),
    ("aistudio.google.com", "Google AI Studio"),
    ("alipan.com", "阿里云盘"),
    ("alipay.com", "支付宝"),
    ("aliyundrive.com", "阿里云盘"),
    ("amap.com", "高德地图"),
    ("androidpublisher.googleapis.com", "Google Play"),
    ("anthropic.com", "Anthropic"),
    ("api.anthropic.com", "Claude"),
    ("arxiv.org", "arXiv"),
    ("b23.tv", "哔哩哔哩"),
    ("baidu.com", "百度"),
    ("baidupcs.com", "百度网盘"),
    ("bard.google.com", "Gemini"),
    ("bilibili.com", "哔哩哔哩"),
    ("bilibili.tv", "哔哩哔哩"),
    ("bilivideo.cn", "哔哩哔哩"),
    ("bilivideo.com", "哔哩哔哩"),
    ("bing.com", "Bing"),
    ("calendar.google.com", "Google 日历"),
    ("cdninstagram.com", "Instagram"),
    ("chat.openai.com", "ChatGPT"),
    ("chatglm.cn", "智谱清言"),
    ("chatgpt.com", "ChatGPT"),
    ("claude.ai", "Claude"),
    ("claude.com", "Claude"),
    ("claudeusercontent.com", "Claude"),
    ("code.visualstudio.com", "Visual Studio Code"),
    ("copilot-proxy.githubusercontent.com", "GitHub Copilot"),
    ("copilot-telemetry.githubusercontent.com", "GitHub Copilot"),
    ("copilot.microsoft.com", "Microsoft Copilot"),
    ("crates.io", "Rust"),
    ("cursor.com", "Cursor"),
    ("cursor.sh", "Cursor"),
    ("deepseek.com", "DeepSeek"),
    ("dingtalk.com", "钉钉"),
    ("discord.com", "Discord"),
    ("discord.gg", "Discord"),
    ("discordapp.com", "Discord"),
    ("discordapp.net", "Discord"),
    ("docker.com", "Docker"),
    ("docker.io", "Docker"),
    ("docs.google.com", "Google 文档"),
    ("docs.googleapis.com", "Google 文档"),
    ("docs.qq.com", "腾讯文档"),
    ("doubao.com", "豆包"),
    ("douyin.com", "抖音"),
    ("douyincdn.com", "抖音"),
    ("douyinvod.com", "抖音"),
    ("drive.google.com", "Google Drive"),
    ("drive.googleapis.com", "Google Drive"),
    ("drive.usercontent.google.com", "Google Drive"),
    ("facebook.com", "Facebook"),
    ("feishu.cn", "飞书"),
    ("gemini.google.com", "Gemini"),
    ("geminiweb-pa.clients6.google.com", "Gemini"),
    ("geminiweb-pa.googleapis.com", "Gemini"),
    ("generativelanguage.googleapis.com", "Gemini"),
    ("github.com", "GitHub"),
    ("githubassets.com", "GitHub"),
    ("githubcopilot.com", "GitHub Copilot"),
    ("githubusercontent.com", "GitHub"),
    ("gitlab.com", "GitLab"),
    ("gmail.com", "Gmail"),
    ("gmail.googleapis.com", "Gmail"),
    ("grok.com", "Grok"),
    ("hdslb.com", "哔哩哔哩"),
    ("huggingface.co", "Hugging Face"),
    ("instagram.com", "Instagram"),
    ("iqiyi.com", "爱奇艺"),
    ("jd.com", "京东"),
    ("kimi.com", "Kimi"),
    ("kimi.moonshot.cn", "Kimi"),
    ("kuaishou.com", "快手"),
    ("mail.126.com", "网易邮箱"),
    ("mail.163.com", "网易邮箱"),
    ("mail.google.com", "Gmail"),
    ("mail.qq.com", "QQ 邮箱"),
    ("map.baidu.com", "百度地图"),
    ("maps.google.com", "Google 地图"),
    ("maps.googleapis.com", "Google 地图"),
    ("meet.google.com", "Google Meet"),
    ("meeting.tencent.com", "腾讯会议"),
    ("meituan.com", "美团"),
    ("music.126.net", "网易云音乐"),
    ("music.163.com", "网易云音乐"),
    ("music.qq.com", "QQ 音乐"),
    ("netflix.com", "Netflix"),
    ("nflximg.net", "Netflix"),
    ("nflxvideo.net", "Netflix"),
    ("notebooklm.google", "NotebookLM"),
    ("notebooklm.google.com", "NotebookLM"),
    ("notion.com", "Notion"),
    ("notion.site", "Notion"),
    ("notion.so", "Notion"),
    ("npmjs.com", "npm"),
    ("npmjs.org", "npm"),
    ("oaistatic.com", "OpenAI"),
    ("oaiusercontent.com", "OpenAI"),
    ("onedrive.com", "OneDrive"),
    ("onedrive.live.com", "OneDrive"),
    ("openai.com", "OpenAI"),
    ("outlook.com", "Outlook"),
    ("outlook.live.com", "Outlook"),
    ("outlook.office.com", "Outlook"),
    ("pan.baidu.com", "百度网盘"),
    ("perplexity.ai", "Perplexity"),
    ("photos.google.com", "Google 相册"),
    ("pinduoduo.com", "拼多多"),
    ("play-apps.googleusercontent.com", "Google Play"),
    ("play-fe.googleapis.com", "Google Play"),
    ("play-lh.googleusercontent.com", "Google Play"),
    ("play.google.com", "Google Play"),
    ("play.googleapis.com", "Google Play"),
    ("pypi.org", "PyPI"),
    ("pythonhosted.org", "PyPI"),
    ("qianwen.com", "通义千问"),
    ("qwen.ai", "通义千问"),
    ("redd.it", "Reddit"),
    ("reddit.com", "Reddit"),
    ("redditmedia.com", "Reddit"),
    ("redditstatic.com", "Reddit"),
    ("rust-lang.org", "Rust"),
    ("scdn.co", "Spotify"),
    ("scholar.google.com", "Google 学术"),
    ("sheets.google.com", "Google 文档"),
    ("slides.google.com", "Google 文档"),
    ("spotify.com", "Spotify"),
    ("stackoverflow.com", "Stack Overflow"),
    ("steamcommunity.com", "Steam"),
    ("steamcontent.com", "Steam"),
    ("steampowered.com", "Steam"),
    ("steamstatic.com", "Steam"),
    ("t.co", "X / Twitter"),
    ("t.me", "Telegram"),
    ("taobao.com", "淘宝"),
    ("teams.live.com", "Microsoft Teams"),
    ("teams.microsoft.com", "Microsoft Teams"),
    ("telegram.me", "Telegram"),
    ("telegram.org", "Telegram"),
    ("tiktok.com", "TikTok"),
    ("tiktokcdn.com", "TikTok"),
    ("tmall.com", "天猫"),
    ("tongyi.aliyun.com", "通义千问"),
    ("translate.google.com", "Google 翻译"),
    ("translate.googleapis.com", "Google 翻译"),
    ("twimg.com", "X / Twitter"),
    ("twitch.tv", "Twitch"),
    ("twitter.com", "X / Twitter"),
    ("v.qq.com", "腾讯视频"),
    ("video.qq.com", "腾讯视频"),
    ("vscode.dev", "Visual Studio Code"),
    ("wechat.com", "微信"),
    ("weibo.cn", "微博"),
    ("weibo.com", "微博"),
    ("weixin.qq.com", "微信"),
    ("whatsapp.com", "WhatsApp"),
    ("whatsapp.net", "WhatsApp"),
    ("wikipedia.org", "Wikipedia"),
    ("windowsupdate.com", "Windows 更新"),
    ("windowsupdate.microsoft.com", "Windows 更新"),
    ("www.google.com", "Google 搜索"),
    ("wx.qq.com", "微信"),
    ("x.com", "X / Twitter"),
    ("xhscdn.com", "小红书"),
    ("xhslink.com", "小红书"),
    ("xiaohongshu.com", "小红书"),
    ("y.qq.com", "QQ 音乐"),
    ("yangkeduo.com", "拼多多"),
    ("youku.com", "优酷"),
    ("youtu.be", "YouTube"),
    ("youtube-nocookie.com", "YouTube"),
    ("youtube.com", "YouTube"),
    ("youtube.googleapis.com", "YouTube"),
    ("youtubei.googleapis.com", "YouTube"),
    ("ytimg.com", "YouTube"),
    ("zhihu.com", "知乎"),
    ("zhimg.com", "知乎"),
    ("zoom.us", "Zoom"),
];

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Rules {
    overrides: BTreeMap<String, String>,
}

pub(crate) fn domain(host: &str) -> Option<Cow<'_, str>> {
    let host = host.strip_suffix('.').unwrap_or(host);
    if host.len() > 253 || !host.contains('.') {
        return None;
    }
    for label in host.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label.chars().all(|c| c.is_alphanumeric() || c == '-')
        {
            return None;
        }
    }
    // An IP literal or a numeric final label is not a domain rule.
    if !host.rsplit('.').next()?.chars().any(char::is_alphabetic) {
        return None;
    }
    if host.chars().any(char::is_uppercase) {
        Some(Cow::Owned(host.to_lowercase()))
    } else {
        Some(Cow::Borrowed(host))
    }
}

impl Rules {
    /// Walk DNS labels from most to least specific. A user-defined parent
    /// always outranks even a more specific built-in subdomain.
    pub fn classify<'a>(&'a self, host: &str) -> &'a str {
        let Some(normalized) = domain(host.trim()) else {
            return UNKNOWN;
        };
        let mut suffix = normalized.as_ref();
        let mut built_in = None;
        loop {
            if let Some(name) = self.overrides.get(suffix) {
                return name;
            }
            if built_in.is_none() {
                if let Ok(i) = BUILTINS.binary_search_by(|(key, _)| (*key).cmp(suffix)) {
                    let result = BUILTINS[i].1;
                    if self.overrides.is_empty() {
                        return result;
                    }
                    built_in = Some(result);
                }
            }
            let Some((_, rest)) = suffix.split_once('.') else {
                break;
            };
            suffix = rest;
        }
        built_in.unwrap_or(UNKNOWN)
    }

    pub fn overrides(&self) -> &BTreeMap<String, String> {
        &self.overrides
    }

    fn insert(&mut self, key: &str, value: &str) -> Result<(), String> {
        let key = key.trim();
        let normalized = domain(key.strip_prefix("*.").unwrap_or(key))
            .ok_or("请输入完整域名，如 example.com。请去掉协议、路径、端口和 IP 地址。")?;
        let service = value.trim();
        if service.is_empty() {
            return Err("请在等号右侧填写服务名。".into());
        }
        if service.contains('=')
            || service.chars().any(|c| {
                c.is_control() || matches!(c, '\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
        {
            return Err("服务名不能包含等号、换行或控制字符。".into());
        }
        if self.overrides.contains_key(normalized.as_ref()) {
            return Err(format!(
                "域名 {normalized} 重复。请为每个域名只保留一条规则。"
            ));
        }
        self.overrides
            .insert(normalized.into_owned(), service.to_owned());
        Ok(())
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut rules = Self::default();
        for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let number = index + 1;
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| format!("第 {number} 行缺少等号。请使用「域名 = 服务名」格式。"))?;
            rules
                .insert(key, value)
                .map_err(|e| format!("第 {number} 行，{e}"))?;
        }
        Ok(rules)
    }

    pub fn text(&self) -> String {
        self.overrides
            .iter()
            .map(|(key, value)| format!("{key} = {value}"))
            .collect::<Vec<_>>()
            .join("\r\n")
    }

    pub fn load(dir: &Path) -> Result<Self, String> {
        let bytes = match fs::read(dir.join(FILE)) {
            Ok(data) => data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(format!("无法读取 {FILE}。{e}")),
        };
        let entries: BTreeMap<String, String> = serde_json::from_slice(
            bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes),
        )
        .map_err(|err| {
            format!(
                "{FILE} 第 {} 行的 JSON 格式有误。请使用域名和服务名组成的对象。",
                err.line()
            )
        })?;
        let mut rules = Self::default();
        for (key, value) in entries {
            rules
                .insert(&key, &value)
                .map_err(|e| format!("{FILE} 中的规则无效。{e}"))?;
        }
        Ok(rules)
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let json = serde_json::to_string_pretty(self.overrides()).map_err(|e| e.to_string())?;
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        // Exclusive creation prevents overwriting a stale temp file. Rename only
        // after a successful flush, on the same volume as the previous settings.
        let (path, mut file) = loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = dir.join(format!("services.{}.{id}.tmp", std::process::id()));
            match fs::File::create_new(&path) {
                Ok(file) => break (path, file),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("无法写入 {FILE}。{e}")),
            }
        };
        let result = writeln!(file, "{json}").and_then(|_| file.sync_all());
        drop(file);
        let result = result.and_then(|_| fs::rename(&path, dir.join(FILE)));
        if result.is_err() {
            let _ = fs::remove_file(path);
        }
        result.map_err(|e| format!("无法保存 {FILE}。{e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_are_sorted_unique_and_reachable() {
        let rules = Rules::default();
        assert!(BUILTINS.windows(2).all(|pair| pair[0].0 < pair[1].0));
        for &(key, name) in BUILTINS {
            assert_eq!(rules.classify(key), name, "{key}");
            assert_eq!(rules.classify(&format!("test.{key}")), name, "test.{key}");
        }
    }

    #[test]
    fn product_specific_hosts_and_provider_boundaries() {
        let rules = Rules::default();
        for (host, expected) in [
            ("ChatGPT.COM.", "ChatGPT"),
            ("codex-cloud-environments.chatgpt.com", "ChatGPT"),
            ("chat.openai.com", "ChatGPT"),
            ("api.openai.com", "OpenAI"),
            ("gemini.google.com", "Gemini"),
            ("geminiweb-pa.clients6.google.com", "Gemini"),
            ("generativelanguage.googleapis.com", "Gemini"),
            ("api.anthropic.com", "Claude"),
            ("claude.ai", "Claude"),
            ("music.youtube.com", "YouTube"),
            ("play.google.com", "Google Play"),
            ("play-fe.googleapis.com", "Google Play"),
            ("raw.githubusercontent.com", "GitHub"),
            ("copilot-proxy.githubusercontent.com", "GitHub Copilot"),
            ("pan.baidu.com", "百度网盘"),
            ("www.bilibili.com", "哔哩哔哩"),
        ] {
            assert_eq!(rules.classify(host), expected, "{host}");
        }
    }

    #[test]
    fn unknown_ambiguous_or_lookalike_hosts_stay_unclassified() {
        let rules = Rules::default();
        for host in [
            "",
            "192.0.2.10",
            "::1",
            "域名未知",
            "notchatgpt.com",
            "github.com.evil.example",
            "github.com..",
            "gstatic.com",
            "fonts.googleapis.com",
            "cdn.cloudflare.net",
            "example.cloudfront.net",
            "googlevideo.com",
            "storage.googleapis.com",
            "images.googleusercontent.com",
            "example.azureedge.net",
            "google.com",
            "https://github.com/",
            "a..chatgpt.com",
            "name@foo.github.com",
        ] {
            assert_eq!(rules.classify(host), UNKNOWN, "{host}");
        }
    }

    #[test]
    fn user_rules_take_priority_then_longest_suffix_wins() {
        let rules = Rules::parse("\u{feff}  # 本地分类\r\n\r\n *.Google.COM. = 自定义服务 \r\nmedia.GOOGLE.com=视频\r\nservice.media.google.com = 素材库").unwrap();
        assert_eq!(rules.classify("google.com"), "自定义服务");
        assert_eq!(rules.classify("gemini.google.com"), "自定义服务");
        assert_eq!(rules.classify("mail.media.google.com"), "视频");
        assert_eq!(rules.classify("cdn.Service.MEDIA.google.com."), "素材库");
        assert_eq!(rules.classify("notgoogle.com"), UNKNOWN);
        assert_eq!(rules.classify("google.com.example"), UNKNOWN);
        assert_eq!(rules.classify("www.github.com"), "GitHub");
        assert_eq!(rules.overrides().len(), 3);
        assert_eq!(Rules::parse(&rules.text()).unwrap(), rules);
        assert_eq!(Rules::default().text(), "");
    }

    #[test]
    fn normalized_duplicates_and_bad_lines_have_their_original_line_number() {
        let duplicate =
            Rules::parse(" # 注释\n *.Example.COM = 一\n\nexample.com. = 二").unwrap_err();
        assert!(duplicate.contains("第 4 行"));
        assert!(duplicate.contains("重复"));
        for bad in [
            "=名称",
            "example.com=",
            "host",
            "localhost = X",
            ".example.com = X",
            "https://example.com = X",
            "example.com/path=X",
            "example.com:80 = X",
            "foo.example?x=X",
            "name@host.com=X",
            "a..example=X",
            "example.com..=X",
            "192.0.2.1=X",
            "::1=X",
            "*.com=X",
            "foo.*.org=X",
            "*.*.com=X",
            "a-.com=X",
            "-a.com=X",
            "test domain.com=X",
            "abc_def.com=X",
            "example.com=a=b",
            "example.com=abc\u{0000}def",
            "example.com=abc\u{202e}def",
        ] {
            let text = format!("# header\n\n  {bad}");
            let err = Rules::parse(&text).unwrap_err();
            assert!(err.contains("第 3 行"), "{bad}: {err}");
        }
        assert!(Rules::parse(&format!("{}.com=X", "a".repeat(64))).is_err());
        assert!(Rules::parse(&format!("{}com=X", "abc.".repeat(63))).is_err());
    }

    #[test]
    fn editing_text_is_deterministic_and_supports_unicode() {
        let rules =
            Rules::parse(" B.Example = 我的服务 #2\nA.example = 影视\n  # 备注\n例子.测试 = 中文")
                .unwrap();
        assert_eq!(
            rules.text(),
            "a.example = 影视\r\nb.example = 我的服务 #2\r\n例子.测试 = 中文"
        );
        assert_eq!(rules.classify("子域.例子.测试"), "中文");
        assert_eq!(Rules::parse(" # no overrides").unwrap(), Rules::default());
    }

    #[test]
    fn disk_roundtrip_replaces_existing_json_and_rejects_corruption() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "clashmeter-rules-test-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join(FILE);
        assert_eq!(Rules::load(&dir).unwrap(), Rules::default());
        assert!(!path.exists());
        let rules = Rules::parse(" *.EXAMPLE.org = 业务\n # 忽略").unwrap();
        rules.save(&dir).unwrap();
        assert_eq!(Rules::load(&dir).unwrap(), rules);
        let json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(json, serde_json::json!({"example.org":"业务"}));
        Rules::default().save(&dir).unwrap();
        assert_eq!(Rules::load(&dir).unwrap(), Rules::default());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        for invalid in [
            r#"{"broken":"x"}"#,
            r#"{"foo.example":3}"#,
            r#"{"foo.example":"a","*.Foo.example":"b"}"#,
            "not json",
        ] {
            fs::write(&path, invalid).unwrap();
            assert!(Rules::load(&dir).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), invalid);
        }
        fs::remove_file(&path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
