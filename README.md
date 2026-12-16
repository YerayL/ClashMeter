<p align="center"><img src="assets/icon.png" width="72" height="72" alt="ClashMeter 图标"></p>

# ClashMeter

在 Windows 上查看哪些程序用了代理流量、访问了哪些域名，以及上传和下载各占多少。ClashMeter 从本机 Clash Verge Rev 的 Mihomo 控制接口读取连接数据，可在系统托盘持续运行。

![ClashMeter 中独立的 Gemini 和 Chrome 流量明细，使用模拟数据](assets/dashboard.png)

*上图使用模拟数据。*

## 开始使用

1. 启动 Clash Verge Rev。当前版本读取 Windows 上的 `%APPDATA%\io.github.clash-verge-rev.clash-verge-rev\clash-verge.yaml`，需要已有的本机 HTTP 控制接口。只提供命名管道的配置暂不支持。
2. 安装带 Tk 的 Python 3.10 或更新版本，下载并解压源代码，双击 `start.cmd`。源码运行只需要 Python 标准库，也可以运行 `python meter.py`。
3. 在「代理估算」中点选左侧软件，右侧会显示域名或目标 IP。支持按上传、下载和合计排序，按 Ctrl+F 可搜索软件或域名。
4. 「本次统计」从启动时累计新流量。「当前连接」显示仍在活动的连接自建立以来的字节数，连接关闭后数值可能下降。历史范围只包含工具运行时的增量。

## 设置和托盘

| 设置 | 默认值 | 行为 |
| --- | --- | --- |
| 分开统计浏览器独立目录 | 开 | 按独立的 `--user-data-dir` 区分浏览器实例。关闭时合并显示，并只按浏览器保存新增流量。 |
| 关闭窗口时最小化到托盘 | 开 | 点 × 后继续统计。点托盘图标或再启动一次即可显示窗口。 |
| 启动时直接进入托盘 | 关 | 打开程序后直接隐藏主窗口。也可以只在某次启动时传入 `--background`。 |

托盘图标的右键菜单可以显示窗口、打开设置或退出。选择「退出」会将待写入的统计保存到本机并停止采样。本程序不会自行设置开机启动。

独立目录识别支持 Chrome、Edge、Brave、Chromium 和 Vivaldi。以独立目录启动的 Gemini 窗口可显示为 `Gemini (Chrome)`。其他独立目录通常显示为「浏览器 · 目录名」。如有重名会显示短摘要。一个独立目录里的其他网页流量也会算在该组。共用浏览器网络进程的普通标签页和 `--profile-directory` 无法可靠拆开。已合并保存的记录无法追溯拆分。

## 统计口径和隐私

- 每 0.5 秒读取一次本地 [Mihomo 连接快照](https://wiki.metacubex.one/api/#connections)，按连接 ID 和开始时间计算增量。依据实际出站类型区分代理、直连和其他。绕过 Clash 的流量不在范围内。
- 进程信息缺失时，会用 Windows 本机 TCP 连接的两端地址和端口查找进程。独立目录识别仅对支持的浏览器读取相关启动参数。归属不明时保留浏览器名或显示「未识别」。
- 短连接和断开前的最后一段流量可能漏采。可见明细与内核累计增量之间的正差额单列到「其他与未分摊」。休眠、断线或计数回退后重建基线。单位使用十进制 MB 和 GB，协议开销和节点倍率以服务商计费为准。
- `%LOCALAPPDATA%\ClashMeter\` 下的 `traffic.sqlite3` 保存每日汇总，`settings.json` 保存选项。历史记录包含软件名、域名或目标 IP、出站类别、字节数，以及独立目录的末级名称或别名与短摘要。请将这份本地数据视作私人浏览记录。
- 不保存完整路径、命令行、控制密钥或请求内容。程序只请求本机回环地址，不会更改 Clash 配置。要清除历史，先从「设置」打开数据目录，再退出程序并移走数据库文件。

## 开发与打包

在 Windows 桌面会话的项目根目录运行下列命令。测试使用模拟流量，托盘测试会短暂创建测试图标。

```powershell
python -B -m unittest discover -s tests
python -m pip install pyinstaller
.\tools\build.ps1
```

生成的 `dist\ClashMeter.exe` 可单独运行。图标可用 `python tools/make_icon.py` 重新生成。
