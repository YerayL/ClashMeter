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

![GitHub traffic across all devices, broken down by destination domain](assets/en/services.png)

## Quick start

1. Start **Clash Verge Rev** or **FlClash** on Windows x64. ClashMeter detects the client automatically. If both are installed, you can pick one under **Settings → Proxy client**.
2. Save [ClashMeter.exe](https://github.com/YerayL/ClashMeter/releases/latest/download/ClashMeter.exe) in a permanent folder and double-click it. No installer, Rust toolchain, or Python runtime is required.
3. Select **Proxy**, then **Apps**, **Devices**, or **Services**. Select a row on the left to see each destination's uploads, downloads, and share of the selected traffic.

ClashMeter opens in **English** on first launch. Use **Settings → Language** to switch between English and Simplified Chinese. Each option appears in its own language. The change takes effect immediately and carries over to your next launch.

**To upgrade**, right-click the tray icon, choose **Exit**, and replace the executable in place. Your history, device labels, settings, and custom rules stay in your user data folder.

## Three ways to explore your traffic

<table>
  <tr>
    <td width="50%" valign="top"><b>Apps · How much data did Gemini use in Chrome?</b><br><br><a href="assets/en/dashboard.png"><img src="assets/en/dashboard.png" alt="Chrome expanded to show Gemini using a separate data directory"></a><br>If Gemini runs in its own Chrome data directory, expand Chrome and select Gemini. Select the Chrome parent row for the browser total.</td>
    <td width="50%" valign="top"><b>Devices · Which phone is using the proxy?</b><br><br><a href="assets/en/devices.png"><img src="assets/en/devices.png" alt="Remote devices listed by source IP and device label"></a><br>Expand <b>Other devices</b> to see traffic by source IP. Select an IP and click <b>Label</b> or press <kbd>F2</kbd> to name it. Save a blank label to remove it.</td>
  </tr>
</table>

### Services · What did this phone access?

Select the phone in **Devices**, then switch to **Services**. Both the totals at the top and the service list now cover just that phone. Use the device menu above the list to switch phones or choose **All devices**. **All services** clears the selected service while keeping the device filter.

![Four YouTube domains account for 101 MB on the selected phone](assets/en/device-services.png)

*All screenshots use simulated data. In this example, the phone used 147 MB of proxy traffic, including about 101 MB attributed to YouTube.*

ClashMeter groups traffic from multiple apps by destination domain using [180 built-in rules](src/services.rs). They cover ChatGPT, Claude, Gemini, GitHub, YouTube, and more. IP-only destinations, unmatched domains, and some shared CDNs appear under **Unclassified**. A service match alone can't tell you which app a remote device used.

### Customize service rules

Right-click a domain in the right pane to prefill a rule. To edit several rules, choose **Rules** in **Services** or **Settings → Service rules…**. Enter one rule per line.

```text
example.org = Team workspace
files.example.org = File sync
```

In this example, `api.example.org` counts toward **Team workspace**. Traffic to `files.example.org` and its subdomains counts toward **File sync**. Custom rules take priority over built-ins. Within each set, the most specific domain wins. Saving a rule also reclassifies past traffic without changing the recorded byte counts. Clear the editor and save to restore the built-ins.

## Everyday controls

| Task | How |
| --- | --- |
| Search | Press `Ctrl+F` to search apps, services, device labels, IPs, or domains. Press `Esc` to clear. Search filters the lists and leaves the totals at the top unchanged. |
| Review history | The top-right menu keeps seven shortcuts. Select **Choose date…** to browse the calendar from your first record through today. Click a day or use the arrow keys and Enter. Esc cancels. |
| Sort destinations | Click a column heading to sort by domain or IP, upload, download, total, or share. |
| List browser directories separately | By default, directories appear under their browser. Enable **Settings → Show browser profiles separately** to show each directory alongside other apps. |
| Keep tracking in the background | **Settings → Minimize to tray on close** is on by default. Click × to hide the window. Click the tray icon or launch the app again to reopen it. Right-click the icon and select **Exit** to save and stop tracking. |
| Start at sign-in | Enable **Settings → Start at sign-in**. To keep the window hidden at launch, also enable **Start in tray**. Both are off by default. Use `ClashMeter.exe --background` for a single hidden launch. |

## FAQ

<details>
<summary><b>Which FlClash settings do I need?</b></summary>

ClashMeter uses one data source at a time. Switching clients keeps your history and starts measuring changes from the new source's first sample.

| FlClash mode | What ClashMeter can show |
| --- | --- |
| **General → Traffic usage** on, external controller off | With [FlClash v0.9.6](https://github.com/concord-net/FlClash/releases/tag/v0.9.6), ClashMeter counts new traffic under **This PC**. The Devices tab shows just that row and explains why individual devices are unavailable. Updates arrive in batches. Active connections and separate browser profiles require the controller. |
| **General → Inbound → External controller** on | Live connections, device IPs and browser profiles when available. Keep the controller on loopback and retain its secret. There is no need to enable LAN access or CORS. |

The local usage database omits source IPs, so **This PC** can include traffic from other devices that shared the proxy while the controller was off. In this mode, Devices groups older **Unknown source** rows under **This PC** for display and hides previously identified LAN devices. Turning the controller back on restores the device list and the device filter in Services. Saved history stays intact.

ClashMeter checks the Windows folders `%APPDATA%\com.follow\clash` and `%APPDATA%\com.follow\flclash`. It reads the saved controller settings from `shared_preferences.json` or, for older configurations, `config.yaml`. Local statistics use read-only access to `usage.sqlite`. Existing FlClash history stays in FlClash.

</details>

<details>
<summary><b>Why do the session and active connection totals differ?</b></summary>

**This session** counts new traffic after the first successful sample. The **Active connections** view shows each open connection's lifetime traffic, including bytes transferred before launch. The total can drop when a connection closes.

Parent rows include their children. Apps, Devices, and Services show the same traffic from different angles, so adding those totals together would count it multiple times.

</details>

<details>
<summary><b>Will the estimate match my provider's bill?</b></summary>

In live mode, ClashMeter reads a local [connection snapshot](https://wiki.metacubex.one/api/#connections) every 0.5 seconds. It tracks changes by connection ID and start time, then checks the outbound route to separate proxy and direct traffic. A short connection or its final bytes can fall between samples. If the core reports more bytes than ClashMeter can attribute to individual connections, the difference appears under **Other**. In the Services view, select **Other** to see that amount.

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

The device must use this PC's Clash proxy, and the local controller must report its source IP. ClashMeter does not scan the network. Loopback and local interface addresses count as **This PC**. A device that changes IPs or uses both IPv4 and IPv6 may appear more than once. Devices sharing an IP appear together. Labels follow IPs, so check them after address changes.

**Unknown source** means ClashMeter could not identify the device. The **Legacy records** group contains traffic saved before device tracking was available.

</details>

<details>
<summary><b>What should I check if ClashMeter cannot connect to Clash Verge Rev?</b></summary>

If you see **Clash port not found**, exit the old version from the tray and [upgrade ClashMeter](https://github.com/YerayL/ClashMeter/releases/latest). Starting with v0.5.1, ClashMeter supports the local named pipes used by Clash Verge Rev v2.6.0 in both normal and service mode. You can leave **Allow LAN** and the TCP controller off.

- Start Clash Verge Rev under the same Windows account and check that its Connections page works. If ClashMeter is waiting for a pipe, restart the Mihomo core. ClashMeter retries automatically.
- ClashMeter reads `external-controller` and `external-controller-pipe` from `%APPDATA%\io.github.clash-verge-rev.clash-verge-rev\clash-verge.yaml`. It leaves that file unchanged.
- If neither interface is available, enable **External Controller** in Clash Verge Rev. Choose a free loopback address such as `127.0.0.1:9097` and set a private secret. The mixed proxy port serves a different purpose. Never share your secret or full configuration.

</details>

<details>
<summary><b>Where is my data stored?</b></summary>

Choose **Settings → Open data folder** to open `%LOCALAPPDATA%\ClashMeter`. Service classification and reporting run locally.

| File | Contents |
| --- | --- |
| `traffic.sqlite3` | Daily byte counts by app, source, destination domain or IP, and route. This PC is stored as `local` and remote devices by IP. Identifiable browser directories use a folder name or alias and a short path hash. |
| `devices.json` | Device labels keyed by IP |
| `services.json` | Custom domain rules |
| `settings.json` | Language, browser grouping, close-to-tray, and start-hidden preferences |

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
