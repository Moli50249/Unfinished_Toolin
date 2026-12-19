# Toolin Protocol v1

- 文档版本：v1.0
- 状态：冻结基线

## 1. 传输与编码

- 控制通道：WebSocket，消息为 UTF-8 JSON 文本帧。
- 文件通道：HTTP/HTTPS Range/分块，二进制流。
- 时间：Unix 毫秒。
- ID：UUID v4。
- 认证：
  - 首次配对用 `pairing_token` + TOTP/HMAC
  - 后续用 `session_token` + `ts` + `nonce` + `hmac_sha256`
  - 服务端允许 ±60s 时间偏差，nonce 5 分钟内不可重放。

## 2. 通用信封

```json
{
  "v": 1,
  "type": "exec.request",
  "id": "uuid",
  "ts": 1730000000000,
  "device_id": "win-device-uuid",
  "session_token": "optional-token",
  "nonce": "base64-random",
  "hmac": "base64-hmac",
  "payload": {}
}
```

## 3. 配对与鉴权

### 3.1 配对二维码/文本内容

```json
{
  "device_id": "uuid",
  "device_name": "LAPTOP-XXXX",
  "lan_addr": "192.168.1.20:18945",
  "tailscale_addr": "100.64.0.12:18945",
  "port": 18945,
  "pairing_token": "one-time-token",
  "secret_b32": "BASE32-TOTP-SECRET",
  "expires_at": 1730000300000
}
```

### 3.2 消息

- `pair.request`：手机提交 `pairing_token`、`totp_code`、`client_pub_info`。
- `pair.accept`：返回 `session_token`、`device_id`、服务端能力、协议版本。
- `pair.reject`：`code`、`message`。
- `auth.challenge` / `auth.verify`：后续重连可选挑战。
- `heartbeat`：每 15s，双向。
- `capability.report`：`protocol_version`、`workspace_readonly`、`max_file_size`、`features`。

## 4. 会话与消息

- `session.list.req` → `session.list.res`

```json
{
  "sessions": [
    {
      "session_id": "s1",
      "title": "修复构建错误",
      "workspace_id": "w1",
      "updated_at": 1730000000000,
      "status": "idle|running|waiting_confirm|error",
      "unread": 2,
      "cached": false
    }
  ]
}
```

- `session.subscribe`：订阅当前会话。
- `message.in`：用户消息入队。
- `message.out`：Codex 回复/摘要。
- `message.delta`：流式增量（可选）。
- `assistant.status`：`thinking|running_tool|done|error`。
- `session.cache`：离线缓存同步，带 `cache_version`。

## 5. 远程执行

- `exec.request`

```json
{
  "session_id": "s1",
  "workspace_id": "w1",
  "prompt": "运行测试并修复错误",
  "attachments": [],
  "mode": "confirm_each|workspace_auto_if_enabled",
  "request_id": "r1"
}
```

- `exec.accepted`：返回 `run_id`。
- `exec.output`：`{ "run_id": "r1", "chunk": "...", "stream": "stdout|log|summary" }`
- `exec.result`：`{ "run_id": "r1", "status": "success|failed|cancelled", "summary": "...", "artifacts": [] }`
- `exec.error`：`{ "run_id": "r1", "code": "...", "message": "..." }`
- `exec.cancel`：取消执行。

## 6. 确认事件（合规核心）

- `confirm.request`

```json
{
  "confirm_id": "c1",
  "run_id": "r1",
  "kind": "shell_command|file_write|network|other",
  "title": "是否允许执行命令",
  "detail": "npm test",
  "risk": "low|medium|high",
  "expires_at": 1730000060000
}
```

- `confirm.response`

```json
{
  "confirm_id": "c1",
  "decision": "approve|reject",
  "reason": "optional",
  "ts": 1730000010000
}
```

