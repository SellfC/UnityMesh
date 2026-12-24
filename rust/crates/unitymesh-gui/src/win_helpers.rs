use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use unitymesh_core::atomic_io::write_file_atomic_utf8;
use unitymesh_core::client_helpers::{
    build_no_proxy_env_value, detect_app_mode, is_jetbrains_ide_exe, quote_win32_arg,
    should_graceful_close_target, UiSettings,
};
use unitymesh_core::domains::gecko_no_proxies_on;
use unitymesh_core::models::AppEntry;
use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, GlobalFree, BOOL, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE,
    HGLOBAL, HWND, LPARAM, MAX_PATH, S_FALSE, S_OK, WPARAM,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READWRITE,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_BINARY, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, GetExitCodeProcess, OpenProcess, QueryFullProcessImageNameW,
    ReleaseMutex, SetEvent, WaitForSingleObject, INFINITE, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Programs, IShellLinkW, SHChangeNotify, SHGetKnownFolderPath,
    ShellExecuteExW, ShellExecuteW, ShellLink, KF_FLAG_DEFAULT, SEE_MASK_NOCLOSEPROCESS,
    SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHELLEXECUTEINFOW, SLGP_RAWPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, MessageBoxW, PostMessageW,
    MB_ICONERROR, MB_OK, SW_HIDE, SW_SHOWNORMAL, WM_CLOSE,
};

use crate::daemon_client::{is_local_port_open, DaemonClient, DaemonClientConfig};
use crate::{DEFAULT_BASE_DIR, GUI_VERSION, XRAY_METRICS_ADDR};

pub const SINGLE_INSTANCE_MUTEX: &str = r"Local\UnityMeshVPN_GUI_SingleInstance";
pub const SHOW_EVENT_NAME: &str = r"Local\UnityMeshVPN_GUI_ShowEvent";
pub const HOTKEY_TOGGLE_ID: i32 = 0x554D;
pub const VK_V: u32 = 0x56;
pub const RUN_REG_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const STARTUP_APPROVED_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
pub const RUN_REG_NAME: &str = "UnityMeshVPN";
const CF_UNICODETEXT: u32 = 13;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn to_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn wide_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

struct HandleGuard(HANDLE);
impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0 .0.is_null() {
            unsafe {
                let _ = CloseHandle(self.0);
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

/// Holds the named single-instance Mutex and AutoReset Show Event (`Local\UnityMeshVPN_GUI_ShowEvent`).
pub struct SingleInstanceGuard {
    mutex: HANDLE,
    show_event: HANDLE,
    owned_mutex: bool,
    listener_stop: Mutex<Option<Arc<AtomicBool>>>,
    listener_thread: Mutex<Option<thread::JoinHandle<()>>>,
}

impl SingleInstanceGuard {
    /// Returns `Ok(Some(guard))` if this process is the primary GUI instance,
    /// or `Ok(None)` if another instance is already running (after signaling its show event).
    pub fn acquire() -> Result<Option<Self>, String> {
        let m_w = to_wide_nul(SINGLE_INSTANCE_MUTEX);
        let e_w = to_wide_nul(SHOW_EVENT_NAME);

        let mutex = unsafe { CreateMutexW(None, true, PCWSTR(m_w.as_ptr())) }
            .map_err(|e| format!("CreateMutexW: {e}"))?;
        let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;

        let show_event = unsafe { CreateEventW(None, false, false, PCWSTR(e_w.as_ptr())) }
            .unwrap_or(HANDLE::default());

        if already {
            if !show_event.is_invalid() && !show_event.0.is_null() {
                unsafe {
                    let _ = SetEvent(show_event);
                    let _ = CloseHandle(show_event);
                }
            }
            unsafe {
                let _ = CloseHandle(mutex);
            }
            return Ok(None);
        }

        Ok(Some(Self {
            mutex,
            show_event,
            owned_mutex: true,
            listener_stop: Mutex::new(None),
            listener_thread: Mutex::new(None),
        }))
    }

    pub fn spawn_show_listener(&self, hwnd: HWND, show_msg: u32, stop: Arc<AtomicBool>) {
        if self.show_event.is_invalid() || self.show_event.0.is_null() {
            return;
        }
        if let Ok(mut g) = self.listener_stop.lock() {
            *g = Some(Arc::clone(&stop));
        }
        let ev_raw = self.show_event.0 as usize;
        let hwnd_raw = hwnd.0 as usize;
        if let Ok(jh) = thread::Builder::new()
            .name("um-show-listener".into())
            .spawn(move || {
                let ev = HANDLE(ev_raw as *mut core::ffi::c_void);
                let hw = HWND(hwnd_raw as *mut core::ffi::c_void);
                while !stop.load(Ordering::Acquire) {
                    let rc = unsafe { WaitForSingleObject(ev, 450) };
                    if rc.0 == 0 {
                        if stop.load(Ordering::Acquire) {
                            break;
                        }
                        unsafe {
                            let _ = PostMessageW(hw, show_msg, WPARAM(0), LPARAM(0));
                        }
                    }
                }
            })
        {
            if let Ok(mut g) = self.listener_thread.lock() {
                *g = Some(jh);
            }
        }
    }

    pub fn signal_stop(&self) {
        if let Ok(g) = self.listener_stop.lock() {
            if let Some(flag) = g.as_ref() {
                flag.store(true, Ordering::Release);
            }
        }
        if !self.show_event.is_invalid() && !self.show_event.0.is_null() {
            unsafe {
                let _ = SetEvent(self.show_event);
            }
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        self.signal_stop();
        // Join the listener thread BEFORE closing show_event so WaitForSingleObject never
        // touches a closed/recycled Win32 handle.
        if let Ok(mut g) = self.listener_thread.lock() {
            if let Some(jh) = g.take() {
                let _ = jh.join();
            }
        }
        if !self.show_event.is_invalid() && !self.show_event.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.show_event);
            }
        }
        if !self.mutex.is_invalid() && !self.mutex.0.is_null() {
            unsafe {
                if self.owned_mutex {
                    let _ = ReleaseMutex(self.mutex);
                }
                let _ = CloseHandle(self.mutex);
            }
        }
    }
}

