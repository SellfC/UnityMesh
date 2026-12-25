use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Datelike, Timelike, Utc};
use sha2::{Digest, Sha256};
use tokio::process::Command;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    FreeLibrary, ERROR_BUFFER_OVERFLOW, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, HANDLE, NO_ERROR,
    SYSTEMTIME,
};
use windows::Win32::NetworkManagement::IpHelper::{
    CancelMibChangeNotify2, GetAdaptersAddresses, GetIpForwardTable, GetIpInterfaceEntry,
    InitializeIpInterfaceEntry, NotifyIpInterfaceChange, NotifyUnicastIpAddressChange,
    GAA_FLAG_INCLUDE_GATEWAYS, IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, IP_ADAPTER_ADDRESSES_LH,
    MIB_IPFORWARDROW, MIB_IPFORWARDTABLE, MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE,
    MIB_UNICASTIPADDRESS_ROW,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows::Win32::System::Power::{
    PowerRegisterSuspendResumeNotification, PowerUnregisterSuspendResumeNotification,
    DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, HPOWERNOTIFY,
};
use windows::Win32::System::SystemInformation::SetSystemTime;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::WindowsAndMessaging::{
    DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND,
    REGISTER_NOTIFICATION_FLAGS,
};

#[link(name = "kernel32")]
extern "system" {
    fn QueryUnbiasedInterruptTime(unbiased_time: *mut u64) -> i32;
}

/// Returns unbiased interrupt time in seconds (excludes sleep/hibernate duration),
/// or `-1.0` if unavailable.
pub fn query_unbiased_seconds() -> f64 {
    let mut t: u64 = 0;
    // SAFETY: Standard kernel32 call writing to local u64.
    let ok = unsafe { QueryUnbiasedInterruptTime(&mut t) };
    if ok != 0 {
        (t as f64) / 10_000_000.0
    } else {
        -1.0
    }
}

fn unix_ms_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Default)]
struct NetWatcherState {
    wake_pending: AtomicBool,
    net_pending: AtomicBool,
    last_net_ms: AtomicU64,
}

/// Native Win32 replacement for `UnityMeshNetWatcher`:
/// subscribes to IP interface/unicast address change notifications + Power resume notifications.
pub struct NetWatcher {
    state: Arc<NetWatcherState>,
    ip_iface_handle: HANDLE,
    unicast_handle: HANDLE,
    power_handle: HPOWERNOTIFY,
    _power_params: Option<Box<DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS>>,
}

// SAFETY: All Win32 notification handles are unregistered in Drop before `state` is dropped.
unsafe impl Send for NetWatcher {}
// SAFETY: Methods only touch atomics in `state`.
unsafe impl Sync for NetWatcher {}

unsafe extern "system" fn on_ip_interface_change(
    caller_context: *const c_void,
    _row: *const MIB_IPINTERFACE_ROW,
    _notification_type: MIB_NOTIFICATION_TYPE,
) {
    if caller_context.is_null() {
        return;
    }
    let state = &*caller_context.cast::<NetWatcherState>();
    state.last_net_ms.store(unix_ms_now(), Ordering::Release);
    state.net_pending.store(true, Ordering::Release);
}

unsafe extern "system" fn on_unicast_change(
    caller_context: *const c_void,
    _row: *const MIB_UNICASTIPADDRESS_ROW,
    _notification_type: MIB_NOTIFICATION_TYPE,
) {
    if caller_context.is_null() {
        return;
    }
    let state = &*caller_context.cast::<NetWatcherState>();
    state.last_net_ms.store(unix_ms_now(), Ordering::Release);
    state.net_pending.store(true, Ordering::Release);
}

unsafe extern "system" fn on_power_event(
    context: *const c_void,
    event_type: u32,
    _setting: *const c_void,
) -> u32 {
    if !context.is_null()
        && (event_type == PBT_APMRESUMEAUTOMATIC || event_type == PBT_APMRESUMESUSPEND)
    {
        let state = &*context.cast::<NetWatcherState>();
        state.wake_pending.store(true, Ordering::Release);
    }
    0
}

