# 3suRfing 纯 Rust 重构计划（macOS 优先版）

> 适配环境为 Google Antigravity 加 `pstack`（入口 `/poteto-mode`）。
> 执行原则是先验证高风险原型，再按任务栈推进，每条任务对应一次原子 Git Commit，并附带可复现的验证输出。
> 本地与远端 Git 仓库均使用 `sha256` 对象格式，不要重建 `.git`。

---

## 0. 决策日志与参考基线

### 架构决策摘要

* **项目与产物定名为 `3suRfing`**：目标产物是 macOS arm64 原生应用包 `3suRfing.app`，零外部 dylib、JRE、WebView 或子进程依赖。
* **macOS 优先与跨平台边界**：优先在 macOS Metal 上用 `gpui` 跑通完整开发与实机验收。系统相关逻辑统一收口到 `crates/app/src/platform/` 边界，后续增加 Windows 支持时不需要改动 `core-auth` 和 `ocr`。
* **单账号聚焦，砍掉多拨**：按用户要求移除多拨（多账号并发 `JoinSet` 与多 IP 源地址绑定），同时继续剔除 EasyTier 隧道、`wintun.dll` 与本地 WebUI（`:50000`）。
* **纯 Rust 协议与推理**：放弃 Python/Nuitka/PySide6 与 Tauri/Sidecar，全部网络、加解密、离线 OCR 与原生 UI 使用纯 Rust crate 实现。

### 参考仓库与只读边界

| 仓库 | 地址 | 协议 | 角色与允许的参考范围 |
| :--- | :--- | :--- | :--- |
| **InterKnot_Auth** | `https://github.com/Yish1/InterKnot_Auth` | GPL-3.0 | 业务与资产基线。提取 `yish.ico` 与 `ddddocr/common_old.onnx` 模型及字符集，对齐教师端门户 AJAX 登录（RSA PKCS#1 v1.5 + 验证码）、指定 IP、看门狗、机器码加密与托盘退出行为。 |
| **ESurfingClient-CVersion** | `https://github.com/BadGhost520/ESurfingClient-CVersion` | Apache-2.0 | 协议蓝本（只读参考）。对齐 `cipher/` 下的密钥与算法、`dialer/` 下的 Portal 探测、EConfig 解析、故障转移、ZSM 动态算法轮换、单调时钟心跳与异常恢复登出逻辑。 |

### 已核实的双认证协议摘要

1. **学生端 CCTP XML 协议（默认 macOS 通道 `chn = 5`）**
   * `User-Agent` 为 `CCTP/macdy/5019`，`ostag` 为 `macOS,14.4`。
   * `init_session` 向 `ticket.cgi` 发送空 POST 请求体 `""`，解析以 `001` 开头的二进制 ZSM 响应，提取 36 位 UUID `Algo-ID`。
   * macOS 通道的 6 个 `Algo-ID` 只涉及 3 种算法：`double AES-128-CBC`（转置密钥调度、16 字节 IV 前缀、零填充）、`double AES-128-ECB`（转置密钥调度、零填充）和 `Triple modified-TEA ECB`（`TEA_DELTA = 0x61C88647`、零填充）。
   * 每次 POST 携带 `CDC-Checksum`（密文的小写 MD5 十六进制）、`User-Agent`、`Client-ID`、`Algo-ID`，以及从门户响应头捕获的 `CDC-SchoolId`、`CDC-Domain`、`CDC-Area`。
   * 默认认证服务器为 `14.146.227.141:7001` 和 `121.8.177.212:7001`，同时从门户 `<!--//config.campus.js.chinatelecom.com ... //-->` 的 EConfig 与登录响应的 `keep-url`/`term-url` 吸收集群节点用于故障转移。
   * 完整生命周期为：探测重定向地址 -> 解析门户 EConfig -> `init_session`（ZSM）-> `ticket.cgi`（处理 `Error-Code: 200` 的 ZSM 轮换）-> `auth.cgi` -> `keep.cgi`（单调时钟计时）-> `term.cgi`（并持久化崩溃恢复 `logout_state`）。
2. **教师端 Web Portal AJAX 协议（账号以 `t` 开头或手动切换教师模式）**
   * 不走 CCTP XML 或 ZSM。
   * 流程为：同一 Cookie 会话 GET `http://{esurfingurl}/qs/index_gz.jsp?wlanacip={wlanacip}&wlanuserip={wlanuserip}` -> 正则匹配 `/common/image_code\.jsp\?time=\d+` 下载验证码 -> 本地 `ddddocr` 推理（灰度化、阈值 128 二值化、3x3 中值滤波、去除标点）-> 将紧凑 JSON `{"userName":...,"password":...,"rand":...}` 用硬编码 1024 位 RSA 公钥做 PKCS#1 v1.5 加密并转十六进制 -> POST 表单 `loginKey`、`wlanuserip`、`wlanacip` 至 `/ajax/login`，校验 `resultCode` 为 `"0"` 或 `"13002000"` 并保存 `signature` Cookie。
   * 下线向 `/ajax/logout` POST `wlanuserip={...}&wlanacip={...}`，携带 Cookie `signature={...}; loginUser={...}`。

