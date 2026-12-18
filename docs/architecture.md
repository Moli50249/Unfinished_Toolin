# Toolin 架构设计文档

- 文档版本：v1.0
- 状态：冻结基线
- 最终交付物：
  1. Windows 端 Codex 桌面官方扩展插件包（内置 Rust Bridge Sidecar）
  2. Android 端 Toolin 单 APK
  3. 配套安装、配对、Tailscale、排障文档
- 不交付、不依赖：
  - 不自建云服务器/中继服务器
  - 不修改 Codex 核心文件与二进制

## 1. 产品定位

- Windows Codex 为主工作端。
- Android Toolin 为移动远程操控端。
- 登录方式仅保留 Codex API Key + 本地设备配对。
- 同步范围：消息、会话、执行状态/结果、确认事件、当前工作区文件。
- 文件权限：默认只读查看，写入需显式授权，冲突必须提示。
- 远程通道：局域网直连优先，外网默认 Tailscale，不自建服务器。

## 2. 总体架构图

```mermaid
flowchart LR
    subgraph Android["Android Toolin APK"]
        UI["Jetpack Compose UI"]
        FFI["Rust Core (UniFFI .so)"]
        KS["Android Keystore\n(API Key / 配对密钥)"]
        FS["Foreground Service + 通知"]
        UI --> FFI
        FFI --> KS
        FS --> FFI
    end

    subgraph Net["混合传输通道（无自建服务器）"]
        LAN["局域网直连\nws/http 内网IP"]
        TS["Tailscale 私有网\n100.x.x.x"]
    end

    subgraph Windows["Windows Codex 桌面端"]
        CX["Codex Desktop + 官方扩展壳"]
        BR["toolin-bridge.exe\n(Rust Sidecar)"]
        IPC["Local IPC\nstdio / NamedPipe"]
        WK["当前工作区文件\n(只读/授权读写)"]
        DPAPI["Windows Credential Manager / DPAPI"]
        CX <--> IPC <--> BR
        BR --> WK
        BR --> DPAPI
    end

    FFI <-->|WSS/HTTPS| LAN
    FFI <-->|WSS/HTTPS| TS
    LAN <--> BR
    TS <--> BR
```

## 3. 组件职责

### 3.1 Android Toolin（单 APK）

- UI 层：Kotlin + Jetpack Compose，WorkBuddy 风格深色界面、侧边栏、四 Tab、离线提示、确认弹窗。
- Rust Core（`.so`，UniFFI）：
  - 协议编解码（`toolin-protocol`）
  - TOTP/HMAC 配对与鉴权（`toolin-crypto`）
  - 文件分块/同步/冲突元数据（`toolin-sync`）
  - 本地状态与离线队列
- 安全存储：API Key、配对共享密钥、会话 Token 存入 Android Keystore / EncryptedSharedPreferences。
- 前台服务：保持长连接、离线重连、执行完成与确认事件通知。
- 网络模块：检测局域网地址与 Tailscale `100.x.x.x` 地址，自动或手动选择通道。

### 3.2 Windows Codex 官方扩展壳

- 按 Codex 官方扩展机制提供插件清单、扩展入口与兼容预检。
- 不直接改 Codex 核心文件。
- 启动/停止/监控 `toolin-bridge.exe`，异常时隔离并自动禁用插件，不影响 Codex 启动。
- 为 Sidecar 提供生命周期管理与基础权限声明。

### 3.3 `toolin-bridge.exe`（Rust Sidecar）

- 本地桥接服务：WebSocket 控制通道 + HTTP 文件通道 + 心跳。
- 会话监听：Codex 当前会话、消息流、执行状态、工具调用摘要、错误。
- 指令转发：接收手机 `exec.request` 写入当前 Codex 会话，监听并回传结果。
- 确认事件转发：Codex 需要批准/拒绝时，发 `confirm.request` 到手机，等待 `confirm.response` 后回写。
- 工作区文件服务：仅限当前工作区，支持列表、只读下载、显式授权写入、diff、冲突检测。
- 设备配对：生成设备 ID、一次性配对 Token、二维码/配对码、LAN/Tailscale 地址。
- 安全：API Key 不落明文；日志脱敏；只绑定内网/Tailscale/回环地址。

