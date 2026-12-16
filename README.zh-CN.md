<p align="center"><img src="assets/icon.png" width="84" height="84" alt="ClashMeter"></p>
<h1 align="center">ClashMeter</h1>
<p align="center"><a href="README.md">English</a> · <b>简体中文</b></p>

<p align="center">
  <b>看看哪些软件和设备用掉了 Clash 代理流量。</b><br>
  按软件、设备和服务查看上传与下载。使用 Rust 编写，Windows 下单个 EXE 即可运行。
</p>
<p align="center">
  <a href="https://github.com/YerayL/ClashMeter/releases/latest"><img src="https://img.shields.io/github/v/release/YerayL/ClashMeter?label=version&amp;color=c2410c" alt="最新版本"></a>
  <img src="https://img.shields.io/badge/Windows-x64-c2410c" alt="Windows x64">
  <img src="https://img.shields.io/badge/Rust-Win32-c2410c" alt="Rust 和 Win32">
</p>
<p align="center">
  <a href="https://github.com/YerayL/ClashMeter/releases/latest/download/ClashMeter.exe"><b>下载 ClashMeter.exe</b></a> ·
  <a href="https://github.com/YerayL/ClashMeter/releases/latest/download/SHA256SUMS.txt">SHA-256 校验</a> ·
  <a href="https://github.com/YerayL/ClashMeter/releases">更新记录</a>
</p>

![在服务页选中 GitHub，查看来自全部设备的用量和各个域名的占比](assets/services.png)

## 快速上手

