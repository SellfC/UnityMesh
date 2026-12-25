use std::collections::{HashMap, HashSet};

use unitymesh_core::scoring::{
    auto_selectable_nodes, is_auto_preferred_profile, is_bridge_node, is_degraded_health_probe,
    is_health_probe_stall_artifact, penalty_cooldown_secs, profile_tier, record_probe_result,
    select_diverse_candidates, smart_profile_score, smart_profile_score_with_tier, tier_penalty,
    DegradeAntiFlap, DegradeDecision, ProbeKind, ProfilePenaltyTracker, ProfileQuality,
    DEGRADE_COOLDOWN_SEC, DEGRADE_PAYLOAD_THRESHOLD_MS, DEGRADE_RTT_THRESHOLD_MS,
};
use unitymesh_core::uri::parse_subscription_uri;

#[test]
fn smart_profile_score_matches_ps_golden_values_and_ema_penalties() {
    let n_xhttp = parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=xhttp&security=tls&sni=example.com&fp=chrome#DE%20Test",
        "sub1",
    )
    .unwrap();
    let pbk = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let n_vision = parse_subscription_uri(
        &format!("vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=tcp&security=reality&pbk={pbk}&sid=a1b2&sni=www.cloudflare.com&fp=firefox&flow=xtls-rprx-vision#FI%20Helsinki"),
        "sub1",
    )
    .unwrap();
    let n_hy2 = parse_subscription_uri(
        "hysteria2://mypw@93.184.216.34:8443/?insecure=1&obfs=salamander&obfs-password=a@b&sni=hy2.example.com#HY1",
        "sub1",
    )
    .unwrap();
    let n_trojan = parse_subscription_uri(
        "trojan://pass123@example.org:443?sni=example.org#TR1",
        "sub1",
    )
    .unwrap();
    let n_bridge = parse_subscription_uri(
        "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=tcp&security=tls#DE%20Мост",
        "sub1",
    )
    .unwrap();

    // Hand-checked golden scores from PS Get-SmartProfileScore(node, 120, 400)
    assert_eq!(smart_profile_score(&n_xhttp, 120, 400, None, 0), 245);
    assert_eq!(smart_profile_score(&n_vision, 120, 400, None, 0), 290);
    assert_eq!(smart_profile_score(&n_hy2, 120, 400, None, 0), 245);
    assert_eq!(smart_profile_score(&n_trojan, 120, 400, None, 0), 245);
    assert!(is_bridge_node(&n_bridge));
    assert!(!is_bridge_node(&n_xhttp));
    assert_eq!(smart_profile_score(&n_bridge, 120, 400, None, 0), 300); // 120 + 0.35*400 + 40

    // EMA & ok_streak bonus (-20 when >=3) & fail_streak penalty (+150 per fail)
    let mut q = ProfileQuality::default();
    record_probe_result(&mut q, true, 100, ProbeKind::Race, 200);
    record_probe_result(&mut q, true, 100, ProbeKind::Race, 200);
    record_probe_result(&mut q, true, 100, ProbeKind::Race, 200);
    assert_eq!(q.ok_streak, 3);
    assert!((q.race_rtt_ema - 100.0).abs() < 1e-6);
    assert!((q.race_payload_ema - 200.0).abs() < 1e-6);
    // Health probes do not overwrite race_rtt_ema
    record_probe_result(&mut q, true, 900, ProbeKind::Health, -1);
    assert!((q.race_rtt_ema - 100.0).abs() < 1e-6);
    assert!((q.health_rtt_ema - 900.0).abs() < 1e-6);

    // measured=260, hist=170 -> base = 0.75*260 + 0.25*170 = 237.5, -15 (xhttp) -20 (ok_streak>=3) = 202.5 -> 202 (ties-to-even)
    let with_q = smart_profile_score(&n_xhttp, 120, 400, Some(&q), 0);
    assert_eq!(with_q, 202);
    let with_fail = smart_profile_score(&n_xhttp, 120, 400, Some(&q), 2);
    assert_eq!(with_fail - with_q, 300);

    // Defensive case-insensitive scheme/network parity
    let mut upper_vision = n_vision.clone();
    upper_vision.scheme = "VLESS".into();
    assert_eq!(smart_profile_score(&upper_vision, 120, 400, None, 0), 290);

    record_probe_result(&mut q, false, -1, ProbeKind::Race, -1);
    assert_eq!(q.ok_streak, 0);
    assert_eq!(q.fail_count, 1);
}

