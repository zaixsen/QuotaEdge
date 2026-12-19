#![windows_subsystem = "windows"]
mod badge;
mod data;
mod desktop;
mod slider;
mod smooth;
use desktop::*;
use windows_sys::Win32::UI::Shell::{NIM_ADD, NIM_DELETE, NIM_MODIFY};
#[test]
#[ignore]
fn render_examples() {
    unsafe {
        // Use invented numbers in preview files. No account data in the public assets.
        let u = Usage {
            pct: 68,
            reset: now() + 2 * 86400 + 3 * 3600 + 12 * 60,
            credits: "0".into(),
            cards: "1 张".into(),
            short: None,
            updated: now(),
        };
        *DATA.lock().unwrap() = Some(u);
        let screen = GetDC(null_mut());
        let dc = CreateCompatibleDC(screen);
        for light in [false, true] {
            LIGHT.store(light, Relaxed);
            for pct in [100, 85, 68, 50, 27, 10, 1, 0] {
                DATA.lock().unwrap().as_mut().unwrap().pct = pct;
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
        System::{LibraryLoader::GetModuleHandleW, Time::*},
        UI::{HiDpi::*, Shell::ShellExecuteW, WindowsAndMessaging::*},
    },
};
static DATA: Mutex<Option<Usage>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);
static FAILED: AtomicBool = AtomicBool::new(false);
use std::sync::atomic::AtomicPtr;
static TIP: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(null_mut());
const TIP_WIDTH: i32 = 234;
fn tip_height() -> i32 {
    if slider::active() {
        return 40;
    }
    if DATA
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|u| u.short.is_some())
    {
        168
    } else {
        146
    }
}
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
    if BUSY.swap(true, Relaxed) {
        return;
    }
    let handle = h as usize;
    thread::spawn(move || {
        let value = data::read().or_else(|| {
            thread::sleep(std::time::Duration::from_secs(2));
            data::read()
        });
        desktop::status(value.is_some());
        FAILED.store(value.is_none(), Relaxed);
        if value.is_some() {
            *DATA.lock().unwrap() = value
        }
        BUSY.store(false, Relaxed);
        unsafe {
            PostMessageW(handle as HWND, WM_APP, 0, 0);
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
    unsafe fn render(&self, open: bool) {
        SetBkMode(self.0, TRANSPARENT as i32);
        let lock = DATA.lock().unwrap();
        let u = lock.as_ref();
        let failed =
            FAILED.load(Relaxed) || u.is_some_and(|a| now() - a.updated > 600 || a.reset <= now());
        let pct = u.map_or(0, |a| a.pct as i32);
        let label = u.map_or("···".into(), |_| format!("{pct}%"));
        let pal = palette();
        let accent = if failed {
            pal.warning
        } else if u.is_none() {
            pal.dim
        } else {
            display_color(pct)
        };
        if !open {
            // The red channel is the text mask. Green marks the rail and blue the fill.
            self.rect(0, 0, 50, 110, 0, 0);
            self.text(
                0,
                -1,
                38,
                if pct == 100 { 12 } else { 14 },
                700,
                0xff0000,
                DT_CENTER,
                if failed { "—" } else { &label },
            );
            self.rect(14, 26, 10, 70, 10, 0x00ff00);
            self.rect(15, 27, 8, 68, 8, 0x00aa00);
            if pct > 0 && !failed {
                let n = (70 * pct + 50) / 100;
                let n = n.max(4);
                self.rect(15, 95 - n.min(68), 8, n.min(68), 8, 0x0000ff);
            }
            return;
        }
        self.rect(0, 0, 300, 214, 0, pal.bg);
        self.rect(
            0,
            0,
            TIP_WIDTH,
            if u.is_some_and(|a| a.short.is_some()) {
                168
            } else {
                146
            },
            22,
            pal.border,
        );
        self.rect(
            1,
            1,
            TIP_WIDTH - 2,
            if u.is_some_and(|a| a.short.is_some()) {
                166
            } else {
                144
            },
            20,
            pal.bg,
        );
        self.rect(14, 16, 7, 7, 7, accent);
        self.text(28, 7, 126, 14, 600, pal.ink, 0, "Codex 周额度");
        self.text(156, 7, 64, 18, 650, accent, DT_RIGHT, &label);
        self.rect(14, 36, 206, 1, 0, pal.line);
        if let Some(a) = u {
            let row = |y, name: &str, v: &str| {
                self.text(14, y, 75, 12, 400, pal.dim, 0, name);
                self.text(89, y, 131, 13, 500, pal.ink, DT_RIGHT, v);
            };
            if failed {
                self.text(14, 40, 206, 12, 500, accent, 0, "数据已过期，右键可刷新");
            } else {
                row(40, "距离重置", &eta(a.reset));
            }
            row(62, "重置时间", &local(a.reset));
            row(84, "积分余额", &a.credits);
            if let Some(v) = a.short {
                row(106, "5 小时剩余", &format!("{v}%"))
            }
            let y = if a.short.is_some() { 133 } else { 111 };
            self.rect(14, y, 206, 1, 0, pal.line);
            self.rect(11, y + 5, 88, 24, 12, pal.chip);
            self.text(
                19,
                y + 5,
                98,
                12,
                500,
                pal.ink,
                0,
                &format!("重置卡   {}", a.cards),
            );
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
                } else if data::executable().is_none() {
                    "请先安装并登录 Codex"
                } else {
                    "请检查 Codex 登录状态和周额度"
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
        layout(tip, true);
        ShowWindow(tip, SW_SHOWNOACTIVATE);
        SetTimer(bar, 2, 240, None);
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
    ShellExecuteW(
        null_mut(),
        w!("open"),
        w!("https://chatgpt.com/codex/settings/usage"),
        null(),
        null(),
        SW_SHOWNORMAL,
    );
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
        WM_LBUTTONDOWN if !open => {
            if slider::active() {
                hide_tip(h);
            }
            down(h)
        }
        WM_LBUTTONUP if !open => up(h),
        WM_CAPTURECHANGED if !open => cancel(h),
        WM_TIMER if wp == 5 => slider::dismiss(h, tip),
        WM_TIMER if wp == 4 => hover(h, tip),
        TRAY => match lp as u32 {
            WM_LBUTTONUP => toggle(bar),
            WM_RBUTTONUP => menu(bar),
            _ => {}
        },
        n if !open && n != 0 && n == TASKBAR.load(Relaxed) => {
            tray(h, NIM_ADD);
        }
        WM_TIMER if wp == 2 => {
            let mut pt = zeroed();
            GetCursorPos(&mut pt);
            dismiss_if_outside(h, tip, pt);
        }
        WM_TIMER if wp == 1 => refresh(h),
        WM_TIMER | WM_APP => {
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
            layout(h, false);
            if IsWindowVisible(tip) != 0 {
                layout(tip, true);
            }
        }
        WM_RBUTTONUP => menu(bar),
        WM_LBUTTONUP if open => {
            let mut r = zeroed();
            GetClientRect(h, &mut r);
            let y = (lp >> 16) as i32;
            let x = lp as u16 as i32;
            if y > r.bottom - 34 * GetDpiForWindow(h) as i32 / 96 && x > r.right / 2 {
                usage_page()
            }
        }
        WM_DESTROY if !open => {
            tray(h, NIM_DELETE);
            PostQuitMessage(0)
        }
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    0
}
unsafe fn create_pair() -> Option<(HWND, HWND)> {
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let class = if cfg!(test) {
        w!("QuotaEdgeTest02")
    } else {
        w!("QuotaEdge1")
    };
    let previous = FindWindowW(class, null());
    if !previous.is_null() {
        PostMessageW(previous, WM_APP + 10, 0, 0);
        return None;
    }
    let instance = GetModuleHandleW(null());
    let wc = WNDCLASSW {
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
    unsafe {
        sync_theme();
        load();
        let Some((h, _)) = create_pair() else { return };
        TASKBAR.store(RegisterWindowMessageW(w!("TaskbarCreated")), Relaxed);
        tray(h, NIM_ADD);
        SetTimer(h, 1, 300000, None);
        SetTimer(h, 3, 60000, None);
        refresh(h);
        let mut m = zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}
#[test]
#[ignore]
fn hover_windows() {
    unsafe {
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
        SIZE.store(100, Relaxed);
        DestroyWindow(bar);
    }
}
