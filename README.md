<p align="center"><img src="assets/icon.png" width="84" height="84" alt="ClashMeter"></p>
<h1 align="center">ClashMeter</h1>
<p align="center"><b>English</b> · <a href="README.zh-CN.md">简体中文</a></p>

<p align="center">
  <b>See where your Clash proxy traffic goes.</b><br>
  Track uploads and downloads by app, device, and service. Built in Rust and distributed as a single Windows executable.
</p>
<p align="center">
  <a href="https://github.com/YerayL/ClashMeter/releases/latest"><img src="https://img.shields.io/github/v/release/YerayL/ClashMeter?label=version&amp;color=c2410c" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/Windows-x64-c2410c" alt="Windows x64">
  <img src="https://img.shields.io/badge/Rust-Win32-c2410c" alt="Rust and Win32">
</p>
<p align="center">
  <a href="https://github.com/YerayL/ClashMeter/releases/latest/download/ClashMeter.exe"><b>Download ClashMeter.exe</b></a> ·
  <a href="https://github.com/YerayL/ClashMeter/releases/latest/download/SHA256SUMS.txt">SHA-256 checksum</a> ·
  <a href="https://github.com/YerayL/ClashMeter/releases">Release notes</a>
</p>

![GitHub traffic across all devices, broken down by destination domain](assets/services.png)

## Quick start

The app currently uses **Simplified Chinese**. This guide includes the labels you'll see on screen.

