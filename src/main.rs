#![windows_subsystem = "windows"]
mod badge;
mod cheer;
mod data;
mod desktop;
mod dragon;
mod gauges;
mod glints;
mod intel;
mod motion;
mod overview;
mod polling;
mod provider;
mod redeem;
mod skin;
mod slider;
mod smooth;
mod update;
mod watch;
use desktop::*;
use windows_sys::Win32::UI::Shell::{NIM_ADD, NIM_DELETE, NIM_MODIFY};
#[test]
#[ignore]
fn render_examples() {
    unsafe {
        RING.store(false, Relaxed);
        // Use invented numbers in preview files. No account data in the public assets.
        let u = Usage {
            profile: None,
            report: Default::default(),
            pct: 68,
            reset: now() + 2 * 86400 + 3 * 3600 + 12 * 60,
            credits: "0".into(),
            cards: data::Cards::read(
                &serde_json::json!({"availableCount":3,"credits":[
                   {"status":"available","expiresAt":now()+928720},
                   {"status":"available","expiresAt":now()+528720},
                   {"status":"available","expiresAt":now()+628720}
                ]}),
                now(),
            ),
            has_week: true,
            short: None,
            updated: now(),
        };
        *DATA.lock().unwrap() = Some(u);
        let screen = GetDC(null_mut());
        let dc = CreateCompatibleDC(screen);
        for light in [false, true] {
            if std::env::var_os("QUOTA_WATCH_DEMO").is_some() {
                watch::demo(!light);
            }
            LIGHT.store(light, Relaxed);
            for pct in [100, 85, 68, 50, 27, 10, 1, 0] {
                DATA.lock().unwrap().as_mut().unwrap().pct = pct;
                RING.store(true, Relaxed);
                let ring = smooth::pixels(dc, 108, 108, 192, false);
                assert_eq!(ring[0], 0);
                assert_eq!(ring[54] >> 24, 0);
                assert_eq!(ring[54 * 108 + 54] >> 24 > 0, true);
                assert_eq!(ring[8 * 108 + 54] >> 24 == 255, pct > 0);
                assert_eq!(ring[54 * 108 + 99] >> 24 == 255, pct >= 25);
                let bytes: Vec<u8> = ring.iter().flat_map(|p| p.to_le_bytes()).collect();
                std::fs::write(format!("ring-{light}-{pct}.bgra"), bytes).unwrap();
                RING.store(false, Relaxed);
                let pix = smooth::pixels(dc, 152, 392, 384, false);
                assert_eq!(pix[0], 0);
                let mut raw = Vec::with_capacity(pix.len() * 4);
                for p in pix {
                    let a = p >> 24;
                    for s in [16, 8, 0] {
                        raw.push(((((p >> s) & 255) * 255 + a / 2) / a.max(1)).min(255) as u8);
                    }
                    raw.push(a as u8);
                }
                std::fs::write(
                    format!("{}-{pct}.rgba", if light { "day" } else { "night" }),
                    raw,
                )
                .unwrap();
            }
            DATA.lock().unwrap().as_mut().unwrap().pct = 68;
            for (open, width, height, path) in [
                (true, TIP_WIDTH, tip_height(), "open.bmp"),
                (false, 38, 98, "mini.bmp"),
                (false, 238, 98, "scale.bmp"),
                (true, 234, 40, "slider.bmp"),
            ] {
                let mut buf = vec![0u32; (width * height) as usize];
                if path == "scale.bmp" {
                    let original = DATA.lock().unwrap().as_ref().unwrap().pct;
                    for (i, p) in [100, 75, 50, 25, 10].into_iter().enumerate() {
                        DATA.lock().unwrap().as_mut().unwrap().pct = p;
                        let sample = smooth::pixels(dc, 38, 98, 96, false);
                        for (y, row) in sample.chunks_exact(38).enumerate() {
                            let base = y * 238 + i * 50;
                            buf[base..base + 38].copy_from_slice(row);
                        }
                    }
                    DATA.lock().unwrap().as_mut().unwrap().pct = original;
                } else {
                    slider::ACTIVE.store(path == "slider.bmp", Relaxed);
                    buf = smooth::pixels(dc, width, height, 96, open);
                    slider::ACTIVE.store(false, Relaxed);
                }
                let mut info: BITMAPINFO = zeroed();
                let n = (width * height * 4) as u32;
                info.bmiHeader = BITMAPINFOHEADER {
                    biSize: 40,
                    biWidth: width,
                    biHeight: height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biSizeImage: n,
                    ..zeroed()
                };
                let mut bytes = vec![0u8; 54 + n as usize];
                bytes[0..2].copy_from_slice(b"BM");
                bytes[2..6].copy_from_slice(&(n + 54).to_le_bytes());
                bytes[10] = 54;
                bytes[14..54].copy_from_slice(std::slice::from_raw_parts(
                    &info.bmiHeader as *const _ as *const u8,
                    40,
                ));
                for (y, row) in buf.chunks_exact(width as usize).rev().enumerate() {
                    for (x, p) in row.iter().enumerate() {
                        let idx = 54 + (y * width as usize + x) * 4;
                        let a = 255 - (p >> 24);
                        let rgb =
                            (p & 0xffffff) + ((a * if light { 240 } else { 32 }) / 255) * 0x010101;
                        bytes[idx..idx + 4].copy_from_slice(&(rgb | 0xff000000).to_le_bytes());
                    }
                }
                std::fs::write(
                    if light {
                        format!("light-{path}")
                    } else {
                        path.to_string()
                    },
                    bytes,
                )
                .unwrap();
            }
            LIGHT.store(false, Relaxed);
        }
        DeleteDC(dc);
        ReleaseDC(null_mut(), screen);
    }
}
use data::{now, Usage};
use std::{
    mem::zeroed,
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Mutex,
    },
    thread,
};
use windows_sys::{
    w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{
            LibraryLoader::GetModuleHandleW,
            RemoteDesktop::{
                WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
                NOTIFY_FOR_THIS_SESSION,
            },
            Time::*,
        },
        UI::{HiDpi::*, Shell::ShellExecuteW, WindowsAndMessaging::*},
    },
};
static DATA: Mutex<Option<Usage>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);
static FAILED: AtomicBool = AtomicBool::new(false);
use std::sync::atomic::AtomicPtr;
static TIP: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(null_mut());
static SESSION_NOTIFICATIONS: AtomicBool = AtomicBool::new(false);
const TIP_WIDTH: i32 = 234;
const RESUME_TIMER: usize = 13;
const RESET_TIMER: usize = 14;
const _: () = assert!(RESUME_TIMER != watch::DEADLINE && RESET_TIMER != watch::DEADLINE);
// The normal poll may be nearly five minutes away when a window rolls over.
unsafe fn schedule_reset(bar: HWND) {
    let at = now();
    let due = DATA.lock().unwrap().as_ref().and_then(|u| {
        let next_card = match u.cards.view(at).next {
            Some(data::Expiry::Timed(t)) if u.cards.prefs.enabled => Some(t),
            _ => None,
        };
        u.next_reset(at).into_iter().chain(next_card).min()
    });
    KillTimer(bar, RESET_TIMER);
    if let Some(t) = due.filter(|&t| t - at <= 600) {
        SetTimer(bar, RESET_TIMER, ((t - at) * 1000 + 250) as u32, None);
    }
}
fn tip_height() -> i32 {
    if slider::active() {
        return 40;
    }
    detail_height(DATA.lock().unwrap().as_ref())
}
fn detail_height(u: Option<&Usage>) -> i32 {
    174 + watch::height()
        + u.map_or(0, |a| {
            89 * (a.has_week && a.short.is_some()) as i32
                + match a.cards.view(now()).next {
                    Some(data::Expiry::Timed(_)) => 50 + if a.cards.prefs.enabled { 22 } else { 0 },
                    Some(_) => 28,
                    None => 0,
                }
        })
}
thread_local! {static NEXT_EXPIRY:std::cell::Cell<Option<i64>>=const{std::cell::Cell::new(None)};}
static SYSTEM_LIGHT: AtomicBool = AtomicBool::new(false);
static LIGHT: AtomicBool = AtomicBool::new(false);
struct Palette {
    bg: u32,
    ink: u32,
    dim: u32,
    link: u32,
    border: u32,
    track: u32,
    line: u32,
    chip: u32,
    warning: u32,
}
fn palette() -> Palette {
    if LIGHT.load(Relaxed) {
        Palette {
            bg: 0xfafcff,
            ink: 0x172234,
            dim: 0x4f5e71,
            link: 0x1755aa,
            border: 0xb3c1d0,
            track: 0xd8e0eb,
            line: 0xd6dee9,
            chip: 0xe9eff7,
            warning: 0x964200,
        }
    } else {
        Palette {
            bg: 0x151921,
            ink: 0xf3f7fa,
            dim: 0xaabac7,
            link: 0x98bbff,
            border: 0x444e5d,
            track: 0x343f51,
            line: 0x34404d,
            chip: 0x242d3c,
            warning: 0xf2b675,
        }
    }
}
unsafe fn sync_theme() {
    use windows_sys::Win32::System::Registry::*;
    let mut value = 0u32;
    let mut bytes = 4;
    if RegGetValueW(
        HKEY_CURRENT_USER,
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
        w!("AppsUseLightTheme"),
        RRF_RT_REG_DWORD,
        null_mut(),
        &mut value as *mut _ as _,
        &mut bytes,
    ) == 0
    {
        LIGHT.store(value != 0, Relaxed);
    }
    if RegGetValueW(
        HKEY_CURRENT_USER,
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
        w!("SystemUsesLightTheme"),
        RRF_RT_REG_DWORD,
        null_mut(),
        &mut value as *mut _ as _,
        &mut bytes,
    ) == 0
    {
        SYSTEM_LIGHT.store(value != 0, Relaxed);
    }
}
mod colors;
use colors::{light_color, quota_color};
fn display_color(percent: i32) -> u32 {
    if LIGHT.load(Relaxed) {
        light_color(percent)
    } else {
        quota_color(percent)
    }
}
fn color(c: u32) -> u32 {
    c.swap_bytes() >> 8
}
fn refresh(h: HWND) {
    refresh_usage(h, false)
}
fn refresh_usage(h: HWND, force_tokens: bool) {
    if BUSY.swap(true, Relaxed) {
        return;
    }
    let force_tokens = unsafe { polling::begin(h, force_tokens) };
    unsafe {
        dragon::pulse(h, 1);
    }
    let handle = h as usize;
    thread::spawn(move || {
        let publish = |mut new: Usage| {
            intel::update(&mut new, true);
            let mut last = DATA.lock().unwrap();
            // A setting may have changed while the query was in flight.
            if let Some(owner) = new.profile {
                new.cards.prefs = redeem::load(owner);
            }
            let recovery = cheer::change(last.as_ref(), &new);
            *last = Some(new);
            polling::succeeded();
            drop(last);
            desktop::status(true);
            unsafe {
                PostMessageW(handle as HWND, WM_APP, recovery as usize, 1);
            }
        };
        let result = data::read(force_tokens, publish).or_else(|error| {
            if !error.retry_immediately() {
                return Err(error);
            }
            thread::sleep(std::time::Duration::from_secs(2));
            data::read(force_tokens, publish)
        });
        match result {
            Err(error) => polling::failed(error),
            Ok(None) => {}
            Ok(Some(tokens)) => {
                // BUSY serializes refreshes until both replies have been processed.
                if let Some(current) = DATA.lock().unwrap().as_mut() {
                    intel::attach_tokens(current, tokens);
                }
            }
        }
        unsafe {
            PostMessageW(handle as HWND, WM_APP, 0, polling::DONE);
        }
    });
}
fn local(t: i64) -> String {
    unsafe {
        let n = (t as u64 + 11644473600) * 10000000;
        let f = FILETIME {
            dwLowDateTime: n as u32,
            dwHighDateTime: (n >> 32) as u32,
        };
        let mut st: SYSTEMTIME = zeroed();
        let mut s = st;
        FileTimeToSystemTime(&f, &mut st);
        SystemTimeToTzSpecificLocalTime(null(), &st, &mut s);
        format!(
            "{:02}/{:02} {:02}:{:02}",
            s.wMonth, s.wDay, s.wHour, s.wMinute
        )
    }
}
fn eta(t: i64) -> String {
    let m = (t - now() + 59) / 60;
    if m <= 0 {
        return "等待刷新".into();
    }
    if m >= 1440 {
        format!("{} 天 {} 小时 {} 分", m / 1440, m / 60 % 24, m % 60)
    } else {
        format!("{} 小时 {} 分", m / 60, m % 60)
    }
}
struct Canvas(HDC, i32);
impl Canvas {
    fn px(&self, x: i32) -> i32 {
        (x * self.1 + 48) / 96
    }
    unsafe fn rect(&self, x: i32, y: i32, width: i32, height: i32, r: i32, c: u32) {
        if height <= 0 || width <= 0 {
            return;
        }
        let b = CreateSolidBrush(color(c));
        let region = CreateRoundRectRgn(
            self.px(x),
            self.px(y),
            self.px(x + width) + 1,
            self.px(y + height) + 1,
            self.px(r),
            self.px(r),
        );
        FillRgn(self.0, region, b);
        DeleteObject(region);
        DeleteObject(b);
    }
    unsafe fn text(
        &self,
        x: i32,
        y: i32,
        width: i32,
        size: i32,
        weight: i32,
        c: u32,
        align: u32,
        msg: &str,
    ) {
        let face = if msg.is_ascii() {
            w!("Segoe UI")
        } else {
            w!("Microsoft YaHei UI")
        };
        let font = CreateFontW(
            -self.px(size),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            1,
            0,
            0,
            4,
            0,
            face,
        );
        let old = SelectObject(self.0, font);
        SetTextColor(self.0, color(c));
        let mut s: Vec<u16> = msg.encode_utf16().collect();
        let mut rect = RECT {
            left: self.px(x),
            right: self.px(x + width),
            top: self.px(y),
            bottom: self.px(y + 24),
        };
        DrawTextW(
            self.0,
            s.as_mut_ptr(),
            s.len() as i32,
            &mut rect,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | align,
        );
        SelectObject(self.0, old);
        DeleteObject(font);
    }
    unsafe fn render(&self, view: Option<smooth::Readout>) {
        SetBkMode(self.0, TRANSPARENT as i32);
        if let Some(smooth::Readout { meters, failed }) = view {
            let pct = meters.focus().unwrap_or(0) as i32;
            let label = match (meters.focus(), failed) {
                (Some(n), true) => format!("~{n}%"),
                (Some(n), false) => format!("{n}%"),
                (None, true) => "—".into(),
                (None, false) => "···".into(),
            };
            if RING.load(Relaxed) {
                self.rect(0, 0, 60, 60, 0, 0);
                let five = meters.five.is_some();
                if five {
                    self.text(0, 8, DIAMETER, 9, 650, 0xff0000, DT_CENTER, "5h");
                }
                self.text(
                    0,
                    DIAMETER / 2 - 12 + if five { 4 } else { 0 },
                    DIAMETER,
                    if failed && meters.focus().is_some() {
                        if pct == 100 {
                            9
                        } else {
                            11
                        }
                    } else if meters.dual() {
                        if pct == 100 {
                            10
                        } else {
                            12
                        }
                    } else if pct == 100 {
                        13
                    } else {
                        15
                    },
                    700,
                    0xff0000,
                    DT_CENTER,
                    &label,
                );
                return;
            }
            // Red and green are independent text masks for the two meters.
            self.rect(0, 0, 50, 110, 0, 0);
            self.text(
                0,
                -1,
                38,
                if failed {
                    10
                } else if pct == 100 {
                    12
                } else {
                    14
                },
                700,
                0xff0000,
                DT_CENTER,
                &label,
            );
            if meters.dual() {
                self.text(2, 78, 18, 10, 700, 0xff0000, DT_CENTER, "5h");
                self.text(18, 78, 18, 10, 700, 0x00ff00, DT_CENTER, "7d");
            } else if meters.five.is_some() {
                self.text(0, 78, 38, 11, 700, 0xff0000, DT_CENTER, "5h");
            }
            return;
        }
        let lock = DATA.lock().unwrap();
        let u = lock.as_ref();
        let at = now();
        let failed = FAILED.load(Relaxed) || u.is_some_and(intel::stale);
        let meters = u.map(|a| a.display_meters(at)).unwrap_or_default();
        let pal = palette();
        let label = if failed && meters.focus().is_none() {
            "—".into()
        } else {
            meters.focus().map_or("···".into(), |n| format!("{n}%"))
        };
        let accent = if failed {
            pal.warning
        } else {
            meters.focus().map_or(pal.dim, |n| display_color(n as i32))
        };
        self.rect(0, 0, 300, detail_height(u), 0, pal.bg);
        NEXT_EXPIRY.set(None);
        self.rect(0, 0, TIP_WIDTH, detail_height(u), 22, pal.border);
        self.rect(1, 1, TIP_WIDTH - 2, detail_height(u) - 2, 20, pal.bg);
        let ay = detail_height(u) - watch::height() - 28;
        self.rect(14, ay, 206, 1, 0, pal.line);
        self.text(14, ay + 2, 78, 12, 600, pal.link, 0, "用量分析 ↗");
        if let Some(a) = u {
            self.text(
                89,
                ay + 2,
                131,
                12,
                500,
                pal.ink,
                DT_RIGHT,
                &overview::inline(a),
            );
        }
        watch::draw(self, &pal, ay + 28, u.and_then(|a| a.report.last_full));
        self.rect(14, 16, 7, 7, 7, accent);
        let dual = u.is_some_and(|a| a.has_week && a.short.is_some());
        let pname = provider::name();
        let title = if dual {
            format!("{pname} 剩余额度")
        } else if u.is_some_and(|a| !a.has_week) {
            format!("{pname} 5 小时")
        } else {
            format!("{pname} 周额度")
        };
        let header = match u {
            Some(a) if failed && meters.focus().is_some() => {
                let kind = if dual {
                    "缓存"
                } else if a.has_week {
                    "周额度缓存"
                } else {
                    "5h 缓存"
                };
                format!("{kind} · {}", &local(a.updated)[6..])
            }
            _ => title,
        };
        self.text(28, 7, 136, 14, 600, pal.ink, 0, &header);
        if dual {
            self.text(
                145,
                7,
                75,
                12,
                400,
                pal.dim,
                DT_RIGHT,
                if failed {
                    "等待刷新"
                } else {
                    "重置倒计时"
                },
            );
        } else {
            self.text(156, 7, 64, 18, 650, accent, DT_RIGHT, &label);
        }
        self.rect(14, 36, 206, 1, 0, pal.line);
        if let Some(a) = u {
            let row = |y, name: &str, v: &str| {
                self.text(14, y, 75, 12, 400, pal.dim, 0, name);
                self.text(89, y, 131, 13, 500, pal.ink, DT_RIGHT, v);
            };
            let mut y = if dual {
                self.two_limits(a, meters, at, failed);
                row(171, "积分余额", &a.credits);
                200
            } else {
                let window = a.week().or(a.short);
                if failed {
                    self.text(14, 40, 206, 12, 500, accent, 0, polling::hint());
                } else {
                    row(
                        40,
                        "距离重置",
                        &window.and_then(|w| w.reset).map_or("—".into(), eta),
                    );
                }
                row(
                    62,
                    if a.has_week {
                        "下次周重置"
                    } else {
                        "下次重置"
                    },
                    &gauges::reset_label(window, at),
                );
                row(84, "积分余额", &a.credits);
                111
            };
            let cards = a.cards.view(at);
            self.rect(14, y, 206, 1, 0, pal.line);
            if let Some(exp) = cards.next {
                let title = if cards.partial && matches!(exp, data::Expiry::Timed(_)) {
                    "已知最早到期"
                } else if cards.count.unwrap_or(0) > 1 {
                    "最早到期"
                } else {
                    "重置卡到期"
                };
                match exp {
                    data::Expiry::Timed(t) => {
                        NEXT_EXPIRY.set(Some(t));
                        row(y + 3, title, &local(t));
                        row(y + 25, "到期倒计时", &eta(t));
                        y += 50;
                        if a.cards.prefs.enabled {
                            let status = if failed {
                                "等待刷新".into()
                            } else {
                                redeem::status(a, at).unwrap_or_else(|| "等待刷新".into())
                            };
                            row(y - 3, "自动用卡", &status);
                            y += 22;
                        }
                    }
                    data::Expiry::Unlimited => {
                        row(y + 3, "重置卡有效期", "长期有效");
                        y += 28;
                    }
                    data::Expiry::Unknown => {
                        row(y + 3, "重置卡到期", "暂无时间信息");
                        y += 28;
                    }
                }
            }
            if !provider::is_antigravity() {
                let count = cards
                    .count
                    .map_or_else(|| "—".to_string(), |n| format!("{n} 张"));
                self.rect(11, y + 5, 88, 24, 12, pal.chip);
                self.text(
                    19,
                    y + 5,
                    98,
                    12,
                    500,
                    pal.ink,
                    0,
                    &format!("重置卡   {count}"),
                );
            }
            self.text(128, y + 5, 92, 12, 500, pal.link, DT_RIGHT, "打开用量页  ↗");
        } else {
            self.text(
                14,
                60,
                206,
                13,
                400,
                pal.dim,
                0,
                if !failed {
                    "正在读取额度…"
                } else {
                    polling::hint()
                },
            );
        }
    }
}
unsafe fn bounds(h: HWND) -> RECT {
    let mut r = zeroed();
    GetWindowRect(h, &mut r);
    r
}
unsafe fn layout(h: HWND, tip: bool) {
    position(h, tip)
}
unsafe fn reveal(bar: HWND, tip: HWND) {
    if !tip.is_null() && IsWindowVisible(tip) == 0 {
        position(bar, false);
        layout(tip, true);
        ShowWindow(tip, SW_SHOWNOACTIVATE);
        SetTimer(bar, 2, 240, None);
        motion::play(bar, 4);
        dragon::pulse(bar, 0);
    }
}
unsafe fn dismiss_if_outside(bar: HWND, tip: HWND, pt: POINT) {
    let b = bounds(bar);
    let t = bounds(tip);
    // Keep the narrow crossing between the two windows hoverable.
    let bridge = RECT {
        left: t.right.min(b.right),
        top: b.top,
        right: b.left.max(t.left),
        bottom: b.bottom,
    };
    if [b, t, bridge].iter().all(|r| PtInRect(r, pt) == 0) {
        KillTimer(bar, 2);
        ShowWindow(tip, SW_HIDE);
    }
}
unsafe fn usage_page() {
    provider::open_usage_page();
}
unsafe extern "system" fn proc(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    let tip = TIP.load(Relaxed);
    let open = h == tip;
    let bar = if open { GetWindow(h, GW_OWNER) } else { h };
    match msg {
        n if n == WM_APP + 10 => {
            if IsWindowVisible(bar) == 0 {
                toggle(bar)
            }
            refresh(bar);
        }
        n if n == provider::SYNC_VISIBILITY => {
            desktop::set_visible(bar, wp != 0);
        }
        n if n == provider::SYNC_EXIT => {
            DestroyWindow(bar);
        }
        n if n == provider::SYNC_TRAY => {
            tray(bar, NIM_MODIFY);
        }
        WM_PAINT => {
            let mut ps = zeroed();
            let dest = BeginPaint(h, &mut ps);
            if !dest.is_null() {
                smooth::draw(h, open);
            }
            EndPaint(h, &ps);
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE | WM_CAPTURECHANGED
            if open && slider::active() =>
        {
            slider::handle(bar, h, msg, lp)
        }
        WM_MOUSEMOVE if !open => motion(h, tip),
        WM_LBUTTONDBLCLK if !open => {
            position(bar, false);
            overview::show(bar);
        }
        WM_LBUTTONDOWN if !open => {
            if slider::active() {
                hide_tip(h);
            }
            down(h)
        }
        WM_LBUTTONUP if !open => up(h),
        WM_CAPTURECHANGED if !open => cancel(h),
        watch::READY => {
            watch::receive(bar);
            overview::redraw();
            if IsWindowVisible(tip) != 0 && !slider::active() {
                layout(tip, true);
            }
        }
        WM_TIMER if wp == watch::DEADLINE => {
            watch::deadline(bar);
            overview::redraw();
            if IsWindowVisible(tip) != 0 && !slider::active() {
                layout(tip, true);
            }
        }
        WM_TIMER if wp == redeem::TIMER => redeem::tick(bar),
        redeem::FINISHED => redeem::finish(bar),
        WM_TIMER if wp == 11 => watch::poll(bar),
        update::NOTIFY => update::finish(bar),
        WM_TIMER if wp == update::APPLY => update::finish(bar),
        WM_TIMER if wp == 10 => motion::tick(bar),
        WM_TIMER if wp == 9 => {
            if PET.load(Relaxed)
                && dragon::ANIMATE.load(Relaxed)
                && skin::sequence_len() > 0
                && IsWindowVisible(bar) != 0
            {
                skin::advance();
                smooth::draw(bar, false);
            }
        }
        WM_TIMER if wp == 8 => dragon::idle(bar),
        WM_TIMER if wp == 7 => {
            KillTimer(bar, 7);
            SetTimer(bar, 7, 6 * 60 * 60 * 1000, None);
            update::check(bar, false);
        }
        WM_TIMER if wp == 6 => dragon::tick(bar),
        WM_TIMER if wp == 5 => slider::dismiss(h, tip),
        WM_TIMER if wp == 4 => hover(h, tip),
        TRAY => match lp as u32 {
            WM_LBUTTONUP => toggle(bar),
            WM_RBUTTONUP => menu(bar),
            _ => {}
        },
        n if !open && n != 0 && n == TASKBAR.load(Relaxed) => {
            tray(h, NIM_ADD);
            schedule_restore(h);
        }
        WM_TIMER if wp == 2 => {
            let mut pt = zeroed();
            GetCursorPos(&mut pt);
            dismiss_if_outside(h, tip, pt);
            if NEXT_EXPIRY.get().is_some_and(|t| t <= now())
                && IsWindowVisible(tip) != 0
                && !slider::active()
            {
                layout(tip, true);
            }
        }
        WM_POWERBROADCAST if !open && wp == PBT_APMRESUMEAUTOMATIC as usize => {
            intel::interrupted();
            redeem::disarm();
            schedule_restore(bar);
            SetTimer(bar, RESUME_TIMER, 3000, None);
            return 1;
        }
        WM_POWERBROADCAST
            if !open && matches!(wp as u32, PBT_APMRESUMESUSPEND | PBT_APMRESUMECRITICAL) =>
        {
            schedule_restore(bar);
            return 1;
        }
        WM_WTSSESSION_CHANGE
            if !open
                && matches!(
                    wp as u32,
                    WTS_SESSION_UNLOCK | WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT
                ) =>
        {
            schedule_restore(bar)
        }
        WM_DPICHANGED | WM_DWMCOMPOSITIONCHANGED if !open => schedule_restore(bar),
        WM_SHOWWINDOW if !open && wp != 0 && lp != 0 => {
            schedule_restore(bar);
            return DefWindowProcW(h, msg, wp, lp);
        }
        WM_WINDOWPOSCHANGED if !open => {
            if IsWindowVisible(h) != 0 && GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST == 0
            {
                schedule_restore(h);
            }
            return DefWindowProcW(h, msg, wp, lp);
        }
        WM_TIMER if wp == RESTORE_TIMER => restore_display(bar, tip),
        WM_TIMER if wp == RESUME_TIMER => {
            KillTimer(bar, RESUME_TIMER);
            redeem::tick(bar);
            if DATA
                .lock()
                .unwrap()
                .as_ref()
                .is_none_or(|u| now() - u.updated >= 60 || intel::stale(u))
            {
                refresh(bar);
            }
        }
        WM_TIMER if wp == 1 => refresh(h),
        WM_TIMER if wp == polling::RETRY => {
            KillTimer(bar, polling::RETRY);
            if !open && FAILED.load(Relaxed) && !BUSY.load(Relaxed) {
                refresh(bar);
            }
        }
        WM_TIMER | WM_APP => {
            if msg == WM_TIMER && wp == RESET_TIMER {
                KillTimer(bar, RESET_TIMER);
                if BUSY.load(Relaxed) {
                    SetTimer(bar, RESET_TIMER, 2000, None);
                } else {
                    refresh(bar);
                }
            }
            if msg == WM_APP {
                if lp == polling::DONE {
                    polling::finish(bar);
                }
                // A later token-only reply must not cancel a pending reset retry.
                if lp == 1 {
                    schedule_reset(bar);
                    redeem::tick(bar);
                }
                let alert = DATA.lock().unwrap().as_mut().and_then(intel::take_alert);
                if let Some((pending, title, body)) = alert {
                    if watch::notice::coach(bar, title, body) {
                        pending.shown()
                    }
                }
            }
            overview::redraw();
            if msg == WM_APP && lp == 1 {
                if wp == cheer::Recovery::Full as usize {
                    dragon::celebrate(bar);
                } else if wp == cheer::Recovery::Partial as usize {
                    motion::play(bar, 11);
                    dragon::pulse(bar, 2);
                }
            }
            if !tray(bar, NIM_MODIFY) {
                tray(bar, NIM_ADD);
            }
            smooth::draw(bar, false);
            if IsWindowVisible(tip) != 0 && !slider::active() {
                layout(tip, true);
            }
        }
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE
            if !open && !tip.is_null() =>
        {
            sync_theme();
            tray(h, NIM_MODIFY);
            if msg == WM_DISPLAYCHANGE {
                schedule_restore(h);
                return 0;
            }
            layout(h, false);
            if IsWindowVisible(tip) != 0 {
                layout(tip, true);
            }
        }
        WM_RBUTTONUP => menu(bar),
        WM_COMMAND if !open && wp == 34 && lp == 0 => redeem::settings(bar),
        WM_COMMAND if !open && wp == 35 && lp == 0 => dragon::celebrate(bar),
        WM_LBUTTONUP if open => {
            let mut r = zeroed();
            GetClientRect(h, &mut r);
            let y = (lp >> 16) as i32;
            let x = lp as u16 as i32;
            let dpi = GetDpiForWindow(h) as i32;
            let top = r.bottom - (watch::height() * dpi + 48) / 96;
            if watch::enabled() && y >= top {
                watch::open(
                    y >= r.bottom - 27 * dpi / 96 && x < 100 * dpi / 96,
                    (y - top) * 96 / dpi.max(1),
                );
            } else if y >= top - 28 * dpi / 96 {
                overview::show(bar)
            } else if y > top - 62 * dpi / 96 {
                if x > r.right / 2 || provider::is_antigravity() {
                    usage_page()
                } else {
                    hide_tip(bar);
                    redeem::settings(bar);
                }
            }
        }
        WM_DESTROY if !open => {
            if SESSION_NOTIFICATIONS.swap(false, Relaxed) {
                WTSUnRegisterSessionNotification(h);
            }
            provider::close_companion();
            overview::close();
            tray(h, NIM_DELETE);
            PostQuitMessage(0)
        }
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    0
}
unsafe fn create_pair() -> Option<(HWND, HWND)> {
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let class = provider::window_class();
    let previous = FindWindowW(class, null());
    if !previous.is_null() {
        PostMessageW(previous, WM_APP + 10, 0, 0);
        return None;
    }
    let instance = GetModuleHandleW(null());
    let wc = WNDCLASSW {
        style: CS_DBLCLKS,
        lpfnWndProc: Some(proc),
        hInstance: instance,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: class,
        ..zeroed()
    };
    RegisterClassW(&wc);
    let h = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
        class,
        w!("Quota Edge"),
        WS_POPUP,
        0,
        0,
        38,
        98,
        null_mut(),
        null_mut(),
        instance,
        null(),
    );
    if h.is_null() {
        return None;
    }
    let tip = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
        class,
        w!("Quota Edge Details"),
        WS_POPUP,
        0,
        0,
        1,
        1,
        h,
        null_mut(),
        instance,
        null(),
    );
    if tip.is_null() {
        DestroyWindow(h);
        return None;
    }
    TIP.store(tip, Relaxed);
    layout(h, false);
    ShowWindow(h, SW_SHOWNOACTIVATE);
    Some((h, tip))
}
fn main() {
    provider::init_from_args();
    unsafe {
        sync_theme();
        load();
        intel::init();
        let Some((h, _)) = create_pair() else { return };
        SESSION_NOTIFICATIONS.store(
            WTSRegisterSessionNotification(h, NOTIFY_FOR_THIS_SESSION) != 0,
            Relaxed,
        );
        TASKBAR.store(RegisterWindowMessageW(w!("TaskbarCreated")), Relaxed);
        tray(h, NIM_ADD);
        provider::notify_companion_tray();
        if !provider::is_antigravity() {
            watch::init(h);
            SetTimer(h, 11, 180000, None);
        }
        SetTimer(h, 1, 300000, None);
        dragon::sync(h);
        SetTimer(h, 7, 18000, None);
        SetTimer(h, 3, 60000, None);
        refresh(h);
        let mut m = zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            if redeem::panel_key(&m) {
                continue;
            }
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}
#[cfg(test)]
mod display_tests;
#[test]
#[ignore]
fn hover_windows() {
    unsafe {
        RING.store(false, Relaxed);
        let (bar, tip) = create_pair().unwrap();
        let pos = |h| {
            let r = bounds(h);
            (r.left, r.top, r.right, r.bottom)
        };
        let fixed = pos(bar);
        assert_eq!(IsWindowVisible(tip), 0);
        reveal(bar, tip);
        assert_eq!(fixed, pos(bar));
        let b = bounds(bar);
        let t = bounds(tip);
        assert!(t.right < b.left);
        for x in [b.left + 2, b.left - 2, t.right - 4] {
            dismiss_if_outside(bar, tip, POINT { x, y: b.top + 10 });
            assert_ne!(IsWindowVisible(tip), 0);
        }
        dismiss_if_outside(
            bar,
            tip,
            POINT {
                x: t.left - 20,
                y: b.top,
            },
        );
        assert_eq!(IsWindowVisible(tip), 0);
        assert_eq!(fixed, pos(bar));
        toggle(bar);
        assert_eq!(IsWindowVisible(bar), 0);
        toggle(bar);
        assert_ne!(IsWindowVisible(bar), 0);
        slider::show(bar);
        assert!(slider::active());
        assert!(smooth::draw(tip, true));
        hide_tip(bar);
        for scale in [70, 80, 100, 113, 125, 180] {
            SIZE.store(scale, Relaxed);
            position(bar, false);
            assert!(smooth::draw(bar, false));
            let r = bounds(bar);
            assert_eq!(
                r.right - r.left,
                (38 * scale * GetDpiForWindow(bar) as i32 + 4800) / 9600
            );
        }
        RING.store(true, Relaxed);
        for scale in [70, 100, 121, 180] {
            SIZE.store(scale, Relaxed);
            position(bar, false);
            let b = bounds(bar);
            assert_eq!(b.right - b.left, b.bottom - b.top);
            assert!(smooth::draw(bar, false));
            reveal(bar, tip);
            assert!(bounds(tip).right < b.left);
            hide_tip(bar);
        }
        PET.store(true, Relaxed);
        for scale in [70, 121, 180] {
            SIZE.store(scale, Relaxed);
            position(bar, false);
            assert!(smooth::draw(bar, false));
            reveal(bar, tip);
            assert!(bounds(tip).right < bounds(bar).left);
            hide_tip(bar);
            slider::show(bar);
            assert!(bounds(tip).right < bounds(bar).left);
            hide_tip(bar);
            for k in 0..3 {
                dragon::pulse(bar, k);
                dragon::tick(bar);
            }
        }
        PET.store(false, Relaxed);
        dragon::tick(bar);
        SIZE.store(100, Relaxed);
        DestroyWindow(bar);
    }
}
