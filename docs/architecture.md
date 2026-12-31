# 架构说明

## 模块划分

```text
crates/
├── core-auth/src/
│   ├── cipher/        # CDC-Checksum (MD5)、ZSM UUID 提取、double AES-128 & Triple TEA
│   ├── protocol/      # StudentClient、FallbackDnsResolver、EConfig/HTML/JS 重定向解析、错误码表、标题大小写请求头
│   ├── teacher.rs     # TeacherClient (RSA PKCS#1 v1.5 + Cookie 会话)、normalize_portal_host、reset_session
│   └── watchdog.rs    # 单账号断网看门狗、InitialSession 初始会话状态、频率保护、单调时钟心跳与取消下线
├── ocr/src/lib.rs     # 灰度二值化、3x3 中值滤波、tract-onnx DynamicQuantizeLSTM 内存转换与 CTC 解码
└── app/src/
    ├── main.rs        # GPUI 启动（挂载 AppAssets）、托盘图标构建、退出钩子
    ├── assets.rs      # AppAssets 实现 gpui::AssetSource，静态嵌入 assets/ui/ SVG
    ├── theme.rs       # 双栏工业终端色板、窗口与分栏尺寸、跨平台等宽字体常量
    ├── ui.rs          # AppState / MainView、RightPane 三态视图、InputState 光标编辑与终端日志栏
    ├── backend.rs     # Tokio 后台线程、AppCommand/UiUpdate 通道桥接、看门狗适配与信号处理
    └── platform/
        ├── mod.rs     # 跨平台配置读写、SHA-256 加盐 + AES-256-GCM 加密、3surfing.log 轮转
        ├── macos.rs   # IOKit/CoreFoundation 读取 IOPlatformUUID、LaunchAgents plist 自启
        ├── windows.rs # windows-registry 读取 MachineGuid、HKCU Run 注册表自启
        └── linux.rs   # 读取 /etc/machine-id（回退 dbus machine-id）、XDG autostart .desktop 自启
```

## 运行时数据流

- **主线程（GPUI）**：持有 `AppState` 与 `MainView`。窗口为 `1000x650` 双栏工业终端布局（连接中与已连接时左侧品牌栏激活为 `#F4EC41` 并驱动等距插画 Wi-Fi 弧线流水动效，右侧 `RightPane` 在 `SignIn`、`Diagnostics` 与克制米白纸张底色的 `Terminal` 三态间切换）。每 100ms 轮询托盘事件、`UiUpdate` 通道、Wi-Fi 流水相位、在线计时与光标闪烁计数（5 tick ≈ 500ms）。
- **后台线程（Tokio multi-thread）**：运行 `backend_loop`，消费 `AppCommand`（`Connect`、`Disconnect`、`DetectPortal`、`ShutdownAndLogout`），驱动 `StudentClient`、`TeacherClient`、`CaptchaRecognizer` 与 `run_watchdog_with_initial`。
- **退出下线**：捕获托盘退出、GPUI `on_app_quit`、Unix `SIGTERM` 以及 Windows `ctrl_c`/`ctrl_close`/`ctrl_logoff`/`ctrl_shutdown` 信号，在退出前执行 `term.cgi` 或 `/ajax/logout`。

## 输入框状态模型

`crates/app/src/ui.rs` 中的 `InputState { text: String, cursor: usize }` 以 Unicode scalar（`char`）索引维护光标位置：

- 保证所有插入、删除（`backspace` / `delete`）、移动（`left` / `right` / `home` / `end`）和粘贴均落在合法 UTF-8 边界上。
- 密码掩码渲染（`•`）与 `cursor` 一一对应。
- 聚焦状态下光标熄灭时切换为与输入框同底色（`theme::SURFACE_BG`）的等宽占位，避免后续文字抖动。

## 平台边界与持久化

- `platform::default_config_path()` 返回系统本地应用数据目录下的 `3suRfing/config.json`（Linux 统一使用 `dirs::config_dir()`，即 `~/.config/3suRfing/config.json`）。
- `platform::default_log_path()` 返回同目录下的 `3surfing.log`；写入超过 1 MiB 时轮转为 `3surfing.log.old`（先删除旧文件以兼容 Windows `rename` 语义）。
- `logout_state.json` 在学生端登录成功后原子写入，正常下线或下次启动自动补发后清除。
- 密码加密密钥由硬件 UUID（去 `-`）拼接固定盐做 SHA-256 派生，使用 `aes-gcm`（12 字节随机 nonce）加密存储。
