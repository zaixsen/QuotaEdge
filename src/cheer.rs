//! The refill effect is driven only by observed percentages, never by a timer
//! predicting a reset or by a card request completing.
use super::{dragon, motion, Usage};
use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Recovery {
    None,
    Partial,
    Full,
}

pub fn change(old: Option<&Usage>, new: &Usage) -> Recovery {
    let Some(old) = old.filter(|v| v.profile == new.profile) else {
        return Recovery::None;
    };
    // A window that has just rolled over is often expired by the time the
    // reply arrives. Evaluate each snapshot at its own observation time.
    let before = old.meters(old.updated);
    let after = new.meters(new.updated);
    [before.five.zip(after.five), before.week.zip(after.week)]
        .into_iter()
        .flatten()
        .map(|(a, b)| match b {
            100 if a < 100 && new.profile.is_some() => Recovery::Full,
            _ if b > a => Recovery::Partial,
            _ => Recovery::None,
        })
        .max()
        .unwrap_or(Recovery::None)
}

pub const DURATION_MS: u64 = 3250;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{self, Window};
    fn usage(w: i64, f: i64) -> Usage {
        let mut u = data::parse(serde_json::json!({"rateLimits":{"primary":{
            "usedPercent":100-w,"windowDurationMins":10080,"resetsAt":data::now()+600
        }}}))
        .unwrap();
        u.profile = Some(1);
        u.short = Some(Window {
            pct: f,
            reset: Some(u.updated + 60),
        });
        u
    }
    #[test]
    fn refill_is_a_transition_within_one_account() {
        let mut old = usage(75, 92);
        let mut full = usage(100, 100);
        assert_eq!(change(None, &full), Recovery::None);
        assert_eq!(change(Some(&old), &full), Recovery::Full);
        assert_eq!(change(Some(&full), &full), Recovery::None);
        assert_eq!(change(Some(&old), &usage(50, 100)), Recovery::Full);
        assert_eq!(change(Some(&old), &usage(100, 80)), Recovery::Full);
        assert_eq!(change(Some(&old), &usage(80, 95)), Recovery::Partial);
        assert_eq!(change(Some(&old), &usage(70, 90)), Recovery::None);
        old.reset = old.updated + 1;
        full.updated = old.updated + 300;
        assert_eq!(change(Some(&old), &full), Recovery::Full);
        old.short = None;
        assert_eq!(change(Some(&old), &usage(75, 100)), Recovery::None);
        full.profile = Some(2);
        assert_eq!(change(Some(&old), &full), Recovery::None);
        old.has_week = false;
        old.short = Some(Window {
            pct: 80,
            reset: None,
        });
        assert_eq!(change(Some(&old), &usage(90, 100)), Recovery::Full);
        assert_eq!(change(Some(&old), &usage(100, 80)), Recovery::None);
    }
    #[test]
    fn celebration_is_bounded_and_does_not_cover_the_number() {
        for (w, h, d) in [(62, 77, 38), (88, 110, 54), (158, 198, 97)] {
            let mut frames = std::collections::HashSet::new();
            for i in 0..=78 {
                let t = i as f32 / 78.;
                let mut frame = vec![0; (w * h) as usize];
                draw(&mut frame, w, h, d as f32, t);
                for (idx, &px) in frame.iter().enumerate() {
                    if px == 0 {
                        continue;
                    }
                    let x = idx as i32 % w - w / 2;
                    let y = idx as i32 / w - h + d / 2;
                    assert!(x * x + y * y > (d / 4) * (d / 4));
                    assert!([0, 8, 16].iter().all(|s| (px >> s) & 255 <= px >> 24));
                }
                if i == 0 || i == 78 {
                    assert!(frame.iter().all(|&v| v == 0));
                }
                frames.insert(frame);
            }
            assert!(frames.len() > 60);
        }
    }
}

// Frame holds at 24 fps. Wind up, throw both fists up, open the wings,
// land, jump again, then settle into the happy idle pose.
const POSES: &[(u8, usize)] = &[
    (0, 12),
    (2, 13),
    (4, 14),
    (7, 15),
    (9, 16),
    (11, 68),
    (13, 69),
    (15, 70),
    (17, 71),
    (21, 70),
    (23, 69),
    (25, 28),
    (27, 26),
    (29, 24),
    (31, 25),
    (33, 27),
    (35, 28),
    (37, 29),
    (40, 30),
    (42, 32),
    (44, 34),
    (48, 33),
    (50, 32),
    (52, 30),
    (54, 29),
    (56, 28),
    (58, 27),
    (60, 26),
    (62, 25),
    (64, 24),
    (66, 25),
    (68, 26),
    (70, 25),
    (73, 24),
];
pub fn lift_256(t: f32) -> i32 {
    let frame = t * 78.;
    // Offset in source pixels. The top margin is smallest on frame 70.
    let arc = |from: f32, to: f32| {
        let u = ((frame - from) / (to - from)).clamp(0., 1.);
        4. * u * (1. - u)
    };
    let lift = 6.5 * arc(7., 26.) + 8. * arc(31., 52.) + 3. * arc(54., 63.);
    (256. * lift).round() as i32
}
pub fn pose(t: f32) -> (&'static [u8], i32) {
    let frame = t * 78.;
    let i = POSES.partition_point(|&(n, _)| n as f32 <= frame);
    let id = POSES[i.saturating_sub(1)].1;
    (motion::sprite(id), lift_256(t))
}

