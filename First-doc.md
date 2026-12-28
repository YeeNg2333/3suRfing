# InterKnot_Auth 纯血 Rust 重构计划（pstack 规范版）

> **适配环境**：Google Antigravity + `pstack`（入口：`/poteto-mode` 或 `/pstack:poteto-mode`）\
> **执行原则**：Go deep first；1 Task = 1 Atomic Commit；严禁“假完成”，每步必须产出可复现的机械验证证据。

---

## 0. 决策日志与参考基线（Decision Log & References）

### 架构决策摘要

* **放弃 Python + Nuitka / PySide6**：规避 CI 编译耗时过长、UPX 破坏 Qt 插件及运行时体积臃肿问题。
* **放弃 Tauri v2 / Sidecar**：彻底剔除 WebView2、前端构建链、JRE 与外部 `.exe` 子进程。
* **GUI 选用 GPUI**：采用 Zed 团队开源的纯 Rust GPU 加速 UI 框架（Windows 原生 DirectX/Direct2D 渲染），兼顾纯血 Rust 与现代桌面级交互质感。
* **剔除 EasyTier（ET）及本地 WebUI（`:50000`）**：砍掉唯一的外部驱动依赖 `wintun.dll`，实现 100% 纯血 Rust 单文件绿色运行。

### 参考仓库与只读边界（Reference Baseline）

| 仓库 | 地址 | 协议 | 角色与允许的参考范围 |
| :--- | :--- | :--- | :--- |
| **InterKnot_Auth** | `https://github.com/Yish1/InterKnot_Auth` | GPL-3.0 | **业务与资产基线**：提取 `yish.ico`、`ddddocr` 的 `.onnx` 模型与字符集；对齐学生/教师端登录、指定 IP、一键多拨、看门狗、机器码加密与托盘行为。 |
| **ESurfingClient-CVersion** | `https://github.com/BadGhost520/ESurfingClient-CVersion` | Apache-2.0 | **协议蓝本（仅作文档阅读）**：重点参考 `esurfingclient/app/src/cipher/`（硬编码 key/iv）与 `dialer/`（含 2026 最新网关修复与故障转移逻辑）。 |

---

## 1. 目标与明确非目标（Goals & Non-Goals）

### 目标（Goals）

1. 产出单一独立文件 `InterKnot_Auth.exe`（Windows x64，零外部 DLL/JRE 依赖）。
2. 纯 Rust 实现天翼校园网（ESurfing）学生端与教师端认证、心跳保活、优雅下线及服务器故障转移。
3. 纯 Rust 实现离线验证码识别（`tract-onnx` + `image`，模型通过 `include_bytes!` 内嵌）。
4. 纯 Rust 原生 GUI（**GPUI**，可选搭配 `gpui-component`）+ 看门狗 + 并发多拨 + 原生 Win32 计划任务自启与机器码加密存储。
5. 配置 GitHub Actions（`windows-latest`）在推送 `v*` 标签时自动编译并发布单文件 Release。

### 非目标（Non-Goals — 严禁越界实现）

* **禁止**实现 EasyTier 隧道、虚拟网卡或本地 WebUI（`:50000`）。
* **禁止**使用 `cc` crate 静态/动态链接 `ESurfingClient-CVersion` 的 C 代码，**禁止**将其作为 Sidecar 子进程调用。
* **禁止**引入 `ort`（依赖 C++ `onnxruntime.dll`）或 OpenSSL（`reqwest` 必须关闭默认特性并强制 `rustls-tls`）。
* **禁止**调用外部 `cmd.exe`、`powershell.exe`、`schtasks.exe`（严禁黑框闪现，系统操作必须走 `windows` crate 原生 API）。
* **禁止**引入任何前端框架（HTML/CSS/JS/WebView）。

---

## 2. 经验分叉与前置原型（Empirical Forks — Prototype First）

> **pstack 铁律**：在搭建完整业务代码前，先用最小一次性原型解决高风险未知数，拿到实测证据后再进入 Stack 阶段。

### Fork-01：`tract-onnx` 算子兼容性验证

