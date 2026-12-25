use std::collections::{HashMap, HashSet};

use crate::models::SubscriptionNode;

pub const DEGRADE_RTT_THRESHOLD_MS: i32 = 850;
pub const DEGRADE_PAYLOAD_THRESHOLD_MS: i32 = 2800;
pub const DEGRADE_STREAK_REQUIRED: u32 = 3;
pub const DEGRADE_COOLDOWN_SEC: f64 = 300.0;
pub const STABLE_PENALTY_CLEAR_SEC: f64 = 90.0;
pub const STABLE_PENALTY_CLEAR_MAX_RTT_MS: i32 = 900;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeKind {
    Race,
    Health,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProfileQuality {
    pub ema_rtt: f64,
    pub race_rtt_ema: f64,
    pub race_payload_ema: f64,
    pub health_rtt_ema: f64,
    pub ok_streak: u32,
    pub fail_count: u32,
}

/// Returns the profile tier (`3` for missing/null profile, `1` for present profiles),
/// matching `Get-ProfileTier` in `payload/lib/prober.ps1`.
pub fn profile_tier(node: Option<&SubscriptionNode>) -> u8 {
    match node {
        None => 3,
        Some(_) => 1,
    }
}

/// Non-subscription profile tier score penalty matching `Get-SmartProfileScore` in `prober.ps1`.
pub fn tier_penalty(tier: u8) -> f64 {
    match tier {
        2 => 45.0,
        3 => 140.0,
        t if t >= 4 => 240.0,
        _ => 0.0,
    }
}

/// Failure cooldown duration in seconds matching `Mark-ProfileFailed` (`90s`, `180s`, `360s`).
pub fn penalty_cooldown_secs(fail_streak: u32) -> u32 {
    match fail_streak {
        0 => 0,
        1 => 90,
        2 => 180,
        _ => 360,
    }
}

/// Pure penalty, cooldown, and quality state tracker matching `Mark-ProfileFailed`,
/// `Test-ProfilePenalized`, `Clear-ProfilePenalty`, and `Clear-AllProfilePenalties` in `prober.ps1`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProfilePenaltyTracker {
    fail_streak: HashMap<String, u32>,
    penalty_until_mono: HashMap<String, f64>,
    quality: HashMap<String, ProfileQuality>,
    stable_since_mono: Option<f64>,
}