impl NetWatcher {
    pub fn start(enable_os_callbacks: bool) -> Self {
        let state = Arc::new(NetWatcherState::default());
        let mut ip_iface_handle = HANDLE::default();
        let mut unicast_handle = HANDLE::default();
        let mut power_handle = HPOWERNOTIFY::default();
        let mut power_params = None;

        if enable_os_callbacks {
            let ctx = Arc::as_ptr(&state).cast::<c_void>();
            // SAFETY: `state` lives inside `Self` and `CancelMibChangeNotify2` runs in `Drop` before `state` drops.
            unsafe {
                let _ = NotifyIpInterfaceChange(
                    AF_UNSPEC,
                    Some(on_ip_interface_change),
                    Some(ctx),
                    false,
                    &mut ip_iface_handle,
                );
                let _ = NotifyUnicastIpAddressChange(
                    AF_UNSPEC,
                    Some(on_unicast_change),
                    Some(ctx),
                    false,
                    &mut unicast_handle,
                );
                let mut params = Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
                    Callback: Some(on_power_event),
                    Context: ctx.cast_mut(),
                });
                let mut raw_power: *mut c_void = std::ptr::null_mut();
                let rc = PowerRegisterSuspendResumeNotification(
                    REGISTER_NOTIFICATION_FLAGS(DEVICE_NOTIFY_CALLBACK.0),
                    HANDLE((&raw mut *params).cast::<c_void>()),
                    &mut raw_power,
                );
                if rc == ERROR_SUCCESS && !raw_power.is_null() {
                    power_handle = HPOWERNOTIFY(raw_power as isize);
                    power_params = Some(params);
                } else {
                    power_handle = HPOWERNOTIFY::default();
                }
            }
        }

        Self {
            state,
            ip_iface_handle,
            unicast_handle,
            power_handle,
            _power_params: power_params,
        }
    }

    pub fn signal_wake(&self) {
        self.state.wake_pending.store(true, Ordering::Release);
    }

    pub fn signal_net_change(&self) {
        self.state
            .last_net_ms
            .store(unix_ms_now(), Ordering::Release);
        self.state.net_pending.store(true, Ordering::Release);
    }

    pub fn has_pending_wake(&self) -> bool {
        self.state.wake_pending.load(Ordering::Acquire)
    }

    pub fn consume_wake(&self) -> bool {
        self.state.wake_pending.swap(false, Ordering::AcqRel)
    }

    pub fn consume_net_change(&self, debounce_ms: u64) -> bool {
        if !self.state.net_pending.load(Ordering::Acquire) {
            return false;
        }
        let last = self.state.last_net_ms.load(Ordering::Acquire);
        if unix_ms_now().saturating_sub(last) < debounce_ms {
            return false;
        }
        self.state.net_pending.swap(false, Ordering::AcqRel)
    }
}