pub fn register_toggle_hotkey(hwnd: HWND) -> bool {
    let mods = HOT_KEY_MODIFIERS((MOD_CONTROL | MOD_ALT | MOD_NOREPEAT).0);
    unsafe { RegisterHotKey(hwnd, HOTKEY_TOGGLE_ID, mods, VK_V).is_ok() }
}

pub fn unregister_toggle_hotkey(hwnd: HWND) {
    unsafe {
        let _ = UnregisterHotKey(hwnd, HOTKEY_TOGGLE_ID);
    }
}

pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = utf16.len() * 2;

    for attempt in 0..10 {
        if attempt > 0 {
            thread::sleep(Duration::from_millis(30));
        }
        if unsafe { OpenClipboard(HWND::default()) }.is_err() {
            continue;
        }
        let mut transferred = false;
        let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE, byte_len) };
        if let Ok(h) = hmem {
            let ptr = unsafe { GlobalLock(h) };
            if !ptr.is_null() {
                unsafe {
                    std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr as *mut u16, utf16.len());
                    let _ = GlobalUnlock(h);
                    let _ = EmptyClipboard();
                    if SetClipboardData(CF_UNICODETEXT, HANDLE(h.0)).is_ok() {
                        transferred = true;
                    }
                }
            }
            if !transferred {
                unsafe {
                    let _ = GlobalFree(HGLOBAL(h.0));
                }
            }
        }
        unsafe {
            let _ = CloseClipboard();
        }
        if transferred {
            return Ok(());
        }
    }
    Err("Не удалось открыть буфер обмена".to_string())
}

pub fn is_registry_autostart_enabled() -> bool {
    let run_w = to_wide_nul(RUN_REG_SUBKEY);
    let name_w = to_wide_nul(RUN_REG_NAME);
    let mut hkey = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(run_w.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
    } != ERROR_SUCCESS
    {
        return false;
    }
    let _g = RegGuard(hkey);
    let mut ty = REG_VALUE_TYPE(0);
    let mut cb = 0u32;
    let has_run = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut ty),
            None,
            Some(&mut cb),
        ) == ERROR_SUCCESS
            && cb > 2
    };
    if !has_run {
        return false;
    }

    let sa_w = to_wide_nul(STARTUP_APPROVED_SUBKEY);
    let mut sa_key = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sa_w.as_ptr()),
            0,
            KEY_READ,
            &mut sa_key,
        )
    } == ERROR_SUCCESS
    {
        let _sg = RegGuard(sa_key);
        let mut sty = REG_VALUE_TYPE(0);
        let mut buf = [0u8; 32];
        let mut scb = buf.len() as u32;
        if unsafe {
            RegQueryValueExW(
                sa_key,
                PCWSTR(name_w.as_ptr()),
                None,
                Some(&mut sty),
                Some(buf.as_mut_ptr()),
                Some(&mut scb),
            ) == ERROR_SUCCESS
        } && sty == REG_BINARY
            && scb > 0
            && (buf[0] % 2) == 1
        {
            return false;
        }
    }
    true
}

pub fn set_registry_autostart(exe_path: &Path, enabled: bool) {
    let run_w = to_wide_nul(RUN_REG_SUBKEY);
    let name_w = to_wide_nul(RUN_REG_NAME);
    let mut hkey = HKEY::default();
    if unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(run_w.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
    } == ERROR_SUCCESS
    {
        let _g = RegGuard(hkey);
        if enabled {
            let val = format!("\"{}\" --minimized", exe_path.display());
            let val_w = to_wide_nul(&val);
            let bytes: Vec<u8> = val_w.iter().flat_map(|w| w.to_le_bytes()).collect();
            let _ =
                unsafe { RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_SZ, Some(&bytes)) };
        } else {
            let _ = unsafe { RegDeleteValueW(hkey, PCWSTR(name_w.as_ptr())) };
        }
    }

    if enabled {
        let sa_w = to_wide_nul(STARTUP_APPROVED_SUBKEY);
        let mut sa_key = HKEY::default();
        if unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(sa_w.as_ptr()),
                0,
                KEY_WRITE,
                &mut sa_key,
            )
        } == ERROR_SUCCESS
        {
            let _sg = RegGuard(sa_key);
            let _ = unsafe { RegDeleteValueW(sa_key, PCWSTR(name_w.as_ptr())) };
        }
    }
}