#[test]
fn auto_selectable_nodes_excludes_blocked_countries_ru_and_penalized_with_fallbacks() {
    let n_ru = parse_subscription_uri("trojan://p@1.1.1.1:443#Москва", "s1").unwrap();
    let n_cn = parse_subscription_uri("trojan://p@1.1.1.2:443#🇨🇳%20CN", "s1").unwrap();
    let n_de = parse_subscription_uri("trojan://p@1.1.1.3:443#DE%20Frankfurt", "s1").unwrap();
    let n_fi = parse_subscription_uri("trojan://p@1.1.1.4:443#FI%20Helsinki", "s1").unwrap();
    let nodes = vec![n_ru.clone(), n_cn.clone(), n_de.clone(), n_fi.clone()];

    let mut penalized = HashSet::new();
    penalized.insert(n_de.id.clone());

    let tier1 = auto_selectable_nodes(&nodes, Some(&n_fi.id), &penalized, false);
    // Tier 1 has none (fi excluded, de penalized, ru/cn blocked) -> falls back to Tier 2 (ignores penalties -> returns de)
    assert_eq!(tier1.len(), 1);
    assert_eq!(tier1[0].id, n_de.id);

    // Without excluding fi, tier 1 returns fi only
    let ok = auto_selectable_nodes(&nodes, None, &penalized, false);
    assert_eq!(ok.len(), 1);
    assert_eq!(ok[0].id, n_fi.id);

    // If only RU/CN exist, falls back to RU/CN rather than returning empty
    let ru_only = vec![n_ru.clone(), n_cn.clone()];
    let fb = auto_selectable_nodes(&ru_only, None, &HashSet::new(), false);
    assert_eq!(fb.len(), 2);
}

#[test]
fn select_diverse_candidates_respects_buckets_country_cap_and_max_count() {
    let mut nodes = Vec::new();
    for i in 1..=4 {
        let mut n =
            parse_subscription_uri(&format!("trojan://p@93.184.216.{i}:443#DE%20Node{i}"), "s1")
                .unwrap();
        n.rtt_ms = 20 + i * 5;
        nodes.push(n);
    }
    let mut fi_hy2 =
        parse_subscription_uri("hysteria2://pw@93.184.216.50:8443#FI%20Hy2", "s1").unwrap();
    fi_hy2.rtt_ms = 40;
    nodes.push(fi_hy2.clone());

    let mut nl_bridge =
        parse_subscription_uri("trojan://p@93.184.216.51:443#NL%20Bridge", "s1").unwrap();
    nl_bridge.rtt_ms = 35;
    nodes.push(nl_bridge.clone());

    let pool: Vec<_> = nodes.iter().collect();
    let chosen = select_diverse_candidates(&pool, &HashMap::new(), &HashMap::new(), 4);
    assert_eq!(chosen.len(), 4);
    // Bucket 2 takes at most 2 DE nodes, then Bucket 4 takes FI Hy2, Bucket 5 takes NL Bridge!
    let ids: Vec<&str> = chosen.iter().map(|n| n.id.as_str()).collect();
    assert!(ids.contains(&fi_hy2.id.as_str()));
    assert!(ids.contains(&nl_bridge.id.as_str()));
    let de_count = chosen.iter().filter(|n| n.country == "DE").count();
    assert_eq!(de_count, 2);
}

