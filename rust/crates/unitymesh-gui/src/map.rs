use std::collections::HashMap;
use std::net::{IpAddr, ToSocketAddrs};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::daemon_client::winhttp_get;
use crate::theme::{
    clamp01, ease_in_out_cubic, ease_in_out_quint, ease_out_cubic, ease_out_quint, lerp_f64,
    ColorRgba, COL_AMBER, COL_SAGE, COL_TEXT_MUTED,
};

pub const MAP_WORLD_WIDTH: f64 = 1440.0;

pub fn mercator_y(lat_deg: f64) -> f64 {
    let clamped = lat_deg.clamp(-80.0, 80.0);
    let rad = clamped * std::f64::consts::PI / 180.0;
    (std::f64::consts::FRAC_PI_4 + rad * 0.5).tan().ln()
}

pub fn map_world_min_merc_y() -> f64 {
    mercator_y(-62.0)
}

pub fn map_world_max_merc_y() -> f64 {
    mercator_y(80.0)
}

pub fn map_world_height() -> f64 {
    MAP_WORLD_WIDTH * (map_world_max_merc_y() - map_world_min_merc_y())
        / (2.0 * std::f64::consts::PI)
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Point2 {
    pub x: f64,
    pub y: f64,
}

impl Point2 {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

pub fn geo_to_canonical_world(lat: f64, lon: f64) -> Point2 {
    let min_m = map_world_min_merc_y();
    let max_m = map_world_max_merc_y();
    let wh = map_world_height();
    let x = ((lon + 180.0) / 360.0) * MAP_WORLD_WIDTH;
    let m = mercator_y(lat);
    let y = (1.0 - ((m - min_m) / (max_m - min_m).max(0.001))) * wh;
    Point2::new(x, y)
}

/// Evaluates a quadratic Bezier sub-curve on `[u0, u1]` via De Casteljau subdivision.
pub fn quad_sub_arc_segment(
    p0: Point2,
    ctrl: Point2,
    p1: Point2,
    u0: f64,
    u1: f64,
) -> (Point2, Point2, Point2) {
    let a0x = p0.x + (ctrl.x - p0.x) * u1;
    let a0y = p0.y + (ctrl.y - p0.y) * u1;
    let a1x = ctrl.x + (p1.x - ctrl.x) * u1;
    let a1y = ctrl.y + (p1.y - ctrl.y) * u1;
    let end_pt = Point2::new(a0x + (a1x - a0x) * u1, a0y + (a1y - a0y) * u1);

    let mut seg_start = p0;
    let mut seg_ctrl = Point2::new(a0x, a0y);
    if u0 > 0.001 && u1 > u0 {
        let v = u0 / u1;
        let q0x = p0.x + (a0x - p0.x) * v;
        let q0y = p0.y + (a0y - p0.y) * v;
        let q1x = a0x + (end_pt.x - a0x) * v;
        let q1y = a0y + (end_pt.y - a0y) * v;
        seg_start = Point2::new(q0x + (q1x - q0x) * v, q0y + (q1y - q0y) * v);
        seg_ctrl = Point2::new(q1x, q1y);
    }
    (seg_start, seg_ctrl, end_pt)
}

pub fn compute_route_camera_target(
    orig_lat: f64,
    orig_lon: f64,
    dest_lat: f64,
    dest_lon: f64,
    view_w: f64,
    view_h: f64,
    zoomed_in_origin: bool,
) -> (f64, f64, f64) {
    let w = view_w.max(60.0);
    let h = view_h.max(60.0);
    if zoomed_in_origin {
        let scale = w / ((16.0 / 360.0) * MAP_WORLD_WIDTH);
        let op = geo_to_canonical_world(orig_lat, orig_lon);
        return (op.x, op.y + (h * 0.06) / scale, scale.max(0.05).ln());
    }

    let is_europe_view = (-12.0..=58.0).contains(&orig_lon)
        && (35.0..=71.0).contains(&orig_lat)
        && (-12.0..=58.0).contains(&dest_lon)
        && (35.0..=71.0).contains(&dest_lat);

    let (ov_min_lon, ov_max_lon, ov_min_lat, ov_max_lat) = if is_europe_view {
        let mut min_lon: f64 = 3.0;
        let mut max_lon: f64 = 55.0;
        let mut min_lat: f64 = 40.5;
        let mut max_lat: f64 = 67.5;

        let lo_lon = orig_lon.min(dest_lon) - 8.0;
        let hi_lon = orig_lon.max(dest_lon) + 8.0;
        let lo_lat = orig_lat.min(dest_lat) - 5.5;
        let hi_lat = orig_lat.max(dest_lat) + 5.5;

        if lo_lon < min_lon {
            min_lon = lo_lon.max(-18.0);
        }
        if hi_lon > max_lon {
            max_lon = hi_lon.min(75.0);
        }
        if lo_lat < min_lat {
            min_lat = lo_lat.max(30.0);
        }
        if hi_lat > max_lat {
            max_lat = hi_lat.min(75.0);
        }
        (min_lon, max_lon, min_lat, max_lat)
    } else {
        let raw_min_lon = orig_lon.min(dest_lon);
        let raw_max_lon = orig_lon.max(dest_lon);
        let raw_min_lat = orig_lat.min(dest_lat);
        let raw_max_lat = orig_lat.max(dest_lat);
        let lon_span = (raw_max_lon - raw_min_lon).max(22.0);
        let lat_span = (raw_max_lat - raw_min_lat).max(14.0);
        let lon_pad = (lon_span * 0.28).max(14.0);
        let lat_pad_bot = (lat_span * 0.34).max(12.0);
        let lat_pad_top = (lat_span * 0.28).max(10.0);
        (
            (raw_min_lon - lon_pad).max(-176.0),
            (raw_max_lon + lon_pad).min(176.0),
            (raw_min_lat - lat_pad_bot).max(-58.0),
            (raw_max_lat + lat_pad_top).min(78.0),
        )
    };

    let p_bl = geo_to_canonical_world(ov_min_lat, ov_min_lon);
    let p_tr = geo_to_canonical_world(ov_max_lat, ov_max_lon);
    let box_w = (p_tr.x - p_bl.x).abs().max(1.0);
    let box_h = (p_bl.y - p_tr.y).abs().max(1.0);
    let fit_scale = (w / box_w).min(h / box_h);
    (
        (p_bl.x + p_tr.x) * 0.5,
        (p_bl.y + p_tr.y) * 0.5,
        fit_scale.max(0.05).ln(),
    )
}

pub fn compute_mid_origin_camera_target(
    orig_lat: f64,
    orig_lon: f64,
    from_log_scale: f64,
    to_log_scale: f64,
    view_w: f64,
    view_h: f64,
) -> (f64, f64, f64) {
    let w = view_w.max(60.0);
    let h = view_h.max(60.0);
    let breathe_cap = (w / ((24.0 / 360.0) * MAP_WORLD_WIDTH)).ln();
    let max_in_cap = (w / ((18.0 / 360.0) * MAP_WORLD_WIDTH)).ln();
    let min_out_floor = from_log_scale.min(to_log_scale) - 0.10;
    let desired_log = (from_log_scale.max(to_log_scale) + 0.30).min(breathe_cap);
    let out_log_scale = desired_log.min(max_in_cap).max(min_out_floor);
    let mid_scale = out_log_scale.exp().max(0.05);
    let op = geo_to_canonical_world(orig_lat, orig_lon);
    (op.x, op.y + (h * 0.04) / mid_scale, out_log_scale)
}

/// Complete vector coastline rings ported verbatim from `MainWindow.Map.cs`.
pub const COAST_LAND_RINGS: &[&[(f64, f64)]] = &[
    // 1. Full Eurasia mainland
    &[
        (43.5, -5.0),
        (45.5, -1.2),
        (48.4, -4.5),
        (50.0, 1.5),
        (51.2, 3.0),
        (53.2, 4.9),
        (53.6, 8.6),
        (55.5, 8.1),
        (57.1, 8.6),
        (57.7, 10.6),
        (56.1, 10.3),
        (55.4, 9.7),
        (54.4, 10.2),
        (54.0, 11.0),
        (54.4, 13.7),
        (53.9, 14.3),
        (54.8, 18.4),
        (54.4, 19.7),
        (55.0, 20.5),
        (55.7, 21.1),
        (57.6, 21.7),
        (57.0, 24.1),
        (57.9, 24.4),
        (59.4, 24.7),
        (59.4, 28.0),
        (59.95, 30.2),
        (60.5, 28.0),
        (60.2, 24.94),
        (60.0, 22.8),
        (60.5, 21.3),
        (62.5, 21.2),
        (63.8, 22.8),
        (65.0, 25.4),
        (65.8, 24.2),
        (65.6, 22.2),
        (63.8, 20.3),
        (62.4, 17.4),
        (60.7, 17.2),
        (59.3, 18.4),
        (57.7, 16.7),
        (56.2, 15.6),
        (55.4, 14.2),
        (55.6, 12.9),
        (56.1, 12.6),
        (57.7, 11.8),
        (59.1, 10.7),
        (58.0, 7.5),
        (59.0, 5.6),
        (60.4, 5.3),
        (62.5, 6.2),
        (64.0, 10.0),
        (67.3, 14.4),
        (69.6, 18.9),
        (71.1, 25.8),
        (70.4, 31.1),
        (69.1, 33.4),
        (69.0, 36.5),
        (67.2, 41.2),
        (66.1, 38.0),
        (66.7, 33.0),
        (65.2, 34.7),
        (64.0, 38.0),
        (64.7, 40.5),
        (66.0, 39.8),
        (67.9, 44.2),
        (66.8, 44.5),
        (67.6, 48.0),
        (68.9, 53.0),
        (69.7, 60.5),
        (72.8, 70.0),
        (73.5, 85.0),
        (77.5, 104.0),
        (73.5, 125.0),
        (71.0, 150.0),
        (68.8, 172.0),
        (64.5, 172.0),
        (60.0, 165.0),
        (51.0, 156.7),
        (61.5, 162.0),
        (59.5, 143.0),
        (54.0, 138.0),
        (43.0, 132.0),
        (38.0, 128.5),
        (35.1, 129.0),
        (35.0, 126.5),
        (39.5, 124.0),
        (37.5, 122.0),
        (31.2, 121.9),
        (23.0, 116.5),
        (21.5, 108.5),
        (16.0, 108.2),
        (8.6, 105.0),
        (13.5, 100.5),
        (1.3, 103.8),
        (6.5, 100.0),
        (16.5, 97.6),
        (16.0, 94.3),
        (22.3, 91.8),
        (21.6, 89.0),
        (16.5, 82.2),
        (13.0, 80.3),
        (8.1, 77.5),
        (15.4, 73.8),
        (19.1, 72.8),
        (21.5, 72.2),
        (20.7, 70.4),
        (23.0, 68.9),
        (24.8, 67.0),
        (25.4, 57.5),
        (27.1, 56.3),
        (30.0, 48.5),
        (25.3, 51.5),
        (25.2, 55.3),
        (22.5, 59.8),
        (17.0, 54.1),
        (12.6, 43.5),
        (21.5, 39.1),
        (29.5, 34.9),
        (28.0, 33.7),
        (31.2, 32.5),
        (33.9, 35.5),
        (36.8, 35.8),
        (36.5, 34.0),
        (36.8, 27.3),
        (40.1, 26.4),
        (40.9, 25.0),
        (37.9, 23.7),
        (36.8, 22.5),
        (39.6, 20.1),
        (43.5, 16.4),
        (45.6, 13.8),
        (41.1, 16.9),
        (38.0, 15.6),
        (41.9, 12.5),
        (44.4, 8.9),
        (43.3, 5.4),
        (41.4, 2.2),
        (36.1, -5.3),
        (38.7, -9.4),
    ],
    // 2. Africa mainland
    &[
        (35.8, -5.8),
        (36.8, 3.0),
        (37.3, 9.8),
        (33.9, 10.8),
        (31.2, 20.0),
        (31.2, 32.3),
        (27.5, 34.0),
        (19.6, 37.2),
        (15.6, 39.5),
        (12.6, 43.3),
        (11.8, 51.3),
        (2.0, 45.3),
        (-4.0, 39.7),
        (-11.0, 40.5),
        (-19.8, 35.0),
        (-26.0, 32.6),
        (-34.0, 25.6),
        (-34.8, 20.0),
        (-33.9, 18.4),
        (-22.9, 14.5),
        (-12.5, 13.4),
        (-5.8, 12.2),
        (4.0, 9.5),
        (6.4, 3.4),
        (4.8, -7.5),
        (8.5, -13.2),
        (14.7, -17.4),
        (21.0, -17.0),
        (30.4, -9.6),
        (34.0, -6.8),
    ],
    // 3. North & Central America mainland
    &[
        (66.0, -168.0),
        (71.3, -156.8),
        (70.0, -130.0),
        (68.5, -95.0),
        (63.0, -90.0),
        (52.0, -80.5),
        (62.5, -77.5),
        (59.0, -64.0),
        (52.0, -55.6),
        (46.5, -60.5),
        (44.6, -63.6),
        (41.7, -70.0),
        (40.7, -74.0),
        (35.2, -75.5),
        (30.3, -81.4),
        (25.2, -80.3),
        (27.8, -82.8),
        (30.0, -88.0),
        (29.0, -94.8),
        (22.0, -97.7),
        (19.2, -96.1),
        (21.4, -87.0),
        (16.0, -88.5),
        (15.0, -83.2),
        (9.0, -79.5),
        (7.5, -80.5),
        (14.0, -91.5),
        (16.8, -99.9),
        (23.2, -106.4),
        (31.5, -114.5),
        (23.0, -110.0),
        (32.5, -117.1),
        (37.8, -122.4),
        (48.4, -124.7),
        (55.0, -133.0),
        (60.5, -149.5),
        (54.5, -163.0),
        (60.0, -166.0),
    ],
    // 4. South America mainland
    &[
        (11.0, -74.8),
        (12.2, -71.5),
        (10.5, -62.0),
        (5.0, -52.5),
        (0.5, -49.0),
        (-3.7, -38.5),
        (-6.0, -35.0),
        (-13.0, -38.5),
        (-23.0, -43.2),
        (-33.7, -53.4),
        (-35.0, -57.0),
        (-42.5, -64.0),
        (-52.0, -68.5),
        (-55.0, -67.0),
        (-52.5, -75.0),
        (-42.0, -74.0),
        (-33.0, -71.6),
        (-18.5, -70.4),
        (-12.0, -77.1),
        (-4.5, -81.3),
        (-1.5, -80.8),
        (5.0, -77.5),
        (8.5, -77.3),
    ],
    // 5. Australia mainland
    &[
        (-12.4, 130.8),
        (-12.2, 136.8),
        (-17.0, 139.0),
        (-10.8, 142.5),
        (-19.3, 146.8),
        (-27.5, 153.5),
        (-33.9, 151.3),
        (-37.5, 150.0),
        (-38.5, 144.8),
        (-35.0, 138.5),
        (-32.0, 133.0),
        (-33.9, 121.9),
        (-34.4, 115.1),
        (-32.0, 115.8),
        (-22.0, 114.1),
        (-18.0, 122.2),
    ],
    // 6. Greenland
    &[
        (60.0, -44.0),
        (65.5, -37.5),
        (72.0, -22.0),
        (81.5, -18.0),
        (82.8, -35.0),
        (78.0, -68.0),
        (73.0, -56.0),
        (64.2, -51.7),
    ],
    // 7. Great Britain
    &[
        (50.1, -5.5),
        (51.4, -3.2),
        (52.8, -4.1),
        (54.5, -3.5),
        (56.0, -4.8),
        (58.6, -3.1),
        (57.6, -1.8),
        (56.0, -2.7),
        (54.5, -0.8),
        (52.7, 1.7),
        (51.1, 1.4),
        (50.6, -1.8),
    ],
    // 8. Ireland
    &[
        (51.6, -9.5),
        (53.2, -9.8),
        (55.2, -7.4),
        (54.6, -5.6),
        (52.2, -6.4),
    ],
    // 9. Iceland
    &[
        (63.4, -19.0),
        (64.2, -22.5),
        (66.2, -23.0),
        (66.3, -15.0),
        (64.5, -14.0),
    ],
    // 10. Japan
    &[
        (31.4, 130.5),
        (33.8, 130.2),
        (35.5, 135.5),
        (38.5, 139.5),
        (43.4, 141.3),
        (45.4, 141.9),
        (43.2, 145.6),
        (41.3, 141.4),
        (38.3, 141.5),
        (35.6, 140.8),
        (34.4, 136.9),
        (32.8, 132.8),
    ],
    // 11. Madagascar
    &[
        (-12.0, 49.3),
        (-15.5, 50.4),
        (-24.5, 47.2),
        (-25.5, 45.2),
        (-20.3, 44.3),
        (-15.7, 46.3),
    ],
    // 12. Sri Lanka
    &[(9.7, 80.1), (8.0, 81.6), (6.0, 80.5), (7.2, 79.8)],
    // 13. Sumatra
    &[
        (5.5, 95.3),
        (3.5, 99.0),
        (-1.0, 104.2),
        (-5.9, 105.9),
        (-5.5, 104.5),
        (1.5, 98.0),
    ],
    // 14. Java
    &[
        (-6.0, 105.9),
        (-6.9, 112.8),
        (-8.5, 114.4),
        (-8.2, 111.0),
        (-7.0, 106.5),
    ],
    // 15. Borneo
    &[
        (6.9, 117.0),
        (5.2, 119.0),
        (-3.5, 116.2),
        (-3.4, 111.0),
        (1.5, 109.2),
        (4.2, 113.8),
    ],
    // 16. Papua New Guinea
    &[
        (-1.5, 131.0),
        (-2.5, 141.0),
        (-6.5, 147.5),
        (-10.5, 150.5),
        (-8.5, 143.0),
        (-4.5, 135.5),
    ],
    // 17. New Zealand
    &[
        (-34.5, 172.7),
        (-37.7, 178.5),
        (-41.3, 175.2),
        (-46.5, 168.0),
        (-43.0, 170.5),
        (-38.5, 174.5),
    ],
    // 18. Taiwan
    &[(25.3, 121.6), (22.0, 120.8), (23.0, 120.1), (24.8, 121.0)],
    // 19. Philippines Luzon
    &[
        (18.5, 121.2),
        (14.0, 123.8),
        (12.8, 123.5),
        (14.6, 120.4),
        (17.5, 120.4),
    ],
    // 20. Cuba
    &[
        (21.8, -84.9),
        (23.2, -81.0),
        (20.2, -74.2),
        (19.9, -77.5),
        (21.5, -82.0),
    ],
    // 21. Zealand
    &[(55.1, 11.4), (56.0, 12.6), (55.5, 12.4), (55.0, 12.1)],
    // 22. Gotland
    &[(57.0, 18.2), (57.9, 19.0), (57.4, 18.8)],
];

pub const SEA_CUTOUT_RINGS: &[&[(f64, f64)]] = &[
    // Black Sea + Sea of Azov
    &[
        (41.15, 29.05),
        (42.1, 27.9),
        (43.2, 27.95),
        (44.2, 28.65),
        (45.2, 29.7),
        (46.45, 30.75),
        (46.6, 32.3),
        (46.1, 33.4),
        (45.4, 32.5),
        (44.5, 33.5),
        (44.4, 34.15),
        (45.0, 35.4),
        (45.2, 36.45),
        (45.42, 36.68),
        (45.7, 35.0),
        (46.2, 35.1),
        (46.75, 36.8),
        (47.08, 37.55),
        (47.18, 39.25),
        (46.9, 38.9),
        (46.7, 38.25),
        (45.9, 38.0),
        (45.35, 37.05),
        (44.9, 37.3),
        (44.65, 37.8),
        (44.1, 39.05),
        (43.58, 39.72),
        (42.9, 41.0),
        (41.65, 41.63),
        (41.02, 39.72),
        (41.32, 36.33),
        (42.02, 35.15),
        (41.9, 33.9),
        (41.2, 31.4),
    ],
    // Caspian Sea
    &[
        (36.7, 53.0),
        (37.5, 49.5),
        (40.4, 50.0),
        (44.0, 47.6),
        (46.4, 48.2),
        (47.0, 52.0),
        (44.8, 51.0),
        (41.6, 52.6),
        (39.0, 53.3),
    ],
    // Lake Ladoga
    &[(60.0, 31.1), (61.1, 30.0), (61.7, 31.5), (60.8, 32.8)],
];

const RU_CITY_MAP: &[(&str, &str)] = &[
    ("rostov-on-don", "Ростов-на-Дону"),
    ("rostov on don", "Ростов-на-Дону"),
    ("moscow", "Москва"),
    ("saint petersburg", "Санкт-Петербург"),
    ("st petersburg", "Санкт-Петербург"),
    ("st. petersburg", "Санкт-Петербург"),
    ("krasnodar", "Краснодар"),
    ("kazan", "Казань"),
    ("novosibirsk", "Новосибирск"),
    ("yekaterinburg", "Екатеринбург"),
    ("ekaterinburg", "Екатеринбург"),
    ("nizhny novgorod", "Нижний Новгород"),
    ("samara", "Самара"),
    ("voronezh", "Воронеж"),
    ("volgograd", "Волгоград"),
    ("sochi", "Сочи"),
    ("ufa", "Уфа"),
    ("perm", "Пермь"),
    ("chelyabinsk", "Челябинск"),
    ("omsk", "Омск"),
    ("krasnoyarsk", "Красноярск"),
    ("kaliningrad", "Калининград"),
    ("murmansk", "Мурманск"),
    ("vladivostok", "Владивосток"),
    ("saratov", "Саратов"),
    ("tyumen", "Тюмень"),
    ("tolyatti", "Тольятти"),
    ("izhevsk", "Ижевск"),
    ("barnaul", "Барнаул"),
    ("ulyanovsk", "Ульяновск"),
    ("irkutsk", "Иркутск"),
    ("khabarovsk", "Хабаровск"),
    ("yaroslavl", "Ярославль"),
    ("makhachkala", "Махачкала"),
    ("tomsk", "Томск"),
    ("orenburg", "Оренбург"),
    ("kemerovo", "Кемерово"),
    ("novokuznetsk", "Новокузнецк"),
    ("ryazan", "Рязань"),
    ("astrakhan", "Астрахань"),
    ("penza", "Пенза"),
    ("lipetsk", "Липецк"),
    ("tula", "Тула"),
    ("kirov", "Киров"),
    ("cheboksary", "Чебоксары"),
    ("kursk", "Курск"),
    ("stavropol", "Ставрополь"),
    ("belgorod", "Белгород"),
    ("taganrog", "Таганрог"),
    ("shakhty", "Шахты"),
    ("helsinki", "Хельсинки"),
    ("stockholm", "Стокгольм"),
    ("frankfurt", "Франкфурт"),
    ("frankfurt am main", "Франкфурт"),
    ("amsterdam", "Амстердам"),
    ("warsaw", "Варшава"),
    ("berlin", "Берлин"),
    ("minsk", "Минск"),
    ("almaty", "Алматы"),
    ("astana", "Астана"),
    ("paris", "Париж"),
    ("london", "Лондон"),
    ("vienna", "Вена"),
    ("prague", "Прага"),
    ("zurich", "Цюрих"),
    ("tallinn", "Таллин"),
    ("riga", "Рига"),
    ("vilnius", "Вильнюс"),
    ("istanbul", "Стамбул"),
    ("singapore", "Сингапур"),
    ("tokyo", "Токио"),
    ("new york", "Нью-Йорк"),
    ("los angeles", "Лос-Анджелес"),
    ("milan", "Милан"),
    ("madrid", "Мадрид"),
    ("sofia", "София"),
    ("bucharest", "Бухарест"),
    ("oslo", "Осло"),
    ("copenhagen", "Копенгаген"),
    ("dublin", "Дублин"),
    ("brussels", "Брюссель"),
    ("lisbon", "Лиссабон"),
    ("nuremberg", "Нюрнберг"),
    ("falkenstein", "Фалькенштейн"),
    ("munich", "Мюнхен"),
    ("düsseldorf", "Дюссельдорф"),
    ("dusseldorf", "Дюссельдорф"),
    ("rotterdam", "Роттердам"),
    ("the hague", "Гаага"),
    ("malmö", "Мальмё"),
    ("malmo", "Мальмё"),
    ("gothenburg", "Гётеборг"),
    ("espoo", "Эспоо"),
    ("tampere", "Тампере"),
    ("kista", "Стокгольм"),
    ("solna", "Стокгольм"),
    ("bromma", "Стокгольм"),
    ("bangalore", "Бангалор"),
    ("bengaluru", "Бангалор"),
    ("mumbai", "Мумбаи"),
    ("delhi", "Дели"),
    ("new delhi", "Дели"),
    ("chennai", "Ченнаи"),
    ("hyderabad", "Хайдарабад"),
    ("seoul", "Сеул"),
    ("hong kong", "Гонконг"),
    ("bangkok", "Бангкок"),
    ("dubai", "Дубай"),
    ("sydney", "Сидней"),
    ("toronto", "Торонто"),
    ("são paulo", "Сан-Паулу"),
    ("sao paulo", "Сан-Паулу"),
    ("kyiv", "Киев"),
    ("kiev", "Киев"),
    ("lagos", "Лагос"),
];

pub fn clean_russian_city_name(raw_city: &str, raw_region: &str) -> String {
    let mut s = raw_city
        .trim()
        .replace(['\u{00AB}', '\u{00BB}', '"', '\''], "")
        .trim()
        .to_string();
    const PREFIXES: &[&str] = &[
        "муниципальное образование ",
        "городской округ ",
        "городское поселение ",
        "сельское поселение ",
        "рабочий посёлок ",
        "посёлок городского типа ",
        "город ",
        "г. ",
    ];
    let mut changed = true;
    while changed && !s.is_empty() {
        changed = false;
        let low = s.to_lowercase();
        for &pref in PREFIXES {
            if low.starts_with(pref) {
                s = s[pref.len()..].trim().to_string();
                changed = true;
                break;
            }
        }
    }
    if !s.is_empty() {
        let low = s.to_lowercase();
        if let Some((_, mapped)) = RU_CITY_MAP.iter().find(|(k, _)| *k == low) {
            s = (*mapped).to_string();
        }
    }
    if s.is_empty() && !raw_region.trim().is_empty() {
        s = raw_region.trim().to_string();
    }
    s
}

pub fn try_guess_city_from_label(label: &str) -> Option<(&'static str, f64, f64)> {
    let l = label.trim().to_lowercase();
    if l.is_empty() {
        return None;
    }
    const RULES: &[(&[&str], &str, f64, f64)] = &[
        (
            &["швец", "sweden", "stockholm", "стокгольм", "🇸🇪"],
            "Стокгольм",
            59.3293,
            18.0686,
        ),
        (
            &[
                "нидерланд",
                "голланд",
                "netherlands",
                "holland",
                "amsterdam",
                "амстердам",
                "🇳🇱",
            ],
            "Амстердам",
            52.3676,
            4.9041,
        ),
        (
            &[
                "герман",
                "germany",
                "frankfurt",
                "франкфурт",
                "berlin",
                "берлин",
                "munich",
                "мюнхен",
                "nuremberg",
                "🇩🇪",
            ],
            "Франкфурт",
            50.1109,
            8.6821,
        ),
        (
            &["финлянд", "finland", "helsinki", "хельсинки", "🇫🇮"],
            "Хельсинки",
            60.1699,
            24.9384,
        ),
        (
            &["польш", "poland", "warsaw", "варшава", "🇵🇱"],
            "Варшава",
            52.2297,
            21.0122,
        ),
        (
            &["франц", "france", "paris", "париж", "🇫🇷"],
            "Париж",
            48.8566,
            2.3522,
        ),
        (
            &["великобрит", "англ", "britain", "london", "лондон", "🇬🇧"],
            "Лондон",
            51.5072,
            -0.1276,
        ),
        (
            &[
                "сша",
                "америк",
                "usa",
                "united states",
                "new york",
                "нью-йорк",
                "🇺🇸",
            ],
            "Нью-Йорк",
            40.7128,
            -74.0060,
        ),
        (
            &["турц", "turkey", "istanbul", "стамбул", "🇹🇷"],
            "Стамбул",
            41.0082,
            28.9784,
        ),
        (
            &["япон", "japan", "tokyo", "токио", "🇯🇵"],
            "Токио",
            35.6762,
            139.6503,
        ),
        (
            &["сингапур", "singapore", "🇸🇬"],
            "Сингапур",
            1.3521,
            103.8198,
        ),
        (
            &["швейцар", "switzerland", "zurich", "цюрих", "🇨🇭"],
            "Цюрих",
            47.3769,
            8.5417,
        ),
        (
            &["эстон", "estonia", "tallinn", "таллин", "🇪🇪"],
            "Таллин",
            59.4370,
            24.7536,
        ),
        (
            &["латв", "latvia", "riga", "рига", "🇱🇻"],
            "Рига",
            56.9496,
            24.1052,
        ),
        (
            &["литв", "lithuania", "vilnius", "вильнюс", "🇱🇹"],
            "Вильнюс",
            54.6872,
            25.2797,
        ),
        (
            &["чех", "czech", "prague", "прага", "🇨🇿"],
            "Прага",
            50.0755,
            14.4378,
        ),
        (
            &["австр", "austria", "vienna", "вена", "🇦🇹"],
            "Вена",
            48.2082,
            16.3738,
        ),
        (
            &["итал", "italy", "milan", "милан", "🇮🇹"],
            "Милан",
            45.4642,
            9.1900,
        ),
        (
            &["испан", "spain", "madrid", "мадрид", "🇪🇸"],
            "Мадрид",
            40.4168,
            -3.7038,
        ),
        (
            &["казах", "kazakhstan", "almaty", "алматы", "🇰🇿"],
            "Алматы",
            43.2220,
            76.8512,
        ),
        (
            &["норвег", "norway", "oslo", "осло", "🇳🇴"],
            "Осло",
            59.9139,
            10.7522,
        ),
        (
            &["дани", "denmark", "copenhagen", "копенгаген", "🇩🇰"],
            "Копенгаген",
            55.6761,
            12.5683,
        ),
        (
            &["ирланд", "ireland", "dublin", "дублин", "🇮🇪"],
            "Дублин",
            53.3498,
            -6.2603,
        ),
        (
            &[
                "инди",
                "india",
                "bangalore",
                "bengaluru",
                "бангалор",
                "mumbai",
                "мумбаи",
                "🇮🇳",
            ],
            "Бангалор",
            12.9716,
            77.5946,
        ),
        (
            &["нигер", "nigeria", "lagos", "лагос", "🇳🇬"],
            "Лагос",
            6.5244,
            3.3792,
        ),
        (
            &["украин", "ukraine", "kyiv", "kiev", "киев", "🇺🇦"],
            "Киев",
            50.4501,
            30.5234,
        ),
        (
            &["оаэ", "эмират", "dubai", "дубай", "uae", "🇦🇪"],
            "Дубай",
            25.2048,
            55.2708,
        ),
        (
            &["коре", "korea", "seoul", "сеул", "🇰🇷"],
            "Сеул",
            37.5665,
            126.9780,
        ),
        (
            &["гонконг", "hong kong", "🇭🇰"],
            "Гонконг",
            22.3193,
            114.1694,
        ),
        (
            &["австрал", "australia", "sydney", "сидней", "🇦🇺"],
            "Сидней",
            -33.8688,
            151.2093,
        ),
        (
            &["канад", "canada", "toronto", "торонто", "🇨🇦"],
            "Торонто",
            43.6532,
            -79.3832,
        ),
    ];
    for &(pats, city, lat, lon) in RULES {
        if pats.iter().any(|p| l.contains(p)) {
            return Some((city, lat, lon));
        }
    }
    None
}

#[derive(Debug, Clone)]
pub struct GeoLookup {
    pub ip: String,
    pub city: String,
    pub lat: f64,
    pub lon: f64,
    pub is_fallback: bool,
}

pub fn parse_geo_response_json(raw: &str, allow_region_fallback: bool) -> Option<GeoLookup> {
    if raw.trim().is_empty() {
        return None;
    }
    let v: Value = serde_json::from_str(raw).ok()?;
    let obj = v.as_object()?;
    if obj.get("success").and_then(|x| x.as_bool()) == Some(false) {
        return None;
    }
    if let Some(st) = obj.get("status").and_then(|x| x.as_str()) {
        if !st.eq_ignore_ascii_case("success") {
            return None;
        }
    }
    let get_num = |k: &str| -> Option<f64> {
        obj.get(k).and_then(|x| {
            x.as_f64()
                .or_else(|| x.as_str().and_then(|s| s.parse().ok()))
        })
    };
    let (lat, lon) = get_num("latitude")
        .zip(get_num("longitude"))
        .or_else(|| get_num("lat").zip(get_num("lon")))?;
    let raw_city = obj.get("city").and_then(|x| x.as_str()).unwrap_or("");
    let mut fallback = if allow_region_fallback {
        obj.get("region").and_then(|x| x.as_str()).unwrap_or("")
    } else {
        ""
    };
    if fallback.is_empty() {
        fallback = obj.get("country").and_then(|x| x.as_str()).unwrap_or("");
    }
    let city = clean_russian_city_name(raw_city, fallback);
    if city.is_empty() {
        return None;
    }
    let ip = obj
        .get("ip")
        .or_else(|| obj.get("query"))
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    Some(GeoLookup {
        ip,
        city,
        lat,
        lon,
        is_fallback: false,
    })
}

/// Fetches the user's real direct (bypassing VPN) city & IP via WinHTTP (`NO_PROXY`).
pub fn fetch_origin_geo_direct() -> Option<GeoLookup> {
    for url in [
        "https://ipwho.is/?lang=ru",
        "https://get.geojs.io/v1/ip/geo.json",
    ] {
        if let Some(raw) = winhttp_get(url, None, 4500) {
            if let Some(g) = parse_geo_response_json(&raw, true) {
                return Some(g);
            }
        }
    }
    None
}

/// Resolves VPN destination city & coordinates (proxied via `:10813`, then server IP lookup, then label guess).
pub fn fetch_dest_geo(
    active_profile_label: &str,
    server_host: &str,
    vpn_enabled: bool,
) -> GeoLookup {
    if vpn_enabled {
        let proxy = Some("http://127.0.0.1:10813");
        for url in [
            "https://ipwho.is/?lang=ru",
            "https://get.geojs.io/v1/ip/geo.json",
            "http://ip-api.com/json/?lang=ru&fields=status,city,country,lat,lon,query",
        ] {
            if let Some(raw) = winhttp_get(url, proxy, 4500) {
                if let Some(g) = parse_geo_response_json(&raw, false) {
                    return g;
                }
            }
        }
    }

    if !server_host.trim().is_empty() {
        let clean = server_host.trim().trim_matches(|c| c == '[' || c == ']');
        let query_host = if clean.parse::<IpAddr>().is_ok() {
            clean.to_string()
        } else {
            (clean, 443)
                .to_socket_addrs()
                .ok()
                .and_then(|mut it| it.find(|a| a.is_ipv4()).map(|a| a.ip().to_string()))
                .unwrap_or_else(|| clean.to_string())
        };
        let url = format!("https://ipwho.is/{query_host}?lang=ru");
        if let Some(raw) = winhttp_get(&url, None, 4000) {
            if let Some(g) = parse_geo_response_json(&raw, false) {
                return g;
            }
        }
    }

    if let Some((city, lat, lon)) = try_guess_city_from_label(active_profile_label) {
        return GeoLookup {
            ip: String::new(),
            city: city.to_string(),
            lat,
            lon,
            is_fallback: true,
        };
    }

    GeoLookup {
        ip: String::new(),
        city: "Европа".to_string(),
        lat: 50.1109,
        lon: 8.6821,
        is_fallback: vpn_enabled,
    }
}

#[derive(Debug, Clone)]
pub struct DestGeoEntry {
    pub city: String,
    pub lat: f64,
    pub lon: f64,
    pub saved_at: Instant,
    pub is_fallback: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapVisualMode {
    Off,
    On,
    Starting,
    TransitionOn,
    TransitionOff,
    Offline,
}

/// Complete finite-duration camera, route-arc, ripple, and power-orbit animation state.
/// When `is_animating()` is `false`, the GUI kills its animation timer completely (0% CPU/GPU).
pub struct MapState {
    pub origin_ip: String,
    pub origin_city: String,
    pub origin_lat: f64,
    pub origin_lon: f64,
    pub has_origin_geo: bool,
    pub last_origin_ok: Option<Instant>,

    pub dest_city: String,
    pub dest_lat: f64,
    pub dest_lon: f64,
    pub disp_dest_city: String,
    pub disp_dest_lat: f64,
    pub disp_dest_lon: f64,

    pub resolved_dest_key: String,
    pub dest_cache: HashMap<String, DestGeoEntry>,

    pub visual_mode: MapVisualMode,
    pub target_show_route: bool,
    pub initial_synced: bool,

    pub cam_initialized: bool,
    pub cam_cx: f64,
    pub cam_cy: f64,
    pub cam_log_scale: f64,
    cam_from_cx: f64,
    cam_from_cy: f64,
    cam_from_log_scale: f64,
    cam_to_cx: f64,
    cam_to_cy: f64,
    cam_to_log_scale: f64,

    pub camera_zoom: f64,
    pub arc_progress: f64,
    anim_from_zoom: f64,
    anim_to_zoom: f64,
    anim_from_arc: f64,
    anim_to_arc: f64,
    anim_start: Instant,
    anim_dur_ms: f64,
    anim_expanding: bool,
    pub anim_active: bool,

    // Switch animation (retract to origin -> swap dest -> launch)
    pub switch_active: bool,
    pub retract_hold_at_origin: bool,
    switch_launch_only: bool,
    pub switch_swapped: bool,
    switch_lock_ripple_fired: bool,
    switch_start: Instant,
    switch_dur_ms: f64,
    switch_from_arc: f64,
    sw_from_cx: f64,
    sw_from_cy: f64,
    sw_from_log_scale: f64,
    sw_mid_cx: f64,
    sw_mid_cy: f64,
    sw_mid_log_scale: f64,
    sw_to_cx: f64,
    sw_to_cy: f64,
    sw_to_log_scale: f64,

    // Arrival/departure ripples
    pub ripple_active: bool,
    pub ripple_on_dest: bool,
    pub ripple_progress: f64,
    ripple_start: Instant,
    ripple_dur_ms: f64,

    // Smooth arc color blend
    pub color_current: ColorRgba,
    color_from: ColorRgba,
    color_to: ColorRgba,
    color_start: Instant,
    color_dur_ms: f64,
    pub color_blend_active: bool,

    // Connecting pulse comet (ONLY while connecting/transition_on)
    pub connecting_pulse_active: bool,
    pulse_start: Instant,
    pub pulse_head_u: f64,

    // Power button orbital ring + confirmation wave + press detent
    pub power_orbit_active: bool,
    pub power_orbit_opacity: f64,
    pub power_orbit_angle: f64,
    power_orbit_last: Instant,

    pub power_pulse_active: bool,
    pub power_pulse_scale: f64,
    pub power_pulse_opacity: f64,
    pub power_pulse_color: ColorRgba,
    power_pulse_start: Instant,
    power_pulse_dur_ms: f64,

    pub power_detent_active: bool,
    pub power_detent_scale: f64,
    power_detent_start: Instant,
}

impl Default for MapState {
    fn default() -> Self {
        let now = Instant::now();
        let init_col = ColorRgba::from_argb(COL_TEXT_MUTED);
        Self {
            origin_ip: String::new(),
            origin_city: "Определяем...".to_string(),
            origin_lat: 55.7558,
            origin_lon: 37.6173,
            has_origin_geo: false,
            last_origin_ok: None,

            dest_city: "Европа".to_string(),
            dest_lat: 50.1109,
            dest_lon: 8.6821,
            disp_dest_city: "Европа".to_string(),
            disp_dest_lat: 50.1109,
            disp_dest_lon: 8.6821,

            resolved_dest_key: String::new(),
            dest_cache: HashMap::new(),

            visual_mode: MapVisualMode::Off,
            target_show_route: false,
            initial_synced: false,

            cam_initialized: false,
            cam_cx: 0.0,
            cam_cy: 0.0,
            cam_log_scale: 0.0,
            cam_from_cx: 0.0,
            cam_from_cy: 0.0,
            cam_from_log_scale: 0.0,
            cam_to_cx: 0.0,
            cam_to_cy: 0.0,
            cam_to_log_scale: 0.0,

            camera_zoom: 0.0,
            arc_progress: 0.0,
            anim_from_zoom: 0.0,
            anim_to_zoom: 0.0,
            anim_from_arc: 0.0,
            anim_to_arc: 0.0,
            anim_start: now,
            anim_dur_ms: 1060.0,
            anim_expanding: true,
            anim_active: false,

            switch_active: false,
            retract_hold_at_origin: false,
            switch_launch_only: false,
            switch_swapped: false,
            switch_lock_ripple_fired: false,
            switch_start: now,
            switch_dur_ms: 1340.0,
            switch_from_arc: 1.0,
            sw_from_cx: 0.0,
            sw_from_cy: 0.0,
            sw_from_log_scale: 0.0,
            sw_mid_cx: 0.0,
            sw_mid_cy: 0.0,
            sw_mid_log_scale: 0.0,
            sw_to_cx: 0.0,
            sw_to_cy: 0.0,
            sw_to_log_scale: 0.0,

            ripple_active: false,
            ripple_on_dest: true,
            ripple_progress: 1.0,
            ripple_start: now,
            ripple_dur_ms: 740.0,

            color_current: init_col,
            color_from: init_col,
            color_to: init_col,
            color_start: now,
            color_dur_ms: 420.0,
            color_blend_active: false,

            connecting_pulse_active: false,
            pulse_start: now,
            pulse_head_u: -1.0,

            power_orbit_active: false,
            power_orbit_opacity: 0.0,
            power_orbit_angle: 0.0,
            power_orbit_last: now,

            power_pulse_active: false,
            power_pulse_scale: 1.0,
            power_pulse_opacity: 0.0,
            power_pulse_color: ColorRgba::from_argb(COL_SAGE),
            power_pulse_start: now,
            power_pulse_dur_ms: 560.0,

            power_detent_active: false,
            power_detent_scale: 1.0,
            power_detent_start: now,
        }
    }
}

impl MapState {
    pub fn is_animating(&self) -> bool {
        self.anim_active
            || self.switch_active
            || self.retract_hold_at_origin
            || self.ripple_active
            || self.color_blend_active
            || self.connecting_pulse_active
            || self.power_orbit_active
            || self.power_orbit_opacity > 0.005
            || self.power_pulse_active
            || self.power_detent_active
    }

    pub fn ensure_camera(&mut self, view_w: f64, view_h: f64) {
        if !self.cam_initialized {
            let (cx, cy, ls) = compute_route_camera_target(
                self.origin_lat,
                self.origin_lon,
                self.disp_dest_lat,
                self.disp_dest_lon,
                view_w,
                view_h,
                !self.target_show_route,
            );
            self.cam_cx = cx;
            self.cam_cy = cy;
            self.cam_log_scale = ls;
            self.cam_initialized = true;
        }
    }

    pub fn stop_animations(&mut self, snap_to_target: bool, view_w: f64, view_h: f64) {
        self.anim_active = false;
        self.switch_active = false;
        self.retract_hold_at_origin = false;
        self.switch_launch_only = false;
        self.switch_swapped = false;
        self.ripple_active = false;
        self.color_blend_active = false;
        self.connecting_pulse_active = false;
        self.pulse_head_u = -1.0;
        self.power_orbit_active = false;
        self.power_orbit_opacity = 0.0;
        self.power_pulse_active = false;
        self.power_pulse_opacity = 0.0;
        self.power_detent_active = false;
        self.power_detent_scale = 1.0;

        if snap_to_target {
            self.disp_dest_lat = self.dest_lat;
            self.disp_dest_lon = self.dest_lon;
            self.disp_dest_city = self.dest_city.clone();
            let (cx, cy, ls) = compute_route_camera_target(
                self.origin_lat,
                self.origin_lon,
                self.disp_dest_lat,
                self.disp_dest_lon,
                view_w,
                view_h,
                !self.target_show_route,
            );
            self.cam_cx = cx;
            self.cam_cy = cy;
            self.cam_log_scale = ls;
            self.cam_initialized = true;
            self.camera_zoom = if self.target_show_route { 1.0 } else { 0.0 };
            self.arc_progress = if self.target_show_route { 1.0 } else { 0.0 };
            self.ripple_progress = 1.0;
            self.color_current = self.color_to;
        }
    }

    pub fn set_visual_mode(
        &mut self,
        mode: MapVisualMode,
        visible: bool,
        view_w: f64,
        view_h: f64,
    ) {
        let prev = self.visual_mode;
        self.visual_mode = mode;

        let target_col = match mode {
            MapVisualMode::On => ColorRgba::from_argb(COL_SAGE),
            MapVisualMode::Starting | MapVisualMode::TransitionOn => {
                ColorRgba::from_argb(COL_AMBER)
            }
            MapVisualMode::TransitionOff => ColorRgba::from_argb(0xFF78808A),
            MapVisualMode::Off | MapVisualMode::Offline => ColorRgba::from_argb(0xFF686E78),
        };
        self.start_color_blend(target_col, visible && self.initial_synced);

        let show_route = matches!(
            mode,
            MapVisualMode::On | MapVisualMode::Starting | MapVisualMode::TransitionOn
        );
        let trigger_lock_ripple = mode == MapVisualMode::On
            && matches!(prev, MapVisualMode::Starting | MapVisualMode::TransitionOn);

        let now = Instant::now();
        match mode {
            MapVisualMode::On => {
                self.connecting_pulse_active = false;
                self.power_orbit_active = false;
                if !visible {
                    self.power_orbit_opacity = 0.0;
                }
                if visible && matches!(prev, MapVisualMode::Starting | MapVisualMode::TransitionOn)
                {
                    self.trigger_power_pulse(ColorRgba::from_argb(COL_SAGE), true);
                }
            }
            MapVisualMode::Starting | MapVisualMode::TransitionOn => {
                if !self.connecting_pulse_active {
                    self.pulse_start = now;
                }
                self.connecting_pulse_active = visible;
                self.power_orbit_active = visible;
                self.power_orbit_last = now;
            }
            MapVisualMode::TransitionOff => {
                self.connecting_pulse_active = false;
                self.power_orbit_active = false;
                if visible {
                    self.trigger_power_pulse(ColorRgba::from_argb(0xFF8E9299), false);
                }
            }
            MapVisualMode::Off | MapVisualMode::Offline => {
                self.connecting_pulse_active = false;
                self.power_orbit_active = false;
                if !visible {
                    self.power_orbit_opacity = 0.0;
                }
                if visible && matches!(prev, MapVisualMode::On | MapVisualMode::TransitionOn) {
                    self.trigger_power_pulse(ColorRgba::from_argb(0xFF8E9299), false);
                }
            }
        }

        self.start_camera_transition(show_route, visible, trigger_lock_ripple, view_w, view_h);
    }

    pub fn trigger_ripple(&mut self, on_dest: bool, visible: bool) {
        self.trigger_ripple_at(on_dest, visible, Instant::now());
    }

    pub fn trigger_ripple_at(&mut self, on_dest: bool, visible: bool, now: Instant) {
        if !visible {
            return;
        }
        self.ripple_active = true;
        self.ripple_on_dest = on_dest;
        self.ripple_progress = 0.0;
        self.ripple_start = now;
    }

    pub fn trigger_power_pulse(&mut self, color: ColorRgba, with_detent: bool) {
        let now = Instant::now();
        self.power_pulse_color = color;
        self.power_pulse_active = true;
        self.power_pulse_start = now;
        if with_detent {
            self.power_detent_active = true;
            self.power_detent_start = now;
        }
    }

    fn start_color_blend(&mut self, target: ColorRgba, animate: bool) {
        if !animate {
            self.color_from = target;
            self.color_to = target;
            self.color_current = target;
            self.color_blend_active = false;
            return;
        }
        if self.color_to == target && !self.color_blend_active {
            return;
        }
        self.color_from = self.color_current;
        self.color_to = target;
        self.color_start = Instant::now();
        self.color_blend_active = true;
    }

    pub fn start_camera_transition(
        &mut self,
        show_route: bool,
        animate: bool,
        trigger_lock_ripple: bool,
        view_w: f64,
        view_h: f64,
    ) {
        if show_route && (self.switch_active || self.retract_hold_at_origin) {
            self.target_show_route = true;
            return;
        }

        self.target_show_route = show_route;
        self.switch_active = false;
        self.retract_hold_at_origin = false;
        self.switch_launch_only = false;
        self.switch_swapped = false;
        self.disp_dest_lat = self.dest_lat;
        self.disp_dest_lon = self.dest_lon;
        self.disp_dest_city = self.dest_city.clone();

        let target_zoom = if show_route { 1.0 } else { 0.0 };
        let target_arc = if show_route { 1.0 } else { 0.0 };
        let (to_cx, to_cy, to_ls) = compute_route_camera_target(
            self.origin_lat,
            self.origin_lon,
            self.disp_dest_lat,
            self.disp_dest_lon,
            view_w,
            view_h,
            !show_route,
        );
        self.cam_to_cx = to_cx;
        self.cam_to_cy = to_cy;
        self.cam_to_log_scale = to_ls;

        if !self.initial_synced || !animate {
            self.anim_active = false;
            self.ripple_active = false;
            self.ripple_progress = 1.0;
            self.camera_zoom = target_zoom;
            self.arc_progress = target_arc;
            self.cam_cx = to_cx;
            self.cam_cy = to_cy;
            self.cam_log_scale = to_ls;
            self.cam_initialized = true;
            self.initial_synced = true;
            return;
        }

        if self.anim_active && self.anim_expanding == show_route {
            return;
        }

        if (self.camera_zoom - target_zoom).abs() < 0.001
            && (self.arc_progress - target_arc).abs() < 0.001
        {
            self.anim_active = false;
            self.camera_zoom = target_zoom;
            self.arc_progress = target_arc;
            self.cam_cx = to_cx;
            self.cam_cy = to_cy;
            self.cam_log_scale = to_ls;
            self.cam_initialized = true;
            if trigger_lock_ripple {
                self.trigger_ripple(true, animate);
            }
            return;
        }

        if !self.cam_initialized {
            let (cx, cy, ls) = compute_route_camera_target(
                self.origin_lat,
                self.origin_lon,
                self.disp_dest_lat,
                self.disp_dest_lon,
                view_w,
                view_h,
                show_route,
            );
            self.cam_cx = cx;
            self.cam_cy = cy;
            self.cam_log_scale = ls;
            self.cam_initialized = true;
        }

        self.cam_from_cx = self.cam_cx;
        self.cam_from_cy = self.cam_cy;
        self.cam_from_log_scale = self.cam_log_scale;
        self.anim_from_zoom = self.camera_zoom;
        self.anim_to_zoom = target_zoom;
        self.anim_from_arc = self.arc_progress;
        self.anim_to_arc = target_arc;
        self.anim_expanding = show_route;
        self.anim_dur_ms = if show_route { 1060.0 } else { 960.0 };
        self.anim_start = Instant::now();
        self.anim_active = true;
        self.ripple_active = false;
        self.ripple_progress = 1.0;
    }

    pub fn start_retract_to_origin_for_switch(&mut self, view_w: f64, view_h: f64, visible: bool) {
        if !self.initial_synced || !visible {
            return;
        }
        self.ensure_camera(view_w, view_h);
        self.anim_active = false;
        self.target_show_route = true;
        self.sw_from_cx = self.cam_cx;
        self.sw_from_cy = self.cam_cy;
        self.sw_from_log_scale = self.cam_log_scale;
        let (mcx, mcy, mls) = compute_mid_origin_camera_target(
            self.origin_lat,
            self.origin_lon,
            self.sw_from_log_scale,
            self.sw_from_log_scale,
            view_w,
            view_h,
        );
        self.sw_mid_cx = mcx;
        self.sw_mid_cy = mcy;
        self.sw_mid_log_scale = mls;
        self.switch_from_arc = self.arc_progress.max(0.20);
        self.retract_hold_at_origin = true;
        self.switch_launch_only = false;
        self.switch_swapped = false;
        self.switch_lock_ripple_fired = false;
        self.switch_dur_ms = 560.0;
        self.switch_start = Instant::now();
        self.switch_active = true;
        self.ripple_active = false;
        self.ripple_progress = 1.0;
    }

    pub fn start_launch_from_origin_to_dest(
        &mut self,
        new_lat: f64,
        new_lon: f64,
        new_city: String,
        view_w: f64,
        view_h: f64,
        visible: bool,
    ) {
        self.dest_lat = new_lat;
        self.dest_lon = new_lon;
        self.dest_city = new_city.clone();
        self.disp_dest_lat = new_lat;
        self.disp_dest_lon = new_lon;
        self.disp_dest_city = new_city;
        self.ensure_camera(view_w, view_h);

        self.sw_mid_cx = self.cam_cx;
        self.sw_mid_cy = self.cam_cy;
        self.sw_mid_log_scale = self.cam_log_scale;
        let (tcx, tcy, tls) = compute_route_camera_target(
            self.origin_lat,
            self.origin_lon,
            new_lat,
            new_lon,
            view_w,
            view_h,
            false,
        );
        self.sw_to_cx = tcx;
        self.sw_to_cy = tcy;
        self.sw_to_log_scale = tls;

        self.anim_active = false;
        self.target_show_route = true;
        self.retract_hold_at_origin = false;
        self.switch_launch_only = true;
        self.switch_swapped = true;
        self.switch_lock_ripple_fired = false;
        self.switch_dur_ms = 820.0;
        self.switch_start = Instant::now();
        self.switch_active = true;
        self.arc_progress = 0.0;
        self.trigger_ripple(false, visible);
    }

    pub fn resume_launch_to_current_dest(&mut self, view_w: f64, view_h: f64, visible: bool) {
        if !self.retract_hold_at_origin {
            return;
        }
        let lat = self.dest_lat;
        let lon = self.dest_lon;
        let city = self.dest_city.clone();
        if visible && self.initial_synced {
            self.start_launch_from_origin_to_dest(lat, lon, city, view_w, view_h, true);
        } else {
            self.stop_animations(true, view_w, view_h);
        }
    }

    pub fn start_dest_switch_transition(
        &mut self,
        new_lat: f64,
        new_lon: f64,
        new_city: String,
        view_w: f64,
        view_h: f64,
    ) {
        self.dest_lat = new_lat;
        self.dest_lon = new_lon;
        self.dest_city = new_city;
        self.ensure_camera(view_w, view_h);

        let (tcx, tcy, tls) = compute_route_camera_target(
            self.origin_lat,
            self.origin_lon,
            new_lat,
            new_lon,
            view_w,
            view_h,
            false,
        );
        self.sw_to_cx = tcx;
        self.sw_to_cy = tcy;
        self.sw_to_log_scale = tls;

        if self.switch_active
            && !self.switch_swapped
            && !self.retract_hold_at_origin
            && !self.switch_launch_only
        {
            let (mcx, mcy, mls) = compute_mid_origin_camera_target(
                self.origin_lat,
                self.origin_lon,
                self.sw_from_log_scale,
                self.sw_to_log_scale,
                view_w,
                view_h,
            );
            self.sw_mid_cx = mcx;
            self.sw_mid_cy = mcy;
            self.sw_mid_log_scale = mls;
            return;
        }

        self.anim_active = false;
        self.retract_hold_at_origin = false;
        self.switch_launch_only = false;
        self.target_show_route = true;
        self.sw_from_cx = self.cam_cx;
        self.sw_from_cy = self.cam_cy;
        self.sw_from_log_scale = self.cam_log_scale;
        let (mcx, mcy, mls) = compute_mid_origin_camera_target(
            self.origin_lat,
            self.origin_lon,
            self.sw_from_log_scale,
            self.sw_to_log_scale,
            view_w,
            view_h,
        );
        self.sw_mid_cx = mcx;
        self.sw_mid_cy = mcy;
        self.sw_mid_log_scale = mls;
        self.switch_from_arc = self.arc_progress.max(0.20);
        self.switch_swapped = false;
        self.switch_lock_ripple_fired = false;
        self.switch_dur_ms = 1340.0;
        self.switch_start = Instant::now();
        self.switch_active = true;
        self.ripple_active = false;
        self.ripple_progress = 1.0;
    }

    pub fn apply_origin_geo(&mut self, geo: GeoLookup, view_w: f64, view_h: f64) {
        self.origin_ip = geo.ip;
        self.origin_city = geo.city;
        self.origin_lat = geo.lat;
        self.origin_lon = geo.lon;
        self.has_origin_geo = true;
        self.last_origin_ok = Some(Instant::now());
        if !self.anim_active && !self.switch_active {
            let (cx, cy, ls) = compute_route_camera_target(
                self.origin_lat,
                self.origin_lon,
                self.disp_dest_lat,
                self.disp_dest_lon,
                view_w,
                view_h,
                !self.target_show_route,
            );
            self.cam_cx = cx;
            self.cam_cy = cy;
            self.cam_log_scale = ls;
            self.cam_initialized = true;
        }
    }

    pub fn apply_dest_geo(
        &mut self,
        geo: GeoLookup,
        dest_key: String,
        visible: bool,
        view_w: f64,
        view_h: f64,
    ) {
        self.resolved_dest_key = dest_key.clone();
        self.dest_cache.insert(
            dest_key,
            DestGeoEntry {
                city: geo.city.clone(),
                lat: geo.lat,
                lon: geo.lon,
                saved_at: Instant::now(),
                is_fallback: geo.is_fallback,
            },
        );
        let dist_deg = (geo.lat - self.disp_dest_lat).abs() + (geo.lon - self.disp_dest_lon).abs();
        let city_changed = geo.city != self.disp_dest_city;

        if self.retract_hold_at_origin && self.initial_synced && visible {
            self.start_launch_from_origin_to_dest(
                geo.lat, geo.lon, geo.city, view_w, view_h, visible,
            );
        } else {
            let can_animate_switch = self.initial_synced
                && visible
                && (self.visual_mode == MapVisualMode::On || self.target_show_route)
                && (self.arc_progress > 0.15 || self.switch_active)
                && (dist_deg > 0.35 || city_changed);
            if can_animate_switch {
                self.start_dest_switch_transition(geo.lat, geo.lon, geo.city, view_w, view_h);
            } else {
                self.dest_city = geo.city.clone();
                self.dest_lat = geo.lat;
                self.dest_lon = geo.lon;
                self.disp_dest_city = geo.city;
                self.disp_dest_lat = geo.lat;
                self.disp_dest_lon = geo.lon;
                if !self.anim_active && !self.switch_active {
                    let (cx, cy, ls) = compute_route_camera_target(
                        self.origin_lat,
                        self.origin_lon,
                        self.disp_dest_lat,
                        self.disp_dest_lon,
                        view_w,
                        view_h,
                        !self.target_show_route,
                    );
                    self.cam_cx = cx;
                    self.cam_cy = cy;
                    self.cam_log_scale = ls;
                    self.cam_initialized = true;
                }
            }
        }
    }

    pub fn cached_dest_entry(&self, key: &str) -> Option<&DestGeoEntry> {
        let entry = self.dest_cache.get(key)?;
        let ttl = if entry.is_fallback {
            Duration::from_secs(30)
        } else {
            Duration::from_secs(600)
        };
        if entry.saved_at.elapsed() < ttl {
            Some(entry)
        } else {
            None
        }
    }

    /// Advances all active finite animations by one VSync step at `now`.
    /// Returns `true` if a repaint is required.
    pub fn tick(&mut self, now: Instant) -> bool {
        if !self.is_animating() {
            return false;
        }

        if self.switch_active {
            let elapsed_ms = now
                .saturating_duration_since(self.switch_start)
                .as_secs_f64()
                * 1000.0;
            if self.retract_hold_at_origin {
                let p = clamp01(elapsed_ms / self.switch_dur_ms.max(1.0));
                self.arc_progress = lerp_f64(self.switch_from_arc, 0.0, ease_in_out_cubic(p));
                let ep = ease_in_out_quint(p);
                self.cam_cx = lerp_f64(self.sw_from_cx, self.sw_mid_cx, ep);
                self.cam_cy = lerp_f64(self.sw_from_cy, self.sw_mid_cy, ep);
                self.cam_log_scale = lerp_f64(self.sw_from_log_scale, self.sw_mid_log_scale, ep);
                self.camera_zoom = lerp_f64(1.0, 0.55, ep);
                if p >= 1.0 && !self.switch_swapped {
                    self.switch_swapped = true;
                    self.trigger_ripple_at(false, true, now);
                }
                // Safety upper bound: never keep 60fps animation timer spinning forever
                // if a reconnect/reselect action fails to deliver a follow-up destination.
                if elapsed_ms >= 12_000.0 {
                    self.retract_hold_at_origin = false;
                    self.switch_active = false;
                    self.arc_progress = if self.target_show_route { 1.0 } else { 0.0 };
                    self.camera_zoom = if self.target_show_route { 1.0 } else { 0.0 };
                }
            } else if self.switch_launch_only {
                let q = clamp01(elapsed_ms / self.switch_dur_ms.max(1.0));
                let eq_cam = ease_in_out_quint(clamp01(q / 0.88));
                let eq_arc = ease_in_out_cubic(clamp01((q - 0.04) / 0.88));
                self.cam_cx = lerp_f64(self.sw_mid_cx, self.sw_to_cx, eq_cam);
                self.cam_cy = lerp_f64(self.sw_mid_cy, self.sw_to_cy, eq_cam);
                self.cam_log_scale = lerp_f64(self.sw_mid_log_scale, self.sw_to_log_scale, eq_cam);
                self.arc_progress = eq_arc;
                self.camera_zoom = lerp_f64(0.55, 1.0, eq_cam);
                if eq_arc >= 0.96
                    && !self.switch_lock_ripple_fired
                    && self.visual_mode == MapVisualMode::On
                {
                    self.switch_lock_ripple_fired = true;
                    self.trigger_ripple_at(true, true, now);
                }
                if q >= 1.0 {
                    self.switch_active = false;
                    self.switch_launch_only = false;
                    self.arc_progress = 1.0;
                    self.camera_zoom = 1.0;
                    self.cam_cx = self.sw_to_cx;
                    self.cam_cy = self.sw_to_cy;
                    self.cam_log_scale = self.sw_to_log_scale;
                }
            } else {
                const RETRACT_FRAC: f64 = 0.42;
                let t = clamp01(elapsed_ms / self.switch_dur_ms.max(1.0));
                if t < RETRACT_FRAC {
                    let p = clamp01(t / RETRACT_FRAC);
                    self.arc_progress = lerp_f64(self.switch_from_arc, 0.0, ease_in_out_cubic(p));
                    let ep = ease_in_out_quint(p);
                    self.cam_cx = lerp_f64(self.sw_from_cx, self.sw_mid_cx, ep);
                    self.cam_cy = lerp_f64(self.sw_from_cy, self.sw_mid_cy, ep);
                    self.cam_log_scale =
                        lerp_f64(self.sw_from_log_scale, self.sw_mid_log_scale, ep);
                    self.camera_zoom = lerp_f64(1.0, 0.55, ep);
                } else {
                    if !self.switch_swapped {
                        self.switch_swapped = true;
                        self.disp_dest_lat = self.dest_lat;
                        self.disp_dest_lon = self.dest_lon;
                        self.disp_dest_city = self.dest_city.clone();
                        self.trigger_ripple_at(false, true, now);
                    }
                    let q = clamp01((t - RETRACT_FRAC) / (1.0 - RETRACT_FRAC));
                    let eq_cam = ease_in_out_quint(clamp01(q / 0.88));
                    let eq_arc = ease_in_out_cubic(clamp01((q - 0.05) / 0.86));
                    self.cam_cx = lerp_f64(self.sw_mid_cx, self.sw_to_cx, eq_cam);
                    self.cam_cy = lerp_f64(self.sw_mid_cy, self.sw_to_cy, eq_cam);
                    self.cam_log_scale =
                        lerp_f64(self.sw_mid_log_scale, self.sw_to_log_scale, eq_cam);
                    self.arc_progress = eq_arc;
                    self.camera_zoom = lerp_f64(0.55, 1.0, eq_cam);
                    if eq_arc >= 0.96
                        && !self.switch_lock_ripple_fired
                        && self.visual_mode == MapVisualMode::On
                    {
                        self.switch_lock_ripple_fired = true;
                        self.trigger_ripple_at(true, true, now);
                    }
                }
                if t >= 1.0 {
                    self.switch_active = false;
                    self.arc_progress = 1.0;
                    self.camera_zoom = 1.0;
                    self.cam_cx = self.sw_to_cx;
                    self.cam_cy = self.sw_to_cy;
                    self.cam_log_scale = self.sw_to_log_scale;
                }
            }
        } else if self.anim_active {
            let elapsed_ms = now.saturating_duration_since(self.anim_start).as_secs_f64() * 1000.0;
            let t = clamp01(elapsed_ms / self.anim_dur_ms.max(1.0));
            if self.anim_expanding {
                let ez = ease_in_out_quint(clamp01(t / 0.80));
                let ea = ease_in_out_cubic(clamp01((t - 0.10) / 0.78));
                self.camera_zoom = lerp_f64(self.anim_from_zoom, self.anim_to_zoom, ez);
                self.arc_progress = lerp_f64(self.anim_from_arc, self.anim_to_arc, ea);
                self.cam_cx = lerp_f64(self.cam_from_cx, self.cam_to_cx, ez);
                self.cam_cy = lerp_f64(self.cam_from_cy, self.cam_to_cy, ez);
                self.cam_log_scale = lerp_f64(self.cam_from_log_scale, self.cam_to_log_scale, ez);
                if self.arc_progress >= 0.96
                    && !self.ripple_active
                    && self.anim_to_arc > 0.5
                    && self.visual_mode == MapVisualMode::On
                {
                    self.trigger_ripple_at(true, true, now);
                }
            } else {
                let ea = ease_in_out_cubic(clamp01(t / 0.56));
                let ez = ease_in_out_quint(clamp01((t - 0.06) / 0.90));
                self.arc_progress = lerp_f64(self.anim_from_arc, self.anim_to_arc, ea);
                self.camera_zoom = lerp_f64(self.anim_from_zoom, self.anim_to_zoom, ez);
                self.cam_cx = lerp_f64(self.cam_from_cx, self.cam_to_cx, ez);
                self.cam_cy = lerp_f64(self.cam_from_cy, self.cam_to_cy, ez);
                self.cam_log_scale = lerp_f64(self.cam_from_log_scale, self.cam_to_log_scale, ez);
                if t >= 0.76 && !self.ripple_active && self.anim_to_zoom < 0.5 {
                    self.trigger_ripple_at(false, true, now);
                }
            }
            if t >= 1.0 {
                self.anim_active = false;
                self.camera_zoom = self.anim_to_zoom;
                self.arc_progress = self.anim_to_arc;
                self.cam_cx = self.cam_to_cx;
                self.cam_cy = self.cam_to_cy;
                self.cam_log_scale = self.cam_to_log_scale;
            }
        }

        if self.ripple_active {
            let elapsed_ms = now
                .saturating_duration_since(self.ripple_start)
                .as_secs_f64()
                * 1000.0;
            let rt = clamp01(elapsed_ms / self.ripple_dur_ms.max(1.0));
            self.ripple_progress = rt;
            if rt >= 1.0 {
                self.ripple_active = false;
            }
        }

        if self.color_blend_active {
            let elapsed_ms = now
                .saturating_duration_since(self.color_start)
                .as_secs_f64()
                * 1000.0;
            let ct = clamp01(elapsed_ms / self.color_dur_ms.max(1.0));
            self.color_current = self
                .color_from
                .lerp(self.color_to, ease_out_cubic(ct) as f32);
            if ct >= 1.0 {
                self.color_current = self.color_to;
                self.color_blend_active = false;
            }
        }

        if self.connecting_pulse_active && !self.anim_active && self.arc_progress > 0.95 {
            let elapsed_ms = now
                .saturating_duration_since(self.pulse_start)
                .as_secs_f64()
                * 1000.0;
            let phase = (elapsed_ms % 1350.0) / 1350.0;
            self.pulse_head_u = ease_in_out_cubic(phase);
        } else {
            self.pulse_head_u = -1.0;
        }

        if self.power_orbit_active || self.power_orbit_opacity > 0.005 {
            let dt = now
                .saturating_duration_since(self.power_orbit_last)
                .as_secs_f64()
                .clamp(0.0, 0.05);
            self.power_orbit_last = now;
            self.power_orbit_angle = (self.power_orbit_angle + dt * 175.0) % 360.0;
            let target_op = if self.power_orbit_active { 0.90 } else { 0.0 };
            self.power_orbit_opacity =
                lerp_f64(self.power_orbit_opacity, target_op, (dt * 7.5).min(1.0));
            if !self.power_orbit_active && self.power_orbit_opacity < 0.01 {
                self.power_orbit_opacity = 0.0;
            }
        }

        if self.power_pulse_active {
            let elapsed_ms = now
                .saturating_duration_since(self.power_pulse_start)
                .as_secs_f64()
                * 1000.0;
            let pt = clamp01(elapsed_ms / self.power_pulse_dur_ms.max(1.0));
            let pe = ease_out_quint(pt);
            self.power_pulse_scale = lerp_f64(1.0, 1.66, pe);
            self.power_pulse_opacity = 0.62 * (1.0 - pt) * (1.0 - pt);
            if pt >= 1.0 {
                self.power_pulse_active = false;
                self.power_pulse_opacity = 0.0;
            }
        }

        if self.power_detent_active {
            let elapsed_ms = now
                .saturating_duration_since(self.power_detent_start)
                .as_secs_f64()
                * 1000.0;
            let dt = clamp01(elapsed_ms / 340.0);
            self.power_detent_scale =
                1.0 + 0.055 * (dt * std::f64::consts::PI).sin() * (1.0 - 0.35 * dt);
            if dt >= 1.0 {
                self.power_detent_active = false;
                self.power_detent_scale = 1.0;
            }
        }

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coastline_and_sea_rings_are_complete() {
        assert_eq!(COAST_LAND_RINGS.len(), 22);
        assert_eq!(SEA_CUTOUT_RINGS.len(), 3);
        assert!(COAST_LAND_RINGS.iter().all(|r| r.len() >= 3));
        assert!(SEA_CUTOUT_RINGS.iter().all(|r| r.len() >= 4));
    }

    #[test]
    fn russian_city_cleaning_and_label_guessing() {
        assert_eq!(
            clean_russian_city_name("Rostov-on-Don", ""),
            "Ростов-на-Дону"
        );
        assert_eq!(clean_russian_city_name("город Москва", ""), "Москва");
        assert_eq!(clean_russian_city_name("Helsinki", ""), "Хельсинки");
        assert_eq!(clean_russian_city_name("", "Финляндия"), "Финляндия");

        let (c, lat, lon) = try_guess_city_from_label("🇫🇮 Финляндия • XHTTP").unwrap();
        assert_eq!(c, "Хельсинки");
        assert!((lat - 60.17).abs() < 0.1 && (lon - 24.94).abs() < 0.1);
    }

    #[test]
    fn map_animation_is_strictly_finite_and_stops_at_zero_cpu() {
        let mut st = MapState::default();
        // Initial sync (no animation)
        st.set_visual_mode(MapVisualMode::Off, true, 394.0, 170.0);
        assert!(!st.is_animating());

        // Trigger VPN On -> camera zoom out + arc flight + arrival ripple
        st.set_visual_mode(MapVisualMode::On, true, 394.0, 170.0);
        assert!(st.is_animating());

        // Advance time past max animation duration (1060ms + 740ms ripple)
        let t1 = Instant::now() + Duration::from_millis(1200);
        st.tick(t1);
        let t2 = t1 + Duration::from_millis(900);
        st.tick(t2);
        assert!(
            !st.is_animating(),
            "Map animations MUST settle to false for 0% idle CPU/GPU"
        );
        assert!((st.arc_progress - 1.0).abs() < 0.001);
        assert!((st.camera_zoom - 1.0).abs() < 0.001);
    }

    #[test]
    fn retract_hold_resumes_and_settles_on_same_server_reconnect() {
        let mut st = MapState::default();
        st.set_visual_mode(MapVisualMode::On, true, 394.0, 170.0);
        assert!(!st.is_animating());

        // User clicks Reconnect -> retract & hold at origin
        st.start_retract_to_origin_for_switch(394.0, 170.0, true);
        assert!(st.retract_hold_at_origin);
        assert!(st.is_animating());

        // Same server wins -> resume launch back to current destination
        st.resume_launch_to_current_dest(394.0, 170.0, true);
        assert!(!st.retract_hold_at_origin);
        assert!(st.switch_active);

        let t1 = Instant::now() + Duration::from_millis(900);
        st.tick(t1);
        let t2 = t1 + Duration::from_millis(800);
        st.tick(t2);
        assert!(
            !st.is_animating(),
            "Map must settle to 0% idle after same-server reconnect"
        );
        assert!((st.arc_progress - 1.0).abs() < 0.001);
    }

    #[test]
    fn quad_sub_arc_endpoint_matches_full_bezier_at_u1() {
        let p0 = Point2::new(10.0, 100.0);
        let c = Point2::new(150.0, 20.0);
        let p1 = Point2::new(300.0, 110.0);
        let (s, _sc, e) = quad_sub_arc_segment(p0, c, p1, 0.0, 1.0);
        assert!((s.x - p0.x).abs() < 1e-6 && (e.x - p1.x).abs() < 1e-6);
        let (_s2, _sc2, mid) = quad_sub_arc_segment(p0, c, p1, 0.25, 0.5);
        let expected_x = 0.25 * p0.x + 0.5 * c.x + 0.25 * p1.x;
        let expected_y = 0.25 * p0.y + 0.5 * c.y + 0.25 * p1.y;
        assert!((mid.x - expected_x).abs() < 1e-6 && (mid.y - expected_y).abs() < 1e-6);
    }
}
