use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};
use unitymesh_core::atomic_io::write_file_atomic_utf8;
use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_SUCCESS, MAX_PATH, S_FALSE, S_OK};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, STGM_READ, STGM_READWRITE,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_DWORD,
    REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Programs, IShellLinkW, SHChangeNotify, SHGetKnownFolderPath,
    ShellLink, KF_FLAG_DEFAULT, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SLGP_RAWPATH,
};

use crate::acl::to_wide_nul;
use crate::service::wide_to_string;
use crate::{safe_eprintln, safe_println};

pub const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const STARTUP_APPROVED_RUN_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
pub const UNINSTALL_SUBKEY: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\UnityMeshVPN";
pub const RUN_VALUE_NAME: &str = "UnityMeshVPN";

struct ComGuard(bool);
impl ComGuard {
    fn init() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self(hr == S_OK || hr == S_FALSE)
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct RegGuard(HKEY);
impl Drop for RegGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0 .0.is_null() {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ShortcutInfo {
    pub target_path: String,
    pub arguments: String,
    pub working_dir: String,
    pub icon_location: String,
    pub description: String,
}

pub fn read_shortcut(lnk_path: &Path) -> Result<ShortcutInfo, String> {
    let _com = ComGuard::init();
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| format!("CoCreateInstance(ShellLink): {e}"))?;
    let pf: IPersistFile = link.cast().map_err(|e| format!("cast IPersistFile: {e}"))?;
    let lnk_w = to_wide_nul(&lnk_path.to_string_lossy());
    unsafe { pf.Load(PCWSTR(lnk_w.as_ptr()), STGM_READ) }
        .map_err(|e| format!("IPersistFile::Load({}): {e}", lnk_path.display()))?;

    let mut buf = vec![0u16; (MAX_PATH as usize) * 8];
    let _ = unsafe { link.GetPath(&mut buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32) };
    let target_path = wide_to_string(&buf);

    buf.fill(0);
    let _ = unsafe { link.GetArguments(&mut buf) };
    let arguments = wide_to_string(&buf);

    buf.fill(0);
    let _ = unsafe { link.GetWorkingDirectory(&mut buf) };
    let working_dir = wide_to_string(&buf);

    buf.fill(0);
    let mut icon_idx = 0i32;
    let _ = unsafe { link.GetIconLocation(&mut buf, &mut icon_idx) };
    let icon_path = wide_to_string(&buf);
    let icon_location = if icon_path.is_empty() {
        String::new()
    } else {
        format!("{icon_path},{icon_idx}")
    };

    buf.fill(0);
    let _ = unsafe { link.GetDescription(&mut buf) };
    let description = wide_to_string(&buf);

    Ok(ShortcutInfo {
        target_path,
        arguments,
        working_dir,
        icon_location,
        description,
    })
}

pub fn write_shortcut(lnk_path: &Path, info: &ShortcutInfo) -> Result<(), String> {
    if let Some(parent) = lnk_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _com = ComGuard::init();
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| format!("CoCreateInstance(ShellLink): {e}"))?;
    let pf: IPersistFile = link.cast().map_err(|e| format!("cast IPersistFile: {e}"))?;

    let lnk_w = to_wide_nul(&lnk_path.to_string_lossy());
    if lnk_path.is_file() {
        let _ = unsafe { pf.Load(PCWSTR(lnk_w.as_ptr()), STGM_READWRITE) };
    }

    if !info.target_path.is_empty() {
        let w = to_wide_nul(&info.target_path);
        unsafe { link.SetPath(PCWSTR(w.as_ptr())) }.map_err(|e| format!("SetPath: {e}"))?;
    }
    let args_w = to_wide_nul(&info.arguments);
    unsafe { link.SetArguments(PCWSTR(args_w.as_ptr())) }
        .map_err(|e| format!("SetArguments: {e}"))?;
    if !info.working_dir.is_empty() {
        let w = to_wide_nul(&info.working_dir);
        unsafe { link.SetWorkingDirectory(PCWSTR(w.as_ptr())) }
            .map_err(|e| format!("SetWorkingDirectory: {e}"))?;
    }
    if !info.description.is_empty() {
        let w = to_wide_nul(&info.description);
        unsafe { link.SetDescription(PCWSTR(w.as_ptr())) }
            .map_err(|e| format!("SetDescription: {e}"))?;
    }
    if !info.icon_location.is_empty() {
        let (path_part, idx_part) = match info.icon_location.rsplit_once(',') {
            Some((p, i)) => (p, i.trim().parse::<i32>().unwrap_or(0)),
            None => (info.icon_location.as_str(), 0),
        };
        let w = to_wide_nul(path_part);
        unsafe { link.SetIconLocation(PCWSTR(w.as_ptr()), idx_part) }
            .map_err(|e| format!("SetIconLocation: {e}"))?;
    }

