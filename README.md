<p align="center"><img src="assets/icon.png" width="84" height="84" alt="ClashMeter"></p>
<h1 align="center">ClashMeter</h1>

<p align="center">
  <b>查清 Clash 的代理流量花在了哪里。</b><br>
  按软件、设备和服务查看上传与下载。用 Rust 编写，Windows 单文件运行。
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

1. 在 Windows x64 上启动 Clash Verge Rev。ClashMeter 自动读取本机 Mihomo 的 HTTP 控制接口配置。
2. 将 [ClashMeter.exe](https://github.com/YerayL/ClashMeter/releases/latest/download/ClashMeter.exe) 放在常用目录，双击运行。无需安装，也无需单独安装 Rust 或 Python。
3. 选「代理估算」，再选「软件」「设备」或「服务」。点左侧一行，右侧就会列出该项访问的域名、上传量、下载量和占比。

**升级**时，从托盘菜单退出旧版，再用新版替换原位置的 EXE。统计记录、设备备注和设置保存在用户数据目录中。

## 三种查看方式

<table>
  <tr>
    <td width="50%" valign="top"><b>软件 · Chrome 里的 Gemini 用了多少？</b><br><br><a href="assets/dashboard.png"><img src="assets/dashboard.png" alt="展开 Chrome，选中 Gemini 的独立目录"></a><br>展开 Chrome，选择独立的 Gemini 目录。点击 Chrome 本身可以查看整个浏览器的合计。</td>
    <td width="50%" valign="top"><b>设备 · 哪台手机在用代理？</b><br><br><a href="assets/devices.png"><img src="assets/devices.png" alt="通过来源 IP 和设备备注识别手机"></a><br>展开「其他设备」，按来源 IP 查看每台设备的用量。选中 IP 后按 F2 添加备注，留空保存即可清除。</td>
  </tr>
</table>

### 服务 · 这台手机访问了什么？

在「设备」选中手机，再切到「服务」。上方的流量合计和下方的服务列表都会限定到这台手机。用左上角的下拉菜单切换到另一台设备，或选择「全部设备」恢复汇总。

![选中我的手机后，YouTube 的四个域名合计使用 101 MB](assets/device-services.png)

*所有截图均使用模拟数据。示例中手机的代理流量为 147 MB，其中约 101 MB 来自归入 YouTube 的域名。*

ClashMeter 在本机按目标域名归类，内置 [180 条域名规则](src/services.rs)，涵盖 ChatGPT、Claude、Gemini、GitHub、YouTube 等服务。多个软件访问同一服务时可以合并查看。只有 IP、无法识别的域名和部分共享 CDN 会留在「未分类」。服务名无法证明远端设备使用了哪个 App。

### 自定义归类

右键点击右侧的域名可以预填一条规则。也可以从「设置 → 服务规则」批量编辑，每行一条。

```text
example.org = 团队服务
files.example.org = 文件同步
```

上例中，`api.example.org` 归入「团队服务」，`files.example.org` 和它的子域名归入「文件同步」。自定义规则优先于内置规则，同一类规则中更具体的域名优先。保存后，历史记录也会按新规则显示，原始字节数保持不变。清空自定义规则并保存即可恢复内置分类。

## 日常使用

| 操作 | 用法 |
| --- | --- |
| 查找 | 按 `Ctrl+F` 搜索软件、服务、设备备注、IP 或域名。按 `Esc` 清空。 |
| 看历史 | 在右上角选择今天、近 7 天、近 30 天、本月、指定日期或全部记录。 |
| 排序 | 点击右侧表头按域名、上传、下载、合计或占比排序。 |
| 分开显示浏览器目录 | 默认合并。打开「设置 → 分开显示浏览器独立目录」，各目录会与其他软件并列显示。 |
| 后台统计 | 默认点击 × 隐藏到托盘。点击托盘图标或再次运行即可打开，右键选择「退出」会保存并停止统计。 |
| 登录后自动统计 | 在设置中勾选「开机自启」和「启动时隐藏到托盘」，两项默认关闭。也可单次运行 `ClashMeter.exe --background`。 |

## 常见问题

<details>
<summary><b>为什么「本次统计」和「当前连接」数值不同？</b></summary>

「本次统计」从启动后第一次成功采样开始累加新增流量。「当前连接」显示仍然活跃的连接自建立以来的累计量，断开后数值可能下降。父项已经包含子项，无需再加一次。软件、设备、服务也是同一份流量的三种查看方式。

</details>

<details>
<summary><b>能和订阅服务商的扣费对上吗？</b></summary>

ClashMeter 每 0.5 秒读取一次本机 [Mihomo 连接快照](https://wiki.metacubex.one/api/#connections)，按连接 ID 和开始时间计算增量，再按出口区分代理和直连。短连接、断开前的尾段可能漏采。内核累计增量与已分配流量的正差额记入「其他与未分摊」。断线、休眠或内核计数回退后会重新建立基线。

只统计经过这台电脑上 Clash 的连接，MB 和 GB 使用十进制。协议开销、节点倍率等会影响实际扣费，请以服务商账单为准。

</details>

<details>
<summary><b>为什么有些 Gemini 流量仍在 Chrome 下？</b></summary>

「软件」按进程和可识别的浏览器目录统计，支持 Chrome、Edge、Brave、Chromium 和 Vivaldi 的独立 `--user-data-dir`。同一目录内共享网络进程的标签页、网页应用和普通 `--profile-directory` 无法可靠拆分。旧版只保存了浏览器总量的记录也无法回拆。

如果只想查 Gemini 的相关域名，直接在「服务」里搜索 Gemini。一个浏览器目录可能还访问了其他服务，两种统计的数值可能不同。

</details>

<details>
<summary><b>为什么看不到某台局域网设备？</b></summary>

这台设备需要通过本机 Clash 访问网络，并且 Mihomo 需要提供来源 IP。ClashMeter 不扫描局域网。本机回环和本机网络接口地址归入「本机」。同一设备更换 IP 或同时使用 IPv4 和 IPv6 时可能出现多行，多台设备共享一个来源 IP 时则会合并。备注跟随 IP，地址重新分配后请检查备注。

「来源未知」表示本次无法识别来源。「历史未区分」保留旧版未记录来源的流量。

</details>

<details>
<summary><b>连接不上 Clash 时应检查什么？</b></summary>

检查 Clash Verge Rev 是否正在运行，以及 `%APPDATA%\io.github.clash-verge-rev.clash-verge-rev\clash-verge.yaml` 中是否有可用的本机 HTTP 控制接口。仅提供命名管道的配置暂不支持。ClashMeter 不修改 Clash 配置。

</details>

<details>
<summary><b>数据保存在哪里？</b></summary>

从「设置 → 打开数据目录」进入 `%LOCALAPPDATA%\ClashMeter`。服务归类和历史统计均在本机完成。

| 文件 | 内容 |
| --- | --- |
| `traffic.sqlite3` | 按日保存软件名、来源 IP、目标域名或 IP、出口类别、上下行字节数及可识别目录的末级名称或别名和路径短摘要 |
| `devices.json` | IP 与设备备注 |
| `services.json` | 自定义域名规则 |
| `settings.json` | 窗口、托盘和浏览器分组选项 |

程序使用本机 TCP 端点补全进程名，并读取相关浏览器的启动参数来识别目录。不会在历史记录中保存完整命令行、完整路径、控制密钥或请求正文。请勿公开上传数据目录。退出后移走数据库可重置历史。

开机自启使用当前用户的 Windows 登录启动项。如果要移动 EXE，请先关闭该选项，移动后再重新启用。

</details>

## 从源码构建

在 Windows x64 上安装稳定版 Rust 和相应的链接工具，在项目根目录运行以下命令。

```powershell
cargo test --locked
cargo build --release --locked
.\target\release\ClashMeter.exe
```

也可以运行 `.\tools\build.ps1` 完成测试、编译、复制到 `dist` 并输出 SHA-256。程序使用原生 Win32 界面和 Windows 自带的 SQLite 组件。

界面配色和本页排版参考了 [Arke](https://github.com/Koimsurai/Arke)。