impl ProfilePenaltyTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks `profile_id` failed at monotonic timestamp `now_mono_sec`.
    /// Returns `Some((fail_streak, cooldown_secs))`, or `None` if `profile_id` is blank
    /// or `now_mono_sec` is non-finite.
    pub fn mark_failed(&mut self, profile_id: &str, now_mono_sec: f64) -> Option<(u32, u32)> {
        if profile_id.trim().is_empty() || !now_mono_sec.is_finite() {
            return None;
        }
        let entry = self.fail_streak.entry(profile_id.to_string()).or_insert(0);
        *entry = entry.saturating_add(1);
        let cnt = *entry;
        let pen_sec = penalty_cooldown_secs(cnt);
        self.penalty_until_mono
            .insert(profile_id.to_string(), now_mono_sec + f64::from(pen_sec));
        self.stable_since_mono = None;
        self.record_probe(profile_id, false, -1, ProbeKind::Race, -1);
        Some((cnt, pen_sec))
    }

    /// Returns `true` if `profile_id` currently has an active cooldown at `now_mono_sec`.
    pub fn is_penalized(&self, profile_id: &str, now_mono_sec: f64) -> bool {
        if profile_id.trim().is_empty() || !now_mono_sec.is_finite() {
            return false;
        }
        self.penalty_until_mono
            .get(profile_id)
            .is_some_and(|&until| now_mono_sec < until)
    }

    /// Clears cooldown and fail streak for `profile_id` without resetting quality history
    /// or `stable_since_mono` (matching `Clear-ProfilePenalty`).
    pub fn clear_penalty(&mut self, profile_id: &str) {
        if profile_id.trim().is_empty() {
            return;
        }
        self.penalty_until_mono.remove(profile_id);
        self.fail_streak.remove(profile_id);
    }

    /// Clears all cooldowns, fail streaks, and `stable_since_mono`
    /// (matching `Clear-AllProfilePenalties`).
    pub fn clear_all_penalties(&mut self) {
        self.fail_streak.clear();
        self.penalty_until_mono.clear();
        self.stable_since_mono = None;
    }

    pub fn record_probe(
        &mut self,
        profile_id: &str,
        ok: bool,
        rtt_ms: i32,
        kind: ProbeKind,
        payload_ms: i32,
    ) {
        if profile_id.trim().is_empty() {
            return;
        }
        let q = self.quality.entry(profile_id.to_string()).or_default();
        record_probe_result(q, ok, rtt_ms, kind, payload_ms);
    }

    pub fn set_stable_since_mono(&mut self, now_mono_sec: f64) {
        if now_mono_sec.is_finite() {
            self.stable_since_mono = Some(now_mono_sec);
        }
    }

    pub fn stable_since_mono(&self) -> Option<f64> {
        self.stable_since_mono
    }

    /// Clears penalty for `profile_id` once it has remained stable for `>= 90s`
    /// with a healthy probe RTT `< 900ms` (matching `prober.ps1:2190-2199`).
    pub fn clear_penalty_if_stable(
        &mut self,
        profile_id: &str,
        now_mono_sec: f64,
        probe_ms: i32,
    ) -> bool {
        if profile_id.trim().is_empty() || !now_mono_sec.is_finite() {
            return false;
        }
        let since = *self.stable_since_mono.get_or_insert(now_mono_sec);
        if (now_mono_sec - since) >= STABLE_PENALTY_CLEAR_SEC
            && (1..STABLE_PENALTY_CLEAR_MAX_RTT_MS).contains(&probe_ms)
        {
            self.clear_penalty(profile_id);
            true
        } else {
            false
        }
    }

    pub fn penalized_ids_at(&self, now_mono_sec: f64) -> HashSet<String> {
        if !now_mono_sec.is_finite() {
            return HashSet::new();
        }
        self.penalty_until_mono
            .iter()
            .filter(|(_, &until)| now_mono_sec < until)
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub fn fail_streak(&self, profile_id: &str) -> u32 {
        self.fail_streak.get(profile_id).copied().unwrap_or(0)
    }

    pub fn fail_streaks(&self) -> &HashMap<String, u32> {
        &self.fail_streak
    }

    pub fn quality(&self, profile_id: &str) -> Option<&ProfileQuality> {
        self.quality.get(profile_id)
    }

    pub fn quality_map(&self) -> &HashMap<String, ProfileQuality> {
        &self.quality
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DegradeDecision {
    Healthy,
    IgnoredWallJump,
    StreakPending { streak: u32 },
    CooldownActive { streak: u32 },
    TriggerSwitch,
}

pub fn is_auto_preferred_profile(preferred: &str) -> bool {
    preferred.is_empty()
        || preferred.eq_ignore_ascii_case("auto")
        || preferred.starts_with("sub_auto_")
}

pub fn is_degraded_health_probe(probe_ms: i32, was_payload: bool) -> bool {
    (!was_payload && probe_ms >= DEGRADE_RTT_THRESHOLD_MS)
        || (was_payload && probe_ms >= DEGRADE_PAYLOAD_THRESHOLD_MS)
}

/// Pure anti-flap degrade detector matching `prober.ps1:2201-2221`
/// (3 consecutive degraded hits + 300s switch cooldown + wall-jump ignore).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DegradeAntiFlap {
    high_rtt_streak: u32,
    last_switch_mono: Option<f64>,
}

impl DegradeAntiFlap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn evaluate(
        &mut self,
        preferred_profile: &str,
        probe_ms: i32,
        was_payload: bool,
        now_mono_sec: f64,
        last_wall_jump_sec: f64,
    ) -> DegradeDecision {
        if is_auto_preferred_profile(preferred_profile)
            && is_degraded_health_probe(probe_ms, was_payload)
        {
            if !last_wall_jump_sec.is_finite() || last_wall_jump_sec >= 3.0 {
                return DegradeDecision::IgnoredWallJump;
            }
            self.high_rtt_streak = self.high_rtt_streak.saturating_add(1);
            if self.high_rtt_streak >= DEGRADE_STREAK_REQUIRED {
                let cooldown_ok = now_mono_sec.is_finite()
                    && self
                        .last_switch_mono
                        .is_none_or(|prev| (now_mono_sec - prev) >= DEGRADE_COOLDOWN_SEC);
                if cooldown_ok {
                    self.high_rtt_streak = 0;
                    self.last_switch_mono = Some(now_mono_sec);
                    return DegradeDecision::TriggerSwitch;
                }
                return DegradeDecision::CooldownActive {
                    streak: self.high_rtt_streak,
                };
            }
            return DegradeDecision::StreakPending {
                streak: self.high_rtt_streak,
            };
        }
        self.high_rtt_streak = 0;
        DegradeDecision::Healthy
    }

    pub fn reset_streak(&mut self) {
        self.high_rtt_streak = 0;
    }

    pub fn high_rtt_streak(&self) -> u32 {
        self.high_rtt_streak
    }

    pub fn last_switch_mono(&self) -> Option<f64> {
        self.last_switch_mono
    }
}