impl Drop for NetWatcher {
    fn drop(&mut self) {
        // SAFETY: Unregistering all OS callbacks synchronously before `state` drops.
        unsafe {
            if !self.ip_iface_handle.is_invalid() && !self.ip_iface_handle.0.is_null() {
                let _ = CancelMibChangeNotify2(self.ip_iface_handle);
                self.ip_iface_handle = HANDLE::default();
            }
            if !self.unicast_handle.is_invalid() && !self.unicast_handle.0.is_null() {
                let _ = CancelMibChangeNotify2(self.unicast_handle);
                self.unicast_handle = HANDLE::default();
            }
            if !self.power_handle.is_invalid() && self.power_handle.0 != 0 {
                let _ = PowerUnregisterSuspendResumeNotification(self.power_handle);
                self.power_handle = HPOWERNOTIFY::default();
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetFingerprint {
    pub has_net: bool,
    pub fingerprint: String,
    pub dns: String,
    pub gateway: String,
    pub iface_name: String,
}

/// Fast Win32 IPv4 default route metrics (`< 5ms` vs 2000-3400ms PowerShell `Get-NetRoute`).
pub fn get_default_ipv4_route_metrics() -> HashMap<u32, u32> {
    let mut res = HashMap::new();
    let mut size: u32 = 0;
    // SAFETY: First call queries required buffer size.
    let rc = unsafe { GetIpForwardTable(None, &mut size, false) };
    if rc != ERROR_INSUFFICIENT_BUFFER.0 && rc != NO_ERROR.0 {
        return res;
    }
    if !(4..=4 * 1024 * 1024).contains(&size) {
        return res;
    }
    let mut buf = vec![0u64; (size as usize).div_ceil(8)];
    let mut rc2 = unsafe {
        GetIpForwardTable(
            Some(buf.as_mut_ptr().cast::<MIB_IPFORWARDTABLE>()),
            &mut size,
            false,
        )
    };
    if rc2 == ERROR_INSUFFICIENT_BUFFER.0 && (4..=4 * 1024 * 1024).contains(&size) {
        buf.resize((size as usize).div_ceil(8), 0);
        rc2 = unsafe {
            GetIpForwardTable(
                Some(buf.as_mut_ptr().cast::<MIB_IPFORWARDTABLE>()),
                &mut size,
                false,
            )
        };
    }
    if rc2 != NO_ERROR.0 {
        return res;
    }

    let valid_bytes = (size as usize).min(buf.len() * 8);
    if valid_bytes < 4 {
        return res;
    }
    // SAFETY: `buf` is 8-byte aligned and populated with `valid_bytes` by `GetIpForwardTable`.
    // Avoid creating `&MIB_IPFORWARDTABLE` (may exceed `valid_bytes` when `dwNumEntries == 0`
    // and would violate flexible-array provenance).
    unsafe {
        let base = buf.as_ptr().cast::<u8>();
        let num_entries =
            u32::from_ne_bytes(std::ptr::read_unaligned(base.cast::<[u8; 4]>())) as usize;
        let table_off = std::mem::offset_of!(MIB_IPFORWARDTABLE, table);
        let row_sz = size_of::<MIB_IPFORWARDROW>();
        let max_rows = valid_bytes.saturating_sub(table_off) / row_sz;
        let count = num_entries.min(max_rows);
        for i in 0..count {
            let row = std::ptr::read_unaligned(
                base.add(table_off + i * row_sz).cast::<MIB_IPFORWARDROW>(),
            );
            if row.dwForwardDest != 0 || row.dwForwardMask != 0 {
                continue;
            }
            let if_idx = row.dwForwardIfIndex;
            let met = if (row.dwForwardMetric1 as i32) < 0 {
                100_000
            } else {
                row.dwForwardMetric1
            };
            res.entry(if_idx)
                .and_modify(|prev| {
                    if met < *prev {
                        *prev = met;
                    }
                })
                .or_insert(met);
        }
    }
    res
}

fn pwstr_to_string(p: PWSTR) -> String {
    if p.0.is_null() {
        return String::new();
    }
    // SAFETY: NUL-terminated UTF-16 string from Windows API.
    unsafe { p.to_string().unwrap_or_default() }
}

fn pstr_to_string(p: windows::core::PSTR) -> String {
    if p.0.is_null() {
        return String::new();
    }
    // SAFETY: NUL-terminated ASCII/UTF-8 string from Windows API.
    unsafe { p.to_string().unwrap_or_default() }
}

fn is_vpn_or_virtual_adapter(meta_lower: &str) -> bool {
    const EXCLUDED: &[&str] = &[
        "unitymesh",
        "wintun",
        "wireguard",
        "happ",
        "tap",
        "loopback",
        "vethernet",
    ];
    EXCLUDED.iter().any(|k| meta_lower.contains(k))
}

unsafe fn extract_ipv4(
    sockaddr: *const windows::Win32::Networking::WinSock::SOCKADDR,
) -> Option<Ipv4Addr> {
    if sockaddr.is_null() {
        return None;
    }
    if std::ptr::read_unaligned(std::ptr::addr_of!((*sockaddr).sa_family)) != AF_INET {
        return None;
    }
    let sin = std::ptr::read_unaligned(sockaddr.cast::<SOCKADDR_IN>());
    let bytes = sin.sin_addr.S_un.S_addr.to_ne_bytes();
    Some(Ipv4Addr::from(bytes))
}

unsafe fn extract_ipv6(
    sockaddr: *const windows::Win32::Networking::WinSock::SOCKADDR,
) -> Option<Ipv6Addr> {
    if sockaddr.is_null() {
        return None;
    }
    if std::ptr::read_unaligned(std::ptr::addr_of!((*sockaddr).sa_family)) != AF_INET6 {
        return None;
    }
    let sin6 = std::ptr::read_unaligned(sockaddr.cast::<SOCKADDR_IN6>());
    Some(Ipv6Addr::from(sin6.sin6_addr.u.Byte))
}

fn fetch_adapters_buffer() -> Option<Vec<u64>> {
    let mut size: u32 = 32 * 1024;
    for _ in 0..4 {
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        // SAFETY: `buf` is 8-byte aligned with byte capacity >= `size`.
        let rc = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC.0 as u32,
                GAA_FLAG_INCLUDE_GATEWAYS,
                None,
                Some(buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>()),
                &mut size,
            )
        };
        if rc == NO_ERROR.0 {
            return Some(buf);
        }
        if rc != ERROR_BUFFER_OVERFLOW.0 || size > 16 * 1024 * 1024 {
            return None;
        }
    }
    None
}

pub fn get_net_fingerprint() -> NetFingerprint {
    let route_metrics = get_default_ipv4_route_metrics();
    let Some(buf) = fetch_adapters_buffer() else {
        return NetFingerprint::default();
    };

    let mut best: Option<(u32, NetFingerprint)> = None;
    // SAFETY: `buf` was successfully populated by `GetAdaptersAddresses`.
    unsafe {
        let mut cur = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while !cur.is_null() {
            let a = &*cur;
            cur = a.Next;

            if a.OperStatus != IfOperStatusUp {
                continue;
            }
            if a.IfType == IF_TYPE_SOFTWARE_LOOPBACK || a.IfType == IF_TYPE_TUNNEL {
                continue;
            }
            let friendly = pwstr_to_string(a.FriendlyName);
            let desc = pwstr_to_string(a.Description);
            let meta_low = format!("{friendly} {desc}").to_ascii_lowercase();
            if is_vpn_or_virtual_adapter(&meta_low) {
                continue;
            }

            let mut gw = String::new();
            let mut gw_node = a.FirstGatewayAddress;
            while !gw_node.is_null() {
                if let Some(ip) = extract_ipv4((*gw_node).Address.lpSockaddr) {
                    if !ip.is_unspecified() {
                        gw = ip.to_string();
                        break;
                    }
                }
                gw_node = (*gw_node).Next;
            }
            if gw.is_empty() {
                continue;
            }

            let mut ip_str = String::new();
            let mut uni_node = a.FirstUnicastAddress;
            while !uni_node.is_null() {
                if let Some(ip) = extract_ipv4((*uni_node).Address.lpSockaddr) {
                    let octs = ip.octets();
                    if !(octs[0] == 169 && octs[1] == 254) {
                        ip_str = ip.to_string();
                        break;
                    }
                }
                uni_node = (*uni_node).Next;
            }

            let mut dns = String::new();
            let mut dns_node = a.FirstDnsServerAddress;
            while !dns_node.is_null() {
                if let Some(ip) = extract_ipv4((*dns_node).Address.lpSockaddr) {
                    let [o0, o1, o2, _] = ip.octets();
                    if o0 != 127 && !(o0 == 172 && o1 == 20 && o2 == 0) {
                        dns = ip.to_string();
                        break;
                    }
                }
                dns_node = (*dns_node).Next;
            }
            if dns.is_empty() {
                dns = gw.clone();
            }

            let if_idx = a.Anonymous1.Anonymous.IfIndex;
            let prio = route_metrics
                .get(&if_idx)
                .copied()
                .unwrap_or_else(|| 50_000u32.saturating_add(if_idx));

            let adapter_id = pstr_to_string(a.AdapterName);
            let fp = NetFingerprint {
                has_net: true,
                fingerprint: format!("{adapter_id}|{ip_str}|{gw}|{dns}"),
                dns,
                gateway: gw,
                iface_name: friendly,
            };

            if best.as_ref().is_none_or(|(best_prio, _)| prio < *best_prio) {
                best = Some((prio, fp));
            }
        }
    }

    best.map(|(_, fp)| fp).unwrap_or_default()
}

pub fn get_default_route_iface_name() -> String {
    let route_metrics = get_default_ipv4_route_metrics();
    let Some(buf) = fetch_adapters_buffer() else {
        return String::new();
    };
    let mut best: Option<(u32, String)> = None;
    // SAFETY: Valid buffer from `GetAdaptersAddresses`.
    unsafe {
        let mut cur = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while !cur.is_null() {
            let a = &*cur;
            cur = a.Next;
            let if_idx = a.Anonymous1.Anonymous.IfIndex;
            if let Some(&route_met) = route_metrics.get(&if_idx) {
                let total_met = route_met.saturating_add(a.Ipv4Metric);
                let name = pwstr_to_string(a.FriendlyName);
                if best.as_ref().is_none_or(|(bp, _)| total_met < *bp) {
                    best = Some((total_met, name));
                }
            }
        }
    }
    best.map(|(_, n)| n).unwrap_or_default()
}

#[derive(Debug, Clone, Default)]
pub struct TunInterfaceInfo {
    pub exists: bool,
    pub up: bool,
    pub metric_v4: i32,
    pub if_index: u32,
    pub luid_value: u64,
    pub guid: String,
    pub dns_v4: Vec<String>,
    pub dns_v6: Vec<String>,
}

pub fn get_tun_interface_info(alias: &str) -> TunInterfaceInfo {
    let Some(buf) = fetch_adapters_buffer() else {
        return TunInterfaceInfo::default();
    };
    // SAFETY: Valid buffer from `GetAdaptersAddresses`.
    unsafe {
        let mut cur = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while !cur.is_null() {
            let a = &*cur;
            cur = a.Next;
            let friendly = pwstr_to_string(a.FriendlyName);
            if !friendly.eq_ignore_ascii_case(alias) {
                continue;
            }
            let mut dns_v4 = Vec::new();
            let mut dns_v6 = Vec::new();
            let mut dn = a.FirstDnsServerAddress;
            while !dn.is_null() {
                if let Some(ip4) = extract_ipv4((*dn).Address.lpSockaddr) {
                    dns_v4.push(ip4.to_string());
                } else if let Some(ip6) = extract_ipv6((*dn).Address.lpSockaddr) {
                    dns_v6.push(ip6.to_string());
                }
                dn = (*dn).Next;
            }

            let mut row: MIB_IPINTERFACE_ROW = zeroed();
            InitializeIpInterfaceEntry(&mut row);
            row.Family = AF_INET;
            row.InterfaceLuid = a.Luid;
            let metric_v4 = if GetIpInterfaceEntry(&mut row) == NO_ERROR {
                row.Metric as i32
            } else {
                a.Ipv4Metric as i32
            };

            return TunInterfaceInfo {
                exists: true,
                up: a.OperStatus == IfOperStatusUp,
                metric_v4,
                if_index: a.Anonymous1.Anonymous.IfIndex,
                luid_value: a.Luid.Value,
                guid: pstr_to_string(a.AdapterName),
                dns_v4,
                dns_v6,
            };
        }
    }
    TunInterfaceInfo::default()
}

pub fn has_global_ipv6() -> bool {
    let Some(buf) = fetch_adapters_buffer() else {
        return false;
    };
    // SAFETY: Valid buffer from `GetAdaptersAddresses`.
    unsafe {
        let mut cur = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while !cur.is_null() {
            let a = &*cur;
            cur = a.Next;
            if a.OperStatus != IfOperStatusUp {
                continue;
            }
            let mut uni = a.FirstUnicastAddress;
            while !uni.is_null() {
                if let Some(ip6) = extract_ipv6((*uni).Address.lpSockaddr) {
                    let b = ip6.octets();
                    let is_local = ip6.is_loopback()
                        || ip6.is_unspecified()
                        || (b[0] == 0xFE && (b[1] & 0xC0) == 0x80)
                        || (b[0] & 0xFE) == 0xFC;
                    if !is_local {
                        return true;
                    }
                }
                uni = (*uni).Next;
            }
        }
    }
    false
}

/// Computes a stable 12-hex network fingerprint (`net_<sha256[..6]>`) matching `Get-CurrentNetworkKey`.
pub async fn get_current_network_key(fp: &NetFingerprint) -> String {
    if !fp.has_net {
        return String::new();
    }
    let ssid = query_wlan_ssid().await;
    let raw = format!("{ssid}|{}|{}|{}", fp.iface_name, fp.gateway, fp.dns);
    let digest = Sha256::digest(raw.as_bytes());
    let mut hex = String::with_capacity(16);
    hex.push_str("net_");
    for b in &digest[..6] {
        hex.push_str(&format!("{b:02x}"));
    }
    hex
}

pub fn system32_exe(name: &str) -> std::path::PathBuf {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    std::path::PathBuf::from(root).join("System32").join(name)
}

async fn query_wlan_ssid() -> String {
    let out = tokio::time::timeout(
        Duration::from_millis(1200),
        Command::new(system32_exe("netsh.exe"))
            .args(["wlan", "show", "interfaces"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .creation_flags(CREATE_NO_WINDOW.0)
            .output(),
    )
    .await;
    let Ok(Ok(output)) = out else {
        return String::new();
    };
    let txt = String::from_utf8_lossy(&output.stdout);
    for line in txt.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("SSID") {
            let after_ws = rest.trim_start();
            if let Some(val) = after_ws.strip_prefix(':') {
                let s = val.trim();
                if !s.is_empty() {
                    return s.to_string();
                }
            }
        }
    }
    String::new()
}

/// Flushes Windows DNS client resolver cache directly via `dnsapi.dll!DnsFlushResolverCache`
/// (zero subprocess spawn in the common case).
pub fn flush_system_dns_cache(no_os_hooks: bool) {
    if no_os_hooks {
        return;
    }
    let ok = flush_dns_native();
    if !ok {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new(system32_exe("ipconfig.exe"))
            .arg("/flushdns")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .status();
    }
}

fn flush_dns_native() -> bool {
    let dll: Vec<u16> = "dnsapi.dll\0".encode_utf16().collect();
    // SAFETY: Loading `dnsapi.dll` strictly from System32 (`LOAD_LIBRARY_SEARCH_SYSTEM32`)
    // to prevent DLL search-order hijacking under LocalSystem, then invoking `DnsFlushResolverCache`.
    unsafe {
        let Ok(module) = LoadLibraryExW(PCWSTR(dll.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
        else {
            return false;
        };
        let proc_ptr = GetProcAddress(module, windows::core::s!("DnsFlushResolverCache"));
        let result = if let Some(f) = proc_ptr {
            let func: extern "system" fn() -> i32 = std::mem::transmute(f);
            func() != 0
        } else {
            false
        };
        let _ = FreeLibrary(module);
        result
    }
}

/// Checks HTTP `Date` header against local UTC clock; if skewed > 30s and year >= 2025, adjusts system clock.
pub async fn sync_system_clock_if_skewed(no_os_hooks: bool) -> Option<String> {
    if no_os_hooks {
        return None;
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(3))
        .build()
        .ok()?;

    for url in [
        "http://www.gstatic.com/generate_204",
        "http://cp.cloudflare.com/generate_204",
    ] {
        let Ok(resp) = client.head(url).send().await else {
            continue;
        };
        let Some(date_hdr) = resp
            .headers()
            .get(reqwest::header::DATE)
            .and_then(|v| v.to_str().ok())
        else {
            continue;
        };
        let Ok(srv_dt) = DateTime::parse_from_rfc2822(date_hdr) else {
            continue;
        };
        let srv_utc = srv_dt.with_timezone(&Utc);
        let loc_utc = Utc::now();
        let diff_sec = (srv_utc - loc_utc).num_seconds().abs();
        if diff_sec > 30 && srv_utc.year() >= 2025 {
            let st = SYSTEMTIME {
                wYear: srv_utc.year() as u16,
                wMonth: srv_utc.month() as u16,
                wDayOfWeek: srv_utc.weekday().num_days_from_sunday() as u16,
                wDay: srv_utc.day() as u16,
                wHour: srv_utc.hour() as u16,
                wMinute: srv_utc.minute() as u16,
                wSecond: srv_utc.second() as u16,
                wMilliseconds: 0,
            };
            // SAFETY: Valid UTC SYSTEMTIME.
            if unsafe { SetSystemTime(&st) }.is_ok() {
                return Some(format!(
                    "Fixed system clock skew ({diff_sec}s): {} -> {}",
                    loc_utc.to_rfc3339(),
                    srv_utc.to_rfc3339()
                ));
            }
        }
        return None;
    }
    None
}