#[test]
fn health_probe_stall_artifact_guard_matches_t12_contract() {
    assert!(is_health_probe_stall_artifact(158197, 6.0, 0.1));
    assert!(is_health_probe_stall_artifact(6166, 4.0, 3.5));
    assert!(is_health_probe_stall_artifact(100, 4.0, 2.5));
    assert!(!is_health_probe_stall_artifact(1200, 4.0, 0.1));
    assert!(!is_health_probe_stall_artifact(6500, 4.0, 0.1));
    assert!(is_health_probe_stall_artifact(6501, 4.0, 0.1));
    // Non-finite inputs must fail safely without corrupting stall detection or scores
    assert!(is_health_probe_stall_artifact(100, 4.0, f64::NAN));
    assert!(is_health_probe_stall_artifact(100, 4.0, f64::INFINITY));
    assert!(!is_health_probe_stall_artifact(100, f64::NAN, 0.0));
    assert!(!is_health_probe_stall_artifact(100, f64::INFINITY, 0.0));

    let n = parse_subscription_uri("trojan://p@example.org:443#TR", "s1").unwrap();
    let mut poisoned_q = ProfileQuality {
        ema_rtt: f64::NAN,
        race_rtt_ema: f64::INFINITY,
        race_payload_ema: f64::NAN,
        health_rtt_ema: f64::NEG_INFINITY,
        ok_streak: 0,
        fail_count: 0,
    };
    // Poisoned non-finite EMAs must be ignored (falling back to measured score 120 - 15 = 105)
    assert_eq!(smart_profile_score(&n, 120, 0, Some(&poisoned_q), 0), 105);
    // Recording a valid probe recovers poisoned EMAs cleanly
    record_probe_result(&mut poisoned_q, true, 90, ProbeKind::Race, 200);
    record_probe_result(&mut poisoned_q, true, 110, ProbeKind::Health, -1);
    assert_eq!(poisoned_q.race_rtt_ema, 90.0);
    assert_eq!(poisoned_q.race_payload_ema, 200.0);
    assert_eq!(poisoned_q.health_rtt_ema, 110.0);
}

#[test]
fn profile_tier_and_non_sub_tier_penalties_match_prober_ps1() {
    let n_sub = parse_subscription_uri(
        "trojan://pass123@example.org:443?sni=example.org#TR1",
        "sub1",
    )
    .unwrap();
    assert_eq!(profile_tier(None), 3);
    assert_eq!(profile_tier(Some(&n_sub)), 1);
    assert_eq!(
        smart_profile_score_with_tier(None, 50, 0, None, 0, None),
        999_999
    );

    assert_eq!(tier_penalty(0), 0.0);
    assert_eq!(tier_penalty(1), 0.0);
    assert_eq!(tier_penalty(2), 45.0);
    assert_eq!(tier_penalty(3), 140.0);
    assert_eq!(tier_penalty(4), 240.0);
    assert_eq!(tier_penalty(99), 240.0);

    let mut non_sub = n_sub.clone();
    non_sub.is_sub = false;
    // Default tier for non-null profile is 1 (+0) -> measured = 120 + 0.35*400 = 260
    assert_eq!(smart_profile_score(&non_sub, 120, 400, None, 0), 260);
    assert_eq!(
        smart_profile_score_with_tier(Some(&non_sub), 120, 400, None, 0, Some(1)),
        260
    );
    assert_eq!(
        smart_profile_score_with_tier(Some(&non_sub), 120, 400, None, 0, Some(2)),
        305 // +45
    );
    assert_eq!(
        smart_profile_score_with_tier(Some(&non_sub), 120, 400, None, 0, Some(3)),
        400 // +140
    );
    assert_eq!(
        smart_profile_score_with_tier(Some(&non_sub), 120, 400, None, 0, Some(4)),
        500 // +240
    );
    assert_eq!(
        smart_profile_score_with_tier(Some(&non_sub), 120, 400, None, 0, Some(7)),
        500 // >=4 => +240
    );
    // Combined with fail_streak (+150) and ok_streak>=3 (-20)
    let mut q = ProfileQuality::default();
    for _ in 0..3 {
        record_probe_result(&mut q, true, 120, ProbeKind::Race, 400);
    }
    assert_eq!(
        smart_profile_score_with_tier(Some(&non_sub), 120, 400, Some(&q), 1, Some(2)),
        435 // 260 + 45 + 150 - 20
    );
}

