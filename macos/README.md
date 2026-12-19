# Quota Edge for Mac · 1.2.0 Beta 1

适用于 macOS 13 及以上，通用包同时包含 Apple 芯片和 Intel 版本。第三方工具，使用 AppKit 绘制界面，与 Windows 版共享 Rust 额度读取和颜色计算。

## 使用

1. 先安装并登录 Codex，确认[官方用量页](https://chatgpt.com/codex/settings/usage)有周额度。
2. 在[预览版发布页](https://github.com/zaixsen/QuotaEdge/releases/tag/v1.2.0-beta.1)下载 ZIP 和 SHA256SUMS.txt，在下载目录运行 `shasum -a 256 -c SHA256SUMS.txt` 核对。
3. 解压，将 Quota Edge.app 拖入「应用程序」，打开。默认显示在屏幕右侧中间，菜单栏也有数字。

预览版使用本地临时签名，尚无 Apple Developer ID 签名及公证。macOS 可能阻止首次启动。请遵守设备管理要求，不要关闭系统安全功能。如有疑虑，可从本分支源码构建。

| 操作 | 效果 |
| --- | --- |
| 悬停 / 单击进度条 | 查看详情 / 刷新额度 |
| 拖动进度条 | 自动贴到屏幕左侧或右侧，记住位置 |
| 单击菜单栏圆环 | 隐藏或恢复进度条 |
| 右键点击圆环或进度条 | 单滑块缩放、锁定位置、打开用量页、登录时启动、退出 |

启动和唤醒时读取额度，运行中每 5 分钟刷新一次，每分钟更新倒计时。登录启动默认关闭，macOS 可能需要在系统设置中批准。卸载前请关闭登录启动，退出应用，再移除应用。

## 没有显示额度

应用通过本机 Codex 的标准输入输出查询 `account/rateLimits/read`。它需要可执行的 codex 和登录状态。只在浏览器登录或只有 API Key 时可能无法使用。不会代你使用重置卡。

按顺序检查 QUOTA_EDGE_CODEX 指定的绝对路径、应用程序目录中的 Codex 或 ChatGPT、Homebrew、用户应用目录、~/.local/bin 和 PATH。Finder 启动时的 PATH 可能与终端不同。若使用自定义路径，可以在终端指定可信的可执行文件，例如：

```bash
QUOTA_EDGE_CODEX="$(command -v codex)" "/Applications/Quota Edge.app/Contents/MacOS/QuotaEdge"
```

## 构建与验证

需要 Xcode 命令行工具、Rust 和 Python 3。在本分支根目录执行以下命令。

```bash
cd macos
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo test --locked
bash build.sh
python3 test.py
```

产物在 macos/dist。测试使用临时模拟 CLI，启动 AppKit 并验证数值、窗口显隐和缩放，不访问真实账户。当前测试只在 Apple 芯片运行时执行，Intel 通过通用包架构检查。真实账户、多显示器、系统登录启动和首次下载启动仍需使用者实机验证。
