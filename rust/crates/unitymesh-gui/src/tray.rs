use std::mem::size_of;

use unitymesh_core::models::SubscriptionView;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    PostMessageW, SetForegroundWindow, SetMenuDefaultItem, TrackPopupMenuEx, HICON, ICONINFO,
    MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, TPM_RIGHTBUTTON, WM_NULL,
};

use crate::daemon_client::GuiStatus;

pub const IDM_TRAY_OPEN: usize = 3001;
pub const IDM_TRAY_TOGGLE: usize = 3002;
pub const IDM_TRAY_RECONNECT: usize = 3003;
pub const IDM_TRAY_PROFILE_AUTO: usize = 3004;
pub const IDM_TRAY_RESELECT: usize = 3005;
pub const IDM_TRAY_MANAGE_SUBS: usize = 3006;
pub const IDM_TRAY_FULL_VPN: usize = 3007;
pub const IDM_TRAY_BYPASS_RU: usize = 3008;
pub const IDM_TRAY_UPDATE: usize = 3009;
pub const IDM_TRAY_EXIT: usize = 3010;
pub const IDM_TRAY_SUB_BASE: usize = 3100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayVisualState {
    On,
    Warn,
    Off,
}

fn to_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn copy_wide_fixed(src: &str, dst: &mut [u16]) {
    dst.fill(0);
    if dst.is_empty() {
        return;
    }
    let max_units = dst.len() - 1;
    for (i, u) in src.encode_utf16().take(max_units).enumerate() {
        dst[i] = u;
    }
}

