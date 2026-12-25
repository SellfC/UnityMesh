# UnityMesh VPN — project state

Windows split-tunnel / Full-VPN client (v3.20.4) — full native Rust migration & zero-script Direct2D setup wizard complete (`rust/`, x86_64 MSVC `+crt-static`, zero `.bat`/`.cmd` / PowerShell 5.1 / .NET / WebView2 / VC++ redistributable). All 3 deployed binaries (`UnityMeshService.exe`, `UnityMeshVPN.exe`, `UnityMeshSetup.exe`) pass 122/122 workspace tests, strict clippy/fmt, PE64 system-only DLL + `WINDOWS_GUI` subsystem checks, and live sandbox Direct2D benchmarks.

## Status
| ID | Component | State | Evidence |
|---|---|---|---|
| S2 | Rust toolchain (MSVC x64) | ok | rustc/cargo 1.101.0, clippy, rustfmt, MSVC 14.44 + Win10 SDK, `+crt-static` |
| S3 | `rust/crates/unitymesh-core` (Wave 1) | ok | 45/45 cargo tests (real xray/sing-box, golden PS parity, adversarial zero-panic, client helpers incl. SHA-256, shared theme tokens), clippy/fmt clean |
| S4 | `rust/crates/unitymesh-daemon` -> `payload/UnityMeshService.exe` (Wave 2) | ok | 26/26 cargo tests (all 36 routes, HKCU hooks/NRPT, Job Object, xray `adrules`), 3.67 MB `+crt-static` PE64 (`kb/wave2-daemon.md`) |
| S5 | `unitymesh-gui` + legacy PS/C# removal (Wave 3) | ok | 1.63 MB `+crt-static` PE64 `WINDOWS_GUI`, 0 `.ps1`/`.cs`, frameless Direct2D «Тихая картография» main window + all 5 modal dialogs (`dialogs/{shell,add_app,domain_rules,subscriptions,leak_check,app_diag}.rs`), re-entrancy-safe `WndProc` + `OwnerEnableGuard` + `modal_open` guard + real `GetTextMetricsW` multiline `EDIT` snapping & DPI-safe `HFONT` swap, 0% idle CPU & 0% GPU, 32/32 GUI tests (incl. 13/13 `modal_reentrancy`), Visual QA PASS (0 defects across all 5 dialogs) (`kb/wave3-rust-complete.md`) |
| S6 | Zero-batch native Direct2D `unitymesh-setup` GUI wizard (`payload/UnityMeshSetup.exe`) | ok | 0 `.bat`/`.cmd` wrappers (5→0), 2.94 MB `+crt-static` PE64 `WINDOWS_GUI`, 122/122 workspace tests (incl. `pack-release`, mock Releases `manifest.json` SHA-256 diff, zero `api.github.com` scan, `%TEMP%` self-delete relocation & explicit cross-UAC DACL), 0 clippy/fmt diffs, 207–254 ms cold start, 0.01% idle CPU & 0% GPU, visual QA PASS (0 defects on `online`, `maint_online`, `update`, `error`) |

Retired: **S1** (PS 5.1 daemon + C# WPF GUI removed after 100% green Rust workspace tests)

## Now
Full Rust migration Waves 1–3 + zero-batch native Direct2D setup/update/uninstall GUI wizard + public GitHub Releases per-file SHA-256 updater (live `v3.20.3` Release published and verified via `update --check-only` / `install --online --dry-run`) + frameless Direct2D «Тихая картография» modal dialogs & `RefCell`/`DefWindowProcW` modal freeze fix complete in sandbox/CI: pure-Rust daemon (`payload/UnityMeshService.exe`), native Direct2D/Win32 GUI (`payload/UnityMeshVPN.exe` with re-entrancy-safe `WndProc`, RAII `OwnerEnableGuard`, `modal_open` guard, custom D2D scrollbars/dropdowns/lists, exact DirectWrite layout metrics, DPI-safe `HFONT` replacement, `--preview-dialog` sandbox mode, Visual QA PASS 5/5 dialogs), native Direct2D GUI installer/updater/uninstaller (`payload/UnityMeshSetup.exe`), 0 `.bat`/`.cmd`/`.ps1`/`.cs` files, and 122/122 passing workspace tests. Only privileged live-host soak testing (`P5`) remains unverified by design.

## Next
| ID | Task | Why / blocked on |
|---|---|---|
| P5 | Live elevated soak test on dedicated test VM/host + live public GitHub Release check: publish `pack-release` assets (`12` flat files + `manifest.json`) to public `SellfC/unitymesh` Release, verify standalone online install & incremental hot-UI vs UAC GUI update from `UnityMeshVPN.exe`, double-click `UnityMeshSetup.exe` offline install (SCM `LocalSystem`, `HKLM` policies, NTFS ACLs, Wintun `unitymesh-discord`, NRPT, cross-UAC live progress), interactive GUI click-through of all 5 dialogs + tray + `Ctrl+Alt+V`, and full `UnityMeshSetup.exe uninstall` `%TEMP%` self-delete rollback | validates live GitHub Release hosting and privileged Win32/SCM/Wintun paths that automated sandbox tests intentionally isolate away from the live dev host |

Retired: **P1 P2 P3 P4**

## Knowledge base
Map, invariants, decisions, gotchas, negative knowledge and deep-dive files live in
`C:\Users\sellfc\Documents\ProjectBase\unitymesh\` — start at `INDEX.md`. Both sides are maintained by the `roadmap` skill.
