# Toolin 版本兼容矩阵与回滚规则

- 文档版本：v1.0
- 状态：冻结基线

## 1. 版本字段定义

- `protocol_version`：Toolin 通信协议版本，当前为 `1`
- `min_supported`：最低可接受协议版本
- `codex_version`：Windows Codex 桌面客户端版本
- `plugin_version`：Toolin Codex 插件版本
- `bridge_version`：`toolin-bridge.exe` 版本
- `android_version`：Toolin Android APK 版本

## 2. 基础兼容矩阵

| 组件 | 最低要求 | 推荐 | 备注 |
|---|---|---|---|
| Windows | Windows 10 1909 x64 | Windows 11 x64 | 不支持 32 位系统 |
| Codex Desktop | 安装时预检 | 最新稳定版 | 不兼容时插件自动禁用 |
| Android | Android 10 | Android 12+ | 架构：arm64-v8a |
| 协议 | v1 | v1 | 握手不匹配则拒绝并提示升级 |
| 网络通道 | 局域网或 Tailscale | 局域网优先 / Tailscale 默认远程 | 不依赖自建服务器 |
| 文件同步 | 当前工作区 | 单文件 ≤ 10MB | 超限仅读元数据 |

## 3. 功能能力协商

连接握手时由 Bridge 返回能力项：

- `protocol_version`
- `workspace_readonly`
- `write_requires_authorization`
- `max_file_size`
- `confirm_mode_supported`
- `tailscale_available`
- `lan_available`

Android 端根据能力项展示或禁用对应操作，不假设电脑端一定支持全部功能。

## 4. 兼容检查规则

1. 插件安装前检查 Codex 版本与插件清单。
2. Bridge 启动时向扩展壳上报自身版本与协议版本。
3. 手机连接时执行版本握手：
   - `protocol_version` 不匹配 → 拒绝连接并提示升级
   - 低于 `min_supported` → 拒绝并提示
4. 高风险操作（命令执行、文件写入）不受降级影响，仍必须确认。
5. 自动批准默认关闭，跨版本也不默认开启。

## 5. 回滚规则

| 场景 | 处理 |
|---|---|
| Codex 版本不兼容 | 插件自动禁用，不修改 Codex 核心，提示升级插件 |
| 插件安装中断 | 恢复安装前状态，清理临时文件 |
| Bridge 启动失败 | 有限次数重启；仍失败则禁用插件并提示 |
| Bridge 运行崩溃 | 隔离崩溃，不影响 Codex 主进程；记录脱敏日志 |
| 协议握手失败 | 手机端提示版本不匹配，拒绝执行指令 |
| 文件同步冲突 | 不静默覆盖，提示覆盖/放弃/查看 diff |
| 用户卸载插件 | 清理进程、自启、防火墙规则、缓存；API Key 由用户选择删除 |

## 6. 发布前检查清单

- [ ] Codex 多版本安装/启动/卸载测试通过
- [ ] 安装失败与不兼容回滚测试通过
- [ ] 协议 v1 握手与降级提示测试通过
- [ ] Android 10/12+ 安装与前台服务测试通过
- [ ] 局域网与 Tailscale 通道切换测试通过
- [ ] API Key 不明文落盘、不进日志
- [ ] 工作区路径越界与未授权写入拦截通过
- [ ] 确认弹窗与超时处理测试通过
- [ ] 卸载后无残留进程、端口、自启、防火墙规则

## 7. 只读联调版范围

该版握手仍为协议 v1，但正式配对客户端必须核验证书指纹并验证响应签名。未接入的 Codex 执行/确认能力和文件写入能力不会在能力报告中声明。Android 调试包、Windows 本地插件 ZIP、回环测试不替代本页的发布前检查清单。桌面版本兼容状态、局域网/Tailscale 真机结果须独立记录。
