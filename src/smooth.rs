use super::*;
use windows_sys::Win32::Foundation::SIZE as Dimensions;

// Render at 4x on both axes, then average premultiplied samples.
// This covers the external silhouette too, unlike a binary window region.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Readout {
    pub meters: data::Meters,
    pub failed: bool,
}
pub(super) fn readout() -> Readout {
    let state = DATA.lock().unwrap();
    let at = now();
    let meters = state
        .as_ref()
        .map(|u| u.display_meters(at))
        .unwrap_or_default();
    let failed = FAILED.load(Relaxed)
        || state
            .as_ref()
            .is_some_and(|u| at - u.updated > 600 || meters.focus().is_none());
    Readout { meters, failed }
}
pub unsafe fn pixels(dc: HDC, width: i32, height: i32, dpi: i32, detail: bool) -> Vec<u32> {
    let view = (!detail).then(readout);
    render_pixels(dc, width, height, dpi, view, |c| {
        if detail && slider::active() {
            slider::paint(c)
        } else {
            c.render(view)
        }
    })
}
pub(super) unsafe fn render_pixels(
    dc: HDC,
    width: i32,
    height: i32,
    dpi: i32,
    view: Option<Readout>,
    paint: impl FnOnce(&Canvas),
) -> Vec<u32> {
    let factor = 4;
    let (w, h) = (width * factor, height * factor);
    let mut info: BITMAPINFO = zeroed();
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: 40,
        biWidth: w,
        biHeight: -h,
        biPlanes: 1,
        biBitCount: 32,
        ..zeroed()
    };
    let mut raw = null_mut();
    let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut raw, null_mut(), 0);
    if bitmap.is_null() {
        return Vec::new();
    }
    let old = SelectObject(dc, bitmap);
    let c = Canvas(dc, dpi * factor);
    paint(&c);
    GdiFlush();
    let src = std::slice::from_raw_parts(raw as *const u32, (w * h) as usize);
    let detail = view.is_none();
    let view = view.unwrap_or_default();
    let meters = view.meters;
    let accent = if view.failed {
        palette().warning
    } else {
        meters
            .focus()
            .map_or(palette().dim, |n| display_color(n as i32))
    };
    let ring = !detail && RING.load(Relaxed);
    let dual = ring && meters.dual();
    let weekly_ink = meters.week.map_or(accent, |v| display_color(v as i32));
    let rails = (!detail && !ring).then(|| Rails::new(w, h, meters, accent, weekly_ink));
    let outer = Gauge::new(
        w,
        if dual { 0.443 } else { 0.42 },
        if dual { 0.034 } else { 0.043 },
        meters.focus(),
        accent,
    );
    let inner = dual.then(|| Gauge::new(w, 0.344, 0.028, meters.week, weekly_ink));
    let light = LIGHT.load(Relaxed);
    let halo = if light { 0xffffff } else { 0x080d18 };
    let track = if light { 0x94a3b8 } else { 0x66758b };
    let outline = if light { 0xf5f8ff } else { 0x0c1420 };
    let step = (dpi / 32).clamp(2, 8);
    let offsets = [
        (-step, 0),
        (step, 0),
        (0, step),
        (0, -step),
        (-step / 2, -step / 2),
        (step / 2, -step / 2),
        (step / 2, step / 2),
        (-step / 2, step / 2),
    ];
    let r = if detail { c.px(11) } else { w / 2 };
    let mut out = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let (mut red, mut green, mut blue, mut alpha) = (0u32, 0u32, 0u32, 0u32);
            for j in 0..factor {
                let v = y * factor + j;
                let dy = (2 * v + 1 - 2 * r).min(0) + (2 * v + 1 - 2 * (h - r)).max(0);
                for i in 0..factor {
                    let u = x * factor + i;
                    let dx = (2 * u + 1 - 2 * r).min(0) + (2 * u + 1 - 2 * (w - r)).max(0);
                    let d = dx * dx + dy * dy;
                    let p = src[(v * w + u) as usize];
                    if detail {
                        if d > 4 * r * r {
                            continue;
                        }
                        red += (p >> 16) & 255;
                        green += (p >> 8) & 255;
                        blue += p & 255;
                        alpha += 255;
                        continue;
                    }
                    // No opaque panel. The glyph has a narrow contrast keyline.
                    let (rgb, a) = if ring
                        && p == 0
                        && d as f32
                            > 4.0
                                * (inner.as_ref().unwrap_or(&outer).inside - step as f32)
                                    .max(0.)
                                    .powi(2)
                    {
                        let radial = (d as f32).sqrt() * 0.5;
                        let arc = inner
                            .as_ref()
                            .filter(|_| radial < w as f32 * 0.39)
                            .unwrap_or(&outer);
                        let dist = (radial - arc.radius).abs();
                        if dist > arc.stroke + step as f32 {
                            if radial < outer.radius {
                                (0, 1)
                            } else {
                                continue;
                            }
                        } else if dist > arc.stroke {
                            (halo, 130)
                        } else if arc.filled(dx as f32 * 0.5, dy as f32 * 0.5) {
                            (arc.rgb, 255)
                        } else {
                            (track, 155)
                        }
                    } else if let Some((ink, a)) =
                        rails.as_ref().and_then(|b| b.sample(u, v, outline, track))
                    {
                        (ink, a)
                    } else if p & 0xff00 != 0 {
                        (weekly_ink, 255)
                    } else if p & 0xff0000 != 0 {
                        (accent, 255)
                    } else {
                        let edge = offsets.iter().any(|&(sx, sy)| {
                            let (xx, yy) = (u + sx, v + sy);
                            xx >= 0
                                && xx < w
                                && yy >= 0
                                && yy < h
                                && src[(yy * w + xx) as usize] != 0
                        });
                        if edge {
                            (halo, 189)
                        } else if ring
                            || (u - w / 2).abs() < c.px(if meters.dual() { 15 } else { 9 })
                        {
                            (0, 1)
                        } else {
                            continue;
                        }
                    };
                    red += (((rgb >> 16) & 255) * a + 127) / 255;
                    green += (((rgb >> 8) & 255) * a + 127) / 255;
                    blue += ((rgb & 255) * a + 127) / 255;
                    alpha += a;
                }
            }
            out.push(
                (((alpha + 8) / 16) << 24)
                    | (((red + 8) / 16) << 16)
                    | (((green + 8) / 16) << 8)
                    | ((blue + 8) / 16),
            );
        }
    }
    SelectObject(dc, old);
    DeleteObject(bitmap);
    out
}
// Keep the same 38x98 hit area at every scale. Compute the filled extent
// in supersampled pixels so that 1% and 99% differ from empty and full.
struct Rails {
    main: Rail,
    week: Option<Rail>,
    mid: i32,
}
struct Rail {
    cx: f32,
    top: f32,
    bottom: f32,
    r: f32,
    border: f32,
    level: f32,
    ink: u32,
}
impl Rails {
    fn new(w: i32, h: i32, meters: data::Meters, accent: u32, weekly: u32) -> Self {
        let unit = w as f32 / 38.;
        let top = if meters.five.is_some() { 22. } else { 26. } * h as f32 / 98.;
        let bottom = if meters.five.is_some() { 80. } else { 96. } * h as f32 / 98.;
        let rail = |x: f32, r: f32, v: i64, ink: u32| {
            let radius = (r * unit).min((bottom - top) * 0.49);
            let border = (unit * 0.85).min(radius * 0.45);
            let length = bottom - top - 2. * border;
            // Keep a visible sliver at either end, even at 70% desktop scale.
            let sliver = (unit * 1.6).max(5.).min(length * 0.5);
            let fill = match v {
                0 => 0.,
                100 => length,
                _ => (length * v as f32 / 100.).clamp(sliver, length - sliver),
            };
            let level = bottom - border - fill;
            Rail {
                cx: x * unit,
                top,
                bottom,
                r: radius,
                border,
                level,
                ink,
            }
        };
        let main = if meters.dual() {
            rail(11., 4.75, meters.five.unwrap_or(0), accent)
        } else {
            rail(19., 5., meters.focus().unwrap_or(0), accent)
        };
        let week = meters
            .week
            .filter(|_| meters.dual())
            .map(|v| rail(27., 3.75, v, weekly));
        Self {
            main,
            week,
            mid: w / 2,
        }
    }
    fn sample(&self, u: i32, v: i32, outline: u32, track: u32) -> Option<(u32, u32)> {
        let bar = if u >= self.mid {
            self.week.as_ref().unwrap_or(&self.main)
        } else {
            &self.main
        };
        let x = (u as f32 + 0.5 - bar.cx).abs();
        let y = v as f32 + 0.5;
        if x >= bar.r || y < bar.top || y > bar.bottom {
            return None;
        }
        let center_y = y.clamp(bar.top + bar.r, bar.bottom - bar.r);
        let d = x * x + (y - center_y).powi(2);
        if d > bar.r * bar.r {
            return None;
        }
        let inside = bar.r - bar.border;
        if d > inside * inside {
            return Some((outline, 165));
        }
        let remaining = bar.bottom - bar.border - bar.level;
        let cap = inside.min(remaining.max(0.) * 0.5);
        let dx = (x - inside + cap).max(0.);
        let dy = (bar.level + cap - y).max(0.);
        if remaining <= 0. || y < bar.level || dx * dx + dy * dy > cap * cap {
            return Some((track, 150));
        }
        let shine = (((bar.bottom - y) / (bar.bottom - bar.top)) * 16.) as u32;
        let ch = |shift: u32| ((((bar.ink >> shift) & 255) + shine).min(255)) << shift;
        Some((ch(16) | ch(8) | ch(0), 255))
    }
}
// Both concentric arcs start at noon and use independent round caps.
pub(super) struct Gauge {
    radius: f32,
    stroke: f32,
    inside: f32,
    sweep: f32,
    tip: (f32, f32),
    rgb: u32,
}
impl Gauge {
    pub(super) fn new(width: i32, r: f32, thickness: f32, pct: Option<i64>, rgb: u32) -> Self {
        let radius = width as f32 * r;
        let stroke = width as f32 * thickness;
        let sweep = std::f32::consts::TAU * pct.unwrap_or(0).clamp(0, 100) as f32 / 100.;
        let (sin, cos) = sweep.sin_cos();
        Self {
            radius,
            stroke,
            inside: radius - stroke,
            sweep,
            tip: (radius * sin, -radius * cos),
            rgb,
        }
    }
    pub(super) fn sample(&self, x: f32, y: f32, track: u32) -> Option<(u32, u32)> {
        if ((x * x + y * y).sqrt() - self.radius).abs() > self.stroke {
            None
        } else if self.filled(x, y) {
            Some((self.rgb, 255))
        } else {
            Some((track, 160))
        }
    }
    fn filled(&self, x: f32, y: f32) -> bool {
        let cap = |x: f32, y: f32| x * x + y * y <= self.stroke * self.stroke;
        self.sweep > 0.
            && (self.sweep >= std::f32::consts::TAU
                || x.atan2(-y).rem_euclid(std::f32::consts::TAU) <= self.sweep
                || cap(x, y + self.radius)
                || cap(x - self.tip.0, y - self.tip.1))
    }
}
thread_local! {
    static LAST_FAILURE: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}