## 4. 数据流

### 4.1 首次配对

1. 用户安装 Windows 插件并启动 Codex。
2. 插件启动 Bridge，生成一次性配对 Token 与共享密钥（有效期 5 分钟）。
3. Bridge 展示二维码/配对码，包含：`device_id`、`lan_addr`、`tailscale_addr`、`port`、`pairing_token`、`expires_at`。
4. Android 扫码或手动输入，保存密钥到 Keystore。
5. Android 用 `pairing_token + TOTP/HMAC` 发起 `pair.request`。
6. Bridge 校验后返回设备会话 Token；后续请求使用 Token + 时间戳 + HMAC 签名，防止重放。

### 4.2 API Key 登录

1. 用户粘贴 OpenAI API Key。
2. Android 用 Keystore 加密保存，调用 OpenAI 轻量只读接口校验；弱网可先保存后校验。
3. 发送 Codex 请求时，Android 将 Key 放入 HMAC 签名、TLS 指纹固定的单次请求；Bridge 仅为当前 Codex CLI 子进程设置 `CODEX_API_KEY`，并限定 OpenAI 官方 API 地址。
4. Bridge 不把 Key 写进 Windows 凭据库、持久环境变量、磁盘或日志。CLI 子进程退出后，进程环境随之释放。

### 4.3 远程执行与确认

1. Android 发送 `exec.request`。
2. Bridge 写入当前 Codex 会话执行。
3. 若 Codex 触发批准/拒绝，Bridge 发送 `confirm.request` 到手机。
4. 用户在手机端选择批准/拒绝，回传 `confirm.response`。
5. 执行输出/状态通过 `exec.output`、`exec.result`、`exec.error` 回传。
6. 所有消息、会话摘要持久化到本地缓存，支持离线查看。

### 4.4 工作区文件同步

1. Bridge 只监听当前工作区根目录。
2. 默认只读：手机 `file.list` / `file.meta` / `file.download`。
3. 写入需手机端显式授权，Bridge 校验路径白名单，禁止越界与符号链接逃逸。
4. 冲突用版本号/哈希检测，手机端提示覆盖/放弃，不静默覆盖。

## 5. 网络、端口与 IPC

- 手机 ↔ Bridge：
  - 控制：WebSocket over TLS（局域网可自签/指纹校验；Tailscale 内 WireGuard 加密）。
  - 文件：HTTPS 分块/流式接口。
  - 默认监听：仅绑定 `127.0.0.1`、当前局域网 IP、Tailscale `100.x.x.x`；不绑定公网 `0.0.0.0`。
  - 默认端口：`18945`，冲突时自动递增并上报给扩展壳。
- 扩展壳 ↔ Bridge：
  - Windows Named Pipe 或 stdio JSON-RPC（NDJSON）。
  - 用于会话事件、确认事件、生命周期控制。
- 防火墙与卸载：
  - 安装时按需添加局域网/私有网络入站规则；卸载时清理规则、自启、进程与缓存。

## 6. 安全与故障隔离

- API Key：Android Keystore 持久加密；Windows 仅在 Codex CLI 子进程环境中短时存在。
- 配对密钥：本地生成，不上传第三方。
- 传输：TLS/WireGuard + HMAC 防重放。
- 日志：API Key、Token、文件内容正文默认脱敏。
- 回滚：
  - Codex 版本不兼容 → 禁用插件并提示；
  - Sidecar 崩溃 → 扩展壳重启有限次数，失败后禁用插件；
  - 安装失败 → 恢复原有配置，不修改 Codex 核心。

## 7. 兼容性与版本矩阵

- `codex_version ↔ plugin_version ↔ bridge_version ↔ android_version`
- 协议带 `protocol_version` 与 `min_supported`，握手不匹配时拒绝连接并提示升级。