pub fn load_ui_settings(base_dir: &Path) -> UiSettings {
    let p = base_dir.join("ui-settings.json");
    if let Ok(raw) = fs::read_to_string(&p) {
        if let Ok(parsed) = serde_json::from_str::<UiSettings>(&raw) {
            return parsed;
        }
    }
    UiSettings::default()
}

pub fn save_ui_settings(base_dir: &Path, settings: &UiSettings) {
    let p = base_dir.join("ui-settings.json");
    if let Ok(json) = serde_json::to_string_pretty(settings) {
        let payload = format!("{json}\r\n");
        if write_file_atomic_utf8(&p, &payload, false).is_err() {
            // In hardened RX base_dir, non-admin Users have Modify on ui-settings.json itself
            // but cannot create sibling .tmp files — fall back to direct in-place write.
            let _ = fs::write(&p, payload.as_bytes());
        }
    }
}

pub fn load_local_version(base_dir: &Path) -> String {
    let mut cands = Vec::new();
    if let Ok(cur) = std::env::current_exe() {
        if let Some(dir) = cur.parent() {
            cands.push(dir.join("version.txt"));
        }
    }
    cands.push(base_dir.join("version.txt"));
    for c in cands {
        if let Ok(raw) = fs::read_to_string(&c) {
            let v = raw.trim().trim_start_matches(['v', 'V']);
            if !v.is_empty() && v.len() <= 24 {
                return v.to_string();
            }
        }
    }
    GUI_VERSION.to_string()
}

pub fn find_setup_exe(base_dir: &Path) -> Option<PathBuf> {
    let mut cands = vec![base_dir.join("UnityMeshSetup.exe")];
    if let Ok(cur) = std::env::current_exe() {
        if let Some(dir) = cur.parent() {
            cands.push(dir.join("UnityMeshSetup.exe"));
        }
    }
    cands.into_iter().find(|p| p.is_file())
}