    unsafe { pf.Save(PCWSTR(lnk_w.as_ptr()), true) }
        .map_err(|e| format!("IPersistFile::Save({}): {e}", lnk_path.display()))?;
    Ok(())
}

pub fn known_folder_path(folder_id: &windows::core::GUID) -> Option<PathBuf> {
    let raw: PWSTR = unsafe { SHGetKnownFolderPath(folder_id, KF_FLAG_DEFAULT, None) }.ok()?;
    let s = unsafe { raw.to_string().ok() };
    unsafe {
        CoTaskMemFree(Some(raw.0 as *const _));
    }
    s.map(PathBuf::from)
}

pub fn notify_shell_assoc_changed() {
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
}

/// Caches `app.ico` under `%LOCALAPPDATA%\UnityMeshVPN-Updater\icons\app-<sha8>.ico` to defeat Explorer icon cache.
pub fn cache_versioned_app_icon(base_dir: &Path) -> PathBuf {
    let src_ico = base_dir.join("app.ico");
    let Ok(bytes) = fs::read(&src_ico) else {
        return src_ico;
    };
    let hash = Sha256::digest(&bytes);
    let sha8 = format!(
        "{:02x}{:02x}{:02x}{:02x}",
        hash[0], hash[1], hash[2], hash[3]
    );
    let Some(local_app) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
        return src_ico;
    };
    let icons_dir = local_app.join("UnityMeshVPN-Updater").join("icons");
    if fs::create_dir_all(&icons_dir).is_err() {
        return src_ico;
    }
    let ver_ico = icons_dir.join(format!("app-{sha8}.ico"));
    let need_write = fs::metadata(&ver_ico)
        .map(|m| m.len() != bytes.len() as u64)
        .unwrap_or(true);
    if need_write && fs::write(&ver_ico, &bytes).is_err() {
        return src_ico;
    }
    if let Ok(entries) = fs::read_dir(&icons_dir) {
        for ent in entries.flatten() {
            let p = ent.path();
            if p != ver_ico
                && p.file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|n| n.starts_with("app-") && n.ends_with(".ico"))
            {
                let _ = fs::remove_file(&p);
            }
        }
    }
    ver_ico
}

pub fn reg_set_sz(root: HKEY, subkey: &str, name: &str, value: &str) -> Result<(), String> {
    let sub_w = to_wide_nul(subkey);
    let mut hkey = HKEY::default();
    let rc = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR(sub_w.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
    };
    if rc != ERROR_SUCCESS {
        return Err(format!("RegCreateKeyExW({subkey}): code={}", rc.0));
    }
    let _g = RegGuard(hkey);
    let name_w = to_wide_nul(name);
    let val_w = to_wide_nul(value);
    let bytes: Vec<u8> = val_w.iter().flat_map(|w| w.to_le_bytes()).collect();
    let rc2 = unsafe { RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_SZ, Some(&bytes)) };
    if rc2 != ERROR_SUCCESS {
        return Err(format!("RegSetValueExW({name}): code={}", rc2.0));
    }
    Ok(())
}

pub fn reg_set_dword(root: HKEY, subkey: &str, name: &str, value: u32) -> Result<(), String> {
    let sub_w = to_wide_nul(subkey);
    let mut hkey = HKEY::default();
    let rc = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR(sub_w.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
    };
    if rc != ERROR_SUCCESS {
        return Err(format!("RegCreateKeyExW({subkey}): code={}", rc.0));
    }
    let _g = RegGuard(hkey);
    let name_w = to_wide_nul(name);
    let bytes = value.to_le_bytes();
    let rc2 = unsafe { RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_DWORD, Some(&bytes)) };
    if rc2 != ERROR_SUCCESS {
        return Err(format!("RegSetValueExW({name}): code={}", rc2.0));
    }
    Ok(())
}

