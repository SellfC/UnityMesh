# UnityMesh VPN — project state

Windows split-tunnel / Full-VPN client (v3.20.5) — full native Rust migration, zero-script Direct2D setup wizard, and 4-crate security/UB/logic/UX audit complete (`rust/`, x86_64 MSVC `+crt-static`, zero `.bat`/`.cmd` / PowerShell 5.1 / .NET / WebView2 / VC++ redistributable). All 3 deployed binaries (`UnityMeshService.exe`, `UnityMeshVPN.exe`, `UnityMeshSetup.exe`) pass 137/137 workspace tests, strict clippy/fmt, PE64 system-only DLL + `WINDOWS_GUI` subsystem checks, and sandbox Direct2D Visual/idle QA.

## Status
| ID | Component | State | Evidence |
|---|---|---|---|
| S2 | Rust toolchain (MSVC x64) | ok | rustc/cargo 1.101.0, clippy, rustfmt, MSVC 14.44 + Win10 SDK, `+crt-static` |
| S3 | `rust/crates/unitymesh-core` (Wave 1) | ok | 48/48 cargo tests (real xray/sing-box, golden PS parity, SSRF/CIDR/padding/redactor/PE64/atomic-bak hardening), clippy/fmt clean |
| S4 | `rust/crates/unitymesh-daemon` -> `payload/UnityMeshService.exe` (Wave 2) | ok | 28/28 cargo tests (36 routes, HKCU hooks/NRPT, aligned IP Helper `Vec<u64>`, `CreateFileW` SDDL ACL, shutdown `select!`), 3.70 MB `+crt-static` PE64 (`kb/wave2-daemon.md`) |
| S5 | `unitymesh-gui` + legacy PS/C# removal (Wave 3) | ok | 1.64 MB `+crt-static` PE64 `WINDOWS_GUI`, 0 `.ps1`/`.cs`, frameless D2D main window + 5 modal dialogs, re-entrancy-safe `WndProc` + `FocusDialog` + Settings/popover clip & shield + Gecko guard, 0.0195% idle CPU & 0% GPU, 37/37 GUI tests (18/18 `modal_reentrancy`), Visual QA 5/6 PASS (pre-existing `AddApp` 60-char `ES_AUTOHSCROLL` overflow noted) (`kb/wave3-rust-complete.md`) |
| S6 | Zero-batch native Direct2D `unitymesh-setup` GUI wizard (`payload/UnityMeshSetup.exe`) | ok | 0 `.bat`/`.cmd` wrappers, 2.95 MB `+crt-static` PE64 `WINDOWS_GUI`, 24/24 setup tests (137/137 workspace; `ScHandleGuard`, `subscriptions.json.bak` ACL, junction skip, `JoinSet` Range 206 rollback, dynamic `log_max_visible`, `needs_recreate`, Enter/Esc), 0 clippy/fmt diffs, Visual QA PASS (`update`, `error`, `uninstall`) |

Retired: **S1** (PS 5.1 daemon + C# WPF GUI removed after 100% green Rust workspace tests)

## Now
Full Rust migration Waves 1–3 + zero-batch native Direct2D setup/update/uninstall GUI wizard + public GitHub Releases per-file SHA-256 updater (`v3.20.5`) + 4-crate security/UB/logic/UX audit fixes complete in sandbox/CI: `UnityMeshService.exe` (3.70 MB), `UnityMeshVPN.exe` (1.64 MB), `UnityMeshSetup.exe` (2.95 MB), `payload/version.txt` intact (`33 2E 32 30 2E 35`), 0 clippy warnings, 0 fmt diffs, 137/137 passing workspace tests, idle QA (`cpu_pct=0.0195%`, `gpu_pct=0%`). Only privileged live-host soak testing & physical 125%/150% DPI monitors (`P5`) remain unverified by design.

## Next
| ID | Task | Why / blocked on |
|---|---|---|
| P5 | Live elevated soak test on dedicated test VM/host + live public GitHub Release check: publish `pack-release` assets (`12` flat files + `manifest.json`) to public `SellfC/unitymesh` Release, verify standalone online install & incremental hot-UI vs UAC GUI update from `UnityMeshVPN.exe`, double-click `UnityMeshSetup.exe` offline install (SCM `LocalSystem`, `HKLM` policies, NTFS ACLs, Wintun `unitymesh-discord`, NRPT, cross-UAC live progress), interactive GUI click-through of all 5 dialogs + tray + `Ctrl+Alt+V`, and full `UnityMeshSetup.exe uninstall` `%TEMP%` self-delete rollback | validates live GitHub Release hosting and privileged Win32/SCM/Wintun paths that automated sandbox tests intentionally isolate away from the live dev host |

Retired: **P1 P2 P3 P4**

## Knowledge base
Map, invariants, decisions, gotchas, negative knowledge and deep-dive files live in
`C:\Users\sellfc\Documents\ProjectBase\unitymesh\` — start at `INDEX.md`. Both sides are maintained by the `roadmap` skill.