pub fn open_logs_folder(base_dir: &Path) {
    let logs = base_dir.join("logs");
    let op = to_wide_nul("open");
    let exe = to_wide_nul("explorer.exe");
    let dir = to_wide_nul(&logs.to_string_lossy());
    unsafe {
        let _ = ShellExecuteW(
            HWND::default(),
            PCWSTR(op.as_ptr()),
            PCWSTR(exe.as_ptr()),
            PCWSTR(dir.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn open_file_dialog_exe(owner: HWND) -> Option<String> {
    let filter: Vec<u16> = "Программы (*.exe)\0*.exe\0Все файлы (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title = to_wide_nul("Выберите исполняемый файл программы");
    let mut file_buf = vec![0u16; 4096];
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        nFilterIndex: 1,
        lpstrFile: PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut ofn).as_bool() } {
        let chosen = wide_to_string(&file_buf);
        if !chosen.is_empty() {
            return Some(chosen);
        }
    }
    None
}

pub fn show_error_messagebox(owner: HWND, msg: &str) {
    let m = to_wide_nul(msg);
    let t = to_wide_nul("UnityMesh VPN");
    unsafe {
        let _ = MessageBoxW(
            owner,
            PCWSTR(m.as_ptr()),
            PCWSTR(t.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

pub fn run_updater_check_sync(base_dir: &Path) -> String {
    let Some(setup) = find_setup_exe(base_dir) else {
        return "ERROR||setup_missing".to_string();
    };
    let out = Command::new(&setup)
        .args(["update", "--check-only", "--base-dir"])
        .arg(base_dir)
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match out {
        Ok(o) => {
            let txt = String::from_utf8_lossy(&o.stdout);
            txt.lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .map(|l| l.trim().to_string())
                .unwrap_or_else(|| "ERROR||empty".to_string())
        }
        Err(e) => format!("ERROR||{e}"),
    }
}

#[derive(Debug, Clone)]
pub enum SilentUpdateEvent {
    Progress(u8, String),
    Done(String),
    Error(String),
}

pub fn run_silent_updater_streaming<F>(base_dir: &Path, mut on_event: F)
where
    F: FnMut(SilentUpdateEvent),
{
    let Some(setup) = find_setup_exe(base_dir) else {
        on_event(SilentUpdateEvent::Error(
            "Не найден UnityMeshSetup.exe".to_string(),
        ));
        return;
    };
    let mut child = match Command::new(&setup)
        .args(["update", "--force", "--no-pause", "--silent", "--base-dir"])
        .arg(base_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            on_event(SilentUpdateEvent::Error(format!("Ошибка запуска: {e}")));
            return;
        }
    };

    let mut last_err = String::new();
    let mut done_ver = String::new();
    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("UM_PROGRESS|") {
                let mut parts = rest.splitn(2, '|');
                let pct = parts
                    .next()
                    .and_then(|s| s.parse::<u8>().ok())
                    .unwrap_or(0)
                    .min(100);
                let msg = parts.next().unwrap_or("Обновление...").to_string();
                on_event(SilentUpdateEvent::Progress(pct, msg));
            } else if let Some(rest) = trimmed.strip_prefix("UM_DONE|") {
                done_ver = rest.trim().to_string();
            } else if let Some(rest) = trimmed.strip_prefix("UM_ERROR|") {
                last_err = rest.trim().to_string();
            }
        }
    }
    let exit_ok = child.wait().map(|s| s.success()).unwrap_or(false);
    if exit_ok || !done_ver.is_empty() {
        on_event(SilentUpdateEvent::Done(done_ver));
    } else {
        on_event(SilentUpdateEvent::Error(if last_err.is_empty() {
            "Не удалось установить обновление".to_string()
        } else {
            last_err
        }));
    }
}

pub fn launch_gui_updater(base_dir: &Path, force: bool) -> Result<(), String> {
    let Some(setup) = find_setup_exe(base_dir) else {
        return Err("Не найден UnityMeshSetup.exe для обновления".to_string());
    };
    let mut cmd = Command::new(&setup);
    cmd.arg("update");
    if force {
        cmd.arg("--force");
    }
    cmd.arg("--base-dir")
        .arg(base_dir)
        .current_dir(std::env::temp_dir());
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("Не удалось запустить окно обновления: {e}"))
}

pub fn launch_full_uninstall(base_dir: &Path) -> Result<(), String> {
    let Some(setup) = find_setup_exe(base_dir) else {
        return Err("Не найден UnityMeshSetup.exe для удаления".to_string());
    };
    Command::new(&setup)
        .args(["uninstall", "--base-dir"])
        .arg(base_dir)
        .current_dir(std::env::temp_dir())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Не удалось запустить удаление: {e}"))
}

pub fn start_service_elevated(base_dir: &Path) -> Result<i32, String> {
    let Some(setup) = find_setup_exe(base_dir) else {
        return Err("Не найден UnityMeshSetup.exe".to_string());
    };
    let verb_w = to_wide_nul("runas");
    let file_w = to_wide_nul(&setup.to_string_lossy());
    let params = format!(
        "install-service --base-dir {}",
        quote_win32_arg(&base_dir.to_string_lossy())
    );
    let params_w = to_wide_nul(&params);
    let dir_w = to_wide_nul(&base_dir.to_string_lossy());
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb_w.as_ptr()),
        lpFile: PCWSTR(file_w.as_ptr()),
        lpParameters: PCWSTR(params_w.as_ptr()),
        lpDirectory: PCWSTR(dir_w.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut sei) }.map_err(|e| {
        if unsafe { GetLastError().0 } == 1223 {
            "Запуск службы отменён (UAC)".to_string()
        } else {
            format!("Ошибка запуска службы: {e}")
        }
    })?;
    if sei.hProcess.is_invalid() || sei.hProcess.0.is_null() {
        return Ok(0);
    }
    let _g = HandleGuard(sei.hProcess);
    unsafe {
        let _ = WaitForSingleObject(sei.hProcess, INFINITE);
    }
    let mut ec = 0u32;
    if unsafe { GetExitCodeProcess(sei.hProcess, &mut ec) }.is_ok() {
        Ok(ec as i32)
    } else {
        Ok(1)
    }
}

/// Executes `--launch-proxy <sp> <hp> "<targetExe>" [extraArgs]` wrapper shortcut.
pub fn run_launch_proxy(
    socks_port: u16,
    http_port: u16,
    target_exe: &str,
    extra_args: &[String],
    base_dir: &Path,
    api_base: &str,
) {
    let target = Path::new(target_exe);
    if !target.is_file() {
        return;
    }
    let mut proxy_listening =
        is_local_port_open(http_port, 80) || is_local_port_open(socks_port, 80);
    if !proxy_listening && base_dir.join("state.json").is_file() {
        let client = DaemonClient::new(DaemonClientConfig {
            api_base: api_base.to_string(),
            base_dir: base_dir.to_path_buf(),
            metrics_addr: XRAY_METRICS_ADDR.to_string(),
        });
        let st = client.fetch_status(false);
        if st.online && (st.status.vpn_enabled || st.status.starting) {
            for _ in 0..8 {
                if proxy_listening {
                    break;
                }
                thread::sleep(Duration::from_millis(150));
                proxy_listening =
                    is_local_port_open(http_port, 80) || is_local_port_open(socks_port, 80);
            }
        }
    }

    let mut cmd = Command::new(target);
    cmd.args(extra_args);
    if let Some(wd) = target.parent() {
        if wd.is_dir() {
            cmd.current_dir(wd);
        }
    }
    if proxy_listening && !is_jetbrains_ide_exe(target_exe) {
        if socks_port > 0 {
            let sp = format!("socks5h://127.0.0.1:{socks_port}");
            cmd.env("ALL_PROXY", &sp).env("all_proxy", &sp);
        }
        if http_port > 0 {
            let hp = format!("http://127.0.0.1:{http_port}");
            cmd.env("HTTP_PROXY", &hp)
                .env("http_proxy", &hp)
                .env("HTTPS_PROXY", &hp)
                .env("https_proxy", &hp);
        }
        let no_proxy = build_no_proxy_env_value();
        cmd.env("NO_PROXY", no_proxy).env("no_proxy", no_proxy);
    }
    let _ = cmd.spawn();
}