pub fn record_probe_result(
    quality: &mut ProfileQuality,
    ok: bool,
    rtt_ms: i32,
    kind: ProbeKind,
    payload_ms: i32,
) {
    if ok {
        quality.ok_streak = quality.ok_streak.saturating_add(1);
        match kind {
            ProbeKind::Health => {
                if rtt_ms > 0 {
                    let v = f64::from(rtt_ms);
                    if !quality.health_rtt_ema.is_finite() || quality.health_rtt_ema <= 0.0 {
                        quality.health_rtt_ema = v;
                    } else {
                        quality.health_rtt_ema = (0.35 * v) + (0.65 * quality.health_rtt_ema);
                    }
                }
            }
            ProbeKind::Race => {
                if rtt_ms > 0 {
                    let v = f64::from(rtt_ms);
                    if !quality.race_rtt_ema.is_finite() || quality.race_rtt_ema <= 0.0 {
                        quality.race_rtt_ema = v;
                    } else {
                        quality.race_rtt_ema = (0.35 * v) + (0.65 * quality.race_rtt_ema);
                    }
                    quality.ema_rtt = quality.race_rtt_ema;
                }
                if payload_ms > 0 {
                    let v = f64::from(payload_ms);
                    if !quality.race_payload_ema.is_finite() || quality.race_payload_ema <= 0.0 {
                        quality.race_payload_ema = v;
                    } else {
                        quality.race_payload_ema = (0.35 * v) + (0.65 * quality.race_payload_ema);
                    }
                }
            }
        }
    } else {
        quality.ok_streak = 0;
        quality.fail_count = quality.fail_count.saturating_add(1);
    }
}

pub fn is_bridge_node(node: &SubscriptionNode) -> bool {
    let combined = format!("{} {}", node.label, node.name).to_lowercase();
    ["мост", "bridge", "relay", "транзит", "transit"]
        .iter()
        .any(|kw| combined.contains(kw))
}

fn uri_has_xhttp_or_splithttp(uri: &str) -> bool {
    let low = uri.to_ascii_lowercase();
    low.contains("type=xhttp") || low.contains("type=splithttp")
}

fn uri_has_vision_flow(uri: &str) -> bool {
    uri.to_ascii_lowercase().contains("flow=xtls-rprx-vision")
}

fn uri_has_vision_or_reality(uri: &str) -> bool {
    let low = uri.to_ascii_lowercase();
    low.contains("flow=xtls-rprx-vision") || low.contains("security=reality")
}