---

## 1. 目标与明确非目标

### 目标

1. 产出 macOS arm64 原生应用包 `3suRfing.app`（零外部 dylib、JRE、WebView 或子进程依赖）。
2. 纯 Rust 实现天翼校园网学生端 CCTP XML 认证、心跳保活、故障转移、崩溃恢复登出与优雅下线。
3. 纯 Rust 实现教师端 Web Portal AJAX 认证（RSA PKCS#1 v1.5 + Cookie 会话）与指定 `wlanuserip`。
4. 纯 Rust 实现离线验证码识别（`tract-onnx` + `image`，通过 `include_bytes!` 内嵌模型与字符集）。
5. 纯 Rust 原生界面（`gpui` Metal 渲染）、状态栏托盘（`tray-icon`）、单账号断网看门狗、`IOPlatformUUID` 派生密钥的 `aes-gcm` 配置加密，以及 `~/Library/LaunchAgents/` 开机自启。
6. 配置 GitHub Actions（`macos-latest`）在推送 `v*` 标签时自动编译并发布 `3suRfing-macos-arm64.zip` 或 `.dmg` Release。

### 非目标

* **禁止**实现多拨、多账号并发拨号（`JoinSet`）或多 IP 源地址绑定。
* **禁止**实现 EasyTier 隧道、虚拟网卡或本地 WebUI（`:50000`）。
* **禁止**使用 `cc` crate 链接 `ESurfingClient-CVersion` 的 C 代码，或将其作为子进程调用。
* **禁止**引入 `ort`（依赖 C++ `onnxruntime` 动态库）或 OpenSSL（`reqwest` 必须关闭默认特性并强制 `rustls-tls`）。
* **禁止**在运行时调用外部 shell 或 CLI 工具（包括 `cmd.exe`、`powershell.exe`、`schtasks.exe`、`sh`、`ioreg`、`osascript`、`launchctl`）。系统操作必须走原生 API 或直接读写文件。
* **禁止**引入前端框架（HTML、CSS、JS 或 WebView）。

---

## 2. 经验分叉与前置原型

在编写完整业务栈前，先用最小一次性原型验证两个高风险未知数，拿到实测输出后再进入 Layer 1。

### Fork-01：`tract-onnx` 算子兼容性验证

* **风险**：`ddddocr` 的 `common_old.onnx` 模型包含 CNN、LSTM 与 CTC 结构，需确认 `tract-onnx` 能无报错加载并完成前向推理。
* **验证动作**：在 `crates/ocr` 编写最小测试，加载 `common_old.onnx` 并输入一张测试图片。
* **放行标准**：`cargo test -p ocr` 通过且输出非空张量。若遇到不支持的算子，立即暂停并汇报，不要擅自切回 `ort`。
* **实测结论（已拍板）**：直接加载原始 `common_old.onnx` 在 `into_typed()` 阶段因 `DynamicQuantizeLSTM` 算子报错（`Wrong number of outputs. Op says 1, node says 3.`）。采用**方案 B**：保留 13.6 MB 原始 `common_old.onnx` 不变，仅在内存中通过 `tract_onnx::pb::ModelProto` 对该单个节点权重 `W` 与 `R` 做 INT8 反量化与 `(0, 2, 1)` 转置，转换为标准 `ai.onnx::LSTM`，其余 21 层 `ConvInteger` 保持 INT8。实测合成 `"3852"` 验证码（`[1, 1, 64, 160]`）经 CTC 贪心解码精确输出 `"3852"`，Debug 模式下加载加优化 1945.1 ms、推理 385.5 ms。

### Fork-02：`gpui` macOS Metal 编译与动态依赖验证

