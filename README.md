# 3suRfing

纯纯的 Rust 原生跨平台*校园网*认证客户端，支持 macOS arm64、Windows x86_64 与 Linux x86_64（Wayland / X11），零外部动态库、JRE 或 WebView 依赖。

> [!WARNING]
> 为了保证项目安全，请勿在大型公共平台广泛传播，建议低调使用。

本人代码能力仅略高于滚木，本项目（顶真口音）纯纯的AI重构，代码实现参考了两位大佬的项目（
本项目在两个参考项目之间选取了折中路线：有GUI的同时体积不那么大。

Yish1 [绳网认证](https://github.com/Yish1/InterKnot_Auth) GUI布局

BadGhost520 [ESurfingClient C语言实现](https://github.com/BadGhost520/ESurfingClient-CVersion) 学生端登录核心代码

## 功能
【动效演示，账号为演示账号】
<img width="400" height="279" alt="录屏2026-12-30 11 54 42" src="https://github.com/user-attachments/assets/ab4603ad-4d23-4cef-b3d3-165f874ed77d" />

- **双模式认证**：学生端 CCTP XML 协议（macOS 通道 `chn = 5`）与教师端 Web Portal AJAX 协议（账号以 `t` 开头自动切换，或手动选择）。
- **离线验证码识别**：通过 `tract-onnx` 内嵌 `ddddocr` 模型（`common_old.onnx`），无需联网识别服务。
- **单账号看门狗**：多端点连通性探测、连续两次 `302` 防抖重连、频率保护冷却、单调时钟心跳保活、退出优雅下线与崩溃恢复登出。
- **原生桌面 UI**：基于 `gpui 0.3.0` + `tray-icon 0.29.0`，支持系统托盘（Linux 使用纯 Rust `ksni` D-Bus 后端，原生 GNOME 需安装 AppIndicator/StatusNotifier 扩展）、密码机器码绑定加密（AES-256-GCM）、开机自启（macOS `LaunchAgents` / Windows 注册表 `Run` / Linux XDG Autostart）、输入框光标编辑与一键复制日志。
- **诊断日志**：自动追加写入 `3surfing.log`（超过 1 MiB 自动轮转为 `3surfing.log.old`），记录门户探测逐跳状态与 `portal_url` 选择、每个域名的 DNS 解析结果、本机出口 IP、错误完整原因链，以及探测全部失败时的排查提示。

## 数据与日志路径

| 平台 | 目录 |
| --- | --- |
| macOS | `~/Library/Application Support/3suRfing/` |
| Windows | `%LOCALAPPDATA%\3suRfing\` |
| Linux | `~/.config/3suRfing/` |

目录下包含 `config.json`、`logout_state.json`（仅学生端在线期间存在）、`3surfing.log` 与轮转生成的 `3surfing.log.old`。

## 文档

- [docs/development.md](docs/development.md) — 构建、测试、打包、调试日志与 CI 发布流程
- [docs/architecture.md](docs/architecture.md) — Workspace 结构、线程/异步桥接与平台边界
- [docs/protocols.md](docs/protocols.md) — 学生端 CCTP XML 与教师端 AJAX 协议及探测诊断说明
- [AGENTS.md](AGENTS.md) — AI Agent 开发规范与验证门禁
- [First-doc.md](First-doc.md) — 初始重构计划与决策记录

## 致谢与参考

`3suRfing` 是基于纯 Rust 独立重写的原生客户端，与下列参考项目无官方隶属关系。开发过程中参考或复用了以下开源项目的协议文档、设计思路或资源：

- **[InterKnot_Auth](https://github.com/Yish1/InterKnot_Auth)**（`GPL-3.0`）
  参考了教师端 Web Portal AJAX 认证流程、指定 IP、单账号看门狗、机器码加密及托盘退出等交互行为。
- **[ESurfingClient-CVersion](https://github.com/BadGhost520/ESurfingClient-CVersion)**（`Apache-2.0`）
  作为学生端 CCTP XML 协议的只读参考蓝本，对照实现了加解密算法与密钥表、Portal 探测、EConfig 解析、故障转移、ZSM 动态算法轮换、单调时钟心跳与异常恢复登出逻辑。
- **[ddddocr](https://github.com/sml2h3/ddddocr)**
  离线验证码识别所使用的 `common_old.onnx` 模型与 `charset_old.json` 字符集来源于该项目（`assets/common_old.onnx`、`assets/charset_old.json`）。

## 许可证

本项目采用 [GPL-3.0-or-later](LICENSE) 许可证开源。