* **风险**：`ddddocr` 模型包含 CNN + LSTM + CTC 结构，需确认 `tract-onnx` 能否无报错加载并完成前向推理。
* **验证动作**：在 `crates/ocr` 编写最小测试，加载从 `InterKnot_Auth` 提取的 `.onnx` 模型并输入一张测试图。
* **放行标准**：`cargo test -p ocr` 通过且输出非空张量；若遇到不支持算子，立即暂停并汇报，不擅自切换回 `ort`。

### Fork-02：GPUI 在 Windows 下的编译与静态链接验证

* **风险**：GPUI 依赖 Windows DirectX/Direct2D/DirectWrite 系统接口且版本迭代较快，需确认选定的 `gpui`（及 `gpui-component`）版本在 `windows-latest` 工具链下能顺利编译，且与 `+crt-static` 无链接冲突。
* **验证动作**：在 `crates/app` 编写最小 GPUI 窗口（显示标题与单个按钮），验证 `cargo build -p app --release` 编译通过。
* **放行标准**：编译零报错且无多余外部 DLL 依赖；若 `+crt-static` 与 GPUI 底层依赖冲突，记录最小可行的链接方案并汇报确认。

---

## 3. 堆叠任务栈（Stacked Atomic Tasks）

> **执行规则**：按栈序逐条推进；**每条 Task 对应一次独立 Git Commit**（格式：`feat(Txx): ...`）；按需加载上下文，完成并验证通过后再开下一条。

### Layer 1：纯血工程脚手架

* **`T01` 初始化 Workspace 与编译优化配置**
  * **产出**：三包结构（`crates/core-auth`、`crates/ocr`、`crates/app`）、根 `Cargo.toml`（`opt-level="z"`, `lto="fat"`, `codegen-units=1`, `panic="abort"`, `strip="symbols"`）、`.cargo/config.toml`（按 `Fork-02` 结论配置 CRT 链接）。
  * **机械验收**：`cargo check --workspace` 零警告通过。
* **`T02` Windows 清单与图标嵌入**
  * **产出**：`assets/app.manifest`（`requireAdministrator`）、`assets/yish.ico`、`crates/app/build.rs`（`winres`）。
  * **机械验收**：`cargo build -p app` 成功，产物 PE 资源包含图标与 UAC 清单。

### Layer 2：纯 Rust 认证核心（`crates/core-auth`）

* **`T03` 移植 ESurfing Cipher 加解密与 Checksum**
  * **输入**：对照 `ESurfingClient-CVersion` 的 `cipher/` 目录。
  * **产出**：基于 RustCrypto（`aes`, `cbc`, `md-5`, `hex`）的加解密模块与 `CDC-Checksum` 计算。
  * **对抗性验收**：编写单元测试，覆盖标准报文、空串、含特殊符号（`& < > " '`）的密码及错误密钥解密报错；`cargo test -p core-auth cipher` 100% 通过。
* **`T04` 实现 Portal 探测与 XML 协议全链路**
  * **产出**：`reqwest`（`rustls-tls` + **强制 `.no_proxy()`** + 禁用重定向）实现 Portal 参数解析、`ticket.cgi` → `login.cgi` → `keep.cgi` → `term.cgi` 及服务器故障转移；XML 发送端做完整字符转义，接收端用 `quick-xml` 解析。
  * **对抗性验收**：使用本地 Mock HTTP Server 模拟 `302` 重定向、超时、121 服务器故障转移、非法 XML 响应；`cargo test -p core-auth protocol` 通过。
* **`T05` 补齐教师端登录、指定 IP 与 CLI 冒烟入口**
  * **输入**：对照 `InterKnot_Auth/modules/`。
  * **产出**：教师端认证接口、指定 IP 参数支持，以及 `crates/core-auth/examples/cli_smoke.rs`。
  * **机械验收**：`cargo build -p core-auth --example cli_smoke` 通过。

### Layer 3：纯 Rust 离线验证码（`crates/ocr`）