* **风险**：`gpui` 版本迭代较快，需确认选定的 `gpui` 与 `tray-icon` 版本在当前 macOS arm64 工具链下能顺利编译并弹出窗口，且不引入第三方动态库。
* **验证动作**：在 `crates/app` 编写最小 GPUI 窗口（显示标题与单个按钮），执行 `cargo build -p app --release` 并运行 `otool -L`。
* **放行标准**：编译零报错，且 `otool -L` 输出仅包含 macOS 系统框架和系统库。
* **实测结论（已通过）**：`gpui 0.3.0` + `gpui_platform 0.3.0` + `tray-icon 0.29.0` 在仅安装 Command Line Tools（无完整 Xcode `xcrun metal`）的 Mac 上需开启 `gpui_platform` 的 `features = ["font-kit", "runtime_shaders"]` 方可完成 `--release` 编译（耗时 7.34s，产物 11 MB，未开启体积优化）。`otool -L` 实测仅链接 macOS 系统框架和系统库，零第三方 `.dylib`。另注 `gpui_platform_apple 0.3.0` 的 `build.rs` 会调用未带 `--offline` 的 `cargo metadata`，在无网络环境下需预热索引或放行联网。

---

## 3. 堆叠任务栈

按栈序逐条推进。每条任务对应一次独立 Git Commit（格式 `feat(Txx): ...`），验收通过后再开下一条。

### Layer 1：纯 Rust 工程脚手架

* **`T01` 初始化 Workspace 与编译优化配置**
  * **产出**：三包结构（`crates/core-auth`、`crates/ocr`、`crates/app`），根 `Cargo.toml` 配置 `release` profile（`opt-level = "z"`、`lto = "fat"`、`codegen-units = 1`、`panic = "abort"`、`strip = "symbols"`）。
  * **机械验收**：`cargo check --workspace` 零警告通过。
* **`T02` macOS 应用包元数据与图标生成**
  * **产出**：`assets/Info.plist`、使用 `sips` 与 `iconutil` 从 `assets/yish.ico` 生成的 `assets/AppIcon.icns`，以及打包脚本 `scripts/bundle_macos.sh`（预留后续 `#[cfg(windows)]` 构建入口位置）。
  * **机械验收**：`cargo build -p app` 与 `scripts/bundle_macos.sh` 执行成功，产出合法的 `3suRfing.app` 目录结构。

### Layer 2：纯 Rust 认证核心（`crates/core-auth`）

* **`T03` 移植 ZSM 解析、`CDC-Checksum` 与 macOS 通道加解密**
  * **输入**：对照 `ESurfingClient-CVersion` 的 `cipher/`、`DialerTicket.c` 与 `KeyData.c`。
  * **产出**：`crates/core-auth/src/cipher/` 实现 MD5 `CDC-Checksum`、ZSM 二进制 Pascal 字符串 UUID 提取，以及 macOS 通道的 `double AES-128-CBC`、`double AES-128-ECB`、`Triple modified-TEA ECB` 与对应 `Algo-ID` 密钥表。
  * **对抗性验收**：编写单元测试覆盖标准 XML 往返、空串、含特殊字符（`& < > " '`）的密码、ZSM 二进制解析，以及非法 hex 或未知 `Algo-ID` 返回 `Err`。运行 `cargo test -p core-auth cipher` 全部通过。
* **`T04` 实现 Portal 探测与 CCTP XML 协议全链路**
  * **产出**：`crates/core-auth/src/protocol/` 使用 `reqwest`（`rustls-tls`、强制 `.no_proxy()`、禁用自动重定向）实现固定 IP 探测回退（`connect.rom.miui.com` 与 `connectivitycheck.platform.hicloud.com`）、HTTP `3xx` 与 HTML/JS 重定向跟随、Portal EConfig 解析、服务器故障转移（`14.146.227.141:7001` 与 `121.8.177.212:7001`）、`init_session`、`ticket.cgi`（含 `Error-Code: 200` ZSM 轮换）、`auth.cgi`、`keep.cgi`、`term.cgi`、错误码分类（`Fatal`、`Slow`、`Transient`）与崩溃恢复 `logout_state` 持久化。XML 发送端做完整字符转义，接收端使用 `quick-xml` 解析。
  * **对抗性验收**：用本地 Mock HTTP Server 模拟 `302` 重定向、HTML meta/JS 跳转、`502` 瞬态重试、服务器故障转移、`Error-Code: 200` 算法轮换与非法 XML 响应。运行 `cargo test -p core-auth protocol` 全部通过。
* **`T05` 实现教师端 Portal AJAX 认证与 CLI 冒烟入口**
  * **输入**：对照 `InterKnot_Auth/modules/Login_Thread.py` 与 `main.py`。
  * **产出**：教师端 Cookie 会话、`GET /qs/index_gz.jsp`、验证码 URL 提取、`rsa` PKCS#1 v1.5 加密、`POST /ajax/login`、`POST /ajax/logout`、自定义 `wlanuserip` 覆盖，以及 `crates/core-auth/examples/cli_smoke.rs`。
  * **对抗性验收**：用本地 Mock HTTP Server 覆盖登录成功（`resultCode` `"0"` 与 `"13002000"`）、验证码错误、RSA 明文超长返回 `Err` 与下线 Cookie 校验。运行 `cargo test -p core-auth teacher` 与 `cargo build -p core-auth --example cli_smoke` 全部通过。