pub fn smart_profile_score(
    node: &SubscriptionNode,
    rtt_ms: i32,
    payload_ms: i32,
    quality: Option<&ProfileQuality>,
    fail_streak: u32,
) -> i32 {
    smart_profile_score_with_tier(Some(node), rtt_ms, payload_ms, quality, fail_streak, None)
}

/// Full port of `Get-SmartProfileScore` in `payload/lib/prober.ps1`, including `None => 999999`
/// and non-subscription tier penalties (`tier 2 => +45`, `tier 3 => +140`, `tier >= 4 => +240`).
pub fn smart_profile_score_with_tier(
    node: Option<&SubscriptionNode>,
    rtt_ms: i32,
    payload_ms: i32,
    quality: Option<&ProfileQuality>,
    fail_streak: u32,
    tier_override: Option<u8>,
) -> i32 {
    let Some(node) = node else {
        return 999_999;
    };
    let mut measured = f64::from(rtt_ms.max(1));
    if payload_ms > 0 {
        measured += 0.35 * f64::from(payload_ms);
    }
    let mut base = measured;
    if let Some(q) = quality {
        if q.race_rtt_ema.is_finite() && q.race_rtt_ema > 0.0 {
            let mut hist = q.race_rtt_ema;
            if q.race_payload_ema.is_finite() && q.race_payload_ema > 0.0 {
                hist += 0.35 * q.race_payload_ema;
            }
            base = (0.75 * measured) + (0.25 * hist);
        }
    }
    let mut score = base;
    if node.is_sub {
        if node.network.eq_ignore_ascii_case("hy2_udp")
            || node.scheme.eq_ignore_ascii_case("trojan")
            || uri_has_xhttp_or_splithttp(&node.uri)
        {
            score -= 15.0;
        }
        if node.scheme.eq_ignore_ascii_case("vless") && uri_has_vision_flow(&node.uri) {
            score += 30.0;
        }
        if is_bridge_node(node) {
            score += 40.0;
        }
    } else {
        let tier = tier_override.unwrap_or_else(|| profile_tier(Some(node)));
        score += tier_penalty(tier);
    }
    if fail_streak > 0 {
        score += 150.0 * f64::from(fail_streak);
    }
    if let Some(q) = quality {
        if q.ok_streak >= 3 {
            score -= 20.0;
        }
    }
    (score.round_ties_even() as i32).max(1)
}

const BLOCKED_AUTO_COUNTRIES: &[&str] = &["RU", "BY", "CN", "IR", "KP", "AQ"];
const EU_FAST_COUNTRIES: &[&str] = &[
    "NL", "DE", "FI", "SE", "PL", "EE", "LV", "LT", "CZ", "AT", "CH", "FR", "GB", "NO", "DK", "EU",
];

fn is_allowed_geo(node: &SubscriptionNode) -> bool {
    !node.is_ru && !BLOCKED_AUTO_COUNTRIES.contains(&node.country.to_ascii_uppercase().as_str())
}

pub fn auto_selectable_nodes<'a>(
    nodes: &'a [SubscriptionNode],
    exclude_node_id: Option<&str>,
    penalized_ids: &HashSet<String>,
    ignore_penalties: bool,
) -> Vec<&'a SubscriptionNode> {
    if nodes.is_empty() {
        return Vec::new();
    }
    let excl = exclude_node_id.filter(|s| !s.is_empty());
    let not_excl = |n: &&SubscriptionNode| excl.is_none_or(|e| n.id != e);
    let not_pen =
        |n: &&SubscriptionNode| ignore_penalties || !penalized_ids.contains(n.id.as_str());

    let tier1: Vec<&SubscriptionNode> = nodes
        .iter()
        .filter(|n| not_excl(n) && not_pen(n) && is_allowed_geo(n))
        .collect();
    if !tier1.is_empty() {
        return tier1;
    }

    let tier2: Vec<&SubscriptionNode> = nodes
        .iter()
        .filter(|n| not_excl(n) && is_allowed_geo(n))
        .collect();
    if !tier2.is_empty() {
        return tier2;
    }

    if excl.is_some() {
        let tier3: Vec<&SubscriptionNode> = nodes
            .iter()
            .filter(|n| not_pen(n) && is_allowed_geo(n))
            .collect();
        if !tier3.is_empty() {
            return tier3;
        }
        let tier4: Vec<&SubscriptionNode> = nodes.iter().filter(|n| is_allowed_geo(n)).collect();
        if !tier4.is_empty() {
            return tier4;
        }
    }

    let tier5: Vec<&SubscriptionNode> =
        nodes.iter().filter(|n| not_excl(n) && not_pen(n)).collect();
    if !tier5.is_empty() {
        return tier5;
    }

    let tier6: Vec<&SubscriptionNode> = nodes.iter().filter(|n| not_excl(n)).collect();
    if !tier6.is_empty() {
        return tier6;
    }

    nodes.iter().collect()
}

