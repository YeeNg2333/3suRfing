# AGENTS.md

`3suRfing` is a pure-Rust native desktop client for China Telecom campus network (ESurfing) authentication on macOS arm64, Windows x86_64, and Linux x86_64.

## Documentation pointers

- **Modifying crate boundaries, UI state, platform code, or config/log persistence** → read [docs/architecture.md](docs/architecture.md).
- **Modifying portal detection, DNS, HTTP clients, student CCTP XML, teacher AJAX, or error codes** → read [docs/protocols.md](docs/protocols.md).
- **Building, testing, bundling, debugging logs, or triggering CI releases** → read [docs/development.md](docs/development.md).
- **Checking original design decisions or reference-repo origins** → read [First-doc.md](First-doc.md) (historical baseline; code is truth if they diverge).

## Hard guardrails

- Keep the repo pure Rust with zero external runtime dylibs, JRE, WebView, or `ort`. Every `reqwest` client uses `rustls-tls`, `.no_proxy()`, and `.http1_title_case_headers()` (`StudentClient` and `TeacherClient` in `core-auth` also attach `FallbackDnsResolver`). Dropping the title-case flag breaks portal detection: campus BRAS redirect engines match `Host:` case-sensitively and silently drop requests carrying lowercase `host:`.
- Perform system operations via native APIs or direct file I/O (IOKit/CoreFoundation on macOS, `windows-registry` on Windows, `/etc/machine-id` and XDG desktop files on Linux). Never spawn shell/CLI subprocesses (`sh`, `cmd.exe`, `powershell.exe`, `ioreg`, `launchctl`, `schtasks.exe`, `osascript`).
- Keep the existing `.git` directory intact; this repository uses `sha256` Git object format (requires `actions/checkout@v7` in CI).
- Never log or print secrets: `password`, `loginKey`, `ticket`, `CDC-Checksum`, or `signature` cookie.
- Single-account focus only; do not add multi-dialing, EasyTier tunnels, or local WebUI servers.

## Verification gate

Run locally before finishing code changes, pushing, or tagging a release. `.github/workflows/ci.yml` enforces all three steps on `main` pushes and PRs, and `.github/workflows/release.yml` enforces them on `v*` tag pushes and manual dispatches:

1. `cargo fmt --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `cargo test --workspace` (requires loopback TCP for mock HTTP tests and host IOKit/registry access for machine-ID tests)

For macOS release packaging checks, run `cargo build -p app --release && bash scripts/bundle_macos.sh release && bash scripts/package_dmg.sh release` and confirm `otool -L target/release/3suRfing.app/Contents/MacOS/3suRfing` links only `/System/Library/Frameworks/*` and `/usr/lib/*`.
