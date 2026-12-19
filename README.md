# Quota Edge

Mac 用户请查看 [macOS 预览版安装与使用说明](macos/README.md)。以下内容适用于 Windows 正式版。

把 Codex 剩余周额度放到 Windows 屏幕边缘。一根透明进度条，一个百分比，鼠标移上去就能看见下次重置时间。

[下载 Windows x64 安装包](https://github.com/zaixsen/QuotaEdge/releases/latest) · [MIT 许可](LICENSE) · [官方用量页](https://chatgpt.com/codex/settings/usage)

![透明进度条与悬停提示框，演示数据](docs/preview.png)

## 第一次运行

1. 准备 Windows 10/11 x64 和已登录的 Codex。账户需要能返回周额度。可先在官方用量页确认。
2. 在 Releases 下载 `QuotaEdge-1.1.0-x64-Setup.exe`。当前版本未签名，可用 PowerShell 的 `Get-FileHash` 与发布页的 SHA256SUMS.txt 核对。
3. 安装结束保留运行选项。应用启动时自动查询，此后每五分钟刷新。无需在本工具输入 API Key、密码或 Cookie。

安装包只安装 Quota Edge。已有旧版的用户请先从托盘退出。程序安装在当前用户的 `%LOCALAPPDATA%\Programs\Quota Edge`，在 Windows 已安装的应用里可卸载。右键选择「开机自启」可在登录时启动，首次安装默认关闭。

## 怎么用

| 操作 | 效果 |
| --- | --- |
| 悬停 | 查看周额度、重置倒计时、本地重置时刻、积分和重置卡。账户有 5 小时额度时一并显示 |
| 拖动 | 贴到屏幕左侧或右侧，松手记住位置 |
| 单击 | 立即刷新 |
| 右键 → 悬浮条大小 | 用滑块在 70% 到 180% 之间调节，松手保存 |
| 单击托盘数字 | 隐藏或显示进度条 |
| 右键托盘 | 刷新、锁定、恢复位置、管理自启或退出 |

从绿色到红色表示剩余额度降低。数字是剩余百分比，不能直接换算成消息条数。重置卡只显示数量，使用操作请到官方页面完成。

## 如果显示横线

- 检查网络和 Codex 登录状态，然后单击进度条刷新。只有浏览器登录、只有 API 账单或账户不提供周额度时，可能无法显示数据。
- 应用优先使用环境变量 `QUOTA_EDGE_CODEX` 指定的可信 codex.exe 绝对路径，其次寻找 `%LOCALAPPDATA%\OpenAI\Codex\bin\*\codex.exe`，最后查找 PATH 里的 codex.exe。若只安装了 npm 的命令脚本，请指向实际的 exe 再重启。
- 程序依赖 Codex App Server 的 `account/rateLimits/read`。如果客户端版本或返回字段变化，请对照官方用量页。欢迎提 Issue，请不要上传账号凭证、完整额度响应或聊天记录。

## 数据与构建

独立的第三方项目，使用 Rust、Win32 和 GDI。Quota Edge 通过本地子进程的标准输入输出向 Codex 查询，Codex 自身需要联网。应用不保存额度响应，只在 `%LOCALAPPDATA%\QuotaEdge` 写入显示偏好和最近查询时间、成功状态。卸载时保留偏好。

在 Windows x64 上准备 Rust MSVC 工具链、C++ Build Tools 和 Windows SDK。开发使用 Rust 1.88。打包另需 NSIS 3 Unicode。

```powershell
cargo test --locked --release
cargo build --locked --release
makensis /INPUTCHARSET UTF8 setup.nsi
```

可选的 `cargo test --locked --release -- --include-ignored --test-threads=1` 会短暂打开测试窗口，并在当前目录生成模拟数据预览文件。正式程序在 `target\release\quota-edge.exe`。依赖许可见 [第三方声明](THIRD-PARTY-NOTICES.txt)。