### Layer 3：纯 Rust 离线验证码（`crates/ocr`）

* **`T06` 封装 `ddddocr` 推理与 CTC 贪心解码**
  * **前提**：`Fork-01` 已验证通过。
  * **产出**：通过 `include_bytes!` 内嵌 `common_old.onnx` 与字符集，用 `image` 实现灰度化、阈值 128 二值化、3x3 中值滤波、缩放归一化，交由 `tract-onnx` 推理并执行 CTC 贪心解码与标点过滤。
  * **对抗性验收**：测试损坏图片字节流返回 `Err` 不 panic，并跑通标准验证码样本回归测试。运行 `cargo test -p ocr` 全部通过。

### Layer 4：单账号看门狗与 macOS 平台边界

* **`T07` 单账号会话监管与网络看门狗**
  * **产出**：`crates/core-auth/src/watchdog/` 基于 `tokio::time::interval` 实现多端点 HTTP `204`/`HEAD` 连通性探测（无代理、禁重定向）、连续两次 `302` 确认、登录频率保护（60 秒内最多 2 次登录，触发后冷却 35 分钟）、指数退避重连、单调时钟心跳、`Fatal` 错误暂停自动重试、取消令牌优雅触发 `term.cgi`，并通过 `tokio::sync::mpsc` 向外广播状态与日志。
  * **对抗性验收**：测试频率保护触发、`Fatal` 错误停止自动重试、取消信号触发下线。运行 `cargo test -p core-auth watchdog` 全部通过。
* **`T08` macOS 硬件 UUID 加密存储与 LaunchAgent 自启**
  * **产出**：在 `crates/app/src/platform/mod.rs` 定义平台边界接口，在 `crates/app/src/platform/macos.rs` 通过 IOKit 与 CoreFoundation FFI 读取 `IOPlatformUUID`（禁止调用 `ioreg` 子进程），经 SHA-256 加盐派生密钥配合 `aes-gcm` 加密本地配置与密码；直接读写 `~/Library/LaunchAgents/com.yeeng.3surfing.plist` 实现幂等开机自启管理。
  * **对抗性验收**：测试篡改密文时 AES-GCM 认证标签校验失败返回 `Err`、空配置初始化，以及临时目录下的 LaunchAgent plist 写入与删除幂等性。运行 `cargo test -p app platform` 全部通过。

### Layer 5：GPUI 原生界面与 CI 自动发布

* **`T09` GPUI 界面、Tokio 异步桥接与状态栏托盘优雅下线**
  * **前提**：`Fork-02` 已验证通过。
  * **产出**：基于 GPUI `Entity` / `View` 模型实现主登录页（含学生/教师模式切换）、设置页（`esurfingurl`、`wlanacip`、`wlanuserip` 自动探测与看门狗开关）以及 1000 行环形缓冲实时日志面板；通过 `tokio::sync::mpsc` 桥接后台 `tokio` 运行时与前台 `cx.notify()`；集成 `tray-icon` macOS 状态栏图标，捕获退出与 `SIGTERM` 信号并在退出前同步执行 `term.cgi` 或 `/ajax/logout`。
  * **机械验收**：`cargo clippy --workspace --all-targets -- -D warnings` 零警告通过。
* **`T10` GitHub Actions macOS 自动发布流水线**
  * **产出**：`.github/workflows/release.yml`（`macos-latest`、`Swatinem/rust-cache`、`cargo build --release`、`scripts/bundle_macos.sh`、`otool -L` 依赖校验、`softprops/action-gh-release`）。
  * **机械验收**：校验 YAML 语法并确认仅上传打包后的 `3suRfing-macos-arm64.zip`（或 `.dmg`）。

---

## 4. 调试与验收协议

### 调试回环

任一任务验证失败时按顺序执行：

1. 用确定命令稳定复现失败并保留完整报错输出。
2. 修改代码前先写明根因假设（函数名、输入、预期与实际差异）。
3. 只修改根因指向的最小范围，不顺手重构无关代码。
4. 重跑失败用例以及 `cargo test --workspace`。

### 最终交付验证清单

交付前必须提供以下三层实测输出：

1. **静态层**：`cargo fmt --check` 与 `cargo clippy --workspace --all-targets -- -D warnings` 通过日志。
2. **测试层**：`cargo test --workspace` 通过日志（含对抗性边界用例）。
3. **产物层**：`3suRfing.app` 的体积报告与 `otool -L` 输出，确认无第三方 dylib、JRE 或 WebView 依赖。
