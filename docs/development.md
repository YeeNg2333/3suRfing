# 开发与发布指南

## Workspace 结构

- `crates/core-auth` — 认证协议、加解密、门户探测、教师端 AJAX 与看门狗（无 UI 依赖）
- `crates/ocr` — 内嵌 `common_old.onnx` 的离线验证码推理（`tract-onnx` + `image`）
- `crates/app` — GPUI 原生桌面界面、Tokio 后台运行时桥接、托盘图标与平台边界（`platform/`）

## 常用命令

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings

cargo test --workspace

cargo run -p core-auth --example cli_smoke -- --help
```

## 打包

### macOS arm64

在仅安装 Command Line Tools（无完整 Xcode `xcrun metal`）的环境中，依赖 `crates/app/Cargo.toml` 已开启的 `gpui_platform` `features = ["font-kit", "runtime_shaders"]`。

```bash
cargo build -p app --release
bash scripts/bundle_macos.sh release
otool -L target/release/3suRfing.app/Contents/MacOS/3suRfing
bash scripts/package_dmg.sh release
```

- 应用包位于 `target/release/3suRfing.app`（含绑定 `Info.plist` 与 `AppIcon.icns` 的 ad-hoc 签名），确认 `otool -L` 输出仅包含 `/System/Library/Frameworks/*` 与 `/usr/lib/*`。
- 磁盘镜像位于 `target/release/3suRfing-macos-arm64.dmg`（UDZO 只读压缩镜像，内含 `3suRfing.app` 与 `/Applications` 拖拽安装软链）。

### Windows x86_64

```powershell
cargo build -p app --release
pwsh -File scripts/package_msi.ps1 -Profile release
```

- 便携单文件位于 `target/release/3suRfing.exe`，通过 `assets/windows/app.rc` 与 `crates/app/build.rs`（`embed-resource`）内嵌 `assets/yeeng.ico`。GitHub Actions `windows-latest` 构建时通过 `dumpbin /dependents` 校验零第三方运行时 DLL，禁止链接 `onnxruntime`、`libssl`/`libcrypto`、`wintun`、`msvcp`、`qt`、`webview2loader`。
- 安装包位于 `target/release/3suRfing-windows-x86_64.msi`，由 WiX v5（`assets/windows/installer.wxs`）构建为免 UAC 的 `perUser` 安装程序。该安装包将程序写入 `%LOCALAPPDATA%\Programs\3suRfing`，创建开始菜单与桌面快捷方式，并在卸载时清理 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 下的开机自启项。

## 调试与日志收集

- 界面「运行日志」栏右上角点击「复制日志」，可复制内存中全部运行日志（上限 1000 行）。
- 磁盘日志自动写入配置目录下的 `3surfing.log`（格式 `[YYYY-MM-DD HH:MM:SS] <消息>`，超过 1 MiB 自动轮转为 `3surfing.log.old`）：
  - macOS：`~/Library/Application Support/3suRfing/3surfing.log`
  - Windows：`%LOCALAPPDATA%\3suRfing\3surfing.log`
- 排查门户探测与登录失败时重点关注以下日志前缀：
  - `[诊断] 本机出口 IP（→门户 125.88.59.131）...`：核对是否与当前校园网 IP 一致。
  - `[诊断] DNS <host> -> [...]`：若出现 `198.18.0.0/15`，通常是 Clash/代理/TUN 的 fake-ip。
  - `[诊断] 所有外网探测均超时/失败...`：网关未返回重定向，按提示排查已登录、代理/VPN/TUN、认证网段。
  - `[探测] 响应 ... -> HTTP <status>, location=...`：查看是否触发重定向或返回 204/公网直通页。
  - `[探测] 解析汇总: ... portal_url=...`：确认选中的入口地址。
  - `探测成功：userip=... acip=... portal_url=...`：`portal_url` 应指向教师端 Web 门户（如 `:10001`），若为 `:7001` CCTP 服务器则教师端登录会失败。
  - `教师端获取验证码中 (portal=..., acip=..., userip=...)`：与上一条的 `portal_url` 对照，确认教师端用的是门户地址而非 CCTP 服务器。

## CI 与 Release 发布

- 工作流文件：[.github/workflows/release.yml](../.github/workflows/release.yml)
- 触发条件：任意 PR、`workflow_dispatch`，以及推送 `v*` 标签。
- 仓库使用 SHA-256 对象格式，CI 必须使用 `actions/checkout@v7`。
- 推送 `v*` 标签时，CI **跳过** `cargo clippy` 与 `cargo test`（PR 检查已覆盖），仅执行格式检查与打包；因此发布前必须在本地跑完 [AGENTS.md](../AGENTS.md) 的验证门禁。
- 推送 `v*` 标签后，CI 自动构建并上传 `3suRfing-macos-arm64.dmg`、`3suRfing-macos-arm64.zip`、`3suRfing-windows-x86_64.msi` 与 `3suRfing-windows-x86_64.zip` 至对应 GitHub Release。