- `confirm.resolved`：通知手机已处理/已过期。
- 策略：
  - 默认 `confirm_each`；
  - 自动批准默认关闭；仅用户显式开启且限定工作区时生效；
  - 高风险操作始终人工确认。

## 7. 文件同步（仅当前工作区）

### 7.1 元数据

```json
{
  "workspace_id": "w1",
  "path": "src/main.rs",
  "size": 1024,
  "mtime": 1730000000000,
  "sha256": "...",
  "mode": "readonly|readwrite_allowed",
  "is_binary": false
}
```

### 7.2 消息

- `file.list.req/res`：当前工作区目录列表（支持分页/子目录）。
- `file.meta.req/res`。
- `file.download.init` → 返回分块 URL/上传 ID；`file.download.chunk`；`file.download.complete`。
- `file.upload.init`：需 `write_authorized=true`。
- `file.upload.chunk` / `file.upload.complete`。
- `file.diff.req/res`：文本 diff。
- `file.conflict`：`{path, local_sha256, remote_sha256, base_sha256, action_required: "overwrite|discard|merge_manual"}`
- `file.write.authorize`：手机显式授权目标路径/目录。

### 7.3 规则

- 路径必须位于当前工作区根目录内；拒绝 `..`、绝对路径、符号链接逃逸。
- 默认单文件上限 10MB；超限只读元数据。
- 二进制默认只读或仅元信息。
- 忽略 `.git/`、构建缓存等可配置目录。
- 写入前校验版本哈希；冲突必须用户选择。

## 8. 设备与连接状态

- `device.status`：`online|offline|cached|reconnecting`
- `workspace.switch`：切换当前工作区（仅用户授权路径）。
- `channel.info`：`lan_addr`、`tailscale_addr`、当前通道、延迟。
- `error`：统一错误结构。

## 9. 错误码

| code | 含义 |
|---|---|
| `AUTH_INVALID_TOKEN` | 会话 Token 无效/过期 |
| `AUTH_TOTP_FAILED` | TOTP/HMAC 校验失败 |
| `AUTH_REPLAY` | nonce/时间戳重放 |
| `PAIR_TOKEN_EXPIRED` | 配对码过期 |
| `VERSION_UNSUPPORTED` | 协议/Codex 版本不兼容 |
| `WORKSPACE_OUT_OF_BOUNDS` | 文件越界访问 |
| `WRITE_NOT_AUTHORIZED` | 未授权写入 |
| `FILE_TOO_LARGE` | 超过大小限制 |
| `FILE_CONFLICT` | 文件冲突 |
| `EXEC_UNAVAILABLE` | Codex 未就绪/离线 |
| `CONFIRM_EXPIRED` | 确认事件过期 |
| `BRIDGE_DEGRADED` | Sidecar 异常降级 |
| `RATE_LIMITED` | 频率限制 |

## 10. 只读联调版互操作约定

- 控制路径是 `wss://<endpoint>/v1/control`。配对码可携带 `tls_cert_sha256`，为 TLS 叶证书 DER 的小写十六进制 SHA-256；本版验证配对时要求该字段及端点主机名匹配。旧配对码只可用于保存地址。
- 配对消息携带 `protocol_version` 与 `min_supported`；接受帧由服务器签名。第一次配对仅在已核验 TLS 证书的连接内发送明文配对材料。
- 配对期限 5 分钟。TOTP 使用 30 秒步长、6 位数字和 HMAC-SHA1，接受相邻时间步；会话 MAC 仍使用 HMAC-SHA256。
- Session Token 是 32 字节随机数的无填充 Base64URL。会话签名密钥为 `HMAC-SHA256(配对密钥, "toolin/v1/session\0" || 原始 Token 字节)`。MAC 输入为方向域 `toolin/v1/c2s\0` 或 `toolin/v1/s2c\0` 加去掉 `hmac` 后的 RFC 8785 规范 JSON 字节。nonce 和 MAC 是无填充标准 Base64；nonce 原始长度 16 字节。
- 标准请求的响应复用其 `id`；客户端同时校验设备 ID、响应类型和服务器签名。未通过鉴权的错误帧可能没有签名，不应作为设备在线的证据。
- `device.status` 响应携带 `workspace_id`。`file.list.req` 使用 `workspace_id`、`path`、`offset`、`limit`，返回 `entries`、`next_offset`、`truncated`。`file.meta.req` 和 `file.download.init` 使用 `workspace_id`、`path`。
- 下载初始化同名响应携带 `url`（相对路径 `/v1/file`）、`download_token`、`download_id`、`sha256` 和 `size`。HTTP 用 `Authorization: Bearer <download_token>`，支持单段 Range。令牌 30 秒有效且一次性，重新发起分段请求需新令牌。上传和写入授权未启用。