pub unsafe fn draw(h: HWND, detail: bool) -> bool {
    // While the desktop is unavailable, don't reset the layer at animation speed.
    if !detail
        && LAST_FAILURE
            .get()
            .is_some_and(|t| t.elapsed().as_millis() < 300)
    {
        return false;
    }
    let ok = draw_frame(h, detail);
    if !detail {
        LAST_FAILURE.set((!ok).then(std::time::Instant::now));
        if !ok && IsWindow(h) != 0 {
            schedule_restore(h);
        }
    }
    ok
}
unsafe fn draw_frame(h: HWND, detail: bool) -> bool {
    let rect = bounds(h);
    let dims = Dimensions {
        cx: rect.right - rect.left,
        cy: rect.bottom - rect.top,
    };
    if dims.cx <= 0 || dims.cy <= 0 {
        return false;
    }
    let dpi = GetDpiForWindow(h) as i32;
    let dpi = if detail {
        dpi
    } else {
        (dpi * SIZE.load(Relaxed) + 50) / 100
    };
    let dc = CreateCompatibleDC(null_mut());
    if dc.is_null() {
        return false;
    }
    let pixels = if !detail && PET.load(Relaxed) {
        dragon::compose(dc, dims.cx, dims.cy, dpi)
    } else {
        pixels(dc, dims.cx, dims.cy, dpi, detail)
    };
    let ok = present(h, dc, dims, &pixels);
    DeleteDC(dc);
    ok
}
pub(super) unsafe fn present(h: HWND, dc: HDC, dims: Dimensions, pixels: &[u32]) -> bool {
    if dc.is_null() || pixels.is_empty() || pixels.len() != (dims.cx * dims.cy) as usize {
        return false;
    }
    let mut info: BITMAPINFO = zeroed();
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: 40,
        biWidth: dims.cx,
        biHeight: -dims.cy,
        biPlanes: 1,
        biBitCount: 32,
        ..zeroed()
    };
    let mut raw = null_mut();
    let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut raw, null_mut(), 0);
    let mut ok = false;
    if !bitmap.is_null() && !raw.is_null() {
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), raw as *mut u32, pixels.len());
        let old = SelectObject(dc, bitmap);
        if old.is_null() {
            DeleteObject(bitmap);
            return false;
        }
        let blend = BLENDFUNCTION {
            BlendOp: 0,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: 1,
        };
        let submit = || {
            UpdateLayeredWindow(
                h,
                null_mut(),
                null(),
                &dims,
                dc,
                &POINT { x: 0, y: 0 },
                0,
                &blend,
                ULW_ALPHA,
            ) != 0
        };
        ok = submit() || retry_layer(h, GetLastError(), submit);
        SelectObject(dc, old);
    }
    DeleteObject(bitmap);
    ok
}

unsafe fn retry_layer(h: HWND, error: u32, submit: impl FnOnce() -> bool) -> bool {
    if IsWindow(h) == 0 {
        return false;
    }
    // A global opacity override blocks per-pixel alpha until WS_EX_LAYERED
    // is cleared and set again. Keep the HWND and retry the same DIB once.
    let style = GetWindowLongW(h, GWL_EXSTYLE) as u32;
    if style & WS_EX_LAYERED != 0 {
        SetWindowLongW(h, GWL_EXSTYLE, (style & !WS_EX_LAYERED) as i32);
    }
    SetWindowLongW(h, GWL_EXSTYLE, (style | WS_EX_LAYERED) as i32);
    let ok = submit();
    // One local diagnostic at most per minute. Never record window titles or usage.
    static LAST_REPORT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    let at = now();
    if at - LAST_REPORT.load(Relaxed) >= 60 {
        LAST_REPORT.store(at, Relaxed);
        let _ = std::fs::write(
            path().join("display-status.txt"),
            format!("{at} UpdateLayeredWindow error={error} recovered={ok}"),
        );
    }
    ok
}
