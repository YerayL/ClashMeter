<p align="center"><img src="assets/icon.png" width="72" height="72" alt="ClashMeter 图标"></p>

# ClashMeter

用 Windows 原生界面查看哪些软件使用了代理流量、访问了哪些域名，以及各自的上传量和下载量。使用 Rust、Win32 和 Windows 自带的 SQLite 组件，支持托盘后台统计。

![展开 Chrome，在子项中选择 Gemini 查看域名和上下行用量](assets/dashboard.png)

*界面截图使用模拟数据。*

## 使用

1. 启动 Clash Verge Rev。ClashMeter 从 `%APPDATA%\io.github.clash-verge-rev.clash-verge-rev\clash-verge.yaml` 读取本机 HTTP 控制接口配置。只提供命名管道的配置暂不支持。
2. 运行 `ClashMeter.exe`。如果下载的是源码，请先按下方步骤编译。
3. 在「代理估算」中选中软件查看域名。点 Chrome 左侧箭头展开独立目录。点 Chrome 本身查看合计，点 Gemini 查看该目录的明细。子项已包含在父项中。
4. 按 Ctrl+F 搜索软件或域名，按 Esc 清除搜索。可以用方向键选择软件、展开或收起分组，点右侧表头排序。

「本次统计」从程序启动时开始累计新增流量。「当前连接」显示当前活动连接自建立以来的累计量，连接断开后数值可能下降。还可按日、本月、近 7 天或近 30 天查看历史数据。

## 设置

| 选项 | 默认 | 行为 |
| --- | --- | --- |
| 分开显示浏览器独立目录 | 关 | 开启后各目录与其他软件并列显示。两种视图使用同一份明细，切换不会清空或重复计算用量。 |
| 开机自启 | 关 | 勾选后在当前 Windows 用户登录时启动。取消勾选即可关闭。 |
| 启动时隐藏到托盘 | 关 | 可与开机自启一起使用。也可单次运行 `ClashMeter.exe --background`。 |
| 关闭窗口时隐藏到托盘 | 开 | 点击 × 后继续统计。点击托盘图标或再次运行程序即可唤回。 |

右键托盘图标选择「退出」会保存统计并停止采样。自启指向启用时的程序位置。移动程序时，请先关闭自启，移动后在新位置重新开启。

## 浏览器分组

支持使用独立 `--user-data-dir` 的 Chrome、Edge、Brave、Chromium 和 Vivaldi。一个目录内的所有网页都记在该目录下，共享网络进程的标签页和普通 `--profile-directory` 配置无法可靠区分。名称相同的目录会显示短摘要以便区分。

旧版已保存的独立目录明细可继续查看。旧版只有浏览器总量的记录无法回拆，有独立目录时会归入「默认及未区分」。

## 统计范围和本机数据

- 每 0.5 秒读取一次本地 [Mihomo 连接快照](https://wiki.metacubex.one/api/#connections)，按连接 ID 和开始时间计算增量。使用实际出口区分代理、直连和其他流量。程序不修改 Clash 配置。
- 只计入经过 Clash 的连接。短连接和断开前的尾段可能漏采。内核累计增量与已分配流量的正差额列入「其他与未分摊」。断线、休眠和核心计数回退后重建基线。单位使用十进制 MB 和 GB。协议开销和节点倍率以服务商计费为准。
- 使用本机 TCP 端点补全进程名。对支持的浏览器读取相关启动参数以识别独立目录，不记录命令行、完整路径、控制密钥或请求内容。
- 通过「设置 → 打开数据目录」进入 `%LOCALAPPDATA%\ClashMeter`。其中 `traffic.sqlite3` 含每日的软件名、域名或目标 IP、出站类别、上传下载字节数及可识别目录的末级名称或别名和路径短摘要，属于私人浏览记录。退出程序后移走数据库可清空历史。
- 普通选项保存在 `settings.json`。开机自启只由用户操作当前账户的 Windows 登录启动项控制。

## 从源码构建

在 Windows x64 桌面环境使用稳定版 Rust 工具链，从项目根目录运行以下命令。

```powershell
cargo test --locked
cargo build --release --locked
.\target\release\ClashMeter.exe
```

也可执行 `.\tools\build.ps1` 完成测试、构建并将程序复制到 `dist` 目录。图标和应用清单随构建嵌入 EXE。运行时无需 Python 或其他单独安装的运行环境。
