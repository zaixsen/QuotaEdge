use super::*;
use std::{
    cell::{Cell, RefCell},
    time::Instant,
};
type Key = (i32, i32, i32, smooth::Readout, bool);
thread_local! {
    static CACHE:RefCell<Option<(Key,Vec<u32>)>>=const{RefCell::new(None)};
    static FX:Cell<Option<(Instant,u8)>>=const{Cell::new(None)};
}
pub static ANIMATE: AtomicBool = AtomicBool::new(true);
const CHEER: u8 = 4;
const LENGTHS: [u64; 5] = [600, 1000, 1260, 1680, cheer::DURATION_MS];
pub fn cheering() -> bool {
    FX.get().is_some_and(|(start, k)| {
        k == CHEER && start.elapsed().as_millis() < cheer::DURATION_MS as u128
    })
}
pub unsafe fn celebrate(h: HWND) {
    pulse(h, CHEER);
    if cheering() {
        smooth::draw(h, false);
    }
}
pub unsafe fn sync(h: HWND) {
    KillTimer(h, 8);
    KillTimer(h, 9);
    KillTimer(h, 10);
    invalidate();
    if ANIMATE.load(Relaxed) && PET.load(Relaxed) && IsWindowVisible(h) != 0 {
        if motion::active() {
            motion::reset();
            SetTimer(h, 10, 15, None);
        }
        SetTimer(h, 8, 8200, None);
        if skin::sequence_len() > 0 {
            SetTimer(h, 9, 42, None);
        }
    } else {
        FX.set(None);
        KillTimer(h, 6);
    }
}
pub unsafe fn idle(h: HWND) {
    if IsWindowVisible(h) != 0
        && FX.get().is_none()
        && !slider::active()
        && !BUSY.load(Relaxed)
        && IsWindowVisible(TIP.load(Relaxed)) == 0
    {
        pulse(h, 3);
    }
}
pub unsafe fn toggle_fx(h: HWND) {
    let old = ANIMATE.fetch_xor(true, Relaxed);
    let _ = std::fs::create_dir_all(path());
    let _ = std::fs::write(path().join("motion"), if old { "off" } else { "on" });
    sync(h);
    if PET.load(Relaxed) && IsWindowVisible(h) != 0 {
        smooth::draw(h, false);
        pulse(h, 2);
    }
}
pub unsafe fn pulse(h: HWND, kind: u8) {
    if !ANIMATE.load(Relaxed) || !PET.load(Relaxed) || IsWindowVisible(h) == 0 {
        return;
    }
    if kind != CHEER && cheering() {
        return;
    }
    if kind == 0 && FX.get().is_some_and(|(_, k)| k != 3) {
        return;
    }
    FX.set(Some((Instant::now(), kind)));
    SetTimer(
        h,
        6,
        match kind {
            3 => 40,
            CHEER => 30,
            _ => 32,
        },
        None,
    );
}
pub unsafe fn tick(h: HWND) {
    let visible = PET.load(Relaxed) && IsWindowVisible(h) != 0;
    if !visible
        || FX.get().map_or(true, |(start, k)| {
            start.elapsed().as_millis() >= LENGTHS[k as usize] as u128
        })
    {
        KillTimer(h, 6);
        FX.set(None);
    }
    if visible {
        smooth::draw(h, false);
    }
}
pub(super) fn over(bg: u32, fg: u32) -> u32 {
    let rem = 255 - (fg >> 24);
    if rem == 0 {
        return fg;
    }
    if rem == 255 {
        return bg;
    }
    let c = |s: u32| ((((bg >> s) & 255) * rem + 127) / 255 + ((fg >> s) & 255)).min(255) << s;
    c(24) | c(16) | c(8) | c(0)
}
fn portrait(n: Option<i64>) -> &'static [u8] {
    if provider::is_antigravity() {
        return match n {
            Some(60..) => include_bytes!("../art/gemini_joy.bin"),
            Some(..=19) => include_bytes!("../art/gemini_rest.bin"),
            _ => include_bytes!("../art/gemini_think.bin"),
        };
    }
    match n {
        Some(60..) => include_bytes!("../art/joy.bin"),
        Some(..=19) => include_bytes!("../art/rest.bin"),
        _ => include_bytes!("../art/think.bin"),
    }
}
unsafe fn base(dc: HDC, (w, h, dpi, view, _): Key) -> Vec<u32> {
    let mut dst = vec![0; (w * h) as usize];
    let d = (DIAMETER * dpi + 48) / 96;
    if d < 1 || d > w || d > h {
        return dst;
    }
    let ring = smooth::render_pixels(dc, d, d, dpi, Some(view), |c| c.render(Some(view)));
    if ring.is_empty() {
        return Vec::new();
    }
    for (y, row) in ring.chunks_exact(d as usize).enumerate() {
        let i = ((h - d) * w + (w - d) / 2) as usize + y * w as usize;
        dst[i..i + row.len()].copy_from_slice(row);
    }
    dst
}
fn paint(dst: &mut [u32], w: i32, h: i32, n: Option<i64>, party: Option<f32>) {
    let custom = skin::picture();
    let (art, aw, ah, dy) = if custom.is_none() && ANIMATE.load(Relaxed) {
        let (a, d) = party.map_or_else(motion::pose, cheer::pose);
        if a.len() == 192 * 136 * 4 {
            (a, 192, 136, d)
        } else {
            (a, 288, 204, d * 3 / 2)
        }
    } else {
        (
            custom.as_deref().unwrap_or_else(|| portrait(n)),
            288,
            204,
            0,
        )
    };
    let ph = (w * 204 / 288).min(h).max(1);
    // Average premultiplied samples within each destination pixel.
    let shift = dy * ph / ah;
    for y in 0..ph {
        let top = (y * 256 + shift) * ah / ph;
        let bottom = ((y + 1) * 256 + shift) * ah / ph;
        if top >= ah * 256 {
            break;
        }
        for x in 0..w {
            let mut channels = [0u32; 4];
            let mut count = 0;
            for v in top / 256..((bottom + 255) / 256).min(ah) {
                let weight = (bottom.min((v + 1) * 256) - top.max(v * 256)) as u32;
                for u in x * aw / w..((x + 1) * aw / w).max(x * aw / w + 1) {
                    let off = ((v * aw + u) * 4) as usize;
                    for k in 0..4 {
                        channels[k] += weight * art[off + k] as u32;
                    }
                    count += weight;
                }
            }
            let p = u32::from_le_bytes(channels.map(|v| ((v + count / 2) / count) as u8));
            let i = (y * w + x) as usize;
            dst[i] = over(dst[i], p);
        }
    }
}
pub fn invalidate() {
    CACHE.with(|c| *c.borrow_mut() = None);
}
pub unsafe fn compose(dc: HDC, w: i32, h: i32, dpi: i32) -> Vec<u32> {
    let fx = FX.get().map(|(start, k)| {
        (
            k,
            (start.elapsed().as_secs_f32() * 1000. / LENGTHS[k as usize] as f32).min(1.),
        )
    });
    compose_frame(dc, w, h, dpi, fx)
}
unsafe fn compose_frame(dc: HDC, w: i32, h: i32, dpi: i32, fx: Option<(u8, f32)>) -> Vec<u32> {
    let view = smooth::readout();
    let n = view.meters.focus();
    let key = (w, h, dpi, view, LIGHT.load(Relaxed));
    let mut out = CACHE.with(|cache| {
        let mut slot = cache.borrow_mut();
        if slot.as_ref().map(|v| v.0) != Some(key) {
            *slot = Some((key, base(dc, key)))
        }
        slot.as_ref().unwrap().1.clone()
    });
    if out.is_empty() {
        // Never cache a missing gauge after a transient bitmap allocation failure.
        invalidate();
        return out;
    }
    let party = fx.filter(|(k, t)| *k == CHEER && *t < 1.).map(|(_, t)| t);
    paint(&mut out, w, h, n, party);
    if let Some((k, t)) = fx {
        let d = ((DIAMETER * dpi + 48) / 96) as f32;
        if k == CHEER {
            cheer::draw(&mut out, w, h, d, t);
            return out;
        }
        let strength = (t * std::f32::consts::PI).sin().max(0.);
        let angle = t * std::f32::consts::TAU;
        let (sx, sy) = angle.sin_cos();
        let color = n.map_or(0xb398ff, |v| quota_color(v as i32));
        if k == 3 || k == 1 {
            glints::draw(&mut out, w, h, d, k, t, color);
            return out;
        }
        for y in (h - d as i32 - 2).max(0)..h {
            for x in 0..w {
                let dx = (x as f32 + 0.5 - w as f32 / 2.) / d;
                let dy = (y as f32 + 0.5 - h as f32) / d + 0.5;
                let r = (dx * dx + dy * dy).sqrt();
                if r < 0.31 || r > 0.6 {
                    continue;
                }
                let dist = match k {
                    1 => ((dx - 0.42 * sx).powi(2) + (dy + 0.42 * sy).powi(2)).sqrt(),
                    2 => (r - 0.36 - 0.22 * t).abs() * 1.6,
                    _ => (r - 0.42).abs(),
                };
                let a =
                    (255. * strength * (1. - dist / 0.12).max(0.) * if k == 0 { 0.62 } else { 1. })
                        as u32;
                if a == 0 {
                    continue;
                }
                let ch = |s: u32| (((((color >> s) & 255) + 255) * a + 255) / 510) << s;
                let i = (y * w + x) as usize;
                out[i] = over(out[i], a << 24 | ch(16) | ch(8) | ch(0));
            }
        }
        glints::draw(&mut out, w, h, d, k, t, color);
    }
    out
}
#[test]
#[ignore]
fn full_notification_plays_once_and_honors_visibility() {
    unsafe {
        let pet = PET.swap(true, Relaxed);
        let old = ANIMATE.swap(true, Relaxed);
        let (bar, _) = create_pair().unwrap();
        SendMessageW(bar, WM_COMMAND, 35, 0);
        assert!(cheering());
        let start = FX.get();
        for kind in 0..=3 {
            pulse(bar, kind);
        }
        assert_eq!(start, FX.get());
        FX.set(Some((
            Instant::now() - std::time::Duration::from_secs(4),
            CHEER,
        )));
        tick(bar);
        assert!(FX.get().is_none());
        ANIMATE.store(false, Relaxed);
        celebrate(bar);
        assert!(!cheering());
        ANIMATE.store(true, Relaxed);
        ShowWindow(bar, SW_HIDE);
        celebrate(bar);
        assert!(!cheering());
        DestroyWindow(bar);
        ANIMATE.store(old, Relaxed);
        PET.store(pet, Relaxed);
    }
}
#[test]
#[ignore]
fn cheer_preview() {
    use std::io::{BufWriter, Write};
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let old=DATA.lock().unwrap().replace(data::parse(serde_json::json!({
            "rateLimits":{"secondary":{"usedPercent":0,"windowDurationMins":10080,"resetsAt":now()+3600}}
        })).unwrap());
        let previous_ring = RING.swap(true, Relaxed);
        let previous_animation = ANIMATE.swap(true, Relaxed);
        let mut file = BufWriter::new(std::fs::File::create("target/cheer.bgra").unwrap());
        for i in 0..78 {
            let pixels = compose_frame(dc, 176, 220, 192, Some((CHEER, i as f32 / 78.)));
            assert_eq!(pixels.len(), 176 * 220);
            file.write_all(
                &pixels
                    .iter()
                    .flat_map(|v| v.to_le_bytes())
                    .collect::<Vec<_>>(),
            )
            .unwrap();
        }
        assert_eq!(
            compose_frame(dc, 176, 220, 192, Some((CHEER, 1.))),
            compose_frame(dc, 176, 220, 192, None)
        );
        DeleteDC(dc);
        RING.store(previous_ring, Relaxed);
        ANIMATE.store(previous_animation, Relaxed);
        *DATA.lock().unwrap() = old;
    }
}
#[test]
#[ignore]
fn dragon_preview() {
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        RING.store(true, Relaxed);
        for (i, pct) in [86, 42, 8, 100, 60, 59, 20, 19, 0].into_iter().enumerate() {
            *DATA.lock().unwrap() = Some(Usage {
                profile: None,
                report: Default::default(),
                pct,
                reset: now() + 7200,
                credits: String::new(),
                cards: Default::default(),
                has_week: true,
                short: None,
                updated: now(),
            });
            LIGHT.store(i >= 3, Relaxed);
            let v = compose(dc, 176, 220, 192);
            assert_eq!(v[0], 0);
            assert!(v[66 * 176 + 88] >> 24 > 220);
            assert_eq!(v, compose(dc, 176, 220, 192));
            if i < 3 {
                std::fs::write(
                    format!("demo{i}.bin"),
                    v.iter().flat_map(|p| p.to_le_bytes()).collect::<Vec<_>>(),
                )
                .unwrap();
            }
            for k in 0..4 {
                FX.set(Some((
                    Instant::now() - std::time::Duration::from_millis(245),
                    k,
                )));
                assert_ne!(v, compose(dc, 176, 220, 192));
            }
            FX.set(None);
        }
        *DATA.lock().unwrap() = None;
        LIGHT.store(false, Relaxed);
        DeleteDC(dc);
    }
}
#[test]
#[ignore]
fn gemini_preview() {
    unsafe {
        let old_provider = provider::current();
        provider::set(provider::Provider::Antigravity);
        let old_tone = skin::TONE.swap(1, Relaxed);
        let old_ring = RING.swap(true, Relaxed);
        let old_pet = PET.swap(true, Relaxed);
        let old_anim = ANIMATE.swap(false, Relaxed);
        let dc = CreateCompatibleDC(null_mut());
        let at = now();
        let samples = [
            ("gemini-joy", 82, Some(74), false, None),
            ("gemini-think", 46, Some(42), false, None),
            ("gemini-rest", 12, Some(8), false, None),
            ("gemini-cheer", 100, Some(100), false, Some((CHEER, 0.35))),
            ("gemini-light", 82, Some(74), true, None),
        ];
        for (name, week, five, light, fx) in samples {
            *DATA.lock().unwrap() = Some(Usage {
                profile: Some(42),
                report: Default::default(),
                pct: week,
                reset: at + 3 * 86400 + 4 * 3600,
                credits: "120".into(),
                cards: Default::default(),
                has_week: true,
                short: five.map(|pct| data::Window {
                    pct,
                    reset: Some(at + 2 * 3600 + 18 * 60),
                }),
                updated: at,
            });
            LIGHT.store(light, Relaxed);
            ANIMATE.store(fx.is_some(), Relaxed);
            invalidate();
            let v = compose_frame(dc, 176, 220, 192, fx);
            assert_eq!(v.len(), 176 * 220);
            std::fs::write(
                format!("target/{name}.bgra"),
                v.iter().flat_map(|p| p.to_le_bytes()).collect::<Vec<_>>(),
            )
            .unwrap();
        }
        let card = smooth::pixels(dc, TIP_WIDTH * 2, tip_height() * 2, 192, true);
        std::fs::write(
            "target/gemini-card.bgra",
            card.iter().flat_map(|p| p.to_le_bytes()).collect::<Vec<_>>(),
        )
        .unwrap();
        *DATA.lock().unwrap() = None;
        LIGHT.store(false, Relaxed);
        ANIMATE.store(old_anim, Relaxed);
        PET.store(old_pet, Relaxed);
        RING.store(old_ring, Relaxed);
        skin::TONE.store(old_tone, Relaxed);
        provider::set(old_provider);
        DeleteDC(dc);
    }
}