fn is_eu_fast(node: &SubscriptionNode) -> bool {
    EU_FAST_COUNTRIES.contains(&node.country.to_ascii_uppercase().as_str())
}

pub fn select_diverse_candidates<'a>(
    active_pool: &[&'a SubscriptionNode],
    quality_map: &HashMap<String, ProfileQuality>,
    fail_streaks: &HashMap<String, u32>,
    max_count: usize,
) -> Vec<&'a SubscriptionNode> {
    let mut cands = Vec::new();
    let mut seen_ids: HashSet<&str> = HashSet::new();
    if active_pool.is_empty() || max_count == 0 {
        return cands;
    }

    // Bucket 1 (<=2): proven fast performers from prior race probes
    let mut proven: Vec<(&'a SubscriptionNode, f64)> = active_pool
        .iter()
        .filter_map(|&n| {
            let q = quality_map.get(&n.id)?;
            let fails = fail_streaks.get(&n.id).copied().unwrap_or(0);
            if q.race_rtt_ema > 0.0 && q.race_rtt_ema <= 550.0 && q.ok_streak >= 1 && fails == 0 {
                Some((n, q.race_rtt_ema))
            } else {
                None
            }
        })
        .collect();
    proven.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut proven_added = 0usize;
    for (pn, _) in proven {
        if proven_added >= 2 || cands.len() >= max_count {
            break;
        }
        if seen_ids.insert(pn.id.as_str()) {
            cands.push(pn);
            proven_added += 1;
        }
    }

    // Bucket 2 (<=5): fastest EU non-Vision, non-Bridge, non-Hy2 (max 2 per country)
    let mut eu_non_vision: Vec<(&'a SubscriptionNode, i32)> = active_pool
        .iter()
        .filter(|&&n| {
            n.rtt_ms > 0
                && !n.network.eq_ignore_ascii_case("hy2_udp")
                && !is_bridge_node(n)
                && !(n.scheme.eq_ignore_ascii_case("vless") && uri_has_vision_flow(&n.uri))
                && is_eu_fast(n)
        })
        .map(|&n| {
            let tb =
                if n.scheme.eq_ignore_ascii_case("trojan") || uri_has_xhttp_or_splithttp(&n.uri) {
                    -10
                } else {
                    0
                };
            (n, n.rtt_ms.saturating_add(tb))
        })
        .collect();
    eu_non_vision.sort_by_key(|&(_, score)| score);
    let mut country_cnt: HashMap<String, usize> = HashMap::new();
    let mut b2_added = 0usize;
    for (dn, _) in eu_non_vision {
        if b2_added >= 5 || cands.len() >= max_count {
            break;
        }
        if seen_ids.contains(dn.id.as_str()) {
            continue;
        }
        let c_key = dn.country.to_ascii_uppercase();
        let entry = country_cnt.entry(c_key).or_insert(0);
        if *entry < 2 {
            seen_ids.insert(dn.id.as_str());
            cands.push(dn);
            *entry += 1;
            b2_added += 1;
        }
    }

    // Bucket 3 (<=3): fastest EU Vision/Reality (max 2 per country)
    let mut eu_vision: Vec<&'a SubscriptionNode> = active_pool
        .iter()
        .copied()
        .filter(|n| {
            n.rtt_ms > 0
                && !n.network.eq_ignore_ascii_case("hy2_udp")
                && !is_bridge_node(n)
                && is_eu_fast(n)
                && n.scheme.eq_ignore_ascii_case("vless")
                && uri_has_vision_or_reality(&n.uri)
        })
        .collect();
    eu_vision.sort_by_key(|n| n.rtt_ms);
    let mut vis_country_cnt: HashMap<String, usize> = HashMap::new();
    let mut b3_added = 0usize;
    for vn in eu_vision {
        if b3_added >= 3 || cands.len() >= max_count {
            break;
        }
        if seen_ids.contains(vn.id.as_str()) {
            continue;
        }
        let c_key = vn.country.to_ascii_uppercase();
        let entry = vis_country_cnt.entry(c_key).or_insert(0);
        if *entry < 2 {
            seen_ids.insert(vn.id.as_str());
            cands.push(vn);
            *entry += 1;
            b3_added += 1;
        }
    }

    // Bucket 4 (<=1): fastest EU hy2_udp
    let mut eu_hy2: Vec<&'a SubscriptionNode> = active_pool
        .iter()
        .copied()
        .filter(|n| n.network.eq_ignore_ascii_case("hy2_udp") && is_eu_fast(n))
        .collect();
    eu_hy2.sort_by_key(|n| if n.rtt_ms > 0 { n.rtt_ms } else { 65 });
    for hn in eu_hy2 {
        if cands.len() >= max_count {
            break;
        }
        if seen_ids.insert(hn.id.as_str()) {
            cands.push(hn);
            break;
        }
    }

    // Bucket 5 (<=1): fastest EU Bridge/Relay
    let mut eu_bridges: Vec<&'a SubscriptionNode> = active_pool
        .iter()
        .copied()
        .filter(|n| n.rtt_ms > 0 && is_bridge_node(n) && is_eu_fast(n))
        .collect();
    eu_bridges.sort_by_key(|n| n.rtt_ms);
    for bn in eu_bridges {
        if cands.len() >= max_count {
            break;
        }
        if seen_ids.insert(bn.id.as_str()) {
            cands.push(bn);
            break;
        }
    }

    // Bucket 6: backfill EU reachable -> non-EU reachable -> remaining
    let mut eu_reach: Vec<&'a SubscriptionNode> = active_pool
        .iter()
        .copied()
        .filter(|n| n.rtt_ms > 0 && is_eu_fast(n))
        .collect();
    eu_reach.sort_by_key(|n| n.rtt_ms);
    for rn in eu_reach {
        if cands.len() >= max_count {
            break;
        }
        if seen_ids.insert(rn.id.as_str()) {
            cands.push(rn);
        }
    }

    let mut non_eu_reach: Vec<&'a SubscriptionNode> = active_pool
        .iter()
        .copied()
        .filter(|n| n.rtt_ms > 0 && !is_eu_fast(n))
        .collect();
    non_eu_reach.sort_by_key(|n| n.rtt_ms);
    for rn in non_eu_reach {
        if cands.len() >= max_count {
            break;
        }
        if seen_ids.insert(rn.id.as_str()) {
            cands.push(rn);
        }
    }

    for &fn_node in active_pool {
        if cands.len() >= max_count {
            break;
        }
        if seen_ids.insert(fn_node.id.as_str()) {
            cands.push(fn_node);
        }
    }

    cands
}

pub fn is_health_probe_stall_artifact(
    probe_ms: i32,
    max_wait_sec: f64,
    last_wall_jump_sec: f64,
) -> bool {
    if !last_wall_jump_sec.is_finite() || last_wall_jump_sec >= 2.5 {
        return true;
    }
    if !max_wait_sec.is_finite() || max_wait_sec < 0.0 {
        return false;
    }
    let max_plausible_ms = ((max_wait_sec + 2.5) * 1000.0).round_ties_even() as i32;
    probe_ms > max_plausible_ms
}