* **`T06` 封装 `ddddocr` 推理与 CTC 贪心解码**
  * **前提**：`Fork-01` 已验证通过。
  * **产出**：通过 `include_bytes!` 嵌入 `.onnx` 与字符集，用 `image` 对齐灰度化、等比缩放、归一化与 CTC 贪心解码。
  * **对抗性验收**：测试非法图片字节流（返回 `Err` 不 panic）与标准验证码样本回归测试；`cargo test -p ocr` 通过。

### Layer 4：看门狗、多拨与 Win32 集成

* **`T07` 看门狗与并发多拨调度器**
  * **产出**：基于 `tokio::time::interval` 的断网重连看门狗，以及基于 `tokio::task::JoinSet` 的并发多拨状态机，通过 `tokio::sync::mpsc` 向外广播事件与日志。
  * **对抗性验收**：测试多账号并发取消、部分账号失败不影响其余账号保活；`cargo test -p core-auth scheduler` 通过。
* **`T08` 机器码加密存储与原生 Win32 计划任务自启**
  * **产出**：使用 `windows` crate 读取 `MachineGuid` 派生密钥 + `aes-gcm` 加密本地配置；直接调用 Windows Task Scheduler COM API 注册/移除高权限自启任务。
  * **对抗性验收**：测试配置篡改（AES-GCM 认证标签校验失败返回 `Err`）与空配置初始化；`cargo test -p app storage` 通过。

### Layer 5：GPUI 原生界面与 CI 自动发布

* **`T09` GPUI 界面、Tokio 异步桥接与系统托盘优雅下线**
  * **前提**：`Fork-02` 已验证通过。
  * **产出**：基于 GPUI `Entity` / `View` 模型实现主登录页、多拨管理页、设置页与实时滚动日志面板；通过 `tokio::sync::mpsc` 桥接后台 `tokio` 运行时与 GPUI 前台状态刷新（`cx.notify()`）；集成 `tray-icon` 托盘最小化，捕获退出与系统关机事件并在退出前同步执行 `term.cgi`。
  * **机械验收**：`cargo clippy --workspace --all-targets -- -D warnings` 零警告。
* **`T10` GitHub Actions 单文件自动发布流水线**
  * **产出**：`.github/workflows/release.yml`（`windows-latest` + `Swatinem/rust-cache` + `cargo build --release` + `softprops/action-gh-release`）。
  * **机械验收**：校验 YAML 语法并确认仅上传单个 `InterKnot_Auth.exe`。

---

## 4. 调试与验收协议（Debug & Verify Playbook）

### 调试回环（任一 Task 验证失败时强制触发）

1. **复现**：用确定命令稳定复现失败，保留完整报错输出。
2. **定位**：修改代码前先写明根因假设（函数名、输入、预期 vs 实际）。
3. **最小修改**：仅改动根因指向的最小范围，不顺手重构无关代码。
4. **回归**：重跑失败用例及 `cargo test --workspace`。

### 最终交付验证清单（Final Verification Evidence）

交付前必须提供以下三层客观证据（不可仅回复“已完成”）：

1. **静态层**：`cargo fmt --check` 与 `cargo clippy --workspace --all-targets -- -D warnings` 完整通过日志。
2. **测试层**：`cargo test --workspace` 完整通过日志（含对抗性边界用例）。
3. **产物层**：`cargo build --release` 产出的 `InterKnot_Auth.exe` 体积报告，以及无外部 DLL/JRE/Sidecar 依赖的确认结果。

---

## 5. Antigravity 启动提示词（直接复制使用）

```text
/poteto-mode
请严格按照仓库根目录的 INTERKNOT_AUTH_RUST_PLAN.md 执行重构。
规则：
1. 先阅读第 0~2 节，严格遵守 Non-Goals 红线。
2. 优先执行 Fork-01（tract-onnx 算子兼容性原型）与 Fork-02（GPUI Windows 编译与静态链接验证），拿到实测结果后再按 Layer 1 -> Layer 5 顺序逐条推进 T01~T10。
3. 每完成一条 Task，运行对应的机械/对抗性验收命令并附带输出证据，确认绿灯后再提交一次原子 Commit。
```