#[derive(Clone, Copy)]
enum Mark {
    Heart,
    Star,
    Dot,
}

fn stamp(
    dst: &mut [u32],
    w: i32,
    h: i32,
    center: (f32, f32),
    radius: f32,
    alpha: f32,
    shape: Mark,
    rgb: u32,
) {
    if alpha < 0.01 || radius < 0.45 {
        return;
    }
    let (cx, cy) = center;
    let pad = radius * 1.45 + 1.;
    for y in ((cy - pad).floor() as i32).max(0)..((cy + pad).ceil() as i32).min(h) {
        for x in ((cx - pad).floor() as i32).max(0)..((cx + pad).ceil() as i32).min(w) {
            let u = (x as f32 + 0.5 - cx) / radius;
            let v = (y as f32 + 0.5 - cy) / radius;
            let dist = match shape {
                Mark::Heart => {
                    let lobes = ((u.abs() - 0.42).powi(2) + (v + 0.29).powi(2)).sqrt() - 0.55;
                    let point = (u.abs() + v * 0.93 - 0.89)
                        .max(-v - 0.12)
                        .max(u.abs() - 0.93);
                    lobes.min(point)
                }
                Mark::Star => u.abs() + 0.82 * v.abs() + 3.8 * (u * v).abs() - 1.,
                Mark::Dot => (u * u + v * v).sqrt() - 0.8,
            };
            let body = (0.5 - dist * radius).clamp(0., 1.);
            let rim = (0.5 + 0.15 * radius - dist * radius).clamp(0., 1.);
            if rim == 0. {
                continue;
            }
            let border = if matches!(shape, Mark::Heart) {
                0x981950
            } else {
                0xb46a26
            };
            let shine = if matches!(shape, Mark::Heart) {
                (1. - ((u + 0.45).powi(2) + (v + 0.45).powi(2)) * 10.).clamp(0., 1.) * 0.85
            } else {
                (1. - (u * u + v * v) * 2.).clamp(0., 1.)
            };
            let a = (255. * rim * alpha).round() as u32;
            let ch = |s: u32| {
                let fg = ((rgb >> s) & 255) as f32;
                let edge = ((border >> s) & 255) as f32;
                let color = edge * (1. - body) + body * (fg + (255. - fg) * shine);
                ((color * a as f32 / 255.).round() as u32) << s
            };
            let idx = (y * w + x) as usize;
            dst[idx] = dragon::over(dst[idx], a << 24 | ch(16) | ch(8) | ch(0));
        }
    }
}

pub fn draw(dst: &mut [u32], w: i32, h: i32, d: f32, t: f32) {
    if !(0.0..1.0).contains(&t) {
        return;
    }
    let width = w as f32;
    let half = width * 0.5;
    let ring = h as f32 - d * 0.5;
    // The hoop blooms around the gauge. Keep the numerals unobstructed.
    for launch in [0.09, 0.40] {
        let u = (t - launch) / 0.31;
        if !(0.0..1.0).contains(&u) {
            continue;
        }
        let f = (PI * u).sin().max(0.);
        for j in 0..14 {
            let angle = PI * (j as f32 / 13. * 1.64 + 0.18 + 0.055 * u);
            let (s, c) = angle.sin_cos();
            let r = d * (0.43 + 0.19 * (2. * u - u * u));
            let y = ring - c * r;
            let big = j % 3 == 0;
            // Fade before the lower edge instead of popping out or cutting a star.
            let room = (h as f32 - y) / (d * if big { 0.12 } else { 0.045 });
            let fade = room.clamp(0., 1.);
            stamp(
                dst,
                w,
                h,
                (half + s * r, y),
                d * if big { 0.075 } else { 0.029 } * f.sqrt() * fade,
                f * fade,
                if big { Mark::Star } else { Mark::Dot },
                if big { 0xffd54e } else { 0xff7cbb },
            );
        }
    }
    // Staggered hearts drift up on both sides, leaving the eyes clear.
    for (side, delay, size, offset) in [
        (-1., 0.09, 0.068, 0.0),
        (1., 0.15, 0.060, 0.02),
        (-1., 0.31, 0.044, 0.06),
        (1., 0.41, 0.071, 0.0),
        (-1., 0.51, 0.064, 0.02),
        (1., 0.65, 0.043, 0.06),
    ] {
        let u = (t - delay) / 0.35;
        if !(0.0..1.0).contains(&u) {
            continue;
        }
        let f = (PI * u).sin().max(0.);
        let x = half + side * width * (0.37 - offset + 0.044 * f);
        let y = width * (0.60 - 0.54 * u);
        stamp(
            dst,
            w,
            h,
            (x, y),
            width * size * f.sqrt(),
            (f * 2.).min(1.),
            Mark::Heart,
            if offset > 0.04 { 0xff83bb } else { 0xff427b },
        );
    }
    for (side, delay) in [
        (-1., 0.16),
        (1., 0.28),
        (-1., 0.45),
        (1., 0.59),
        (-1., 0.72),
    ] {
        let u = (t - delay) / 0.24;
        if (0.0..1.0).contains(&u) {
            let f = (PI * u).sin().max(0.);
            stamp(
                dst,
                w,
                h,
                (
                    half + side * width * (0.31 + 0.025 * u),
                    width * (0.15 - 0.06 * u),
                ),
                width * 0.061 * f,
                f,
                Mark::Star,
                0xffcc48,
            );
        }
    }
}