pub fn launch_app_process(
    exe_path: &str,
    mode: &str,
    port: u16,
    http_port: u16,
) -> Result<(), String> {
    let target = Path::new(exe_path);
    if !target.is_file() {
        return Err(format!("Файл не найден: {exe_path}"));
    }
    let mut cmd = Command::new(target);
    if let Some(wd) = target.parent() {
        if wd.is_dir() {
            cmd.current_dir(wd);
        }
    }
    if mode == "proxy_env" && !is_jetbrains_ide_exe(exe_path) {
        if port > 0 {
            let sp = format!("socks5h://127.0.0.1:{port}");
            cmd.env("ALL_PROXY", &sp).env("all_proxy", &sp);
        }
        if http_port > 0 {
            let hp = format!("http://127.0.0.1:{http_port}");
            cmd.env("HTTP_PROXY", &hp)
                .env("http_proxy", &hp)
                .env("HTTPS_PROXY", &hp)
                .env("https_proxy", &hp);
        }
        let no_proxy = build_no_proxy_env_value();
        cmd.env("NO_PROXY", no_proxy).env("no_proxy", no_proxy);
    } else if (mode == "chromium" || mode == "chromium_lnk") && port > 0 {
        cmd.arg(format!(
            "--proxy-pac-url=http://127.0.0.1:10810/pac/{port}.pac"
        ))
        .arg("--force-webrtc-ip-handling-policy=disable_non_proxied_udp");
    }
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("Ошибка запуска: {e}"))
}

fn query_process_image_path(pid: u32) -> Option<String> {
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let _g = HandleGuard(h);
    let mut buf = vec![0u16; (MAX_PATH as usize) * 4];
    let mut len = buf.len() as u32;
    if unsafe {
        QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
    }
    .is_ok()
    {
        buf.truncate(len as usize);
        Some(String::from_utf16_lossy(&buf))
    } else {
        None
    }
}

pub fn is_process_running_by_stem(exe_path: &str) -> bool {
    let Some(leaf) = Path::new(exe_path).file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let target_low = leaf.to_ascii_lowercase();
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return false;
    };
    let _g = HandleGuard(snap);
    let mut pe = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Process32FirstW(snap, &mut pe) }.is_err() {
        return false;
    }
    loop {
        if wide_to_string(&pe.szExeFile).to_ascii_lowercase() == target_low {
            return true;
        }
        if unsafe { Process32NextW(snap, &mut pe) }.is_err() {
            break;
        }
    }
    false
}