pub fn reg_has_value(root: HKEY, subkey: &str, name: &str) -> bool {
    let sub_w = to_wide_nul(subkey);
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(root, PCWSTR(sub_w.as_ptr()), 0, KEY_READ, &mut hkey) }
        != ERROR_SUCCESS
    {
        return false;
    }
    let _g = RegGuard(hkey);
    let name_w = to_wide_nul(name);
    let mut ty = REG_VALUE_TYPE(0);
    let mut cb = 0u32;
    unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut ty),
            None,
            Some(&mut cb),
        ) == ERROR_SUCCESS
    }
}

pub fn reg_delete_value(root: HKEY, subkey: &str, name: &str) {
    let sub_w = to_wide_nul(subkey);
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(root, PCWSTR(sub_w.as_ptr()), 0, KEY_WRITE, &mut hkey) }
        == ERROR_SUCCESS
    {
        let _g = RegGuard(hkey);
        let name_w = to_wide_nul(name);
        let _ = unsafe { RegDeleteValueW(hkey, PCWSTR(name_w.as_ptr())) };
    }
}

pub fn register_uninstall_entry(base_dir: &Path) -> Result<(), String> {
    let ver_str = fs::read_to_string(base_dir.join("version.txt"))
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| crate::SETUP_VERSION.to_string());

    let setup_exe = base_dir.join("UnityMeshSetup.exe");
    let uninst_cmd = format!("\"{}\" uninstall", setup_exe.display());

    reg_set_sz(
        HKEY_LOCAL_MACHINE,
        UNINSTALL_SUBKEY,
        "DisplayName",
        "UnityMesh VPN",
    )?;
    reg_set_sz(
        HKEY_LOCAL_MACHINE,
        UNINSTALL_SUBKEY,
        "Publisher",
        "UnityMesh",
    )?;
    reg_set_sz(
        HKEY_LOCAL_MACHINE,
        UNINSTALL_SUBKEY,
        "DisplayVersion",
        &ver_str,
    )?;
    let ico = base_dir.join("app.ico");
    if ico.is_file() {
        reg_set_sz(
            HKEY_LOCAL_MACHINE,
            UNINSTALL_SUBKEY,
            "DisplayIcon",
            &ico.to_string_lossy(),
        )?;
    }
    reg_set_sz(
        HKEY_LOCAL_MACHINE,
        UNINSTALL_SUBKEY,
        "InstallLocation",
        &base_dir.to_string_lossy(),
    )?;
    reg_set_sz(
        HKEY_LOCAL_MACHINE,
        UNINSTALL_SUBKEY,
        "UninstallString",
        &uninst_cmd,
    )?;
    reg_set_dword(HKEY_LOCAL_MACHINE, UNINSTALL_SUBKEY, "NoModify", 1)?;
    reg_set_dword(HKEY_LOCAL_MACHINE, UNINSTALL_SUBKEY, "NoRepair", 1)?;
    Ok(())
}