#[test]
fn penalty_tracker_enforces_90_180_360_cooldowns_clearing_and_auto_select_integration() {
    assert_eq!(penalty_cooldown_secs(0), 0);
    assert_eq!(penalty_cooldown_secs(1), 90);
    assert_eq!(penalty_cooldown_secs(2), 180);
    assert_eq!(penalty_cooldown_secs(3), 360);
    assert_eq!(penalty_cooldown_secs(10), 360);

    let mut tracker = ProfilePenaltyTracker::new();

    // Blank / whitespace / non-finite inputs are safe no-ops
    assert_eq!(tracker.mark_failed("", 100.0), None);
    assert_eq!(tracker.mark_failed("   ", 100.0), None);
    assert_eq!(tracker.mark_failed("p1", f64::NAN), None);
    assert_eq!(tracker.mark_failed("p1", f64::INFINITY), None);
    assert!(!tracker.is_penalized("", 100.0));
    assert!(!tracker.is_penalized("p1", f64::NAN));
    tracker.clear_penalty("   ");

    // Pre-seed ok_streak and stable_since_mono to verify mark_failed resets both
    tracker.record_probe("p1", true, 80, ProbeKind::Race, 150);
    tracker.record_probe("p1", true, 80, ProbeKind::Race, 150);
    tracker.set_stable_since_mono(50.0);
    assert_eq!(tracker.quality("p1").unwrap().ok_streak, 2);

    // Fail #1 -> 90s cooldown
    assert_eq!(tracker.mark_failed("p1", 100.0), Some((1, 90)));
    assert_eq!(tracker.fail_streak("p1"), 1);
    assert_eq!(tracker.stable_since_mono(), None);
    assert_eq!(tracker.quality("p1").unwrap().ok_streak, 0);
    assert_eq!(tracker.quality("p1").unwrap().fail_count, 1);
    assert!(tracker.is_penalized("p1", 100.0));
    assert!(tracker.is_penalized("p1", 189.999));
    assert!(!tracker.is_penalized("p1", 190.0)); // exact boundary is expired (< until)

    // Fail #2 -> 180s cooldown
    assert_eq!(tracker.mark_failed("p1", 200.0), Some((2, 180)));
    assert!(tracker.is_penalized("p1", 379.5));
    assert!(!tracker.is_penalized("p1", 380.0));

    // Fail #3 and #4 -> 360s cooldown cap
    assert_eq!(tracker.mark_failed("p1", 400.0), Some((3, 360)));
    assert!(tracker.is_penalized("p1", 759.9));
    assert!(!tracker.is_penalized("p1", 760.0));
    assert_eq!(tracker.mark_failed("p1", 800.0), Some((4, 360)));
    assert_eq!(tracker.fail_streak("p1"), 4);

    // Integration with auto_selectable_nodes via penalized_ids_at
    let n1 = parse_subscription_uri("trojan://p@1.1.1.3:443#DE%20One", "s1").unwrap();
    let n2 = parse_subscription_uri("trojan://p@1.1.1.4:443#FI%20Two", "s1").unwrap();
    tracker.mark_failed(&n1.id, 1000.0);
    let nodes = vec![n1.clone(), n2.clone()];
    let active_pen = tracker.penalized_ids_at(1050.0);
    let picked = auto_selectable_nodes(&nodes, None, &active_pen, false);
    assert_eq!(picked.len(), 1);
    assert_eq!(picked[0].id, n2.id);

    // Stability clearing: <90s does not clear, >=90s with RTT>=900 or -1 does not clear, >=90s with RTT<900 clears
    assert!(!tracker.clear_penalty_if_stable(&n1.id, 1010.0, 200)); // initializes stable_since_mono=1010
    assert!(tracker.is_penalized(&n1.id, 1050.0));
    assert!(!tracker.clear_penalty_if_stable(&n1.id, 1099.9, 200));
    assert!(!tracker.clear_penalty_if_stable(&n1.id, 1105.0, 900));
    assert!(!tracker.clear_penalty_if_stable(&n1.id, 1105.0, 0));
    assert!(!tracker.clear_penalty_if_stable(&n1.id, 1105.0, -1));
    assert!(tracker.clear_penalty_if_stable(&n1.id, 1100.0, 450));
    assert!(!tracker.is_penalized(&n1.id, 1050.0));
    assert_eq!(tracker.fail_streak(&n1.id), 0);

    // Clear-ProfilePenalty preserves quality history and stable_since_mono
    tracker.set_stable_since_mono(2000.0);
    tracker.clear_penalty("p1");
    assert_eq!(tracker.fail_streak("p1"), 0);
    assert!(!tracker.is_penalized("p1", 810.0));
    assert_eq!(tracker.stable_since_mono(), Some(2000.0));
    assert_eq!(tracker.quality("p1").unwrap().fail_count, 4);

    // Clear-AllProfilePenalties clears streaks, penalties, and stable_since_mono
    tracker.mark_failed("p2", 2100.0);
    tracker.set_stable_since_mono(2105.0);
    tracker.clear_all_penalties();
    assert!(tracker.fail_streaks().is_empty());
    assert!(!tracker.is_penalized("p2", 2110.0));
    assert_eq!(tracker.stable_since_mono(), None);
}

