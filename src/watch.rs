//! Public reset announcements are advisory. This module never reads account data.
use super::*;
pub(super) mod notice;
use serde_json::Value;
use std::{cell::RefCell, fs, time::Instant};
const URL: &str = "https://gpt-resets.com/api/v1/status";
const SITE: &str = "https://gpt-resets.com/";
const POST: &str = "https://x.com/thsottiaux/status/";
pub const DEADLINE: usize = 12;
pub const READY: u32 = WM_APP + 44;
static RUNNING: AtomicBool = AtomicBool::new(false);
static RESULT: Mutex<Option<Feed>> = Mutex::new(None);
thread_local! {
 static VIEW:RefCell<Feed>=RefCell::new(Feed::default());
 static ON:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
 static START:std::cell::Cell<Option<Instant>>=const{std::cell::Cell::new(None)};
}
#[derive(Default, Clone, Debug, PartialEq)]
enum Event {
    #[default]
    Loading,
    Offline,
    Idle,
    Hint(i64),
    Scheduled(i64, bool),
    Awaiting,
    Recent(i64),
}
#[derive(Default, Clone)]
struct Feed {
    event: Event,
    banked: bool,
    full_pending: bool,
    post: Option<String>,
    checked: i64,
    observed: Option<i64>,
}
// API times are UTC ISO 8601. Reject ambiguous local times.
fn utc(v: &Value) -> Option<i64> {
    let raw = v.as_str()?;
    let stamp = raw
        .strip_suffix('Z')
        .or_else(|| raw.strip_suffix("+00:00"))?;
    let stamp = stamp.split('.').next()?;
    if !stamp.is_ascii() || stamp.len() != 19 || !stamp.starts_with("20") {
        return None;
    }
    let mut parts = stamp.split(['-', 'T', ':']);
    let mut num = || parts.next()?.parse::<u16>().ok();
    let st = SYSTEMTIME {
        wYear: num()?,
        wMonth: num()?,
        wDayOfWeek: 0,
        wDay: num()?,
        wHour: num()?,
        wMinute: num()?,
        wSecond: num()?,
        wMilliseconds: 0,
    };
    let mut ft = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    if unsafe { SystemTimeToFileTime(&st, &mut ft) } == 0 {
        return None;
    }
    Some(
        (((ft.dwHighDateTime as i64) << 32) | ft.dwLowDateTime as i64) / 10_000_000
            - 11_644_473_600,
    )
}
fn parse(raw: &[u8], at: i64) -> Option<Feed> {
    let root: Value = serde_json::from_slice(raw).ok()?;
    let d = &root["data"];
    if !d.is_object() || d.get("scheduled_reset").is_none() && d.get("latest_reset").is_none() {
        return None;
    }
    let checked = utc(&root["meta"]["generated_at"]).unwrap_or(at);
    if checked < at - 1800 || checked > at + 300 {
        return None;
    }
    let make = |item: &Value, event: Event| {
        let post = item["tweet_url"]
            .as_str()
            .or_else(|| item["source"]["url"].as_str())
            .and_then(|u| u.strip_prefix(POST))
            .filter(|id| (1..=20).contains(&id.len()) && id.bytes().all(|c| c.is_ascii_digit()))
            .map(str::to_owned);
        Some(Feed {
            event,
            banked: item["reset_type"] == "banked",
            full_pending: item["reset_type"] == "full"
                && item["status"] == "pending"
                && (item.get("scope").is_none() || item["scope"] == "all")
                && post.is_some(),
            post,
            observed: utc(&item["observed_at"]).or_else(|| utc(&item["announced_at"])),
            checked,
        })
    };
    let s = &d["scheduled_reset"];
    if s.is_object() {
        let event = match utc(&s["scheduled_for"]) {
            Some(t) if t <= at || s["status"] == "awaiting_confirmation" => Event::Awaiting,
            Some(t) => {
                let text = s["text"].as_str().unwrap_or("").to_ascii_lowercase();
                Event::Scheduled(
                    t,
                    text.split_whitespace()
                        .any(|w| matches!(w, "by" | "before" | "until")),
                )
            }
            None => Event::Hint(at + 1800),
        };
        return make(s, event);
    }
    let hint = &d["active_watch"];
    if hint.is_object() {
        let until = utc(&hint["expires_at"]).unwrap_or(at + 1800);
        if until > at {
            return make(hint, Event::Hint(until));
        }
    }
    let last = &d["latest_reset"];
    if let Some(t) = utc(&last["announced_at"]).filter(|t| *t <= at && *t > at - 48 * 3600) {
        return make(last, Event::Recent(t));
    }
    // Ignore the statistical forecast. It is not a scheduled reset.
    Some(Feed {
        event: Event::Idle,
        checked,
        ..Default::default()
    })
}
impl Feed {
    fn full_before(&self, at: i64, weekly: i64) -> Option<(i64, bool)> {
        match self.event(at) {
            Event::Scheduled(t, by) if self.full_pending && !self.banked && t < weekly => {
                Some((t, by))
            }
            _ => None,
        }
    }
    fn event(&self, at: i64) -> Event {
        if self.checked > 0 && at - self.checked > 1800 {
            return Event::Offline;
        }
        match self.event {
            Event::Scheduled(t, _) if t <= at => Event::Awaiting,
            Event::Hint(t) if t <= at => Event::Idle,
            Event::Recent(t) if at - t >= 48 * 3600 => Event::Idle,
            _ => self.event.clone(),
        }
    }
    fn lines(&self) -> (String, String, String) {
        let kind = if self.banked { "发卡" } else { "重置" };
        let source = if self.post.is_some() {
            "Tibo 原帖  ↗"
        } else {
            "查看来源  ↗"
        };
        match self.event(now()) {
            Event::Scheduled(t, by) => (
                format!("{kind}预告 ↗"),
                format!("{}{}", if by { "预计最晚 " } else { "预计 " }, local(t)),
                eta(t),
            ),
            Event::Awaiting => (format!("{kind}预告"), "等待确认".into(), source.into()),
            Event::Hint(_) => (format!("{kind}线索"), "时间待定".into(), source.into()),
            Event::Recent(t) => (format!("上次{kind}记录"), local(t), source.into()),
            Event::Loading => ("额外重置".into(), "正在查询…".into(), String::new()),
            Event::Offline => ("额外重置".into(), "暂时无法获取".into(), "稍后重试".into()),
            Event::Idle => ("额外重置".into(), "暂无新预告".into(), String::new()),
        }
    }
}
pub fn enabled() -> bool {
    ON.get()
}
// Only used on the UI thread, as a conditional spending plan. Never replace
// account timers or use this as evidence that a reset happened.
pub fn full_before(at: i64, weekly: i64) -> Option<(i64, bool)> {
    if !enabled() {
        return None;
    }
    VIEW.with(|v| v.borrow().full_before(at, weekly))
}
pub fn height() -> i32 {
    if !enabled() {
        return 0;
    }
    VIEW.with(|f| match f.borrow().event(now()) {
        Event::Idle | Event::Loading | Event::Offline => 28,
        _ => 50,
    })
}
pub fn init(h: HWND) {
    ON.set(path().join("watch-resets").exists());
    if enabled() {
        poll(h)
    }
}
pub fn toggle(h: HWND) {
    let file = path().join("watch-resets");
    if enabled() {
        let _ = fs::remove_file(file);
        ON.set(false);
        unsafe {
            KillTimer(h, DEADLINE);
            notice::close();
        }
    } else {
        let _ = fs::create_dir_all(path());
        let _ = fs::write(file, "on");
        ON.set(true);
        poll(h);
    }
}
pub fn poll(h: HWND) {
    if !enabled()
        || START.get().is_some_and(|t| t.elapsed().as_secs() < 65)
        || RUNNING.swap(true, Relaxed)
    {
        return;
    }
    START.set(Some(Instant::now()));
    let handle = h as usize;
    thread::spawn(move || {
        let feed = update::get(URL, 128 * 1024)
            .ok()
            .and_then(|b| parse(&b, now()))
            .unwrap_or(Feed {
                event: Event::Offline,
                ..Default::default()
            });
        *RESULT.lock().unwrap() = Some(feed);
        RUNNING.store(false, Relaxed);
        unsafe {
            PostMessageW(handle as HWND, READY, 0, 0);
        }
    });
}
pub unsafe fn receive(h: HWND) {
    if let Some(feed) = RESULT.lock().unwrap().take() {
        if enabled() {
            let state = match feed.event {
                Event::Scheduled(..) => "scheduled",
                Event::Hint(_) => "hint",
                Event::Awaiting => "awaiting",
                Event::Recent(_) => "recent",
                Event::Idle => "idle",
                _ => "offline",
            };
            let _ = fs::write(
                path().join("watch-status.txt"),
                format!("{} {state}", now()),
            );
            // A transient lookup failure must not erase a still-fresh deadline.
            let keep = VIEW.with(|f| {
                matches!(
                    f.borrow().event(now()),
                    Event::Scheduled(..) | Event::Awaiting
                )
            });
            if feed.event == Event::Offline && keep {
                return;
            }
            KillTimer(h, DEADLINE);
            if let Event::Scheduled(t, _) = feed.event {
                let delay = t - now();
                if (1..=1800).contains(&delay) {
                    SetTimer(h, DEADLINE, delay as u32 * 1000 + 100, None);
                }
            }
            let completed = keep && matches!(feed.event, Event::Recent(_));
            notice::observe(h, &feed);
            VIEW.with(|f| *f.borrow_mut() = feed);
            if completed {
                refresh(h)
            }
        }
    }
}
pub unsafe fn deadline(h: HWND) {
    KillTimer(h, DEADLINE);
    if enabled() && VIEW.with(|f| matches!(f.borrow().event(now()), Event::Awaiting)) {
        refresh(h);
        poll(h);
    }
}
pub(super) unsafe fn draw(c: &Canvas, p: &Palette, y: i32) {
    let size = height();
    if size == 0 {
        return;
    }
    let (title, value, extra) = VIEW.with(|v| v.borrow().lines());
    c.rect(14, y, 206, 1, 0, p.line);
    if size == 50 {
        c.text(14, y + 2, 80, 12, 500, p.dim, 0, &title);
        c.text(87, y + 2, 133, 13, 600, p.ink, DT_RIGHT, &value);
    }
    let row = y + size - 26;
    c.text(14, row, 90, 12, 500, p.link, 0, "GPT Resets ↗");
    let right = if size == 50 { extra } else { value };
    c.text(
        99,
        row,
        121,
        12,
        500,
        if right.contains('↗') { p.link } else { p.dim },
        DT_RIGHT,
        &right,
    );
}
pub unsafe fn open(source: bool) {
    let id = VIEW.with(|f| f.borrow().post.clone());
    open_link(id, source)
}
unsafe fn open_link(id: Option<String>, source: bool) {
    let url = if !source {
        id.map(|id| format!("{POST}{id}"))
    } else {
        None
    }
    .unwrap_or_else(|| SITE.into());
    let wide: Vec<u16> = url.encode_utf16().chain(Some(0)).collect();
    ShellExecuteW(
        null_mut(),
        w!("open"),
        wide.as_ptr(),
        null(),
        null(),
        SW_SHOWNORMAL,
    );
}
#[cfg(test)]
pub fn demo(upcoming: bool) {
    ON.set(true);
    VIEW.with(|f| {
        *f.borrow_mut() = Feed {
            event: if upcoming {
                Event::Scheduled(now() + 8100, true)
            } else {
                Event::Recent(now() - 3600)
            },
            checked: now(),
            post: Some("123".into()),
            observed: None,
            banked: false,
            full_pending: upcoming,
        }
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn schedule_rollover() {
        let mut s = json!({"data":{"scheduled_reset":{"scheduled_for":"2026-12-20T00:00:00.000Z","text":"Reset landing tomorrow by 4pm PST.","reset_type":"full","tweet_url":"https://x.com/thsottiaux/status/2134162240869916889","status":"pending"}}});
        let t = 1797724800;
        let f = parse(&serde_json::to_vec(&s).unwrap(), t - 60).unwrap();
        assert_eq!(f.event(t - 10), Event::Scheduled(t, true));
        assert_eq!(f.full_before(t - 10, t + 100), Some((t, true)));
        assert_eq!(f.full_before(t - 10, t), None);
        assert_eq!(f.full_before(t, t + 100), None);
        let mut stale = f.clone();
        stale.checked = t - 2000;
        assert_eq!(stale.full_before(t - 10, t + 100), None);
        for (key, val) in [
            ("status", "cancelled"),
            ("scope", "other"),
            ("reset_type", "banked"),
            ("reset_type", "unknown"),
            ("tweet_url", "https://untrusted.example/1"),
        ] {
            let mut other = s.clone();
            other["data"]["scheduled_reset"][key] = json!(val);
            assert_eq!(
                parse(&serde_json::to_vec(&other).unwrap(), t - 60)
                    .unwrap()
                    .full_before(t - 10, t + 100),
                None
            );
        }
        assert!(f.post.is_some());
        assert_eq!(f.event(t), Event::Awaiting);
        assert_eq!(f.event(t + 2000), Event::Offline);
        s["data"]["scheduled_reset"]["tweet_url"] = json!("https://untrusted.example/1");
        s["data"]["scheduled_reset"]["reset_type"] = json!("banked");
        let f = parse(&serde_json::to_vec(&s).unwrap(), t - 60).unwrap();
        assert!(f.banked && f.post.is_none());
    }
    #[test]
    fn no_prediction_from_stats() {
        let mut s =
            json!({"data":{"scheduled_reset":null,"forecast":{"by":"2026-12-27T00:00:00Z"}}});
        let at = 1797724800;
        let read = |s: &Value| {
            parse(&serde_json::to_vec(s).unwrap(), at)
                .unwrap()
                .event(at)
        };
        assert_eq!(read(&s), Event::Idle);
        s["data"]["active_watch"] = json!({"expires_at":"2026-12-20T00:01:00+00:00"});
        assert_eq!(read(&s), Event::Hint(at + 60));
        s["data"]["active_watch"] = Value::Null;
        s["data"]["latest_reset"] = json!({"announced_at":"2026-12-19T22:00:00.000Z"});
        assert_eq!(read(&s), Event::Recent(at - 7200));
    }
    #[test]
    #[ignore]
    fn live_feed() {
        let body = update::get(URL, 128 * 1024).unwrap();
        let feed = parse(&body, now()).unwrap();
        println!("public event {:?}", feed.lines());
    }
}
// Read on the UI thread, where the announcement feed is owned. A card
// grant or a statistical hint must never suppress a valid redemption window.
pub fn check_before_card(at: i64) -> bool {
    enabled()
        && VIEW.with(|v| {
            let f = v.borrow();
            !f.banked
                && match f.event(at) {
                    Event::Scheduled(t, _) => t - at <= 6 * 3600,
                    Event::Awaiting => true,
                    _ => false,
                }
        })
}
pub fn upcoming(before: i64) -> bool {
    enabled()
        && VIEW.with(|v| {
            let f = v.borrow();
            !f.banked && matches!(f.event(now()),Event::Scheduled(t,_) if t<=before)
        })
}
