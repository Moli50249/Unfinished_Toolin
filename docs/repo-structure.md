# Toolin 仓库目录结构

- 文档版本：v1.0
- 状态：冻结基线

```text
toolin/
├─ Cargo.toml                     # Rust workspace
├─ rust-toolchain.toml
├─ crates/
│  ├─ toolin-core/                # 领域模型、会话、消息、错误码
│  │  └─ src/
│  ├─ toolin-protocol/            # JSON 信封、消息类型、编解码、版本协商
│  │  └─ src/
│  ├─ toolin-crypto/              # TOTP/HMAC、nonce、API Key 加密封装、日志脱敏
│  │  └─ src/
│  ├─ toolin-sync/                # 工作区文件扫描、分块、哈希、冲突元数据
│  │  └─ src/
│  ├─ toolin-bridge/              # Windows Sidecar 可执行程序
│  │  └─ src/
│  │     ├─ main.rs
│  │     ├─ ws_server.rs
│  │     ├─ http_file_server.rs
│  │     ├─ ipc.rs
│  │     ├─ codex_adapter.rs
│  │     ├─ pairing.rs
│  │     ├─ confirm.rs
│  │     └─ rollback.rs
│  └─ toolin-ffi/                 # UniFFI 导出给 Android
│     └─ src/lib.rs
│
├─ codex-plugin/                  # Windows Codex 官方扩展机制插件包
│  ├─ plugin.json                 # 官方扩展清单（按实际 Codex 规范调整）
│  ├─ mcp.json                    # 可选 MCP 配置
│  ├─ skills/                     # 可选扩展技能
│  ├─ hooks/                      # 可选钩子
│  ├─ launcher/                   # 启动/监控 sidecar、版本预检、回滚
│  └─ installer/
│     ├─ ToolinBridgeSetup.exe    # 安装器（打包时生成）
│     ├─ install.ps1
│     ├─ uninstall.ps1
│     └─ firewall_cleanup.ps1
│
├─ android-app/
│  ├─ settings.gradle.kts
│  ├─ build.gradle.kts
│  └─ app/
│     ├─ build.gradle.kts
│     └─ src/main/
│        ├─ AndroidManifest.xml
│        ├─ java/com/toolin/app/
│        │  ├─ MainActivity.kt
│        │  ├─ ui/
│        │  │  ├─ theme/
│        │  │  ├─ home/
│        │  │  ├─ drawer/
│        │  │  ├─ scheduled/
│        │  │  ├─ discover/
│        │  │  ├─ profile/
│        │  │  ├─ auth/
│        │  │  ├─ pairing/
│        │  │  └─ confirm/
│        │  ├─ data/
│        │  │  ├─ api/
│        │  │  ├─ ws/
│        │  │  ├─ repo/
│        │  │  └─ cache/
│        │  ├─ security/
│        │  │  └─ keystore/
│        │  ├─ service/
│        │  │  └─ ToolinForegroundService.kt
│        │  └─ ffi/               # UniFFI 生成绑定
│        ├─ jniLibs/
│        │  └─ arm64-v8a/libtoolin_ffi.so
│        └─ res/
│
├─ scripts/
│  ├─ build-rust-windows.ps1
│  ├─ build-rust-android.sh
│  ├─ build-plugin.ps1
│  ├─ build-apk.sh
│  ├─ package-release.ps1
│  └─ verify-rollback.ps1
│
├─ docs/
│  ├─ architecture.md
│  ├─ protocol-v1.md
│  ├─ repo-structure.md
│  ├─ ui-spec.md
│  ├─ install-windows.md
│  ├─ install-android.md
│  ├─ tailscale-guide.md
│  ├─ api-key-guide.md
│  └─ compatibility-matrix.md
│
└─ tests/
   ├─ protocol/
   ├─ crypto/
   ├─ sync/
   ├─ bridge-integration/
   └─ android-ui/
```

## 构建产物

- `dist/windows/Toolin-Codex-Plugin-<ver>.zip`（或安装器 `ToolinBridgeSetup.exe`）
- `dist/android/Toolin-<ver>.apk`
- `dist/docs/`（上述文档）

## 原则

- Rust workspace 统一共享 core/protocol/crypto/sync。
- Codex 插件壳只负责官方扩展入口、生命周期与回滚；不承载业务逻辑。
- Android 不直接依赖 Rust 业务外其他平台代码，只通过 UniFFI 调用。
- 所有发布产物由 `scripts/` 生成，禁止手工拼包。