/// Software anti-aliased 32x32 hex-mesh shield HICON generator (zero GDI+ dependency).
pub fn create_hex_mesh_hicon(state: TrayVisualState) -> Option<HICON> {
    let (accent, bright, frame, show_halo): ([f32; 3], [f32; 3], [f32; 3], bool) = match state {
        TrayVisualState::On => (
            [124.0, 158.0, 137.0],
            [168.0, 196.0, 178.0],
            [222.0, 218.0, 210.0],
            true,
        ),
        TrayVisualState::Warn => (
            [194.0, 166.0, 121.0],
            [224.0, 200.0, 158.0],
            [222.0, 218.0, 210.0],
            true,
        ),
        TrayVisualState::Off => (
            [108.0, 114.0, 122.0],
            [132.0, 138.0, 146.0],
            [148.0, 154.0, 162.0],
            false,
        ),
    };

    const S: usize = 32;
    const SS: usize = 2; // 2x2 supersampling
    let mut bgra = vec![0u8; S * S * 4];

    let hex_pts = [
        (15.5_f32, 5.5_f32),
        (24.2, 10.5),
        (24.2, 20.5),
        (15.5, 25.5),
        (6.8, 20.5),
        (6.8, 10.5),
    ];
    let center = (15.5_f32, 15.5_f32);

    let blend = |dst: &mut [f32; 4], rgb: [f32; 3], alpha: f32| {
        let a = alpha.clamp(0.0, 1.0);
        if a <= 0.0 {
            return;
        }
        let inv = 1.0 - a;
        let out_a = a + dst[3] * inv;
        if out_a > 1e-5 {
            dst[0] = (rgb[0] * a + dst[0] * dst[3] * inv) / out_a;
            dst[1] = (rgb[1] * a + dst[1] * dst[3] * inv) / out_a;
            dst[2] = (rgb[2] * a + dst[2] * dst[3] * inv) / out_a;
            dst[3] = out_a;
        }
    };

    let dist_seg = |px: f32, py: f32, a: (f32, f32), b: (f32, f32)| -> f32 {
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let l2 = dx * dx + dy * dy;
        let t = if l2 > 1e-6 {
            (((px - a.0) * dx + (py - a.1) * dy) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let cx = a.0 + dx * t;
        let cy = a.1 + dy * t;
        ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
    };

    let sd_rounded_box = |px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32| -> f32 {
        let qx = (px - cx).abs() - (hx - r);
        let qy = (py - cy).abs() - (hy - r);
        let out = qx.max(0.0).hypot(qy.max(0.0));
        let ins = qx.max(qy).min(0.0);
        out + ins - r
    };

    for y in 0..S {
        for x in 0..S {
            let mut acc = [0.0_f32; 4];
            for sy in 0..SS {
                for sx in 0..SS {
                    let px = x as f32 + (sx as f32 + 0.5) / SS as f32;
                    let py = y as f32 + (sy as f32 + 0.5) / SS as f32;
                    let mut col = [0.0_f32; 4];

                    // Squircle background + 1.1px rim
                    let d_box = sd_rounded_box(px, py, 15.5, 15.5, 14.5, 14.5, 6.8);
                    let bg_a = (0.5 - d_box).clamp(0.0, 1.0);
                    blend(&mut col, [24.0, 26.0, 29.0], bg_a);
                    let bd_a = (0.65 - d_box.abs()).clamp(0.0, 1.0);
                    blend(&mut col, [52.0, 58.0, 67.0], bd_a);

                    // Hexagon outline + left & bottom spokes
                    let mut min_frame_d = 100.0_f32;
                    for i in 0..6 {
                        min_frame_d =
                            min_frame_d.min(dist_seg(px, py, hex_pts[i], hex_pts[(i + 1) % 6]));
                    }
                    min_frame_d = min_frame_d.min(dist_seg(px, py, hex_pts[5], center));
                    min_frame_d = min_frame_d.min(dist_seg(px, py, hex_pts[3], center));
                    let f_stroke = (1.15 - min_frame_d).clamp(0.0, 1.0);
                    blend(&mut col, frame, f_stroke);

                    // Outer 5 vertices (skip top-right which is highlighted)
                    for &idx in &[0usize, 2, 3, 4, 5] {
                        let d = (px - hex_pts[idx].0).hypot(py - hex_pts[idx].1);
                        let da = (1.65 - d).clamp(0.0, 1.0);
                        blend(&mut col, frame, da);
                    }

                    // Active spoke (center -> top-right)
                    let d_act = dist_seg(px, py, center, hex_pts[1]);
                    blend(&mut col, accent, (1.45 - d_act).clamp(0.0, 1.0));

                    // Soft halo on top-right node
                    if show_halo {
                        let dh = (px - hex_pts[1].0).hypot(py - hex_pts[1].1);
                        if dh < 4.4 {
                            let ha = (1.0 - dh / 4.4).clamp(0.0, 1.0) * 0.34;
                            blend(&mut col, accent, ha);
                        }
                    }

                    // Center dot + bright top-right node
                    let dc = (px - center.0).hypot(py - center.1);
                    blend(&mut col, accent, (2.15 - dc).clamp(0.0, 1.0));
                    let dt = (px - hex_pts[1].0).hypot(py - hex_pts[1].1);
                    blend(&mut col, bright, (2.55 - dt).clamp(0.0, 1.0));

                    acc[0] += col[0] * col[3];
                    acc[1] += col[1] * col[3];
                    acc[2] += col[2] * col[3];
                    acc[3] += col[3];
                }
            }
            let n = (SS * SS) as f32;
            let a = (acc[3] / n).clamp(0.0, 1.0);
            let idx = (y * S + x) * 4;
            if a > 1e-4 {
                let r = (acc[0] / acc[3]).clamp(0.0, 255.0);
                let g = (acc[1] / acc[3]).clamp(0.0, 255.0);
                let b = (acc[2] / acc[3]).clamp(0.0, 255.0);
                // Premultiplied BGRA for 32-bit alpha HICON
                bgra[idx] = (b * a).round() as u8;
                bgra[idx + 1] = (g * a).round() as u8;
                bgra[idx + 2] = (r * a).round() as u8;
                bgra[idx + 3] = (a * 255.0).round() as u8;
            }
        }
    }

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: S as i32,
            biHeight: -(S as i32), // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    unsafe {
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let hbm_color: HBITMAP =
            CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(hbm_color);
            return None;
        }
        std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits as *mut u8, bgra.len());
        let mask_bytes = [0u8; (S * S) / 8];
        let hbm_mask: HBITMAP = CreateBitmap(
            S as i32,
            S as i32,
            1,
            1,
            Some(mask_bytes.as_ptr() as *const core::ffi::c_void),
        );
        let ii = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let icon = CreateIconIndirect(&ii).ok();
        let _ = DeleteObject(hbm_color);
        if !hbm_mask.is_invalid() {
            let _ = DeleteObject(hbm_mask);
        }
        icon
    }
}

pub struct TrayIcon {
    hwnd: HWND,
    callback_msg: u32,
    ico_on: HICON,
    ico_warn: HICON,
    ico_off: HICON,
    added: bool,
    last_state: Option<TrayVisualState>,
    last_tooltip: String,
}

impl TrayIcon {
    pub fn new(hwnd: HWND, callback_msg: u32) -> Option<Self> {
        let ico_on = create_hex_mesh_hicon(TrayVisualState::On)?;
        let ico_warn = create_hex_mesh_hicon(TrayVisualState::Warn)?;
        let ico_off = create_hex_mesh_hicon(TrayVisualState::Off)?;

        let mut nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: callback_msg,
            hIcon: ico_warn,
            ..Default::default()
        };
        copy_wide_fixed("UnityMesh VPN", &mut nid.szTip);