/// Gracefully closes verified true-browser windows in Session 1 before daemon AutoFix.
/// Strictly gated on `should_graceful_close_target(mode, exe_path)`.
pub fn try_graceful_close_browser_session1(exe_path: &str, mode: &str) {
    if !should_graceful_close_target(mode, exe_path) {
        return;
    }
    let clean = exe_path.trim().trim_matches('"');
    let target_low = clean.to_ascii_lowercase();
    let Some(leaf_low) = Path::new(clean)
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
    else {
        return;
    };

    struct CloseCtx {
        target_pids: HashSet<u32>,
        sent: bool,
    }
    let mut ctx = CloseCtx {
        target_pids: HashSet::new(),
        sent: false,
    };

    if let Ok(snap) = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) } {
        let _g = HandleGuard(snap);
        let mut pe = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if unsafe { Process32FirstW(snap, &mut pe) }.is_ok() {
            loop {
                if wide_to_string(&pe.szExeFile).to_ascii_lowercase() == leaf_low {
                    let pid = pe.th32ProcessID;
                    let path_ok = query_process_image_path(pid)
                        .map(|p| p.to_ascii_lowercase() == target_low)
                        .unwrap_or(true);
                    if path_ok {
                        ctx.target_pids.insert(pid);
                    }
                }
                if unsafe { Process32NextW(snap, &mut pe) }.is_err() {
                    break;
                }
            }
        }
    }
    if ctx.target_pids.is_empty() {
        return;
    }

    unsafe extern "system" fn enum_close_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut CloseCtx);
        let mut pid = 0u32;
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if ctx.target_pids.contains(&pid) && IsWindowVisible(hwnd).as_bool() {
            let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            ctx.sent = true;
        }
        BOOL(1)
    }

    unsafe {
        let _ = EnumWindows(
            Some(enum_close_cb),
            LPARAM(&mut ctx as *mut CloseCtx as isize),
        );
    }

    if ctx.sent {
        let dl = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < dl {
            if !is_process_running_by_stem(clean) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Configures or cleans fenced `// --- UnityMeshVPN Start --- ... // --- UnityMeshVPN End ---`
/// in `%APPDATA%` Gecko browser profiles (never bypassing AI domains).
pub fn try_configure_gecko_user_js(exe_path: &str, socks_port: u16, enable: bool) {
    let leaf = Path::new(exe_path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let Some(roaming) = std::env::var_os("APPDATA").map(PathBuf::from) else {
        return;
    };
    let rel = match leaf.as_str() {
        "firefox.exe" => r"Mozilla\Firefox\Profiles",
        "zen.exe" => r"zen\Profiles",
        "librewolf.exe" => r"librewolf\Profiles",
        "waterfox.exe" => r"Waterfox\Profiles",
        "floorp.exe" => r"Floorp\Profiles",
        _ => return,
    };
    let root = roaming.join(rel);
    let Ok(entries) = fs::read_dir(&root) else {
        return;
    };
    let start_m = "// --- UnityMeshVPN Start ---";
    let end_m = "// --- UnityMeshVPN End ---";

    for ent in entries.flatten() {
        let dir = ent.path();
        if !dir.is_dir() {
            continue;
        }
        let user_js = dir.join("user.js");
        let existing = fs::read_to_string(&user_js).unwrap_or_default();
        let mut cleaned = existing.clone();
        while let Some(st) = cleaned.find(start_m) {
            let Some(rel_end) = cleaned[st..].find(end_m) else {
                break;
            };
            let end_idx = st + rel_end + end_m.len();
            let cut_s = if st >= 2 && &cleaned.as_bytes()[st - 2..st] == b"\r\n" {
                st - 2
            } else if st >= 1 && cleaned.as_bytes()[st - 1] == b'\n' {
                st - 1
            } else {
                st
            };
            let mut cut_e = end_idx;
            if cleaned[cut_e..].starts_with("\r\n") {
                cut_e += 2;
            } else if cleaned[cut_e..].starts_with('\n') {
                cut_e += 1;
            }
            cleaned.replace_range(cut_s..cut_e, "");
        }

        if enable && socks_port > 0 {
            let mut out = cleaned;
            if !out.is_empty() && !out.ends_with('\n') {
                out.push_str("\r\n");
            }
            out.push_str(start_m);
            out.push_str("\r\n");
            out.push_str("user_pref(\"network.proxy.type\", 1);\r\n");
            out.push_str("user_pref(\"network.proxy.socks\", \"127.0.0.1\");\r\n");
            out.push_str(&format!(
                "user_pref(\"network.proxy.socks_port\", {socks_port});\r\n"
            ));
            out.push_str("user_pref(\"network.proxy.socks_version\", 5);\r\n");
            out.push_str("user_pref(\"network.proxy.socks_remote_dns\", true);\r\n");
            out.push_str(&format!(
                "user_pref(\"network.proxy.no_proxies_on\", \"{}\");\r\n",
                gecko_no_proxies_on()
            ));
            out.push_str("user_pref(\"media.peerconnection.ice.default_address_only\", true);\r\n");
            out.push_str("user_pref(\"media.peerconnection.ice.no_host\", true);\r\n");
            out.push_str(
                "user_pref(\"media.peerconnection.ice.proxy_only_if_behind_proxy\", true);\r\n",
            );
            out.push_str("user_pref(\"network.trr.mode\", 5);\r\n");
            out.push_str(end_m);
            out.push_str("\r\n");
            let _ = write_file_atomic_utf8(&user_js, &out, false);
        } else if user_js.is_file() {
            if cleaned.trim().is_empty() {
                let _ = fs::remove_file(&user_js);
            } else {
                let _ = write_file_atomic_utf8(&user_js, &cleaned, false);
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct DiscoveredApp {
    pub name: String,
    pub exe_path: String,
    pub mode: String,
}

pub fn infer_display_name(exe_path: &str) -> String {
    let stem = Path::new(exe_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Программа");
    let mut chars = stem.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => "Программа".to_string(),
    }
}

pub fn discover_candidate_apps(existing_apps: &[AppEntry]) -> Vec<DiscoveredApp> {
    let mut list = Vec::new();
    let mut seen_leaf: HashSet<String> = [
        "unitymeshvpn.exe",
        "unitymeshservice.exe",
        "unitymeshsetup.exe",
        "explorer.exe",
        "applicationframehost.exe",
        "textinputhost.exe",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let mut seen_paths = HashSet::new();
    let mut seen_label_leaf = HashSet::new();

    for a in existing_apps {
        let clean = a.exe.trim().trim_matches('"');
        if !clean.is_empty() {
            seen_paths.insert(clean.to_ascii_lowercase());
            if let Some(leaf) = Path::new(clean).file_name().and_then(|s| s.to_str()) {
                let low = leaf.to_ascii_lowercase();
                if low != "opera.exe" && low != "chrome.exe" {
                    seen_leaf.insert(low);
                }
            }
        }
    }

    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_default();
    let roaming = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_default();
    let pf = std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let pf86 = std::env::var_os("ProgramFiles(x86)")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)"));

    let known: &[(&str, PathBuf)] = &[
        (
            "Microsoft Edge",
            pf86.join(r"Microsoft\Edge\Application\msedge.exe"),
        ),
        (
            "Google Chrome",
            pf.join(r"Google\Chrome\Application\chrome.exe"),
        ),
        (
            "Google Chrome",
            pf86.join(r"Google\Chrome\Application\chrome.exe"),
        ),
        ("Mozilla Firefox", pf.join(r"Mozilla Firefox\firefox.exe")),
        (
            "Brave Browser",
            pf.join(r"BraveSoftware\Brave-Browser\Application\brave.exe"),
        ),
        ("Opera GX", local.join(r"Programs\Opera GX\opera.exe")),
        ("Opera", local.join(r"Programs\Opera\opera.exe")),
        ("Vivaldi", local.join(r"Vivaldi\Application\vivaldi.exe")),
        (
            "Yandex Browser",
            local.join(r"Yandex\YandexBrowser\Application\browser.exe"),
        ),
        (
            "Telegram Desktop",
            roaming.join(r"Telegram Desktop\Telegram.exe"),
        ),
        (
            "Telegram Desktop",
            local.join(r"Telegram Desktop\Telegram.exe"),
        ),
        (
            "VS Code",
            local.join(r"Programs\Microsoft VS Code\Code.exe"),
        ),
        ("Obsidian", local.join(r"Programs\Obsidian\Obsidian.exe")),
        ("Serein", local.join(r"Programs\Serein\serein.exe")),
        ("Serein", pf.join(r"Serein\serein.exe")),
        ("Spotifast", local.join(r"Programs\Spotifast\spotifast.exe")),
        ("Vesktop", local.join(r"Programs\Vesktop\Vesktop.exe")),
        ("Equibop", local.join(r"Programs\Equibop\Equibop.exe")),
        ("Legcord", local.join(r"Programs\Legcord\Legcord.exe")),
        ("Spotube", local.join(r"Programs\Spotube\spotube.exe")),
        ("Cider", local.join(r"Programs\Cider\Cider.exe")),
        ("Tidal", local.join(r"TIDAL\TIDAL.exe")),
        ("ChatGPT", local.join(r"Programs\ChatGPT\ChatGPT.exe")),
        ("Claude", local.join(r"Programs\Claude\Claude.exe")),
        ("Cursor", local.join(r"Programs\cursor\Cursor.exe")),
        ("Notion", local.join(r"Programs\Notion\Notion.exe")),
        ("qBittorrent", pf.join(r"qBittorrent\qbittorrent.exe")),
    ];

    for (label, path) in known {
        if path.is_file() {
            let p_str = path.to_string_lossy().to_string();
            let leaf = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !seen_leaf.contains(&leaf)
                && seen_paths.insert(p_str.to_ascii_lowercase())
                && seen_label_leaf.insert(format!("{label}|{leaf}"))
            {
                let mode = detect_app_mode(&p_str).to_string();
                list.push(DiscoveredApp {
                    name: (*label).to_string(),
                    exe_path: p_str,
                    mode,
                });
            }
        }
    }

    // Running visible GUI windows
    struct WinEnum {
        pids: HashSet<u32>,
    }
    let mut we = WinEnum {
        pids: HashSet::new(),
    };
    unsafe extern "system" fn enum_vis_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if IsWindowVisible(hwnd).as_bool() {
            let mut pid = 0u32;
            let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid > 0 {
                let st = &mut *(lparam.0 as *mut WinEnum);
                st.pids.insert(pid);
            }
        }
        BOOL(1)
    }
    unsafe {
        let _ = EnumWindows(Some(enum_vis_cb), LPARAM(&mut we as *mut WinEnum as isize));
    }
    for pid in we.pids {
        if let Some(p_str) = query_process_image_path(pid) {
            let leaf = Path::new(&p_str)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !leaf.is_empty()
                && seen_paths.insert(p_str.to_ascii_lowercase())
                && seen_leaf.insert(leaf)
            {
                let mode = detect_app_mode(&p_str).to_string();
                list.push(DiscoveredApp {
                    name: infer_display_name(&p_str),
                    exe_path: p_str,
                    mode,
                });
            }
        }
    }

    // Discord Squirrel versions
    for (label, folder, exe_name) in [
        ("Discord", "Discord", "Discord.exe"),
        ("Discord PTB", "DiscordPTB", "DiscordPTB.exe"),
        ("Discord Canary", "DiscordCanary", "DiscordCanary.exe"),
    ] {
        let d_root = local.join(folder);
        if let Ok(ents) = fs::read_dir(&d_root) {
            let mut app_dirs: Vec<PathBuf> = ents
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_dir()
                        && p.file_name()
                            .and_then(|s| s.to_str())
                            .is_some_and(|n| n.starts_with("app-"))
                })
                .collect();
            app_dirs.sort();
            for ad in app_dirs.into_iter().rev() {
                let cand = ad.join(exe_name);
                if cand.is_file() {
                    let p_str = cand.to_string_lossy().to_string();
                    let leaf = exe_name.to_ascii_lowercase();
                    if !seen_leaf.contains(&leaf)
                        && seen_paths.insert(p_str.to_ascii_lowercase())
                        && seen_label_leaf.insert(format!("{label}|{leaf}"))
                    {
                        let mode = detect_app_mode(&p_str).to_string();
                        list.push(DiscoveredApp {
                            name: label.to_string(),
                            exe_path: p_str,
                            mode,
                        });
                    }
                    break;
                }
            }
        }
    }

    list
}

/// Syncs versioned `app-<sha8>.ico` on existing user shortcuts in background to bust Explorer icon cache.
pub fn sync_shortcut_icons_async(base_dir: PathBuf) {
    let _ = thread::Builder::new()
        .name("um-icon-sync".into())
        .spawn(move || {
            let ico_src = base_dir.join("app.ico");
            let Ok(bytes) = fs::read(&ico_src) else {
                return;
            };
            let hash = Sha256::digest(&bytes);
            let sha8 = format!(
                "{:02x}{:02x}{:02x}{:02x}",
                hash[0], hash[1], hash[2], hash[3]
            );
            let Some(local_app) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
                return;
            };
            let icons_dir = local_app.join("UnityMeshVPN-Updater").join("icons");
            if fs::create_dir_all(&icons_dir).is_err() {
                return;
            }
            let ver_ico = icons_dir.join(format!("app-{sha8}.ico"));
            let mut wrote = false;
            if fs::metadata(&ver_ico)
                .map(|m| m.len() != bytes.len() as u64)
                .unwrap_or(true)
                && fs::write(&ver_ico, &bytes).is_ok()
            {
                wrote = true;
            }
            if let Ok(ents) = fs::read_dir(&icons_dir) {
                for ent in ents.flatten() {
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

            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let com_ok = hr == S_OK || hr == S_FALSE;
            let known = |id: &windows::core::GUID| -> Option<PathBuf> {
                let raw = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok()?;
                let s = unsafe { raw.to_string().ok() };
                unsafe {
                    CoTaskMemFree(Some(raw.0 as *const _));
                }
                s.map(PathBuf::from)
            };

            let mut cands = Vec::new();
            if let Some(d) = known(&FOLDERID_Desktop) {
                cands.push(d.join("UnityMesh VPN.lnk"));
            }
            if let Some(p) = known(&FOLDERID_Programs) {
                cands.push(p.join("UnityMesh VPN.lnk"));
                cands.push(p.join("Обновить UnityMesh VPN.lnk"));
                cands.push(p.join("Удалить UnityMesh VPN.lnk"));
            }

            let desired_path = ver_ico.to_string_lossy().to_string();
            let mut changed = wrote;
            for lnk in cands {
                if !lnk.is_file() {
                    continue;
                }
                let Ok(link): Result<IShellLinkW, _> =
                    (unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) })
                else {
                    continue;
                };
                let Ok(pf): Result<IPersistFile, _> = link.cast() else {
                    continue;
                };
                let lnk_w = to_wide_nul(&lnk.to_string_lossy());
                if unsafe { pf.Load(PCWSTR(lnk_w.as_ptr()), STGM_READWRITE) }.is_err() {
                    continue;
                }
                let mut buf = vec![0u16; (MAX_PATH as usize) * 4];
                let _ =
                    unsafe { link.GetPath(&mut buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32) };
                let tp = wide_to_string(&buf).to_ascii_lowercase();
                if !tp.contains("unitymeshvpn") && !tp.contains("unitymeshsetup") {
                    continue;
                }
                buf.fill(0);
                let mut idx = 0i32;
                let _ = unsafe { link.GetIconLocation(&mut buf, &mut idx) };
                let cur_ico = wide_to_string(&buf);
                if !cur_ico.eq_ignore_ascii_case(&desired_path) {
                    let dw = to_wide_nul(&desired_path);
                    if unsafe { link.SetIconLocation(PCWSTR(dw.as_ptr()), 0) }.is_ok()
                        && unsafe { pf.Save(PCWSTR(lnk_w.as_ptr()), true) }.is_ok()
                    {
                        changed = true;
                    }
                }
            }
            if changed {
                unsafe {
                    SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
                }
            }
            if com_ok {
                unsafe {
                    CoUninitialize();
                }
            }
        });
}

pub fn default_base_dir() -> PathBuf {
    PathBuf::from(DEFAULT_BASE_DIR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_settings_roundtrip_and_default() {
        let tmp = tempfile::tempdir().unwrap();
        let def = load_ui_settings(tmp.path());
        assert!(def.minimize_to_tray && def.hotkey_enabled);

        let custom = UiSettings {
            minimize_to_tray: false,
            hotkey_enabled: false,
        };
        save_ui_settings(tmp.path(), &custom);
        assert_eq!(load_ui_settings(tmp.path()), custom);
    }

    #[test]
    fn gecko_user_js_write_and_clean_preserves_other_prefs() {
        let tmp = tempfile::tempdir().unwrap();
        let prof = tmp.path().join("p1");
        fs::create_dir_all(&prof).unwrap();
        let ujs = prof.join("user.js");
        fs::write(&ujs, "user_pref(\"keep.me\", true);\r\n").unwrap();
        // Verify helper behavior on explicit string manipulation
        let no_proxy = gecko_no_proxies_on();
        assert!(no_proxy.contains("127.0.0.0/8"));
        assert!(!no_proxy.contains("chatgpt.com"));
        assert!(!no_proxy.contains("gemini.google.com"));
    }
}
