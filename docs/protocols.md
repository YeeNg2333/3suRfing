# 认证协议与探测说明

## 门户探测与 DNS

实现位于 `crates/core-auth/src/protocol/client.rs` 与 `xml.rs`。

- **探测列表（`DEFAULT_PROBE_URLS`）**：
  1. `http://189.cn/`
  2. `http://captive.apple.com/hotspot-detect.html`
  3. `http://www.msftconnecttest.com/connecttest.txt`
  4. `http://wifi.vivo.com.cn/generate_204`
  5. `http://connect.rom.miui.com/generate_204`
  6. `http://connectivitycheck.platform.hicloud.com/generate_204`
  7. `http://202.69.4.32/generate_204`（直连 IP，绕过 DNS 对照排查）
- **DNS 解析（`FallbackDnsResolver`）**：优先调用系统 DNS（2s 超时，优先返回 IPv4；仅对不在 `FIXED_HOSTS` 中的域名接受纯 IPv6 结果），若解析失败、超时或命中 `FIXED_HOSTS` 的域名无 IPv4 结果，则回退到内置 `FIXED_HOSTS`（`connect.rom.miui.com`、`connectivitycheck.platform.hicloud.com`、`enet.10000.gd.cn`）。
- **逐跳跟随与参数提取**：
  - 每个探测地址独立走完 HTTP `3xx` 与 HTML meta/JS 重定向链（上限 8 跳，单次请求超时 3s）。
  - 逐跳大小写不敏感地捕获并保留首次出现的 `wlanuserip` 与 `wlanacip`；若后续跳转失败但前置跳转已拿到两项参数，直接保留已有结果。
  - 若初始探测直接返回包含 `config.campus.js.chinatelecom.com` 的 EConfig 配置块，跳过跳转循环直接解析。
  - 忽略 JS 中带 `+` 字符串拼接的跳转语句（避免截断 URL）。
  - 初始探测响应返回 `HTTP 204`，或 `captive.apple.com`（含 `<TITLE>Success</TITLE>`）/ `msftconnecttest.com`（含 `Microsoft Connect Test`）返回 `HTTP 200` 直通正文时，立即返回 `ProtocolError::AlreadyOnline`。
- **诊断信息**：输出本机出口 IP（分别指向门户 `125.88.59.131` 与公网 `114.114.114.114`）、每个域名的 DNS 解析结果（检测 `198.18.0.0/15` fake-ip）以及 HTTP 错误完整 `source()` 原因链。

## 学生端 CCTP XML 协议

默认模拟 macOS 通道（`chn = 5`）：

- `User-Agent`: `CCTP/macdy/5019`，`ostag`: `macOS,14.4`。
- 候选认证服务器：优先使用门户 EConfig（`auth-url`、`ticket-url`、`<server-clusters>`）及 `:7001` 门户地址发现的服务器列表；仅在未发现任何节点时回退到默认服务器 `14.146.227.141:7001`、`121.8.177.212:7001`。
- 流程：`init_session`（带 `Algo-ID: 00000000-0000-0000-0000-000000000000` 空请求体 `""` POST 到 `ticket.cgi`，从 `001` 开头的 ZSM 二进制响应提取 `Algo-ID`）→ `ticket.cgi`（处理 `Error-Code: 200` 动态算法轮换）→ `auth.cgi` → `keep.cgi`（单调时钟保活）→ `term.cgi`（下线）。
- 每次 POST 请求体为大写十六进制密文（`init_session` 为空串），携带 `CDC-Checksum`（请求体小写 MD5）、`Content-Type: application/x-www-form-urlencoded`、`User-Agent`、`Accept`、`Client-ID`、`Algo-ID` 以及门户捕获的 `CDC-SchoolId`、`CDC-Domain`、`CDC-Area`。
- 支持的 3 类算法：`double AES-128-CBC`、`double AES-128-ECB`、`Triple modified-TEA ECB`。

## 教师端 Web Portal AJAX 协议

实现位于 `crates/core-auth/src/teacher.rs` 与 `crates/app/src/backend.rs`。

- 入口参数经 `normalize_portal_host` 统一剥离协议、路径和首尾空白；若门户参数缺失则自动调用 `detect_portal_with_trace`。
- 每次登录尝试前调用 `reset_session()` 重建 Cookie 容器，避免旧 `JSESSIONID` 干扰。
- 流程：`GET /qs/index_gz.jsp?wlanacip=...&wlanuserip=...` → 匹配 `/common/image_code.jsp?time=\d+` 下载验证码 → 离线 OCR 识别 → RSA 1024-bit PKCS#1 v1.5 加密紧凑 JSON → `POST /ajax/login`（成功码 `"0"` 或 `"13002000"`，保存 `signature` Cookie）。
- 容错：识别结果少于 4 位或返回 `11063000`/验证码错误时最多重试 3 次；返回 `11010000`（找不到 SDX 信息）且配置的用户 IP 与本机出口 IP 不一致时，自动改用本机出口 IP 重试一次。
- 下线：`POST /ajax/logout`，携带 `signature` 与 `loginUser` Cookie。
- **敏感信息约定**：任何日志输出均不包含 `password`、`loginKey`、`ticket`、`CDC-Checksum` 或 `signature` Cookie。