        let added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() };
        Some(Self {
            hwnd,
            callback_msg,
            ico_on,
            ico_warn,
            ico_off,
            added,
            last_state: Some(TrayVisualState::Warn),
            last_tooltip: "UnityMesh VPN".to_string(),
        })
    }

    pub fn update(&mut self, state: TrayVisualState, tooltip: &str) {
        if !self.added {
            return;
        }
        let clipped: String = tooltip.chars().take(63).collect();
        if self.last_state == Some(state) && self.last_tooltip == clipped {
            return;
        }
        self.last_state = Some(state);
        self.last_tooltip = clipped.clone();

        let hicon = match state {
            TrayVisualState::On => self.ico_on,
            TrayVisualState::Warn => self.ico_warn,
            TrayVisualState::Off => self.ico_off,
        };
        let mut nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: self.callback_msg,
            hIcon: hicon,
            ..Default::default()
        };
        copy_wide_fixed(&clipped, &mut nid.szTip);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn show_balloon(&self, title: &str, msg: &str) {
        if !self.added {
            return;
        }
        let mut nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_INFO,
            dwInfoFlags: NIIF_INFO,
            ..Default::default()
        };
        copy_wide_fixed(title, &mut nid.szInfoTitle);
        copy_wide_fixed(msg, &mut nid.szInfo);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn show_context_menu(
        &self,
        status: &GuiStatus,
        subs: &[SubscriptionView],
        hotkey_enabled: bool,
        action_in_flight: bool,
    ) {
        show_tray_context_menu(self.hwnd, status, subs, hotkey_enabled, action_in_flight);
    }

    pub fn remove(&mut self) {
        if self.added {
            let nid = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                ..Default::default()
            };
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            self.added = false;
        }
    }
}

pub fn show_tray_context_menu(
    hwnd: HWND,
    status: &GuiStatus,
    subs: &[SubscriptionView],
    hotkey_enabled: bool,
    action_in_flight: bool,
) {
    let Ok(hmenu) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let Ok(hsub) = (unsafe { CreatePopupMenu() }) else {
        unsafe {
            let _ = DestroyMenu(hmenu);
        }
        return;
    };

    let online = status.online && !status.status.starting && !action_in_flight;
    let hk = if hotkey_enabled { " (Ctrl+Alt+V)" } else { "" };

    let append = |m, flags, id: usize, text: &str| {
        let w = to_wide_nul(text);
        unsafe {
            let _ = AppendMenuW(m, flags, id, PCWSTR(w.as_ptr()));
        }
    };

    append(hmenu, MF_STRING, IDM_TRAY_OPEN, "Открыть UnityMesh VPN");
    unsafe {
        let _ = SetMenuDefaultItem(hmenu, IDM_TRAY_OPEN as u32, 0);
    }

    let toggle_label = if !status.online {
        "Служба не запущена".to_string()
    } else if status.status.starting || action_in_flight {
        "Подключаемся...".to_string()
    } else if status.status.vpn_enabled {
        format!("Выключить VPN{hk}")
    } else {
        format!("Включить VPN{hk}")
    };
    let en_flag = if online {
        MF_STRING
    } else {
        MF_STRING | MF_GRAYED
    };
    append(hmenu, en_flag, IDM_TRAY_TOGGLE, &toggle_label);
    append(hmenu, en_flag, IDM_TRAY_RECONNECT, "Переподключить");

    // Profile submenu
    let cur_pref = if status.status.preferred_profile.is_empty() {
        "auto"
    } else {
        status.status.preferred_profile.as_str()
    };
    let auto_chk = if cur_pref == "auto" {
        MF_CHECKED
    } else {
        MF_UNCHECKED
    };
    append(
        hsub,
        MF_STRING | auto_chk,
        IDM_TRAY_PROFILE_AUTO,
        "Авто (все подписки)",
    );
    let resel_flag = if online && status.status.vpn_enabled && status.status.total_nodes > 1 {
        MF_STRING
    } else {
        MF_STRING | MF_GRAYED
    };
    append(
        hsub,
        resel_flag,
        IDM_TRAY_RESELECT,
        "Подобрать другой быстрый сервер",
    );

    if !subs.is_empty() {
        unsafe {
            let _ = AppendMenuW(hsub, MF_SEPARATOR, 0, PCWSTR::null());
        }
        for (i, s) in subs.iter().enumerate().take(24) {
            if s.nodes.is_empty() {
                continue;
            }
            let auto_id = format!("sub_auto_{}", s.id);
            let chk = if cur_pref == auto_id {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
            let name = if s.name.trim().is_empty() {
                "Подписка"
            } else {
                s.name.trim()
            };
            append(
                hsub,
                MF_STRING | chk,
                IDM_TRAY_SUB_BASE + i,
                &format!("Подписка: {name}"),
            );
        }
    }
    unsafe {
        let _ = AppendMenuW(hsub, MF_SEPARATOR, 0, PCWSTR::null());
    }
    append(
        hsub,
        MF_STRING,
        IDM_TRAY_MANAGE_SUBS,
        "Подписки и серверы...",
    );

    let sub_flag = if online {
        MF_POPUP
    } else {
        MF_POPUP | MF_GRAYED
    };
    let ch_title = to_wide_nul("Подписка / сервер");
    unsafe {
        let _ = AppendMenuW(hmenu, sub_flag, hsub.0 as usize, PCWSTR(ch_title.as_ptr()));
    }

    let full_chk = if status.status.full_vpn {
        MF_CHECKED
    } else {
        MF_UNCHECKED
    };
    append(
        hmenu,
        en_flag | full_chk,
        IDM_TRAY_FULL_VPN,
        "Полный VPN (все приложения)",
    );
    let ru_chk = if status.status.bypass_ru {
        MF_CHECKED
    } else {
        MF_UNCHECKED
    };
    append(
        hmenu,
        en_flag | ru_chk,
        IDM_TRAY_BYPASS_RU,
        "Сайты РФ напрямую",
    );
    unsafe {
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
    }
    append(hmenu, MF_STRING, IDM_TRAY_UPDATE, "Обновить UnityMesh VPN");
    append(hmenu, MF_STRING, IDM_TRAY_EXIT, "Выключить VPN и выйти");

    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenuEx(
            hmenu,
            (TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON).0,
            pt.x,
            pt.y,
            hwnd,
            None,
        );
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(hmenu);
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        self.remove();
        unsafe {
            if !self.ico_on.is_invalid() {
                let _ = DestroyIcon(self.ico_on);
            }
            if !self.ico_warn.is_invalid() {
                let _ = DestroyIcon(self.ico_warn);
            }
            if !self.ico_off.is_invalid() {
                let _ = DestroyIcon(self.ico_off);
            }
        }
    }
}

