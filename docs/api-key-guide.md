# Toolin Codex API Key 获取与安全说明

- 文档版本：v1.0
- 适用对象：仅使用 API Key 登录 Toolin 的用户

## 1. API Key 来源

- API Key 属于 **Codex / OpenAI 开发者平台**，不是 Toolin 自建账号。
- 获取地址：OpenAI 开发者平台（`platform.openai.com`）→ API Keys。
- 注意：ChatGPT 网页版账号与 API 平台使用同一账户体系，但 API 计费与订阅分开。
- 仅有 ChatGPT 订阅不等于 API 有可用额度；API 侧需单独配置计费/额度。

## 2. 获取步骤

1. 使用 OpenAI 账号登录开发者平台。
2. 如首次创建 Key，按平台要求完成手机号验证等前置步骤。
3. 进入 API Keys 页面。
4. 点击创建新密钥（Create new secret key）。
5. 复制生成的 Key 并立即保存；页面关闭后通常无法再次完整查看。
6. 按平台要求确认 API 计费/额度已可用。

## 3. 在 Toolin 中配置

1. 打开 Toolin → 登录页 → “使用 Codex API Key 登录”。
2. 粘贴 API Key。
3. 选择“校验并保存”或“仅保存，稍后校验”。
4. 保存后，Android 将密钥加密存入 Keystore / EncryptedSharedPreferences，界面仅显示掩码。
5. 可在“我的 → API Key 管理”中重新校验或清除。

## 4. 安全要求

- 不要将 API Key 粘贴到第三方网站、在线验证码工具、聊天群或截图。
- 不要将 API Key 写入脚本、日志、配置文件明文或提交到 Git。
- 点发送后，API Key 经手机与已配对电脑间的 TLS、请求 HMAC 通道交给电脑端 Codex CLI，再由 CLI 用它访问 OpenAI API。Toolin 不设中转服务器；Bridge 不将密钥写入磁盘、环境变量配置或日志，只设置本次 CLI 子进程环境。
- 如怀疑泄露，立即到开发者平台撤销旧 Key 并生成新 Key。
- 建议为 Toolin 单独创建一个 Key，便于审计与撤销。

## 5. 校验与离线策略

- 手机端可调用轻量只读接口校验 Key 有效性。
- 弱网或无法访问校验接口时，允许先本地保存，稍后重试校验。
- Key 校验和 Codex 请求分别由 OpenAI API 验证。
- 校验失败不会导致 Codex 桌面端自身登录失效。

## 6. 常见问题

| 现象 | 处理 |
|---|---|
| 无法创建 Key | 检查手机号验证、账户状态与平台要求 |
| 提示无额度/计费 | 在 API 平台检查 Billing/额度配置 |
| Key 无效 | 确认复制完整、未被撤销；重新生成并更新 |
| 网络不可达 | 检查系统网络/代理；可先保存稍后校验 |
| 担心泄露 | 立即撤销旧 Key，重新生成并替换 |