## 11. 会话与手机文本模式

- `device.status.features` 宣布 `codex.history` 和 `codex.compose`，分别表示历史读取与手机文本发送可用。能力缺失不影响文件通道。
- `codex.api_key_check` 表示支持已配对设备通过签名 `auth.verify` 请求校验 Key。请求须带 `purpose=api_key_check`、`workspace_id` 和 `api_key`；回应仅含状态：`valid`、`invalid`、`access_limited`、`rate_limited`、`unavailable`，不包含密钥或上游正文。签名 `device.status.api_provider` 提供本机配置的 API 主机名。校验与执行使用同一 HTTPS 供应商，不由手机指定地址。
- `session.list.req` 使用 `workspace_id`，返回当前工作区会话摘要。`phone_owned` 表示该会话由当前 Bridge 进程创建；工作区中的桌面会话也可直接续聊。
- `session.history.req` 使用 `workspace_id`、`session_id` 和可选 `cursor`。`session.history.res` 返回按时间排序的 `messages`（`id`、`role`、`text`、`truncated`），以及 `next_cursor`。会话必须属于当前工作区，只传用户可见的文本。
- 后续构建通过 `codex.history_stream` 宣布支持只读订阅。手机在独立控制连接发送签名的 `session.subscribe`，仅带 `workspace_id` 和 `session_id`；Bridge 首次推送以及历史变化时返回 `session.history.res`，约每十秒无变化则发送 `heartbeat`。每帧复用订阅请求 ID 并重新签名。关闭连接即取消订阅；配对轮换后旧连接随下一次刷新结束。每个 Bridge 同时接受一个历史订阅，其他操作使用原请求连接。
- 此订阅推送的是 Bridge 每两秒读取的已保存历史快照，不是桌面端的逐字事件。不调用 `thread/resume`。重连后从最新页恢复，重叠区按消息 ID 合并；最新页与本机缓存无重叠时可用 `next_cursor` 补读较早消息。旧 Bridge 没有该能力时，手机继续使用独立的历史请求。
- `exec.request` 只接受 `confirm_each` 和文本，可选 `api_key` 是由 Android Keystore 读取的 OpenAI API Key，长度上限 1024 个可见 ASCII 字符。它受配对 TLS 与请求 HMAC 保护；Bridge 只将它传给本次 CLI 子进程的 `CODEX_API_KEY` 环境，不保存到文件或日志。空 `session_id` 创建手机会话；非空 `session_id` 允许当前工作区中的桌面会话或手机会话，Bridge 会先通过 Codex App Server 验证工作区范围。旧客户端仍可用 `fork_from` 请求独立分支。`request_id` 使用 UUID v4，Bridge 对近期请求去重。
- `exec.accepted`、`exec.status` 均给出 `run_id`、`session_id`、状态、处理阶段 `progress` 及目前可见的回复片段。处理阶段只包含 `starting`、`thinking`、`running_command`、`changing_files`、`running_tool`、`replying`，不携带命令或内部推理内容。手机使用 `workspace_id` 与 `run_id` 查询或取消。输入和结果不转成宿主脚本；当前模式不对手机开放工具提权和自动审批。