#[test]
fn degrade_anti_flap_requires_three_hits_enforces_cooldown_and_ignores_wall_jumps() {
    assert!(is_auto_preferred_profile(""));
    assert!(is_auto_preferred_profile("auto"));
    assert!(is_auto_preferred_profile("AUTO"));
    assert!(is_auto_preferred_profile("sub_auto_de"));
    assert!(!is_auto_preferred_profile("sub_s1_05a1cae9076a"));

    assert!(!is_degraded_health_probe(
        DEGRADE_RTT_THRESHOLD_MS - 1,
        false
    ));
    assert!(is_degraded_health_probe(DEGRADE_RTT_THRESHOLD_MS, false));
    assert!(!is_degraded_health_probe(
        DEGRADE_PAYLOAD_THRESHOLD_MS - 1,
        true
    ));
    assert!(is_degraded_health_probe(DEGRADE_PAYLOAD_THRESHOLD_MS, true));

    let mut af = DegradeAntiFlap::new();

    // Pinned manual profile stays healthy and resets streak
    assert_eq!(
        af.evaluate("sub_s1_pinned", 2500, false, 10.0, 0.1),
        DegradeDecision::Healthy
    );

    // Two degraded hits -> pending
    assert_eq!(
        af.evaluate("auto", 900, false, 10.0, 0.1),
        DegradeDecision::StreakPending { streak: 1 }
    );
    assert_eq!(
        af.evaluate("sub_auto_eu", 3000, true, 15.0, 0.2),
        DegradeDecision::StreakPending { streak: 2 }
    );
    // Wall jump >= 3.0s ignored without changing streak
    assert_eq!(
        af.evaluate("auto", 1500, false, 20.0, 3.0),
        DegradeDecision::IgnoredWallJump
    );
    assert_eq!(af.high_rtt_streak(), 2);

    // Third real hit triggers switch and starts 300s cooldown
    assert_eq!(
        af.evaluate("auto", 950, false, 25.0, 0.1),
        DegradeDecision::TriggerSwitch
    );
    assert_eq!(af.high_rtt_streak(), 0);
    assert_eq!(af.last_switch_mono(), Some(25.0));

    // Three more hits during 300s cooldown do NOT trigger switch
    assert_eq!(
        af.evaluate("auto", 1000, false, 100.0, 0.0),
        DegradeDecision::StreakPending { streak: 1 }
    );
    assert_eq!(
        af.evaluate("auto", 1000, false, 105.0, 0.0),
        DegradeDecision::StreakPending { streak: 2 }
    );
    assert_eq!(
        af.evaluate("auto", 1000, false, 324.9, 0.0),
        DegradeDecision::CooldownActive { streak: 3 }
    );
    // Once cooldown reaches >= 300s, next degraded hit triggers switch
    assert_eq!(
        af.evaluate("auto", 1000, false, 25.0 + DEGRADE_COOLDOWN_SEC, 0.0),
        DegradeDecision::TriggerSwitch
    );

    // Healthy probe resets partial streak
    assert_eq!(
        af.evaluate("auto", 1000, false, 400.0, 0.0),
        DegradeDecision::StreakPending { streak: 1 }
    );
    assert_eq!(
        af.evaluate("auto", 120, false, 405.0, 0.0),
        DegradeDecision::Healthy
    );
    assert_eq!(af.high_rtt_streak(), 0);
}
