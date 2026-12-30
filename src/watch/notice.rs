//! Reset notifications stay independent of the hover window and never take focus.
use super::*;
use std::cell::Cell;
use windows_sys::Win32::Foundation::SIZE as Dimensions;

const WIDTH: i32 = 344;
const HEIGHT: i32 = 100;
const TIMEOUT: u32 = 10_000;
thread_local! {
    static WARNING:Cell<bool>=const{Cell::new(false)};
    static ACTIVE:Cell<HWND>=const{Cell::new(null_mut())};
    static COACH:Cell<bool>=const{Cell::new(false)};
    static LINK:RefCell<Option<String>>=const{RefCell::new(None)};
}
pub fn enabled() -> bool {
    !path().join("mute-reset-alerts").exists()
}
pub unsafe fn toggle() {
    let file = path().join("mute-reset-alerts");
    if enabled() {
        let _ = fs::write(file, "1");
        if !WARNING.get() {
            close()
        }
    } else {
        let _ = fs::remove_file(file);
    }
}
pub unsafe fn close() {
    let hwnd = ACTIVE.get();
    if !hwnd.is_null() {
        DestroyWindow(hwnd);
    }
}
pub(crate) unsafe fn close_warning() {
    if WARNING.get() {
        close();
    }
}
fn warning(go: i64) -> Notice {
    Notice {
        key: "auto-card".into(),
        title: "即将自动使用 1 张重置卡".into(),
        body: format!("预计 {} 使用，额度已满则跳过。", &local(go)[6..]),
        link: None,
    }
}
pub(crate) unsafe fn warn(h: HWND, go: i64) -> bool {
    show(h, warning(go))
}
pub(crate) unsafe fn result(h: HWND, title: &str, body: &str) {
    show(
        h,
        Notice {
            key: "coach".into(),
            title: title.into(),
            body: body.into(),
            link: None,
        },
    );
}
pub(crate) unsafe fn coach(h: HWND, title: &str, body: String) -> bool {
    if !ACTIVE.get().is_null() {
        return false;
    }
    show(
        h,
        Notice {
            key: "coach".into(),
            title: title.into(),
            body,
            link: None,
        },
    )
}
struct Notice {
    key: String,
    title: String,
    body: String,
    link: Option<String>,
}
fn message(feed: &Feed, at: i64) -> Option<Notice> {
    let kind = if feed.banked {
        "重置卡发放"
    } else {
        "额度重置"
    };
    let (id, title, body) = match feed.event(at) {
        Event::Scheduled(t, by) => (
            format!("schedule-{t}"),
            if feed.inferred {
                format!("Codex {kind} · 原帖推算")
            } else {
                format!("Codex {kind}预告")
            },
            format!(
                "{}{} · 还剩 {}",
                if by { "最晚 " } else { "预计 " },
                local(t),
                eta(t)
            ),
        ),
        Event::Recent(t) => (
            format!("record-{t}"),
            format!("Codex {kind}消息"),
            match feed.rollout {
                Some(end) if end > at => format!("本轮最晚 {} 同步，到账以余额为准", local(end)),
                Some(end) => format!("本轮同步截止 {} 已过，请核对余额", local(end)),
                None => format!("{} 有新记录，请核对账户额度", local(t)),
            },
        ),
        Event::Promised(_) => (
            format!("promise-{}", feed.observed.unwrap_or(0)),
            "Codex 重置已预告".into(),
            "已宣布将重置额度，具体时间待定。".into(),
        ),
        Event::Hint(_) => (
            format!("hint-{}", feed.observed.unwrap_or(0)),
            format!("Codex {kind}线索"),
            if feed.rollout.is_some() && !feed.banked {
                "后续线索未公布下一次重置时间".into()
            } else {
                "有新的公开消息，时间尚未确定".into()
            },
        ),
        _ => return None,
    };
    // Without a post id use the stable event time, never the poll time.
    let key = match (&feed.post, &feed.event) {
        (Some(p), Event::Scheduled(..)) => format!("post-{p}-{id}"),
        (Some(p), _) => format!("post-{p}"),
        _ => format!("{}-{id}", feed.banked),
    };
    Some(Notice {
        key,
        title,
        body,
        link: feed.post.clone(),
    })
}
// Keep a bounded list across restarts. A failed request is not a baseline.
fn record(file: &std::path::Path, feed: &Feed, at: i64) -> Option<Notice> {
    if matches!(feed.event(at), Event::Offline | Event::Loading) {
        return None;
    }
    let old = fs::read_to_string(file).unwrap_or_default();
    let mut lines = old.lines();
    let since = lines.next().and_then(|s| s.parse::<i64>().ok());
    let mut keys: Vec<_> = lines.take(64).collect();
    let item = message(feed, at);
    if let Some(n) = item.as_ref() {
        if keys.contains(&n.key.as_str())
            || keys.iter().any(|k| {
                k.strip_prefix(n.key.as_str())
                    .is_some_and(|suffix| suffix.starts_with("-schedule-"))
            })
        {
            return None;
        }
        keys.insert(0, n.key.as_str());
        keys.truncate(64);
    } else if since.is_some() {
        return None;
    }
    let saved = format!("{}\n{}", since.unwrap_or(at), keys.join("\n"));
    fs::write(file, saved).ok()?;
    // Suppress old history when the feed falls back after an active watch.
    let start = since?;
    if matches!(feed.event,Event::Recent(t) if t<=start) {
        return None;
    }
    item
}
pub(super) unsafe fn observe(h: HWND, feed: &Feed) {
    let _ = fs::create_dir_all(path());
    if let Some(n) = record(&path().join("watch-seen.txt"), feed, now()) {
        if enabled() {
            show(h, n);
        }
    }
}
fn example() -> Notice {
    Notice {
        key: String::new(),
        title: "重置提醒预览".into(),
        body: "有新的重置消息时，会在这里提醒你。".into(),
        link: None,
    }
}
pub unsafe fn preview(h: HWND) {
    show(h, example());
}
unsafe extern "system" fn proc(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as isize,
        WM_LBUTTONUP => {
            let x = lp as u16 as i32 * 96 / GetDpiForWindow(h).max(1) as i32;
            let y = (lp >> 16) as u16 as i32 * 96 / GetDpiForWindow(h).max(1) as i32;
            if WARNING.get() {
                let bar = GetWindow(TIP.load(Relaxed), GW_OWNER);
                if y >= 61 && x >= 74 && x <= 173 && !bar.is_null() {
                    DestroyWindow(h);
                    redeem::skip(bar);
                } else if x >= WIDTH - 36 && y < 36 {
                    DestroyWindow(h);
                }
                return 0;
            }
            let link = LINK.with(|s| s.borrow().clone());
            let coach = COACH.get();
            DestroyWindow(h);
            if coach {
                if !(x >= WIDTH - 36 && y < 36) {
                    let bar = GetWindow(TIP.load(Relaxed), GW_OWNER);
                    if !bar.is_null() {
                        overview::show(bar)
                    }
                }
                return 0;
            }
            if !(x >= WIDTH - 36 && y < 36) {
                open_link(link, y >= 68 && x < 163);
            }
        }
        WM_TIMER if wp != 1 => return DefWindowProcW(h, msg, wp, lp),
        WM_RBUTTONUP | WM_TIMER | WM_CLOSE => {
            DestroyWindow(h);
        }
        WM_DESTROY => {
            KillTimer(h, 1);
            ACTIVE.set(null_mut());
            WARNING.set(false);
            LINK.with(|s| *s.borrow_mut() = None);
        }
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    0
}
unsafe fn pixels(dc: HDC, dims: Dimensions, dpi: i32, n: &Notice) -> Vec<u32> {
    let p = palette();
    let mut out = smooth::render_pixels(dc, dims.cx, dims.cy, dpi, None, |c| {
        SetBkMode(dc, TRANSPARENT as i32);
        c.rect(0, 0, WIDTH, HEIGHT, 0, p.border);
        c.rect(1, 1, WIDTH - 2, HEIGHT - 2, 20, p.bg);
        c.rect(12, 21, 57, 57, 57, p.chip);
        c.text(80, 10, 232, 15, 700, p.ink, 0, &n.title);
        c.text(WIDTH - 33, 5, 26, 18, 400, p.dim, DT_CENTER, "×");
        c.text(80, 36, 258, 13, 450, p.ink, 0, &n.body);
        c.text(
            80,
            65,
            88,
            12,
            400,
            p.link,
            0,
            if n.key == "auto-card" {
                "跳过本次"
            } else if n.key == "coach" {
                "用量分析 ↗"
            } else {
                "GPT Resets ↗"
            },
        );
        c.text(
            169,
            65,
            160,
            12,
            500,
            p.dim,
            DT_RIGHT,
            if n.key == "auto-card" {
                "关闭提醒仍会执行"
            } else if n.link.is_some() {
                "查看 Tibo 原帖 ↗"
            } else {
                "Quota Edge"
            },
        );
    });
    if out.is_empty() {
        return out;
    }
    let art = include_bytes!("../../art/joy.bin");
    let px = |v: i32| (v * dpi + 48) / 96;
    let (w, h) = (px(64), px(45));
    for y in 0..h {
        for x in 0..w {
            let mut sums = [0u32; 4];
            let mut count = 0;
            for v in y * 204 / h..((y + 1) * 204 / h).max(y * 204 / h + 1) {
                for u in x * 288 / w..((x + 1) * 288 / w).max(x * 288 / w + 1) {
                    let offset = ((v * 288 + u) * 4) as usize;
                    for k in 0..4 {
                        sums[k] += art[offset + k] as u32
                    }
                    count += 1;
                }
            }
            let i = ((px(27) + y) * dims.cx + px(8) + x) as usize;
            out[i] = dragon::over(out[i], u32::from_le_bytes(sums.map(|s| (s / count) as u8)));
        }
    }
    out
}
unsafe fn show(bar: HWND, n: Notice) -> bool {
    let warning = n.key == "auto-card";
    if WARNING.get() && !warning {
        return false;
    }
    close();
    let class = w!("QuotaEdgeResetAlert");
    let instance = GetModuleHandleW(null());
    let wc = WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: instance,
        hCursor: LoadCursorW(null_mut(), IDC_HAND),
        lpszClassName: class,
        ..zeroed()
    };
    RegisterClassW(&wc);
    let b = bounds(bar);
    let area = desktop::work(POINT {
        x: (b.left + b.right) / 2,
        y: (b.top + b.bottom) / 2,
    });
    let dpi = GetDpiForWindow(bar).max(96) as i32;
    let px = |v: i32| (v * dpi + 48) / 96;
    let dims = Dimensions {
        cx: px(WIDTH),
        cy: px(HEIGHT),
    };
    let x = area.right - dims.cx - px(16);
    let mut y = area.bottom - dims.cy - px(16);
    if IsWindowVisible(bar) != 0
        && b.right > x
        && b.bottom > y
        && b.top - dims.cy - px(10) >= area.top
    {
        y = b.top - dims.cy - px(10)
    }
    let h = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        class,
        w!("Quota Edge · 重置提醒"),
        WS_POPUP,
        x,
        y,
        dims.cx,
        dims.cy,
        null_mut(),
        null_mut(),
        instance,
        null(),
    );
    if h.is_null() {
        return false;
    }
    let dc = CreateCompatibleDC(null_mut());
    let image = pixels(dc, dims, dpi, &n);
    let ok = smooth::present(h, dc, dims, &image);
    DeleteDC(dc);
    if !ok || (!warning && SetTimer(h, 1, TIMEOUT, None) == 0) {
        DestroyWindow(h);
        return false;
    }
    LINK.with(|s| *s.borrow_mut() = n.link);
    WARNING.set(warning);
    COACH.set(n.key == "coach");
    ACTIVE.set(h);
    ShowWindow(h, SW_SHOWNOACTIVATE);
    true
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn current_rollout_notice_does_not_promise_a_second_reset() {
        let at = now();
        let f = Feed {
            event: Event::Recent(at - 10),
            rollout: Some(at + 900),
            ..Default::default()
        };
        let n = message(&f, at).unwrap();
        assert!(n.body.contains("本轮最晚") && n.body.contains(&local(at + 900)));
        assert!(message(&f, at + 1000).unwrap().body.contains("已过"));
    }
    #[test]
    fn suppress_history_repeat_and_offline() {
        let at = now();
        fs::create_dir_all(path()).unwrap();
        let file = path().join("seen-test");
        let mut f = Feed {
            event: Event::Offline,
            ..Default::default()
        };
        assert!(record(&file, &f, at).is_none() && !file.exists());
        f.event = Event::Recent(at - 60);
        assert!(record(&file, &f, at).is_none() && file.exists());
        f.event = Event::Scheduled(at + 7200, true);
        f.post = Some("111".into());
        assert!(record(&file, &f, at).is_some());
        assert!(record(&file, &f, at + 180).is_none());
        f.event = Event::Offline;
        assert!(record(&file, &f, at + 181).is_none());
        f.event = Event::Scheduled(at + 7200, true);
        assert!(record(&file, &f, at + 360).is_none());
        f.event = Event::Awaiting;
        assert!(record(&file, &f, at + 7200).is_none());
        f.event = Event::Recent(at + 7200);
        assert!(record(&file, &f, at + 7201).is_none());
        f.post = Some("222".into());
        assert!(record(&file, &f, at + 7201).is_some());
        f.event = Event::Recent(at - 120);
        f.post = None;
        assert!(record(&file, &f, at + 7202).is_none());
        f.event = Event::Hint(at + 9000);
        f.post = Some("333".into());
        assert!(record(&file, &f, at + 7203).is_some());
        f.event = Event::Scheduled(at + 8400, false);
        assert!(record(&file, &f, at + 7204).is_some());
        assert!(record(&file, &f, at + 7205).is_none());
    }
    #[test]
    #[ignore]
    fn popup_window() {
        unsafe {
            let (bar, _) = create_pair().unwrap();
            let fg = GetForegroundWindow();
            let n = message(
                &Feed {
                    event: Event::Scheduled(now() + 8400, true),
                    post: Some("123".into()),
                    ..Default::default()
                },
                now(),
            )
            .unwrap();
            let dc = CreateCompatibleDC(null_mut());
            let mut frames = Vec::new();
            for light in [false, true] {
                LIGHT.store(light, Relaxed);
                let frame = pixels(
                    dc,
                    Dimensions {
                        cx: WIDTH * 2,
                        cy: HEIGHT * 2,
                    },
                    192,
                    &n,
                );
                assert_eq!(frame[0], 0);
                frames.extend(frame.into_iter().flat_map(|i| i.to_le_bytes()));
            }
            fs::write("target/notice.bgra", frames).unwrap();
            LIGHT.store(false, Relaxed);
            let panel = pixels(
                dc,
                Dimensions {
                    cx: WIDTH * 2,
                    cy: HEIGHT * 2,
                },
                192,
                &warning(now() + 60),
            );
            fs::write(
                "target/auto-card.bgra",
                panel
                    .iter()
                    .flat_map(|i| i.to_le_bytes())
                    .collect::<Vec<_>>(),
            )
            .unwrap();
            DeleteDC(dc);
            assert!(show(bar, example()));
            let h = ACTIVE.get();
            assert_ne!(IsWindowVisible(h), 0);
            assert_eq!(GetForegroundWindow(), fg);
            ShowWindow(h, SW_HIDE);
            let started = Instant::now();
            let mut msg: MSG = zeroed();
            while !ACTIVE.get().is_null() && started.elapsed().as_secs() < 13 {
                if PeekMessageW(&mut msg, h, WM_TIMER, WM_TIMER, PM_REMOVE) != 0 {
                    DispatchMessageW(&msg);
                } else {
                    thread::sleep(std::time::Duration::from_millis(20));
                }
            }
            println!("preview lifetime {:?}", started.elapsed());
            assert!(started.elapsed().as_millis() >= 9900);
            assert!(ACTIVE.get().is_null());
            assert!(show(bar, example()));
            let h = ACTIVE.get();
            let scale = GetDpiForWindow(h) as i32;
            SendMessageW(h, WM_LBUTTONUP, 0, ((WIDTH - 15) * scale / 96) as isize);
            assert!(ACTIVE.get().is_null());
            DestroyWindow(bar);
        }
    }
}
