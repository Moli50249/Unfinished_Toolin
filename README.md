# Unfinished Toolin

**让 Android 手机成为 Windows Codex 的移动协作端。**

Toolin 是一个尚未完成的个人开发项目。它通过 Windows 本地 Bridge 与 Android 客户端建立配对连接，让手机查看电脑端 Codex 会话、工作区文件，并尝试发送消息和获取执行结果。项目无需自建中转服务器，也不修改 Codex 核心程序。

> 当前是会话同步预览版。此前已在实体设备上验证配对和历史读取；本版新增已保存消息推送及断线重连。桌面端逐字输出、同一会话即时双向收发及工具审批仍待验收。

## 下载

| 组件 | 当前版本 | 下载 |
| --- | --- | --- |
| Windows Codex 插件（x64） | 0.1.10 | [Toolin-Codex-Plugin-0.1.10.zip](https://raw.githubusercontent.com/Moli50249/Unfinished_Toolin/refs/heads/main/dist/windows/Toolin-Codex-Plugin-0.1.10.zip) |
| Android Toolin（ARM64） | 0.1.8 | [Toolin-0.1.8.apk](https://raw.githubusercontent.com/Moli50249/Unfinished_Toolin/refs/heads/main/dist/android/Toolin-0.1.8.apk) |
| 文件校验 | SHA-256 | [SHA256SUMS.txt](dist/SHA256SUMS.txt) |

建议使用表中的配套版本。Android APK 为调试签名构建，最低支持 Android 10（API 29），不是 Google Play 正式发布包。Windows ZIP 内含插件清单、启动脚本、Bridge 和后台守护程序。

## 项目功能

| 功能 | 进度 |
| --- | --- |
| 设备配对、TLS 指纹、TOTP/HMAC 签名与防重放 | 已实现；手机热点联调通过 |
| 手机查看电脑 Codex 会话及历史消息 | 已实现；实体手机已显示电脑会话 |
| 已保存消息推送、断线重连和消息去重 | 新增；Bridge 每两秒检查一次，历史变化时才推送；本地联调测试通过 |
| 手机输入文本、提交会话 ID、查询进度、停止请求 | 已实现调用链；真实 API 双端收发仍待复验 |
| 官方 OpenAI API Key 与 HTTPS Responses 兼容服务 | 已实现基于电脑 Codex 配置的路由；手机显示服务地址 |
| 工作区资料库、文件列表与小型文本预览 | 已实现，只读 |
| 全局后台运行 | 已实现；随 Codex 桌面进程启停，不要求每次对话触发 |
| 桌面当前会话实时双向控制、工具审批、文件上传、后台保活与离线队列 | 未完成 |
| Tailscale 跨网络联机 | 提供地址配置入口；完整联机验收待完成 |

## 安装与使用

### Windows 端：安装 Codex 插件

要求 Windows 10/11 x64、Codex 桌面客户端，以及可运行的 `codex` CLI。下列命令从仓库安装配套插件，创建当前 Windows 用户的本地插件市场。

```powershell
git clone https://github.com/Moli50249/Unfinished_Toolin.git
Set-Location Unfinished_Toolin

$market = Join-Path $env:LOCALAPPDATA 'Toolin/codex-marketplace'
$release = Join-Path $market 'releases/0.1.10'
New-Item -ItemType Directory -Force -Path (Join-Path $market '.agents/plugins') | Out-Null
Expand-Archive -LiteralPath '.\dist\windows\Toolin-Codex-Plugin-0.1.10.zip' -DestinationPath $release
Copy-Item -LiteralPath '.\codex-plugin\marketplace\toolin-local.json' -Destination (Join-Path $market '.agents/plugins/marketplace.json') -Force
codex plugin marketplace add $market
$plugin = codex plugin add toolin@toolin-local --json | ConvertFrom-Json
```

然后设置要供手机访问的**项目目录**及电脑实际局域网 IPv4，启动全局 Bridge。下面的路径和地址仅为示例：

```powershell
$launcher = Join-Path $plugin.installedPath 'launcher/Global-Toolin.ps1'
powershell -NoProfile -ExecutionPolicy RemoteSigned -File $launcher -Mode Install -Workspace 'D:\Projects\MyProject' -Bind '192.168.1.20'
```

打开 Codex 桌面客户端。后台任务仅在 Codex 运行且插件启用时启动 Bridge。Windows 防火墙如出现网络访问提示，请按实际连接网络设置允许相应 Bridge 程序的局域网入站访问。

日常管理（在本机 PowerShell 中执行）：

```powershell
$toolin = "$env:LOCALAPPDATA\Toolin\global\Global-Toolin.ps1"
powershell -NoProfile -ExecutionPolicy RemoteSigned -File $toolin -Mode Status
powershell -NoProfile -ExecutionPolicy RemoteSigned -File $toolin -Mode Pair
```

配对终端只用于生成凭据，日常运行时可关闭。卸载后台任务可使用 `-Mode Remove`，再按需执行 `codex plugin remove toolin@toolin-local`。变更监听地址可重新执行上述 `-Mode Install`；升级或 Bridge 重启后需要重新配对。

### Android 端：安装与连接

1. 安装上方配套 APK；已安装同签名旧版时可以覆盖安装。
2. 让手机和电脑位于可互通的局域网；校园网或访客 Wi-Fi 存在设备隔离时，可以使用 Windows 移动热点。电脑启用热点后，使用其实际热点 IPv4 重新配置 Bridge。
3. 在电脑运行 `-Mode Pair`，将窗口中的完整配对码粘贴到手机的设备配对页，点击「读取配对码」和「验证并绑定电脑」。配对码五分钟有效、一次性使用。
4. 到手机「我的 → API Key 管理」保存与电脑当前 Codex 服务匹配的 API Key，连接成功后按页面显示的服务校验密钥。
5. 回到「任务」页查看最近会话和消息，或创建手机新会话测试发送。资料库仅展示绑定工作区内的文件。

Toolin 的模型请求使用电脑端网络。电脑如已配置本地 HTTP 系统代理，Bridge 会在启动时尝试沿用该代理；手机与 Bridge 的局域网通信保持直连。当前实现使用电脑 Codex 配置中的模型及 HTTPS API 服务地址，手机保存的 Key 仅用于本次调用，不自动复制电脑配置中的旧 Key。

如需在不同网络下使用，请参阅 [Tailscale 配置](docs/tailscale-guide.md)；当前尚未完成跨网实机验收。

## 架构与技术栈

```text
Android (Kotlin / Jetpack Compose)
        |
        | WebSocket over TLS / HTTPS, TOTP + HMAC
        v
Windows Toolin Bridge (Rust / Tokio / Axum)
        |                       |
        | App Server / CLI      | read-only workspace access
        v                       v
Codex / configured API      Selected project directory
```

| 目录 | 用途 |
| --- | --- |
| [android-app/](android-app/) | Android 应用、Compose 页面、Keystore、网络客户端及单测 |
| [codex-plugin/](codex-plugin/) | Codex 插件清单、本地市场配置、Windows 启动器与技能 |
| [crates/toolin-bridge/](crates/toolin-bridge/) | Windows Bridge、Codex IPC、任务执行与设备服务 |
| [crates/toolin-core/](crates/toolin-core/) | 领域对象、状态和错误类型 |
| [crates/toolin-protocol/](crates/toolin-protocol/) | v1 消息协议与版本协商 |
| [crates/toolin-crypto/](crates/toolin-crypto/) | 配对、签名和防重放 |
| [crates/toolin-sync/](crates/toolin-sync/) | 工作区文件及路径校验 |
| [crates/toolin-ffi/](crates/toolin-ffi/) | Rust 与 Android 的 UniFFI 接口 |
| [scripts/](scripts/) | 构建、全局更新及检查脚本 |
| [docs/](docs/) / [tests/](tests/) | 产品基线、协议、安装文档和测试目录 |
| [dist/](dist/) | 当前可下载的 Windows 插件、Android APK 和校验文件 |

## 从源码构建

Windows 需要 Rust（`rust-toolchain.toml` 固定 1.93.0）及 MSVC C++ 构建工具。Android 可直接使用 VS Code，无须安装 Android Studio，但需要 JDK 17、Android SDK（平台 36、Build Tools 35.0.0）及 Android NDK，并配置 `JAVA_HOME`、`ANDROID_HOME`、`ANDROID_NDK_HOME`。

```powershell
# Windows 插件
cargo fmt --all -- --check
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
powershell -NoProfile -ExecutionPolicy RemoteSigned -File .\scripts\build-plugin.ps1

# Android Rust 本机库及 APK
rustup target add aarch64-linux-android
powershell -NoProfile -ExecutionPolicy RemoteSigned -File .\scripts\build-rust-android.ps1
powershell -NoProfile -ExecutionPolicy RemoteSigned -File .\scripts\build-android.ps1
```

Android 调试 APK 输出至 `android-app/app/build/outputs/apk/debug/app-debug.apk`。Windows 插件输出至 `dist/windows/`。仓库包含构建所需源码、固定依赖版本及 Gradle Wrapper；未包含机器私有配置、临时缓存、编译目录和生成的 Android 本机库，后者由构建脚本生成。

## 文档及当前验收边界

- [实际实现与验收状态](IMPLEMENTATION_STATUS.md)
- [产品开发基线](PRODUCT_PROMPT.md)
- [架构](docs/architecture.md) · [协议 v1](docs/protocol-v1.md) · [界面规范](docs/ui-spec.md)
- [Windows 安装](docs/install-windows.md) · [Android 安装](docs/install-android.md)
- [API Key](docs/api-key-guide.md) · [Tailscale](docs/tailscale-guide.md) · [兼容性检查](docs/compatibility-matrix.md)

部分设计文档描述的是目标规格，不代表所有功能已经交付。请优先查看实际实现与验收状态。
