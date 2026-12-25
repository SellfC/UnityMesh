//! Pure state machine and UI model for the native Direct2D UnityMeshSetup wizard.

use std::path::PathBuf;

use unitymesh_core::client_helpers::redact_sensitive_text;

use crate::progress::{ProgressEvent, StepState};
use crate::{DEFAULT_GH_REPO, SETUP_VERSION};

pub const WIN_WIDTH_DIP: f32 = 460.0;
pub const WIN_HEIGHT_DIP: f32 = 540.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WizardScreen {
    Install,
    Maintenance,
    UninstallConfirm,
    Progress,
    Done,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationKind {
    InstallOffline,
    InstallOnline,
    UpdateOnline,
    Uninstall,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaintenanceChoice {
    UpdateOrReinstall,
    Uninstall,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoneVariant {
    Installed,
    UpdatedHotUi,
    UpdatedFull,
    UpToDate,
    Uninstalled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepItem {
    pub id: &'static str,
    pub title: &'static str,
    pub subtitle: String,
    pub state: StepState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WizardAction {
    TitleDrag,
    WinMinimize,
    WinClose,
    ToggleDesktopShortcut,
    ToggleAutostart,
    ToggleLaunchAfter,
    SelectMaintUpdate,
    SelectMaintUninstall,
    StartPrimary,
    ConfirmUninstall,
    CancelUninstall,
    ToggleDetails,
    RetryOperation,
    BackToStart,
    CopyLog,
    LaunchAndClose,
    FinishClose,
}

#[derive(Debug, Clone)]
pub struct InstallUiOptions {
    pub desktop_shortcut: bool,
    pub autostart: bool,
    pub launch_after: bool,
}

impl Default for InstallUiOptions {
    fn default() -> Self {
        Self {
            desktop_shortcut: true,
            autostart: true,
            launch_after: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct WizardModel {
    pub screen: WizardScreen,
    pub operation: OperationKind,
    pub maintenance_choice: MaintenanceChoice,
    pub base_dir: PathBuf,
    pub stage_dir: Option<PathBuf>,
    pub has_local_payload: bool,
    pub is_installed: bool,
    pub is_elevated: bool,
    pub installed_version: String,
    pub package_version: String,
    pub repo: String,
    pub tag: Option<String>,
    pub release_base_url: Option<String>,
    pub force_update: bool,
    pub full_update: bool,
    pub preview_mode: bool,
    pub no_os_hooks: bool,
    pub relocated_temp: bool,
    pub cleanup_temp_exe: Option<PathBuf>,

    pub options: InstallUiOptions,

    // Live progress state
    pub steps: Vec<StepItem>,
    pub progress_target: f32,
    pub progress_display: f32,
    pub status_line: String,
    pub transfer_line: String,
    pub waiting_uac: bool,
    pub uac_cancelled: bool,
    pub spinner_angle: f32,
    pub details_expanded: bool,
    pub log_lines: Vec<String>,
    pub log_scroll: usize,

    // Final screen state
    pub done_variant: DoneVariant,
    pub final_version: String,
    pub final_summary: String,
    pub error_title: String,
    pub error_message: String,
    pub copy_log_flash: bool,
    pub auto_launch_countdown: Option<u8>,
}

impl WizardModel {
    pub fn new_default(base_dir: PathBuf) -> Self {
        Self {
            screen: WizardScreen::Install,
            operation: OperationKind::InstallOffline,
            maintenance_choice: MaintenanceChoice::UpdateOrReinstall,
            base_dir,
            stage_dir: None,
            has_local_payload: false,
            is_installed: false,
            is_elevated: false,
            installed_version: String::new(),
            package_version: SETUP_VERSION.to_string(),
            repo: DEFAULT_GH_REPO.to_string(),
            tag: None,
            release_base_url: None,
            force_update: false,
            full_update: false,
            preview_mode: false,
            no_os_hooks: false,
            relocated_temp: false,
            cleanup_temp_exe: None,
            options: InstallUiOptions::default(),
            steps: Vec::new(),
            progress_target: 0.0,
            progress_display: 0.0,
            status_line: String::new(),
            transfer_line: String::new(),
            waiting_uac: false,
            uac_cancelled: false,
            spinner_angle: 0.0,
            details_expanded: false,
            log_lines: Vec::new(),
            log_scroll: 0,
            done_variant: DoneVariant::Installed,
            final_version: SETUP_VERSION.to_string(),
            final_summary: String::new(),
            error_title: "Не удалось завершить операцию".to_string(),
            error_message: String::new(),
            copy_log_flash: false,
            auto_launch_countdown: None,
        }
    }

    pub fn window_title(&self) -> &'static str {
        match self.screen {
            WizardScreen::Install => match self.operation {
                OperationKind::UpdateOnline => "UnityMesh VPN — Обновление",
                _ => "UnityMesh VPN — Установка",
            },
            WizardScreen::Maintenance => "UnityMesh VPN — Управление",
            WizardScreen::UninstallConfirm => "UnityMesh VPN — Удаление",
            WizardScreen::Progress => match self.operation {
                OperationKind::UpdateOnline => "UnityMesh VPN — Обновление",
                OperationKind::Uninstall => "UnityMesh VPN — Удаление",
                _ => "UnityMesh VPN — Установка",
            },
            WizardScreen::Done => "UnityMesh VPN — Готово",
            WizardScreen::Error => "UnityMesh VPN — Ошибка",
        }
    }

    pub fn reset_steps_for(&mut self, op: OperationKind) {
        self.operation = op;
        self.progress_target = 4.0;
        self.progress_display = 0.0;
        self.waiting_uac = false;
        self.uac_cancelled = false;
        self.transfer_line.clear();
        self.log_lines.clear();
        self.log_scroll = 0;

        self.steps = match op {
            OperationKind::InstallOffline | OperationKind::InstallOnline => vec![
                StepItem {
                    id: "prepare",
                    title: "Подготовка файлов",
                    subtitle: if op == OperationKind::InstallOnline {
                        "Загрузка с GitHub".to_string()
                    } else {
                        "Проверка локального пакета".to_string()
                    },
                    state: StepState::Active,
                },
                StepItem {
                    id: "stop_services",
                    title: "Остановка конфликтующих служб",
                    subtitle: String::new(),
                    state: StepState::Pending,
                },
                StepItem {
                    id: "copy_acl",
                    title: "Копирование и защита ACL",
                    subtitle: String::new(),
                    state: StepState::Pending,
                },
                StepItem {
                    id: "register_service",
                    title: "Регистрация службы Windows (LocalSystem)",
                    subtitle: String::new(),
                    state: StepState::Pending,
                },
                StepItem {
                    id: "shortcuts",
                    title: "Ярлыки и запуск",
                    subtitle: String::new(),
                    state: StepState::Pending,
                },
            ],
            OperationKind::UpdateOnline => vec![
                StepItem {
                    id: "check_ver",
                    title: "Проверка релиза на GitHub",
                    subtitle: format!("GitHub Releases: {}", self.repo),
                    state: StepState::Active,
                },
                StepItem {
                    id: "diff_sha",
                    title: "Сравнение SHA-256 файлов",
                    subtitle: String::new(),
                    state: StepState::Pending,
                },
                StepItem {
                    id: "download",
                    title: "Загрузка изменённых файлов",
                    subtitle: String::new(),
                    state: StepState::Pending,
                },
                StepItem {
                    id: "apply",
                    title: "Применение и перезапуск",
                    subtitle: String::new(),
                    state: StepState::Pending,
                },
            ],
            OperationKind::Uninstall => vec![
                StepItem {
                    id: "cleanup_svc",
                    title: "Остановка клиента и службы UnityMeshVPN",
                    subtitle: String::new(),
                    state: StepState::Active,
                },
                StepItem {
                    id: "cleanup_net",
                    title: "Удаление Wintun и правил DNS NRPT",
                    subtitle: String::new(),
                    state: StepState::Pending,
                },
                StepItem {
                    id: "cleanup_apps",
                    title: "Очистка политик браузеров, Spotify и ярлыков",
                    subtitle: String::new(),
                    state: StepState::Pending,
                },
                StepItem {
                    id: "cleanup_files",
                    title: "Удаление папки установки и сброс DNS",
                    subtitle: String::new(),
                    state: StepState::Pending,
                },
            ],
        };
        self.status_line = self
            .steps
            .first()
            .map(|s| format!("{}...", s.title))
            .unwrap_or_default();
    }

    pub fn push_log(&mut self, line: &str) {
        let red = redact_sensitive_text(line.trim(), None);
        if red.is_empty() {
            return;
        }
        if self.log_lines.last().map(|s| s.as_str()) == Some(red.as_str()) {
            return;
        }
        if self.log_lines.len() >= 200 {
            self.log_lines.remove(0);
        }
        self.log_lines.push(red);
        self.log_scroll = usize::MAX;
    }

    pub fn apply_progress_event(&mut self, ev: ProgressEvent) {
        let clean_msg = redact_sensitive_text(&ev.message, None);
        self.status_line = clean_msg.clone();
        self.waiting_uac = ev.waiting_uac;

        if let Some(rv) = ev.remote_version {
            if !rv.trim().is_empty() {
                self.package_version = rv;
            }
        }

        let pct = (ev.pct.min(100)) as f32;
        if pct > self.progress_target {
            self.progress_target = pct;
        }

        if let (Some(bd), Some(bt), Some(fd), Some(ft)) =
            (ev.bytes_done, ev.bytes_total, ev.files_done, ev.files_total)
        {
            let size_s = if bt >= 1_048_576 {
                format!(
                    "{:.1} / {:.1} МБ",
                    bd as f64 / 1_048_576.0,
                    bt as f64 / 1_048_576.0
                )
            } else {
                format!("{} / {} КБ", bd / 1024, bt.div_ceil(1024).max(1))
            };
            let speed_s = ev
                .speed_bps
                .filter(|&bps| bps >= 102_400)
                .map(|bps| format!("  •  {:.1} МБ/с", bps as f64 / 1_048_576.0))
                .unwrap_or_default();
            self.transfer_line = format!("Файлов: {fd} из {ft}  •  {size_s}{speed_s}");
        }

        if let Some(pos) = self.steps.iter().position(|s| s.id == ev.step) {
            // Mark all prior pending/active steps as Done automatically
            for item in &mut self.steps[..pos] {
                if item.state != StepState::Error {
                    item.state = StepState::Done;
                }
            }
            self.steps[pos].state = ev.state;
            if !clean_msg.is_empty() {
                self.steps[pos].subtitle = clean_msg.clone();
            }
        }

        if let Some(detail) = ev.detail {
            self.push_log(&detail);
        } else {
            self.push_log(&clean_msg);
        }
    }

    /// Returns true if any visual animation needs the VSync timer running.
    /// Returns false on all static screens (0% idle CPU/GPU!).
    pub fn is_animating(&self) -> bool {
        if self.screen != WizardScreen::Progress || self.uac_cancelled {
            return false;
        }
        let bar_moving = (self.progress_target - self.progress_display).abs() > 0.15;
        let has_active_step = self.steps.iter().any(|s| s.state == StepState::Active);
        bar_moving || has_active_step
    }

    /// Advances smooth deterministic progress interpolation and active spinner rotation.
    /// Returns true if the display changed and needs repaint.
    pub fn tick_anim(&mut self, dt_sec: f32) -> bool {
        if !self.is_animating() {
            return false;
        }
        let dt = dt_sec.clamp(0.004, 0.08);
        let diff = self.progress_target - self.progress_display;
        if diff.abs() <= 0.15 {
            self.progress_display = self.progress_target;
        } else {
            let step = (diff * (dt * 9.0).min(0.45)).max(if diff > 0.0 { 0.15 } else { -0.15 });
            self.progress_display = (self.progress_display + step).clamp(0.0, 100.0);
        }
        if self.steps.iter().any(|s| s.state == StepState::Active) {
            self.spinner_angle = (self.spinner_angle + dt * 260.0) % 360.0;
        }
        true
    }

    pub fn copyable_log_text(&self) -> String {
        let mut lines = Vec::new();
        lines.push(format!("UnityMeshSetup v{SETUP_VERSION}"));
        lines.push(format!("Operation: {:?}", self.operation));
        lines.push(format!("BaseDir: {}", self.base_dir.display()));
        if !self.error_message.is_empty() {
            lines.push(format!("Error: {}", self.error_message));
        }
        for l in &self.log_lines {
            lines.push(l.clone());
        }
        redact_sensitive_text(&lines.join("\r\n"), None)
    }

    /// Builds a deterministic sandbox preview state for `--preview-screen <name>`.
    pub fn apply_preview_screen(&mut self, name: &str) {
        self.preview_mode = true;
        self.no_os_hooks = true;
        match name {
            "install" | "offline" => {
                self.screen = WizardScreen::Install;
                self.operation = OperationKind::InstallOffline;
                self.has_local_payload = true;
                self.is_installed = false;
                self.package_version = SETUP_VERSION.to_string();
            }
            "online" => {
                self.screen = WizardScreen::Install;
                self.operation = OperationKind::InstallOnline;
                self.has_local_payload = false;
                self.is_installed = false;
            }
            "maintenance" => {
                self.screen = WizardScreen::Maintenance;
                self.operation = OperationKind::InstallOffline;
                self.has_local_payload = true;
                self.is_installed = true;
                self.installed_version = "3.20.1".to_string();
                self.package_version = SETUP_VERSION.to_string();
                self.maintenance_choice = MaintenanceChoice::UpdateOrReinstall;
            }
            "update" | "progress" => {
                self.screen = WizardScreen::Progress;
                self.reset_steps_for(OperationKind::UpdateOnline);
                self.installed_version = "3.20.2".to_string();
                self.package_version = "3.21.0".to_string();
                self.steps[0].state = StepState::Done;
                self.steps[0].subtitle = "Версия v3.20.2 → v3.21.0".to_string();
                self.steps[1].state = StepState::Done;
                self.steps[1].subtitle =
                    "Изменено файлов: 3 (горячее обновление UI без разрыва VPN)".to_string();
                self.steps[2].state = StepState::Active;
                self.steps[2].subtitle =
                    "Загрузка: 2 из 3 файлов (1.4 / 2.1 МБ · 6.4 МБ/с)".to_string();
                self.steps[3].state = StepState::Pending;
                self.progress_target = 64.0;
                self.progress_display = 64.0;
                self.status_line =
                    "Загрузка дельты: 2 из 3 файлов (1.4 / 2.1 МБ · 6.4 МБ/с)".to_string();
                self.transfer_line = "Файлов: 2 из 3  •  1.4 / 2.1 МБ".to_string();
                self.push_log("Проверка релиза на GitHub (SellfC/UnityMesh)...");
                self.push_log("Найдена новая версия: v3.21.0 (текущая: v3.20.2)");
                self.push_log("Сравнение SHA-256: изменено 3 файла, горячий UI-режим (без UAC)");
            }
            "uac" | "uac_cancelled" => {
                self.screen = WizardScreen::Progress;
                self.reset_steps_for(OperationKind::InstallOffline);
                self.steps[0].state = StepState::Done;
                self.steps[0].subtitle = "Локальный пакет проверен и готов".to_string();
                self.steps[1].state = StepState::Active;
                self.steps[1].subtitle = "Ожидание прав администратора (UAC)".to_string();
                self.progress_target = 22.0;
                self.progress_display = 22.0;
                self.uac_cancelled = true;
                self.details_expanded = true;
                self.status_line = "Запрос прав администратора отменён".to_string();
                self.push_log("Локальный пакет проверен: payload\\UnityMeshVPN.exe");
                self.push_log("Запрос UAC отменён пользователем (код 1223)");
                self.push_log("Нажмите «Повторить (UAC)» для продолжения установки.");
            }
            "maint_online" => {
                self.screen = WizardScreen::Maintenance;
                self.operation = OperationKind::UpdateOnline;
                self.has_local_payload = false;
                self.is_installed = true;
                self.installed_version = SETUP_VERSION.to_string();
                self.maintenance_choice = MaintenanceChoice::UpdateOrReinstall;
            }
            "uninstall" => {
                self.screen = WizardScreen::UninstallConfirm;
                self.operation = OperationKind::Uninstall;
                self.is_installed = true;
                self.installed_version = SETUP_VERSION.to_string();
            }
            "done" | "success" => {
                self.screen = WizardScreen::Done;
                self.operation = OperationKind::UpdateOnline;
                self.done_variant = DoneVariant::UpdatedHotUi;
                self.final_version = SETUP_VERSION.to_string();
                self.final_summary =
                    "Обновлён интерфейс клиента — активное VPN-подключение не прерывалось."
                        .to_string();
                self.auto_launch_countdown = None;
            }
            "error" => {
                self.screen = WizardScreen::Error;
                self.operation = OperationKind::UpdateOnline;
                self.error_title = "Не удалось завершить обновление".to_string();
                self.error_message =
                    "Не удалось загрузить релиз с GitHub Releases. Проверьте подключение к интернету и наличие manifest.json в последнем публичном релизе."
                        .to_string();
                self.push_log(
                    "GET /SellfC/UnityMesh/releases/latest/download/manifest.json -> 404",
                );
                self.push_log("Повторите попытку позже.");
            }
            _ => {
                self.screen = WizardScreen::Install;
                self.operation = OperationKind::InstallOffline;
                self.has_local_payload = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_interpolation_settles_to_zero_fps_when_done() {
        let mut m = WizardModel::new_default(PathBuf::from(r"C:\Temp\UM"));
        m.screen = WizardScreen::Progress;
        m.reset_steps_for(OperationKind::UpdateOnline);
        assert!(m.is_animating());

        m.apply_progress_event(ProgressEvent::step(
            "check_ver",
            StepState::Done,
            25,
            "v3.20.2 -> v3.21.0",
        ));
        m.apply_progress_event(ProgressEvent::step(
            "diff_sha",
            StepState::Done,
            40,
            "Hot UI",
        ));
        m.apply_progress_event(ProgressEvent::step(
            "download",
            StepState::Done,
            80,
            "Downloaded",
        ));
        m.apply_progress_event(ProgressEvent::step("apply", StepState::Done, 100, "Done"));

        // Run finite frames until progress_display converges to 100.0
        for _ in 0..120 {
            if !m.tick_anim(0.016) {
                break;
            }
        }
        assert!((m.progress_display - 100.0).abs() < 0.2);
        assert!(
            !m.is_animating(),
            "Animation MUST settle to idle (0 FPS) once steps complete and bar reaches target"
        );
    }

    #[test]
    fn logs_and_copyable_report_redact_sensitive_patterns() {
        let mut m = WizardModel::new_default(PathBuf::from(r"C:\Temp\UM"));
        let fake_tok = concat!("ghp_", "supersecret1234567890abcdef");
        m.push_log(&format!(
            "Unexpected header with {fake_tok} and Bearer {fake_tok}"
        ));
        m.error_message = format!("HTTP error using {fake_tok}");

        let report = m.copyable_log_text();
        assert!(!report.contains(fake_tok));
        assert!(!report.contains("supersecret"));
    }

    #[test]
    fn preview_screens_populate_valid_states() {
        for name in [
            "install",
            "online",
            "maintenance",
            "maint_online",
            "update",
            "uac",
            "uninstall",
            "done",
            "error",
        ] {
            let mut m = WizardModel::new_default(PathBuf::from(r"C:\Temp\UM"));
            m.apply_preview_screen(name);
            assert!(m.preview_mode);
            if name == "online" {
                assert_eq!(m.operation, OperationKind::InstallOnline);
            }
            if name == "update" {
                assert_eq!(m.steps.len(), 4);
                assert!(m.progress_display > 0.0);
            }
            if name == "uac" {
                assert!(m.uac_cancelled);
                assert!(m.details_expanded);
                assert_eq!(m.steps.len(), 5);
                assert!(!m.is_animating(), "UAC-cancelled state must idle at 0 FPS");
            }
        }
    }

    #[test]
    fn structured_uac_flag_remote_version_and_speed() {
        let mut m = WizardModel::new_default(PathBuf::from(r"C:\Temp\UM"));
        m.screen = WizardScreen::Progress;
        m.reset_steps_for(OperationKind::UpdateOnline);

        // Text mentioning "UAC" without waiting_uac=true MUST NOT falsely trigger amber UAC state!
        m.apply_progress_event(ProgressEvent::step(
            "diff_sha",
            StepState::Done,
            30,
            "Изменено файлов: 3 (горячий UI-режим без UAC)",
        ));
        assert!(!m.waiting_uac);

        // Remote version & 0-byte transfer + speed
        m.apply_progress_event(
            ProgressEvent::step("download", StepState::Active, 40, "Загрузка...")
                .with_remote_version("3.21.0")
                .with_transfer(0, 500 * 1024, 0, 3),
        );
        assert_eq!(m.package_version, "3.21.0");
        assert!(
            m.transfer_line.contains("0 / 500 КБ"),
            "0 bytes must show 0 КБ, got: {}",
            m.transfer_line
        );

        m.apply_progress_event(
            ProgressEvent::step("download", StepState::Active, 65, "Загрузка...")
                .with_transfer(2 * 1_048_576, 4 * 1_048_576, 2, 3)
                .with_speed_bps(5 * 1_048_576),
        );
        assert!(m.transfer_line.contains("5.0 МБ/с"));

        // Explicit waiting_uac=true enables waiting_uac cleanly
        m.apply_progress_event(
            ProgressEvent::step("apply", StepState::Active, 78, "Подтвердите UAC")
                .with_waiting_uac(true),
        );
        assert!(m.waiting_uac);
    }

    #[test]
    fn push_log_auto_scrolls_to_bottom_sentinel() {
        let mut m = WizardModel::new_default(PathBuf::from(r"C:\Temp\UM"));
        for i in 0..20 {
            m.push_log(&format!("line {i}"));
        }
        assert_eq!(m.log_scroll, usize::MAX);
    }
}
