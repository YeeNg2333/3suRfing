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

### Linux x86_64

构建依赖（Debian/Ubuntu 22.04+）：

```bash
sudo apt-get install -y --no-install-recommends \
  pkg-config libfontconfig1-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libxcb1-dev libxcb-shape0-dev libxcb-xfixes0-dev libxcb-render0-dev \
  libxcb-randr0-dev libxcb-xkb-dev libx11-xcb-dev libvulkan-dev libasound2-dev
```

```bash
cargo build -p app --release
ldd target/release/3suRfing
bash scripts/package_linux.sh release
```

- 支持 Wayland 与 X11（`gpui_platform` 开启 `wayland`、`x11`），系统托盘使用纯 Rust `ksni`（D-Bus StatusNotifierItem）后端。托盘初始化成功时关闭窗口最小化到托盘保持看门狗在线；失败时自动退化为关闭窗口即下线退出。原生 GNOME 桌面需安装 AppIndicator/StatusNotifier 扩展以显示托盘图标。
- 便携包位于 `target/release/3suRfing-linux-x86_64.AppImage`（通过 `appimagetool` 构建，仅内嵌 `libxkbcommon.so.0`、`libxkbcommon-x11.so.0`、`libxcb-xkb.so.1` 三个小库；开机自启优先读取 `APPIMAGE` 环境变量），安装包位于 `target/release/3suRfing-linux-x86_64.deb`（由系统 `dpkg-deb` 构建）。
- 本地打包 AppImage 时确保 `appimagetool` 在 `PATH` 中，或通过 `APPIMAGETOOL=/path/to/appimagetool-x86_64.AppImage bash scripts/package_linux.sh release` 指定。
- GitHub Actions `ubuntu-22.04` 构建时通过 `ldd` 校验禁止链接 `libonnxruntime`、`libssl`/`libcrypto`、`libgtk`、`libappindicator`、`libayatana`、`libwebkit`、`libQt`。

## 调试与日志收集

- 界面「运行日志」栏右上角点击「复制日志」，可复制内存中全部运行日志（上限 1000 行）。
- 磁盘日志自动写入配置目录下的 `3surfing.log`（格式 `[YYYY-MM-DD HH:MM:SS] <消息>`，超过 1 MiB 自动轮转为 `3surfing.log.old`）：
  - macOS：`~/Library/Application Support/3suRfing/3surfing.log`
  - Windows：`%LOCALAPPDATA%\3suRfing\3surfing.log`
  - Linux：`~/.config/3suRfing/3surfing.log`
- 排查门户探测与登录失败时重点关注以下日志前缀：
  - `[诊断] 本机出口 IP（→门户 125.88.59.131）...`：核对是否与当前校园网 IP 一致。
  - `[诊断] DNS <host> -> [...]`：若出现 `198.18.0.0/15`，通常是 Clash/代理/TUN 的 fake-ip。
  - `[诊断] 所有外网探测均超时/失败...`：网关未返回重定向，按提示排查已登录、代理/VPN/TUN、认证网段。
  - `[探测] 响应 ... -> HTTP <status>, location=...`：查看是否触发重定向或返回 204/公网直通页。
  - `[探测] 解析汇总: ... portal_url=...`：确认选中的入口地址。
  - `探测成功：userip=... acip=... portal_url=...`：`portal_url` 应指向教师端 Web 门户（如 `:10001`），若为 `:7001` CCTP 服务器则教师端登录会失败。
  - `教师端获取验证码中 (portal=..., acip=..., userip=...)`：与上一条的 `portal_url` 对照，确认教师端用的是门户地址而非 CCTP 服务器。

## CI 与 Release 发布

- 仓库使用 SHA-256 对象格式，所有工作流均使用 `actions/checkout@v7`。
- `Cargo.toml` 的 `[workspace.package] version` 是版本号唯一事实源；`scripts/bundle_macos.sh`（通过 `PlistBuddy` 写入 `CFBundleShortVersionString`）与 `scripts/package_msi.ps1` 均在打包时自动读取并注入，无需手改 `assets/Info.plist`。

### 日常 CI（[.github/workflows/ci.yml](../.github/workflows/ci.yml)）

- 触发条件：推送到 `main` 分支与任意 PR，自动忽略 `**.md` 与 `docs/**` 变更；按 `workflow` + `ref` 启用 `cancel-in-progress: true`。
- 始终在 `macos-latest`、`windows-latest` 与 `ubuntu-22.04` 上并行执行 `cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings` 与 `cargo test --workspace`。
- 当变更涉及 `scripts/**`、`assets/**` 或 `.github/workflows/**`（或新分支推送的 `before` 为全零 / 不存在）时，额外运行三平台发布打包冒烟检查（macOS `bundle_macos.sh` + `otool -L` + `codesign` + `package_dmg.sh`；Windows `dumpbin /dependents` + `package_msi.ps1`；Linux `ldd` + `package_linux.sh`）。

### Release 发布（[.github/workflows/release.yml](../.github/workflows/release.yml)）

- 触发条件：推送 `v*` 标签或手动 `workflow_dispatch`；按 `ref` 串行且 `cancel-in-progress: false`。
- `verify-version`：在 `v*` 标签触发时校验标签与 `Cargo.toml` `[workspace.package] version` 的 `X.Y.Z` 主版本前缀一致；标签含 `-` 时标记 `is_prerelease=true`。
- `build-macos` / `build-windows` / `build-linux`：完整执行 `fmt`、`clippy` 与 `test` 门禁，通过后构建发布包与依赖校验，并以 Actions Artifact 形式上传（`release-macos-arm64` / `release-windows-x86_64` / `release-linux-x86_64`）。
- `publish`（仅推送 `refs/tags/v*` 触发，`permissions: contents: write`）：三平台全部成功后下载产物，生成不含 `dist/` 前缀的 `SHA256SUMS.txt`，原子性创建 **Draft** GitHub Release（开启 `generate_release_notes: true`，预发布标签自动设置 `prerelease: true`），包含 `3suRfing-macos-arm64.dmg`、`3suRfing-macos-arm64.zip`、`3suRfing-windows-x86_64.msi`、`3suRfing-windows-x86_64.zip`、`3suRfing-linux-x86_64.AppImage`、`3suRfing-linux-x86_64.deb` 与 `SHA256SUMS.txt`。
- 手动 `workflow_dispatch` 仅构建并上传 Actions Artifacts，不会创建 GitHub Release。
