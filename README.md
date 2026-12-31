# 苏州大学校园网自动登录

[下载 v2.0.0 · Windows x64](../../releases/tag/v2.0.0) · [更新记录](CHANGELOG.md) · [旧版源码](../../tree/v1.0.7)

面向苏州大学 Dr.COM ePortal 校园网的非官方 Windows 客户端。默认每 5 分钟检查一次公网连接，连续多轮探测失败后尝试认证，成功后再次验证公网连通性。

## 第一次使用

1. 下载 `campus-autologin-v2.0.0-win64.zip`，解压到当前用户可写的固定目录。也可以单独下载 `campus-autologin.exe`。Windows 10/11 x64 无需安装 Python、Rust 或 WebView2。
2. 双击程序，填写学号或工号、密码，选择对应的运营商。点击「保存并启动」。
3. 需要自动运行时，在「网络总览」开启「登录 Windows 后自动启动」。程序以当前用户身份在登录后静默启动。若被系统禁用，请在任务管理器的「启动应用」中检查 `CampusAutoLogin`。
4. 最小化或关闭窗口会收进系统托盘。左键图标或再次双击程序可恢复窗口，右键可检测、立即登录、暂停守护或彻底退出。

![账号设置窗口](docs/settings.png)

「立即检测」发现断网时会尝试认证。「立即登录」会跳过首次探测，直接尝试认证。暂停守护会停止后续定时检测，正在进行的请求会完成。

## 从 v1.x 升级

先在旧版停止守护、关闭旧版自启动并退出所有旧窗口。备份原目录，保留 `config.ini` 和 `logs/`。将新 EXE 放到原目录或将配置复制到新的可写目录，打开后点击「启动守护」，按需重新开启自启动。单文件版本不依赖旧的 `_internal` 目录。不要同时运行两个版本。

## 配置与隐私

- 程序默认在 EXE 同目录读取或创建 UTF-8 `config.ini`，可参考 [配置模板](config.example.ini)。保存账号时会保留其他门户、探测和日志参数。
- 账号密码以明文保存在本机。学校门户使用 HTTP GET，认证请求会携带账号和密码。请仅在可信的校园网络使用，确认门户地址后再登录。不要公开配置、网络抓包或旧版日志。
- `status.json` 记录运行状态、网卡地址和本次运行计数，`ui_state.json` 保存主题。新版不会把账号密码、原始认证响应和完整请求 URL 写入日志。
- `logs/auto_login.log` 默认达到 1 MiB 时轮转，保留 3 份历史文件。日志页显示末尾最多 500 行，可通过「打开完整日志」查看原文件。
- 多地址探测中任意一项成功即视为在线。失败后按配置延长重试间隔。程序优先选择通往门户的物理网卡，忽略虚拟接口，使用 WinHTTP 直连，不跟随重定向。若使用 TUN 或多网卡，请核实总览中的 IPv4 地址。

## 命令行

| 参数 | 行为 |
| --- | --- |
| 无参数 | 打开设置或总览，若已有实例则唤起窗口 |
| `--daemon` | 静默驻留托盘，有账号配置时开始定时检测 |
| `--check` | 只检测并退出，不提交认证 |
| `--once` | 检测一次，必要时认证并复查 |
| `--force-login` | 直接尝试认证并复查 |
| `--config 路径` 或 `-c 路径` | 指定配置文件，数据目录随配置文件变更 |

单次命令将结果写入运行日志。退出码 `0` 表示在线，`1` 表示未通过检测，`2` 表示配置或文件操作错误。图形程序在 PowerShell 中可用 `Start-Process .\campus-autologin.exe -ArgumentList '--check' -Wait -PassThru` 查看退出码。自启动默认使用 EXE 同目录的 `config.ini`。

## 构建与测试

使用 Windows x64、稳定版 Rust 与对应的 Windows 链接器及资源编译器。MSVC 工具链需要 Visual Studio Build Tools 的 C++ 工具和 Windows SDK，GNU 工具链需要 MinGW-w64 的 `dlltool`、`windres` 与 `ar`。

```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
```

产物为 `target/release/campus-autologin.exe`。测试只使用临时配置和回环 HTTP 服务，不需要校园网账户。

`src/window.rs` 处理 Win32 消息和单实例唤起，`src/shell.rs` 处理通知区与自启动，`src/canvas.rs` 和 `src/view.rs` 使用 Direct2D 与 DirectWrite 绘制界面。`src/app.rs` 调度定时器和网络工作线程，`src/network.rs` 负责探测及认证，`src/config.rs` 负责配置和日志轮转。

## 许可证

[MIT](LICENSE)
