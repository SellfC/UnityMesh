mod add_app;
mod app_diag;
mod domain_rules;
mod leak_check;
pub(crate) mod shell;
mod subscriptions;

use std::collections::HashSet;
use std::path::PathBuf;

use unitymesh_core::models::SubscriptionView;

pub use add_app::show_add_app_dialog;
pub use app_diag::show_app_diag_dialog;
pub use domain_rules::show_domain_rules_dialog;
pub use leak_check::show_leak_check_dialog;
pub use subscriptions::show_subscriptions_dialog;

use shell::PreviewConfig;

#[derive(Debug, Clone)]
pub struct AddAppResult {
    pub name: String,
    pub exe: String,
    pub mode: String,
    pub domains: String,
}

#[derive(Debug, Clone)]
pub struct DomainRulesResult {
    pub direct_text: String,
    pub proxy_text: String,
}

#[derive(Debug, Clone)]
pub struct SubscriptionsDialogResult {
    pub subscriptions: Option<Vec<SubscriptionView>>,
    pub profile_changed: bool,
}

pub(crate) fn parse_domain_tokens(raw: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for tok in raw.split([',', ';', '\r', '\n', ' ', '\t']) {
        let d = tok.trim().to_ascii_lowercase();
        if !d.is_empty() && seen.insert(d.clone()) {
            out.push(d);
        }
    }
    out
}

/// Hidden sandbox preview mode (`--preview-dialog <domains|subs|add_app|leaks|app_diag>`):
/// renders any of the 5 Direct2D modal dialogs with realistic mock data without touching
/// the live daemon, network, or host state.
pub fn run_preview_dialog(
    kind: &str,
    auto_exit_ms: Option<u32>,
    perf_log: Option<PathBuf>,
) -> Result<(), String> {
    let cfg = PreviewConfig {
        auto_exit_ms,
        perf_log,
    };
    match kind.trim().to_ascii_lowercase().as_str() {
        "domains" | "domain" | "domain_rules" => domain_rules::run_domain_rules_preview(cfg),
        "subs" | "subscriptions" => subscriptions::run_subscriptions_preview(cfg),
        "add_app" | "addapp" | "add" => add_app::run_add_app_preview(cfg),
        "leaks" | "leak" | "leak_check" => leak_check::run_leak_check_preview(cfg),
        "app_diag" | "diag" | "appdiag" => app_diag::run_app_diag_preview(cfg),
        other => Err(format!(
            "Неизвестный тип диалога для --preview-dialog: {other} (ожидается domains|subs|add_app|leaks|app_diag)"
        )),
    }
}