/// Configures Spotify `prefs` across `C:\Users\*` unless `spotify` is explicitly disabled in `state.json`.
pub fn configure_spotify_prefs<F: FnMut(&str)>(base_dir: &Path, mut log: F) {
    let state_path = base_dir.join("state.json");
    if let Ok(raw) = fs::read_to_string(&state_path) {
        if let Ok(st) = serde_json::from_str::<unitymesh_core::models::DaemonState>(&raw) {
            if let Some(sp) = st.apps.iter().find(|a| a.id == "spotify") {
                if !sp.enabled {
                    log("Skipped Spotify proxy prefs (disabled in state.json).");
                    return;
                }
            }
        }
    }

    let Ok(users) = fs::read_dir(r"C:\Users") else {
        return;
    };
    for ent in users.flatten() {
        let u = ent.path();
        if !u.is_dir() {
            continue;
        }
        let mut pref_paths = vec![u.join(r"AppData\Roaming\Spotify\prefs")];
        let pkgs = u.join(r"AppData\Local\Packages");
        if let Ok(pent) = fs::read_dir(&pkgs) {
            for pe in pent.flatten() {
                let name = pe.file_name().to_string_lossy().to_ascii_lowercase();
                if name.starts_with("spotifyab.spotifymusic_") {
                    pref_paths.push(pe.path().join(r"LocalState\Spotify\prefs"));
                }
            }
        }
        for sp in pref_paths {
            let Some(sp_dir) = sp.parent() else {
                continue;
            };
            if sp.is_file() {
                if let Ok(raw) = fs::read_to_string(&sp) {
                    let mut kept: Vec<String> = raw
                        .lines()
                        .filter(|l| {
                            let t = l.trim();
                            !t.starts_with("network.proxy.addr=")
                                && !t.starts_with("network.proxy.mode=")
                                && !t.starts_with("network.proxy.type=")
                        })
                        .map(|s| s.to_string())
                        .collect();
                    kept.push(r#"network.proxy.addr="127.0.0.1:10811@socks5""#.to_string());
                    kept.push("network.proxy.mode=4".to_string());
                    let out = format!("{}\r\n", kept.join("\r\n"));
                    if write_file_atomic_utf8(&sp, &out, false).is_ok() {
                        log(&format!("Configured Spotify prefs: {}", sp.display()));
                    }
                }
            } else if sp_dir.is_dir() {
                let init =
                    "network.proxy.addr=\"127.0.0.1:10811@socks5\"\r\nnetwork.proxy.mode=4\r\n";
                if write_file_atomic_utf8(&sp, init, false).is_ok() {
                    log(&format!("Created Spotify prefs: {}", sp.display()));
                }
            }
        }
    }
}

/// Syncs versioned app icon on existing user shortcuts without creating new shortcuts.
pub fn sync_versioned_shortcut_icons(base_dir: &Path) {
    let icon_path = cache_versioned_app_icon(base_dir);
    if !icon_path.is_file() {
        return;
    }
    let desired = format!("{},0", icon_path.display());
    let mut targets = Vec::new();
    if let Some(desk) = known_folder_path(&FOLDERID_Desktop) {
        targets.push(desk.join("UnityMesh VPN.lnk"));
    }
    if let Some(progs) = known_folder_path(&FOLDERID_Programs) {
        targets.push(progs.join("UnityMesh VPN.lnk"));
        targets.push(progs.join("Обновить UnityMesh VPN.lnk"));
        targets.push(progs.join("Удалить UnityMesh VPN.lnk"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
        let pinned = appdata.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
        if let Ok(entries) = fs::read_dir(&pinned) {
            for ent in entries.flatten() {
                let p = ent.path();
                if p.extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
                {
                    targets.push(p);
                }
            }
        }
    }

    let mut changed = false;
    for lnk in targets {
        if !lnk.is_file() {
            continue;
        }
        if let Ok(mut info) = read_shortcut(&lnk) {
            let tp_low = info.target_path.to_ascii_lowercase();
            let args_low = info.arguments.to_ascii_lowercase();
            let is_ours = tp_low.contains("unitymeshvpn")
                || tp_low.contains("unitymeshsetup")
                || args_low.contains("update-from-github.ps1");
            if is_ours && !info.icon_location.eq_ignore_ascii_case(&desired) {
                info.icon_location = desired.clone();
                if write_shortcut(&lnk, &info).is_ok() {
                    changed = true;
                }
            }
        }
    }
    if changed {
        notify_shell_assoc_changed();
    }
}

#[derive(Debug, Clone, Copy)]
pub struct InstallUserOptions {
    pub is_update: bool,
    pub create_desktop_shortcut: bool,
    pub enable_autostart: bool,
    pub no_launch: bool,
}

impl Default for InstallUserOptions {
    fn default() -> Self {
        Self {
            is_update: false,
            create_desktop_shortcut: true,
            enable_autostart: true,
            no_launch: false,
        }
    }
}

/// Runs the unprivileged `install-user` phase with full option control.
pub fn run_install_user_with_options(base_dir: &Path, opts: &InstallUserOptions) -> i32 {
    let exe_path = base_dir.join("UnityMeshVPN.exe");
    let setup_exe = base_dir.join("UnityMeshSetup.exe");
    if !exe_path.is_file() {
        safe_eprintln!(
            "ERROR: UnityMeshVPN.exe not found at {}",
            exe_path.display()
        );
        return 1;
    }

    let icon_path = cache_versioned_app_icon(base_dir);
    let icon_loc = if icon_path.is_file() {
        format!("{},0", icon_path.display())
    } else {
        String::new()
    };

    if let Some(desktop) = known_folder_path(&FOLDERID_Desktop) {
        let desktop_lnk = desktop.join("UnityMesh VPN.lnk");
        let should_write = if opts.is_update {
            opts.create_desktop_shortcut && desktop_lnk.is_file()
        } else {
            opts.create_desktop_shortcut
        };
        if should_write {
            let mut info = if opts.is_update {
                read_shortcut(&desktop_lnk).unwrap_or_default()
            } else {
                ShortcutInfo::default()
            };
            if !opts.is_update || info.target_path.is_empty() {
                info.target_path = exe_path.to_string_lossy().to_string();
                info.working_dir = base_dir.to_string_lossy().to_string();
                info.description = "UnityMesh VPN".to_string();
            }
            if !icon_loc.is_empty() {
                info.icon_location = icon_loc.clone();
            }
            match write_shortcut(&desktop_lnk, &info) {
                Ok(()) => safe_println!("Shortcut updated: {}", desktop_lnk.display()),
                Err(e) => safe_eprintln!("WARNING shortcut desktop: {e}"),
            }
        }
    }

    if let Some(programs) = known_folder_path(&FOLDERID_Programs) {
        let main_lnk = programs.join("UnityMesh VPN.lnk");
        let _ = write_shortcut(
            &main_lnk,
            &ShortcutInfo {
                target_path: exe_path.to_string_lossy().to_string(),
                arguments: String::new(),
                working_dir: base_dir.to_string_lossy().to_string(),
                icon_location: icon_loc.clone(),
                description: "UnityMesh VPN".to_string(),
            },
        );
        safe_println!("Created shortcut: {}", main_lnk.display());

        if setup_exe.is_file() {
            let upd_lnk = programs.join("Обновить UnityMesh VPN.lnk");
            let _ = write_shortcut(
                &upd_lnk,
                &ShortcutInfo {
                    target_path: setup_exe.to_string_lossy().to_string(),
                    arguments: "update".to_string(),
                    working_dir: base_dir.to_string_lossy().to_string(),
                    icon_location: icon_loc.clone(),
                    description: "Проверить и установить обновление UnityMesh VPN с GitHub"
                        .to_string(),
                },
            );
            safe_println!("Created shortcut: {}", upd_lnk.display());

            let rem_lnk = programs.join("Удалить UnityMesh VPN.lnk");
            let temp_wd = std::env::temp_dir().to_string_lossy().to_string();
            let _ = write_shortcut(
                &rem_lnk,
                &ShortcutInfo {
                    target_path: setup_exe.to_string_lossy().to_string(),
                    arguments: "uninstall".to_string(),
                    working_dir: temp_wd,
                    icon_location: icon_loc.clone(),
                    description: "Полностью удалить UnityMesh VPN и восстановить настройки сети"
                        .to_string(),
                },
            );
            safe_println!("Created shortcut: {}", rem_lnk.display());
        }
    }

    sync_versioned_shortcut_icons(base_dir);
    notify_shell_assoc_changed();

    // Configure HKCU Run autostart
    let run_val = format!("\"{}\" --minimized", exe_path.display());
    if !opts.is_update {
        if opts.enable_autostart {
            if let Err(e) = reg_set_sz(HKEY_CURRENT_USER, RUN_SUBKEY, RUN_VALUE_NAME, &run_val) {
                safe_eprintln!("WARNING HKCU Run: {e}");
            } else {
                reg_delete_value(
                    HKEY_CURRENT_USER,
                    STARTUP_APPROVED_RUN_SUBKEY,
                    RUN_VALUE_NAME,
                );
                safe_println!("Enabled Windows startup autostart.");
            }
        }
    } else if reg_has_value(HKEY_CURRENT_USER, RUN_SUBKEY, RUN_VALUE_NAME) {
        let _ = reg_set_sz(HKEY_CURRENT_USER, RUN_SUBKEY, RUN_VALUE_NAME, &run_val);
        safe_println!("Preserved existing Windows startup autostart.");
    }

    if !opts.no_launch {
        let _ = Command::new(&exe_path).current_dir(base_dir).spawn();
        safe_println!("Launched UnityMesh VPN GUI.");
    }
    0
}

/// Runs the unprivileged `install-user` phase with default desktop shortcut and autostart enabled.
pub fn run_install_user(base_dir: &Path, is_update: bool, no_launch: bool) -> i32 {
    run_install_user_with_options(
        base_dir,
        &InstallUserOptions {
            is_update,
            create_desktop_shortcut: true,
            enable_autostart: true,
            no_launch,
        },
    )
}