1. Start Clash Verge Rev on Windows x64. ClashMeter reads the local Mihomo HTTP controller settings automatically.
2. Save [ClashMeter.exe](https://github.com/YerayL/ClashMeter/releases/latest/download/ClashMeter.exe) in a permanent folder and double-click it. No installer, Rust toolchain, or Python runtime is required.
3. Select **Estimated proxy traffic (代理估算)**, then **Apps (软件)**, **Devices (设备)**, or **Services (服务)**. Select a row on the left to see each destination's uploads, downloads, and share of the selected traffic.

**To upgrade**, right-click the tray icon, choose Exit (退出), and replace the executable in place. Your history, device labels, settings, and custom rules stay in your user data folder.

## Three ways to explore your traffic

<table>
  <tr>
    <td width="50%" valign="top"><b>Apps · How much data did Gemini use in Chrome?</b><br><br><a href="assets/dashboard.png"><img src="assets/dashboard.png" alt="Chrome expanded to show Gemini using a separate data directory"></a><br>If Gemini runs in its own Chrome data directory, expand Chrome and select Gemini. Select the Chrome parent row for the browser total.</td>
    <td width="50%" valign="top"><b>Devices · Which phone is using the proxy?</b><br><br><a href="assets/devices.png"><img src="assets/devices.png" alt="Remote devices listed by source IP and device label"></a><br>Expand Other devices (其他设备) to see traffic by source IP. Select an IP and press <kbd>F2</kbd> to give it a label. Save a blank label to remove it.</td>
  </tr>
</table>

### Services · What did this phone access?

Select the phone in Devices, then switch to Services. Both the totals at the top and the service list now cover just that phone. Use the device menu above the list to switch phones or choose **All devices (全部设备)**. **All services (全部服务)** clears the selected service while keeping the device filter.

![Four YouTube domains account for 101 MB on the selected phone](assets/device-services.png)

*All screenshots use simulated data. In this example, the phone used 147 MB of proxy traffic, including about 101 MB attributed to YouTube.*

ClashMeter groups traffic from multiple apps by destination domain using [180 built-in rules](src/services.rs). They cover ChatGPT, Claude, Gemini, GitHub, YouTube, and more. IP-only destinations, unmatched domains, and some shared CDNs appear under Unclassified (未分类). A service match alone can't tell you which app a remote device used.

### Customize service rules

Right-click a domain in the right pane to prefill a rule. To edit several rules, choose **Rules (规则)** in Services or **Settings → Service rules (设置 → 服务规则…)**. Enter one rule per line.

```text
example.org = Team workspace
files.example.org = File sync
```

In this example, `api.example.org` counts toward **Team workspace**. Traffic to `files.example.org` and its subdomains counts toward **File sync**. Custom rules take priority over built-ins. Within each set, the most specific domain wins. Saving a rule also reclassifies past traffic without changing the recorded byte counts. Clear the editor and save to restore the built-ins.

## Everyday controls

| Task | How |
| --- | --- |
| Search | Press `Ctrl+F` to search apps, services, device labels, IPs, or domains. Press `Esc` to clear. Search filters the lists and leaves the totals at the top unchanged. |
| Review history | Use the top-right menu for today, the last 7 or 30 days, this month, a date with recorded traffic, or all records. |
| Sort destinations | Click a column heading to sort by domain or IP, upload, download, total, or share. |
| List browser directories separately | By default, directories appear under their browser. Enable **设置 → 分开显示浏览器独立目录** to show each directory alongside other apps. |
| Keep tracking in the background | By default, × hides the window in the system tray. Click the tray icon or launch the app again to reopen it. Right-click the icon and select **退出** to save and stop tracking. |
| Start at sign-in | In Settings (设置), enable **开机自启**. To start in the tray, also enable **启动时隐藏到托盘**. Both are off by default. Use `ClashMeter.exe --background` for a single hidden launch. |

## FAQ

<details>
<summary><b>Why do the session and active connection totals differ?</b></summary>

**This session (本次统计)** counts new traffic after the first successful sample. The **Active connections (当前连接)** view shows each open connection's lifetime traffic, including bytes transferred before launch. The total can drop when a connection closes.

Parent rows include their children. Apps, Devices, and Services show the same traffic from different angles, so adding those totals together would count it multiple times.

</details>

<details>
<summary><b>Will the estimate match my provider's bill?</b></summary>

ClashMeter normally reads a local [Mihomo connection snapshot](https://wiki.metacubex.one/api/#connections) every 0.5 seconds. It tracks changes by connection ID and start time, then checks the outbound route to separate proxy and direct traffic. A short connection or its final bytes can fall between samples. Any excess in Mihomo's overall counters over the attributed bytes appears under Other and unattributed (其他与未分摊).

After a failed read, ClashMeter retries in about 3 seconds. It establishes a fresh baseline after a failure, a sampling gap longer than 8 seconds, or a counter reset.

Only traffic through Clash on this PC is counted. MB and GB are decimal. Protocol overhead and node multipliers can affect billing. Use your provider's records for the billed amount.

</details>

<details>
<summary><b>Why is some Gemini traffic still grouped under Chrome?</b></summary>

ClashMeter can distinguish separate `--user-data-dir` directories in Chrome, Edge, Brave, Chromium, and Vivaldi. Tabs, web apps, and ordinary `--profile-directory` profiles can share a network process, making them hard to separate. Older records that only contain a browser total cannot be split retroactively.

To see traffic attributed to Gemini domains, select the **Gemini** row in Services. A dedicated browser directory can also contact other services, so its total may differ.

</details>

<details>
<summary><b>Why is a device on my network missing?</b></summary>

The device must use this PC's Clash proxy, and Mihomo must report its source IP. ClashMeter does not scan the network. Loopback and local interface addresses count as This PC (本机). A device that changes IPs or uses both IPv4 and IPv6 may appear more than once. Devices sharing an IP appear together. Labels follow IPs, so check them after address changes.

Unknown source (来源未知) means the source could not be identified. The Legacy records (历史未区分) group contains older records saved before device tracking was available.

</details>

<details>
<summary><b>What should I check if ClashMeter cannot connect?</b></summary>

Make sure Clash Verge Rev is running and `%APPDATA%\io.github.clash-verge-rev.clash-verge-rev\clash-verge.yaml` specifies an accessible local HTTP controller. Named-pipe-only configurations are currently unsupported. ClashMeter leaves the Clash configuration unchanged.

</details>

<details>
<summary><b>Where is my data stored?</b></summary>

Choose **Settings → Open data folder (设置 → 打开数据目录)** to open `%LOCALAPPDATA%\ClashMeter`. Service classification and reporting run locally.

| File | Contents |
| --- | --- |
| `traffic.sqlite3` | Daily byte counts by app, source, destination domain or IP, and route. This PC is stored as `local` and remote devices by IP. Identifiable browser directories use a folder name or alias and a short path hash. |
| `devices.json` | Device labels keyed by IP |
| `services.json` | Custom domain rules |
| `settings.json` | Browser grouping, close-to-tray, and start-hidden preferences |

ClashMeter uses local TCP endpoints to identify processes and reads relevant browser launch arguments to identify data directories. History excludes full command lines, full paths, controller secrets, and request bodies. Keep this folder private. To reset history, exit the app and move the database out of the folder.

Start at sign-in uses the current user's Windows registry. Before moving the executable, disable that option and re-enable it at the new location.

</details>

## Build from source

Install stable Rust and the matching linker on Windows x64. Run these commands from the repository root.

```powershell
cargo test --locked
cargo build --release --locked
.\target\release\ClashMeter.exe
```

Alternatively, `.\tools\build.ps1` runs the tests, builds the executable, copies it to `dist`, and prints its SHA-256 checksum. ClashMeter uses the native Win32 UI and the SQLite library included with Windows.