1. 在 Windows x64 上启动 **Clash Verge Rev** 或 **FlClash**。ClashMeter 默认自动识别。如果同时安装了两个客户端，可在「设置 → 代理客户端」中指定一个。
2. 将 [ClashMeter.exe](https://github.com/YerayL/ClashMeter/releases/latest/download/ClashMeter.exe) 放在常用目录，双击运行。无需安装，也无需单独安装 Rust 或 Python。
3. 首次启动默认显示英文。选择 **Settings → Language → 简体中文** 切换到中文界面。
4. 选「代理」，再选「软件」「设备」或「服务」。点选左侧一行，右侧会显示各个目标域名或 IP 的上传量、下载量和占比。

在中文界面中，打开「设置 → 语言」即可切换语言。两个选项始终显示为「English」和「简体中文」。选择后立即生效，下次启动时沿用。

**升级**时，右键点击托盘图标，选「退出」，再用新版替换原位置的 EXE。历史记录、设备备注、设置和自定义规则都保留在用户数据目录中。

## 三种查看方式

<table>
  <tr>
    <td width="50%" valign="top"><b>软件 · Chrome 里的 Gemini 用了多少？</b><br><br><a href="assets/dashboard.png"><img src="assets/dashboard.png" alt="展开 Chrome，选中 Gemini 的独立目录"></a><br>如果 Gemini 使用独立的 Chrome 数据目录，展开 Chrome 即可选中 Gemini。点击 Chrome 父项可查看整个浏览器的合计。</td>
    <td width="50%" valign="top"><b>设备 · 哪台手机在用代理？</b><br><br><a href="assets/devices.png"><img src="assets/devices.png" alt="通过来源 IP 和设备备注识别手机"></a><br>展开「其他设备」，按来源 IP 查看每台设备的用量。选中 IP 后点击「备注」或按 <kbd>F2</kbd> 添加备注，留空保存即可清除。</td>
  </tr>
</table>

### 服务 · 这台手机访问了什么？

在「设备」选中手机，再切到「服务」。顶部合计和服务列表都会限定到这台手机。用列表上方的设备菜单切换到另一台设备，或选「全部设备」恢复所有设备的汇总。「全部服务」只清除选中的服务，保留设备筛选。

![选中我的手机后，YouTube 的四个域名合计使用 101 MB](assets/device-services.png)

*所有截图均使用模拟数据。示例中手机的代理流量为 147 MB，其中约 101 MB 来自归入 YouTube 的域名。*

ClashMeter 在本机按目标域名归类，内置 [180 条域名规则](src/services.rs)，涵盖 ChatGPT、Claude、Gemini、GitHub、YouTube 等服务。多个软件访问同一服务时可以合并查看。只提供了 IP 的连接、未匹配的域名和部分共享 CDN 会归入「未分类」。仅凭服务名无法判断远端设备用的是哪个应用。

### 自定义归类

右键点击右侧的域名可以预填一条规则。批量编辑时，点「服务」页的「规则」，或选「设置 → 服务规则…」，每行填写一条。

```text
example.org = 团队服务
files.example.org = 文件同步
```

上例中，`api.example.org` 归入「团队服务」，`files.example.org` 和它的子域名归入「文件同步」。自定义规则优先于内置规则，同一类规则中更具体的域名优先。保存后，历史记录也会按新规则显示，原始字节数保持不变。清空自定义规则并保存即可恢复内置分类。

## 日常使用

| 操作 | 用法 |
| --- | --- |
| 查找 | 按 `Ctrl+F` 搜索软件、服务、设备备注、IP 或域名。按 `Esc` 清空。搜索只筛选列表，顶部合计保持不变。 |
| 看历史 | 右上角菜单固定显示 7 个快捷选项。点击「选择日期…」打开日历，查看最早记录日至今天的任意一天。用鼠标点选，或按方向键选择后按 Enter 确认，Esc 取消。 |
| 排序 | 点击右侧表头，按域名或 IP、上传、下载、合计或占比排序。 |
| 分开显示浏览器目录 | 默认合并。打开「设置 → 分开显示浏览器独立目录」，各目录会与其他软件并列显示。 |
| 后台统计 | 「设置 → 关闭窗口时隐藏到托盘」默认开启。点击 × 即可隐藏窗口，点击托盘图标或再次运行即可打开。右键点击托盘图标，选择「退出」会保存并停止统计。 |
| 登录后自动统计 | 在设置中勾选「开机自启」。如果希望启动后直接进入托盘，再勾选「启动时隐藏到托盘」。两项默认关闭。也可单次运行 `ClashMeter.exe --background`。 |

## 常见问题

<details>
<summary><b>使用 FlClash 需要哪些设置？</b></summary>

ClashMeter 同一时间只读取一个来源。切换客户端会保留历史记录，并从新来源的第一次采样开始计算增量。

| FlClash 设置 | ClashMeter 可显示的内容 |
| --- | --- |
| 开启「常规 → 流量统计」，关闭外部控制器 | 在 [FlClash v0.9.6](https://github.com/concord-net/FlClash/releases/tag/v0.9.6) 中，新增流量自动计入「本机」。「设备」页只显示「本机」，并提示暂不支持按设备统计。数据分批更新，查看当前连接和区分浏览器独立目录需要开启外部控制器。 |
| 开启「常规 → 入站 → 外部控制器」 | 可查看当前连接，并在信息可用时区分设备 IP 和浏览器独立目录。保留本机回环地址和控制密钥即可，无需开启局域网访问或跨域访问。 |

本地统计没有来源 IP。关闭外部控制器期间，如果其他设备也使用本机代理，它们的流量会一并计入「本机」。此时「设备」页会把旧记录中的「来源未知」合并到「本机」展示，暂时隐藏此前识别的局域网设备。重新开启外部控制器后，设备列表和「服务」页的设备筛选会自动恢复。已保存的历史记录保持原样。

ClashMeter 检查 `%APPDATA%\com.follow\clash` 和 `%APPDATA%\com.follow\flclash`，从 `shared_preferences.json` 或旧版的 `config.yaml` 读取控制器设置。本地统计模式以只读方式打开 `usage.sqlite`，已有的 FlClash 历史不会导入 ClashMeter。

</details>

<details>
<summary><b>为什么「本次统计」和「当前连接」数值不同？</b></summary>

「本次统计」从启动后第一次成功采样开始累加新增流量。「当前连接」显示仍在连接中的累计流量，包含启动前已传输的部分。连接断开后，数值可能下降。

父项已经包含子项，无需再加一次。软件、设备、服务也是同一份流量的三种查看方式。

</details>

<details>
<summary><b>能和订阅服务商的扣费对上吗？</b></summary>

实时模式下，ClashMeter 约每 0.5 秒读取一次本机[连接快照](https://wiki.metacubex.one/api/#connections)，按连接 ID 和开始时间计算增量，再按出口区分代理和直连。短连接和断开前的最后一段流量可能漏采。内核记录的新增流量超出已分配流量的部分会计入「其他」，在「服务」视图中显示为「其它」。

读取失败后，程序会在约 3 秒后重试。读取失败、采样间隔超过 8 秒或内核计数回退后，程序会以新的采样值为起点继续统计。

只统计经过这台电脑上 Clash 的连接，MB 和 GB 使用十进制。协议开销、节点倍率等会影响实际扣费，请以服务商账单为准。

</details>

<details>
<summary><b>为什么有些 Gemini 流量仍在 Chrome 下？</b></summary>

「软件」按进程和可识别的浏览器目录统计，支持 Chrome、Edge、Brave、Chromium 和 Vivaldi 的独立 `--user-data-dir`。同一目录内共享网络进程的标签页、网页应用和普通 `--profile-directory` 无法可靠拆分。旧版只保存了浏览器总量的记录也无法回拆。

要查看归入 Gemini 的域名流量，请在「服务」里点选 **Gemini** 这一行。一个浏览器目录也可能访问其他服务，因此两处的合计可能不同。

</details>

<details>
<summary><b>为什么看不到某台局域网设备？</b></summary>

这台设备需要通过本机 Clash 访问网络，并且本机控制器需要提供来源 IP。ClashMeter 不扫描局域网。本机回环和本机网络接口地址归入「本机」。同一设备更换 IP 或同时使用 IPv4 和 IPv6 时可能出现多行，多台设备共享一个来源 IP 时则会合并。备注跟随 IP，地址重新分配后请检查备注。

「来源未知」表示本次无法识别来源。「历史未区分」保留旧版未记录来源的流量。

</details>

<details>
<summary><b>连接不上 Clash Verge Rev 时应检查什么？</b></summary>

如果看到「未找到 Clash 本机控制端口」，请先从托盘退出旧版并[升级 ClashMeter](https://github.com/YerayL/ClashMeter/releases/latest)。从 v0.5.1 起，ClashMeter 支持 Clash Verge Rev v2.6.0 普通模式和服务模式下的本机命名管道。使用管道时，无需开启「允许局域网连接」或 TCP 外部控制。

- 用同一个 Windows 账户启动两个程序，先确认 Clash Verge Rev 的「连接」页面能正常显示。如果一直显示「等待 Clash 本机管道连接」，请重启 Mihomo 内核，ClashMeter 会自动重试。
- ClashMeter 从 `%APPDATA%\io.github.clash-verge-rev.clash-verge-rev\clash-verge.yaml` 读取 `external-controller` 和 `external-controller-pipe`，不会修改该文件。
- 如果两个接口都不可用，可以在 Clash Verge Rev 中开启「外部控制器」，填入本机回环地址和空闲端口，例如 `127.0.0.1:9097`，并设置独立密钥。请勿填入混合代理端口，也不要分享密钥或完整配置。

</details>

<details>
<summary><b>数据保存在哪里？</b></summary>

从「设置 → 打开数据目录」进入 `%LOCALAPPDATA%\ClashMeter`。服务归类和历史统计均在本机完成。

| 文件 | 内容 |
| --- | --- |
| `traffic.sqlite3` | 按日汇总各软件、来源、目标域名或 IP、出口类别的上下行字节数。本机记为 `local`，其他设备按来源 IP 记录。可识别的浏览器目录保存末级目录名或别名及路径短摘要。 |
| `devices.json` | IP 与设备备注 |
| `services.json` | 自定义域名规则 |
| `settings.json` | 界面语言、浏览器分组、关闭到托盘和启动隐藏选项 |

程序使用本机 TCP 端点补全进程名，并读取相关浏览器的启动参数来识别目录。不会在历史记录中保存完整命令行、完整路径、控制密钥或请求正文。请勿公开上传数据目录。退出后移走数据库可重置历史。

开机自启写入当前用户的 Windows 注册表登录启动项。如果要移动 EXE，请先关闭该选项，移动后再重新启用。

</details>

## 从源码构建

在 Windows x64 上安装稳定版 Rust 和相应的链接工具，在项目根目录运行以下命令。

```powershell
cargo test --locked
cargo build --release --locked
.\target\release\ClashMeter.exe
```

也可以运行 `.\tools\build.ps1` 完成测试、编译、复制到 `dist` 并输出 SHA-256。程序使用原生 Win32 界面和 Windows 自带的 SQLite 组件。
