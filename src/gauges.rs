//! Shared compact quota dials for the native hover card and the dashboard.
use super::*;
use data::{Meters, Window};

pub fn reset_label(window: Option<Window>, at: i64) -> String {
    match window {
        None => "账号未提供".into(),
        Some(v) if !v.current(at) => "等待刷新".into(),
        Some(Window { reset: Some(t), .. }) => local(t),
        _ => "重置时间未知".into(),
    }
}
pub fn tray_text(u: &Usage, at: i64) -> String {
    let meters = u.display_meters(at);
    let mut label = String::from(provider::full_name());
    for (title, position, pct, window) in [
        ("5 小时", "外环 · ", meters.five, u.short),
        ("本周", "内环 · ", meters.week, u.week()),
    ] {
        if let Some(pct) = pct {
            let pos = if meters.dual() { position } else { "" };
            label.push_str(&format!("\n{pos}{title}剩余 {pct}%"));
            if let Some(t) = window.and_then(|v| v.reset) {
                label.push_str(&format!(" · {} 重置", local(t)))
            }
        }
    }
    label
}

impl Canvas {
    // Draw the track and stroke at the same 4× scale as the rest of the panel.
    pub(super) unsafe fn dial(&self, x: i32, y: i32, size: i32, pct: Option<i64>) {
        let p = palette();
        let ink = pct.map_or(p.dim, |n| display_color(n as i32));
        let dc = self.0;
        let (cx, cy) = (self.px(x), self.px(y));
        let pen_width = self.px(if size >= 50 { 4 } else { 3 }).max(1);
        let radius = (self.px(size) - pen_width) / 2;
        let brush = SelectObject(dc, GetStockObject(HOLLOW_BRUSH));
        let direction = SetArcDirection(dc, AD_CLOCKWISE);
        for (n, rgb) in [(100, p.line), (pct.unwrap_or(0), ink)] {
            if n == 0 {
                continue;
            }
            let pen = CreatePen(PS_SOLID, pen_width, color(rgb));
            let old = SelectObject(dc, pen);
            if n == 100 {
                Ellipse(dc, cx - radius, cy - radius, cx + radius, cy + radius);
            } else {
                let (s, c) = (std::f32::consts::TAU * n as f32 / 100.).sin_cos();
                Arc(
                    dc,
                    cx - radius,
                    cy - radius,
                    cx + radius,
                    cy + radius,
                    cx,
                    cy - radius,
                    cx + (s * radius as f32).round() as i32,
                    cy - (c * radius as f32).round() as i32,
                );
            }
            SelectObject(dc, old);
            DeleteObject(pen);
        }
        SetArcDirection(dc, direction);
        SelectObject(dc, brush);
        let label = pct.map_or("—".to_string(), |v| format!("{v}%"));
        self.text(
            x - size / 2,
            y - 12,
            size,
            if size >= 50 {
                if pct == Some(100) {
                    13
                } else {
                    15
                }
            } else if pct == Some(100) {
                10
            } else {
                12
            },
            700,
            ink,
            DT_CENTER,
            &label,
        );
    }
    pub(super) unsafe fn two_limits(&self, u: &Usage, meters: Meters, at: i64, failed: bool) {
        let p = palette();
        self.rect(117, 50, 1, 111, 0, p.line);
        for (x, label, value, window) in [
            (64, "5 小时", meters.five, u.short),
            (170, "本周", meters.week, u.week()),
        ] {
            self.dial(x, 73, 54, value);
            let label = if meters.dual() {
                let positions = if RING.load(Relaxed) {
                    ["外环", "内环"]
                } else {
                    ["左条", "右条"]
                };
                format!("{} · {label}", positions[usize::from(x != 64)])
            } else {
                label.to_owned()
            };
            self.text(x - 52, 102, 104, 12, 600, p.ink, DT_CENTER, &label);
            let time = window.and_then(|v| v.reset).filter(|t| *t > at);
            let countdown = if failed && value.is_none() {
                "等待更新".to_string()
            } else if failed {
                "缓存 · 待刷新".to_string()
            } else if let Some(t) = time {
                let min = (t - at + 59) / 60;
                if min >= 1440 {
                    format!("{}天{}时{}分", min / 1440, min / 60 % 24, min % 60)
                } else {
                    format!("{}小时{}分", min / 60, min % 60)
                }
            } else {
                "—".into()
            };
            self.text(x - 52, 123, 104, 12, 500, p.ink, DT_CENTER, &countdown);
            self.text(
                x - 52,
                142,
                104,
                11,
                400,
                p.dim,
                DT_CENTER,
                &reset_label(window, at),
            );
        }
    }
}
#[test]
#[ignore]
fn plus_preview() {
    unsafe {
        RING.store(true, Relaxed);
        FAILED.store(false, Relaxed);
        skin::TONE.store(0, Relaxed);
        let dc = CreateCompatibleDC(null_mut());
        let at = now();
        let short = serde_json::json!({"windowDurationMins":300,"usedPercent":68,"resetsAt":at+2*3600+24*60});
        let weekly = serde_json::json!({"windowDurationMins":10080,"usedPercent":22,"resetsAt":at+3*86400+6*3600+15*60});
        let mut u = data::parse(serde_json::json!({"rateLimitsByLimitId":{"codex":{
            "limitId":"codex","planType":"plus","primary":short,"secondary":weekly,"credits":{"balance":"0"}
        }}})).unwrap();
        u.report.budget = 19;
        let tip = tray_text(&u, at);
        assert!(tip.contains("5 小时剩余 32%") && tip.contains("本周剩余 78%"));
        *DATA.lock().unwrap() = Some(u);
        for light in [false, true] {
            LIGHT.store(light, Relaxed);
            let height = tip_height() * 2;
            let panel = smooth::pixels(dc, TIP_WIDTH * 2, height, 192, true);
            let ring = smooth::pixels(dc, 108, 108, 192, false);
            assert_eq!(ring[101 * 108 + 54] >> 24, 155); // 5h has less than half left.
            assert_eq!(ring[91 * 108 + 54] >> 24, 255); // Week has more than half left.
            assert_eq!(ring[54 * 108 + 101] >> 24, 255);
            let pet = dragon::compose(dc, 176, 220, 192);
            let mut sheet =
                vec![if light { 0xffe9eff7 } else { 0xff0c111b }; 692 * (height + 32) as usize];
            let mut put = |left: usize, top: usize, width: usize, src: &[u32]| {
                for (i, &pixel) in src.iter().enumerate() {
                    let dest = &mut sheet[(top + i / width) * 692 + left + i % width];
                    *dest = dragon::over(*dest, pixel);
                }
            };
            put(16, 76, 176, &pet);
            put(50, 370, 108, &ring);
            put(208, 16, TIP_WIDTH as usize * 2, &panel);
            std::fs::write(
                format!("target/plus-{light}.bgra"),
                sheet
                    .iter()
                    .flat_map(|p| p.to_le_bytes())
                    .collect::<Vec<_>>(),
            )
            .unwrap();
            let set = |short, week| {
                let mut lock = DATA.lock().unwrap();
                let u = lock.as_mut().unwrap();
                u.short.as_mut().unwrap().pct = short;
                u.pct = week;
            };
            set(32, 0);
            let empty_week = dragon::compose(dc, 176, 220, 192);
            assert!(pet != empty_week);
            set(100, 0);
            assert!(empty_week != dragon::compose(dc, 176, 220, 192));
            let full = smooth::pixels(dc, 108, 108, 192, false);
            assert_eq!(full[101 * 108 + 54] >> 24, 255);
            assert_eq!(full[91 * 108 + 54] >> 24, 155);
            set(0, 100);
            let empty = smooth::pixels(dc, 108, 108, 192, false);
            assert_eq!(empty[6 * 108 + 54] >> 24, 155);
            assert_eq!(empty[17 * 108 + 54] >> 24, 255);
            set(32, 78);
        }
        // Switching between accounts must also resize the popup and invalidate
        // the cached image, even when the first percentage stays the same.
        let dual_height = tip_height();
        let dual = dragon::compose(dc, 176, 220, 192);
        for (slot, label) in [(short, "5 小时剩余 32%"), (weekly, "本周剩余 78%")] {
            let single = data::parse(serde_json::json!({"rateLimits":{"primary":slot}})).unwrap();
            let tray = tray_text(&single, at);
            assert!(tray.contains(label));
            assert_eq!(tray.lines().count(), 2);
            *DATA.lock().unwrap() = Some(single);
            assert_eq!(tip_height(), dual_height - 89);
            assert!(dual != dragon::compose(dc, 176, 220, 192));
            let h = tip_height() * 2;
            assert_eq!(
                smooth::pixels(dc, TIP_WIDTH * 2, h, 192, true).len(),
                (TIP_WIDTH * 2 * h) as usize
            );
        }
        *DATA.lock().unwrap() = None;
        LIGHT.store(false, Relaxed);
        DeleteDC(dc);
    }
}
#[test]
#[ignore]
fn all_shapes_preview() {
    unsafe {
        let old_ring = RING.swap(true, Relaxed);
        let old_light = LIGHT.load(Relaxed);
        let old_tone = skin::TONE.swap(0, Relaxed);
        let old_failed = FAILED.swap(false, Relaxed);
        let dc = CreateCompatibleDC(null_mut());
        let at = now();
        let frame = |five, week| {
            let short = serde_json::json!({"windowDurationMins":300,"usedPercent":100-five,"resetsAt":at+7200});
            let weekly = serde_json::json!({"windowDurationMins":10080,"usedPercent":100-week,"resetsAt":at+2*86400+3600});
            let mut u=data::parse(serde_json::json!({"rateLimits":{"primary":short,"secondary":weekly,"credits":{"balance":"0"}}})).unwrap();
            u.report.budget = 16;
            *DATA.lock().unwrap() = Some(u);
        };
        let bar =
            |dpi: i32| smooth::pixels(dc, (38 * dpi + 48) / 96, (98 * dpi + 48) / 96, dpi, false);
        let mut sheet = vec![0u32; 620 * 520];
        let mut scales = vec![0xff0c111b; 500 * 218];
        let put =
            |buf: &mut [u32], stride: usize, left: usize, top: usize, w: usize, src: &[u32]| {
                for (i, &fg) in src.iter().enumerate() {
                    let bg = &mut buf[(top + i / w) * stride + left + i % w];
                    *bg = dragon::over(*bg, fg);
                }
            };
        for light in [false, true] {
            LIGHT.store(light, Relaxed);
            RING.store(true, Relaxed);
            frame(32, 78);
            let row = &mut sheet[light as usize * 620 * 260..][..620 * 260];
            row.fill(if light { 0xffedf2f9 } else { 0xff0c111b });
            put(row, 620, 16, 20, 176, &dragon::compose(dc, 176, 220, 192));
            put(
                row,
                620,
                232,
                76,
                108,
                &smooth::pixels(dc, 108, 108, 192, false),
            );
            RING.store(false, Relaxed);
            let b = bar(192);
            // Neither balance should recolor or move the opposite rail.
            frame(32, 0);
            let empty_week = bar(192);
            frame(0, 78);
            let empty_five = bar(192);
            for y in 44..160 {
                let start = y * 76;
                assert_eq!(b[start..start + 38], empty_week[start..start + 38]);
                assert_eq!(
                    b[start + 38..start + 76],
                    empty_five[start + 38..start + 76]
                );
            }
            frame(32, 78);
            put(row, 620, 398, 32, 76, &b);
            put(
                row,
                620,
                538,
                114,
                32,
                &badge::pixels(smooth::readout().meters, light),
            );
            assert_eq!(b[100 * 76 + 22] >> 24, 150);
            assert_eq!(b[100 * 76 + 54] >> 24, 255);
            assert_eq!(b[142 * 76 + 22] >> 24, 255);
            assert_ne!(b[142 * 76 + 22], b[142 * 76 + 54]);
            let panel = smooth::pixels(dc, TIP_WIDTH * 2, tip_height() * 2, 192, true);
            if !light {
                std::fs::write(
                    "target/bar-panel.bgra",
                    panel
                        .iter()
                        .flat_map(|p| p.to_le_bytes())
                        .collect::<Vec<_>>(),
                )
                .unwrap();
            }
            for (i, (dpi, five, week)) in [
                (67, 32, 78),
                (96, 32, 78),
                (120, 98, 2),
                (144, 1, 99),
                (173, 100, 0),
                (192, 0, 100),
            ]
            .into_iter()
            .enumerate()
            {
                frame(five, week);
                let size = (38 * dpi + 48) / 96;
                let ht = (98 * dpi + 48) / 96;
                let out = bar(dpi);
                assert_eq!(out.len(), (size * ht) as usize);
                assert_eq!(out[0], 0);
                for (x, value) in [(11, five), (27, week)] {
                    let filled = (ht / 4..ht * 4 / 5)
                        .filter(|y| out[(y * size + x * size / 38) as usize] >> 24 == 255)
                        .count();
                    if value == 0 {
                        assert_eq!(filled, 0)
                    }
                    if value == 100 {
                        assert!(filled > ht as usize / 2)
                    }
                }
                if !light {
                    put(
                        &mut scales,
                        500,
                        12 + i * 80,
                        (218 - ht) as usize / 2,
                        size as usize,
                        &out,
                    );
                }
            }
            frame(32, 78);
            DATA.lock().unwrap().as_mut().unwrap().has_week = false;
            let one = bar(192);
            assert_eq!(one[142 * 76 + 38] >> 24, 255);
            assert!(one[142 * 76 + 54] >> 24 < 10);
            DATA.lock().unwrap().as_mut().unwrap().short = None;
            assert!(smooth::readout().failed);
        }
        for (name, buf) in [("shapes", sheet), ("scales", scales)] {
            std::fs::write(
                format!("target/{name}.bgra"),
                buf.iter().flat_map(|p| p.to_le_bytes()).collect::<Vec<_>>(),
            )
            .unwrap();
        }
        *DATA.lock().unwrap() = None;
        skin::TONE.store(old_tone, Relaxed);
        LIGHT.store(old_light, Relaxed);
        RING.store(old_ring, Relaxed);
        FAILED.store(old_failed, Relaxed);
        DeleteDC(dc);
    }
}