/// Computes the exact tray visual state & tooltip (`<= 63` chars) matching `MainWindow.ApplyStatus`.
pub fn compute_tray_presentation(
    status: &GuiStatus,
    action_in_flight: bool,
) -> (TrayVisualState, String) {
    if !status.online {
        return (
            TrayVisualState::Warn,
            "UnityMesh VPN \u{2014} Служба не запущена".to_string(),
        );
    }
    if action_in_flight || status.status.starting {
        return (
            TrayVisualState::Warn,
            "UnityMesh VPN \u{2022} Подключение...".to_string(),
        );
    }
    if status.status.vpn_enabled {
        let ping = status.status.latency_ms;
        if ping >= 1000 {
            return (
                TrayVisualState::Warn,
                format!("UnityMesh VPN \u{2022} Медленно ({ping} мс)"),
            );
        }
        let tip = if ping > 0 {
            format!("UnityMesh VPN \u{2022} Подкл. ({ping} мс)")
        } else {
            "UnityMesh VPN \u{2022} Подкл.".to_string()
        };
        return (TrayVisualState::On, tip);
    }
    (
        TrayVisualState::Off,
        "UnityMesh VPN \u{2014} Отключено".to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_all_three_tray_hicons_cleanly() {
        for st in [
            TrayVisualState::On,
            TrayVisualState::Warn,
            TrayVisualState::Off,
        ] {
            let h = create_hex_mesh_hicon(st).expect("create_hex_mesh_hicon");
            assert!(!h.is_invalid());
            unsafe {
                let _ = DestroyIcon(h);
            }
        }
    }

    #[test]
    fn tray_state_switches_to_amber_on_high_ping_or_reconnect() {
        let mut gs = GuiStatus::default();
        assert_eq!(
            compute_tray_presentation(&gs, false).0,
            TrayVisualState::Warn
        );

        gs.online = true;
        gs.status.vpn_enabled = false;
        assert_eq!(
            compute_tray_presentation(&gs, false).0,
            TrayVisualState::Off
        );

        gs.status.vpn_enabled = true;
        gs.status.latency_ms = 65;
        let (s1, t1) = compute_tray_presentation(&gs, false);
        assert_eq!(s1, TrayVisualState::On);
        assert!(t1.contains("65 мс"));

        gs.status.latency_ms = 1250;
        let (s2, t2) = compute_tray_presentation(&gs, false);
        assert_eq!(s2, TrayVisualState::Warn);
        assert!(t2.contains("1250 мс"));
    }
}
