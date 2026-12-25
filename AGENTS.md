# UnityMesh VPN — agent rules

Windows split-tunnel and optional Full-VPN client (v3.20.5) backed by user subscriptions (`VLESS`, `Trojan`, `VMess`, `Shadowsocks`, `Hysteria2`), `xray.exe`, and `sing-box.exe` (Wintun Mini-TUN). Fully native Rust (`rust/`, x86_64 MSVC `+crt-static`, zero PowerShell/`.bat`/`.cmd`/.NET/WebView2):
- `rust/crates/unitymesh-core` — pure domain models, URI parser, SSRF/config validators, Xray/sing-box/PAC builders, scoring, client helpers, shared «Тихая картография» theme tokens.
- `rust/crates/unitymesh-daemon` -> `payload/UnityMeshService.exe` — Windows Service (`LocalSystem`), 36-route loopback Control API (`127.0.0.1:10810`), proxy shields, prober, Win32 hooks/NRPT.
- `rust/crates/unitymesh-gui` -> `payload/UnityMeshVPN.exe` — native Direct2D + DirectWrite + Win32 desktop UI («Тихая картография», strictly on-demand rendering: 0% idle/tray CPU & GPU).
- `rust/crates/unitymesh-setup` -> `payload/UnityMeshSetup.exe` — native Direct2D + DirectWrite GUI installer, uninstaller (with `%TEMP%` self-delete staging), ACL/SCM configurator, cross-UAC JSONL progress protocol, and public GitHub Releases per-file SHA-256 updater (`manifest.json` + `pack-release`, zero GitHub API / zero tokens, `windows_subsystem = "windows"`, full headless CLI parity, zero `.bat`/`.cmd` wrappers).

## Commands
| Task | Command | cwd |
|---|---|---|
| Full regression & E2E suite | `cargo test --manifest-path rust\Cargo.toml --workspace` | repo root |
| Clippy (zero warnings) | `cargo clippy --manifest-path rust\Cargo.toml --workspace --all-targets -- -D warnings` | repo root |
| Format check | `cargo fmt --manifest-path rust\Cargo.toml --all -- --check` | repo root |
| Release build (all 3 EXEs) | `cargo build --manifest-path rust\Cargo.toml --release --target x86_64-pc-windows-msvc` | repo root |

Prepend `$env:USERPROFILE\.cargo\bin` to `PATH` in fresh shells if `cargo` is not found.

## Never
- Never add a BOM or trailing newline to `payload/version.txt` — breaks version validation and updater checks.
- Never commit secrets or runtime state (`auth.token`, `state.json`, `subscriptions.json`, `UnityMeshVPN-OnlineInstall.bat`, `ghp_*`/`github_pat_*` tokens) — enforced by workspace hygiene tests.
- Never break backwards compatibility of `state.json`, `subscriptions.json`, the 28-field `StatusResponse` schema, or the 36 Control API routes (`127.0.0.1:10810`).
- Never embed WebView2/Chromium/Electron, heavy blur/Acrylic shaders, or continuous idle render loops in `unitymesh-gui` or `unitymesh-setup`, and never reintroduce `.bat`/`.cmd` or PowerShell wrapper scripts.
- Never remove the preserved Settings note constant (`SETTINGS_EASTER_EGG_NOTE` in `rust/crates/unitymesh-gui/src/theme.rs`).
- Never bypass AI services (Gemini, ChatGPT, Claude, NotebookLM, Labs) to direct by default — enforced by workspace routing tests.
- Never touch live host state (`C:\Users\Public\Documents\UnityMeshVPN`, `HKLM\SOFTWARE\Policies`, live `UnityMeshVPN` service on `:10810`) from automated tests — use sandbox temp dirs, ephemeral ports, `--no-os-hooks --disable-shields`, and `HKCU`.

## Context
`ROADMAP.md` = status and plan; read it once before substantive work. Knowledge base:
`C:\Users\sellfc\Documents\ProjectBase\unitymesh\` — `rules.md` (read with the roadmap), `map.md`, `gotchas.md` / `negative.md`
(search first), deep files indexed in `INDEX.md`. Maintained by the `roadmap` skill.
