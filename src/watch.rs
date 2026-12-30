//! Public reset announcements are advisory. This module never reads account data.
use super::*;
pub(super) mod notice;
mod timing;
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
    Promised(i64),
    Scheduled(i64, bool),
    Awaiting,
    Recent(i64),
}
#[derive(Default, Clone)]
struct Feed {
    event: Event,
    previous: Option<(i64, bool, Option<String>)>,
    rollout: Option<i64>,
    last_for_now: bool,
    inferred: bool,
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
fn source_id(item: &Value) -> Option<String> {
    item["tweet_url"]
        .as_str()
        .or_else(|| item["source"]["url"].as_str())
        .and_then(|u| u.strip_prefix(POST))
        .filter(|id| (1..=20).contains(&id.len()) && id.bytes().all(|c| c.is_ascii_digit()))
        .map(str::to_owned)
}

fn acknowledged(item: &Value) -> bool {
    let Some(text) = item["text"].as_str() else {
        return false;
    };
    let mut words = text.split_whitespace().filter(|w| !w.starts_with('@'));
    words
        .next()
        .is_some_and(|s| s.trim_matches(['.', '!']).eq_ignore_ascii_case("ok"))
        && words.next().is_none()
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
    let last = &d["latest_reset"];
    let previous = utc(&last["announced_at"])
        .filter(|t| *t <= at && *t > at - 48 * 3600)
        .map(|t| (t, last["reset_type"] == "banked", source_id(last)));
    let last_post = previous.as_ref().and_then(|(landed, _, _)| {
        let post = timing::Post::read(last, at)?;
        (last["announced"] == true
            && last["scope"] == "all"
            && post.posted.abs_diff(*landed) <= 86400)
            .then_some(post)
    });
    let rollout = last_post
        .as_ref()
        .and_then(timing::Post::rollout)
        .map(|v| v.at);
    let make = |item: &Value, event: Event| {
        let post = source_id(item);
        Some(Feed {
            event,
            previous: previous.clone(),
            rollout,
            last_for_now: last_post.as_ref().is_some_and(timing::Post::last_for_now),
            inferred: false,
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
    let inferred = |item: &Value, time: timing::Timing| {
        let mut feed = make(item, Event::Scheduled(time.at, time.by))?;
        feed.inferred = true;
        feed.full_pending = false;
        Some(feed)
    };
    let current = |item: &Value| {
        let post = timing::Post::read(item, at)?;
        let time = post.schedule()?;
        if time.at <= at
            || previous.as_ref().is_some_and(|(t, _, id)| {
                time.at <= *t || source_id(item) == *id || post.posted < *t
            })
            || rollout == Some(time.at)
        {
            return None;
        }
        Some(time)
    };
    let s = &d["scheduled_reset"];
    if s.is_object()
        && !matches!(
            s["status"].as_str(),
            Some("cancelled" | "canceled" | "completed" | "expired")
        )
    {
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
            None if s["status"] == "awaiting_confirmation" => Event::Awaiting,
            None => {
                if let Some(time) = current(s) {
                    return inferred(s, time);
                }
                if s["status"] == "pending" && s["reset_type"] == "full" && source_id(s).is_some() {
                    Event::Promised(at + 1800)
                } else {
                    Event::Hint(at + 1800)
                }
            }
        };
        return make(s, event);
    }
    let hint = &d["active_watch"];
    let until = utc(&hint["expires_at"]).unwrap_or(at + 1800);
    let active = hint.is_object() && until > at;
    if s.is_null() {
        // Never let an un-timed reply obscure a real deadline.
        if active {
            if let Some(time) = current(hint) {
                return inferred(hint, time);
            }
        }
        if let (Some(post), Some((landed, _, _))) = (&last_post, &previous) {
            if let Some(time) = post.next().filter(|v| v.at > at && v.at > *landed) {
                return inferred(last, time);
            }
        }
        // The tracker sometimes receives the rollout post before it moves it
        // from active_watch into latest_reset. Keep the same clock in both states.
        if active {
            if let Some(post) = timing::Post::read(hint, at)
                .filter(|p| previous.as_ref().is_none_or(|(t, _, _)| p.posted > *t))
            {
                if let Some(t) = post.rollout() {
                    let mut feed = make(hint, Event::Recent(post.posted))?;
                    feed.previous = Some((post.posted, false, feed.post.clone()));
                    feed.rollout = Some(t.at);
                    feed.last_for_now = post.last_for_now();
                    feed.full_pending = false;
                    return Some(feed);
                }
                if post.promised() && post.schedule().is_none() {
                    return make(hint, Event::Promised(until));
                }
            }
        }
    }
    if active {
        // A bare acknowledgement during the rollout is not another reset.
        let same_rollout = rollout.is_some_and(|due| {
            !matches!(hint["reset_type"].as_str(), Some("banked"))
                && acknowledged(hint)
                && utc(&hint["observed_at"])
                    .is_some_and(|t| t <= due && last_post.as_ref().is_some_and(|p| t >= p.posted))
        });
        if !same_rollout {
            return make(hint, Event::Hint(until));
        }
    }
    if let Some((t, _, _)) = previous.as_ref() {
        return make(last, Event::Recent(*t));
    }
    // Ignore the statistical forecast. It is not a scheduled reset.
    Some(Feed {
        event: Event::Idle,
        checked,
        ..Default::default()
    })
}
impl Feed {
    fn height_at(&self, at: i64) -> i32 {
        match self.event(at) {
            Event::Idle | Event::Loading | Event::Offline => 28,
            _ if self.previous.is_some() && self.rollout.is_some() => 116,
            _ if self.previous.is_some() => 72,
            _ => 50,
        }
    }
    fn refresh_at(&self, at: i64) -> Option<i64> {
        let scheduled = match self.event(at) {
            Event::Scheduled(t, _) => Some(t),
            Event::Offline => return None,
            _ => None,
        };
        [scheduled, self.rollout]
            .into_iter()
            .flatten()
            .filter(|t| *t > at)
            .min()
    }
    fn row_link(&self, y: i32, at: i64) -> Option<String> {
        if y < self.height_at(at) - 48 {
            self.previous.as_ref().and_then(|v| v.2.clone())
        } else {
            self.post.clone()
        }
    }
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
            Event::Hint(t) | Event::Promised(t) if t <= at => self
                .previous
                .as_ref()
                .filter(|(stamp, _, _)| at - *stamp < 48 * 3600)
                .map_or(Event::Idle, |(stamp, _, _)| Event::Recent(*stamp)),
            Event::Recent(t) if at - t >= 48 * 3600 => Event::Idle,
            _ => self.event.clone(),
        }
    }
    fn observed_full(&self, observed: Option<i64>) -> Option<i64> {
        let start = self.previous.as_ref()?.0;
        let end = self.rollout?;
        observed.filter(|t| *t >= start && *t <= end)
    }
    fn lines(&self) -> (String, String, String) {
        self.lines_at(now())
    }
    fn lines_at(&self, at: i64) -> (String, String, String) {
        let kind = if self.banked { "发卡" } else { "重置" };
        let source = if self.post.is_some() {
            "Tibo 原帖  ↗"
        } else {
            "查看来源  ↗"
        };
        match self.event(at) {
            Event::Scheduled(t, by) => (
                format!("下次{kind}"),
                format!("{}{}", if by { "最晚 " } else { "预计 " }, local(t)),
                eta(t),
            ),
            Event::Awaiting => (format!("{kind}预告"), "等待确认".into(), source.into()),
            Event::Promised(_) => ("下次重置".into(), "已预告 · 时间待定".into(), source.into()),
            Event::Hint(_) => (format!("{kind}线索"), "未公布时间".into(), source.into()),
            Event::Recent(_) if self.last_for_now => {
                ("原帖说明".into(), "近期最后一轮".into(), source.into())
            }
            Event::Recent(_) => ("下一轮".into(), "尚未公布".into(), source.into()),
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
pub fn post_estimate(at: i64, weekly: i64) -> Option<(i64, bool)> {
    if !enabled() {
        return None;
    }
    VIEW.with(|v| {
        let f = v.borrow();
        match f.event(at) {
            Event::Scheduled(t, by) if f.inferred && !f.banked && t < weekly => Some((t, by)),
            _ => None,
        }
    })
}
pub fn height() -> i32 {
    if !enabled() {
        return 0;
    }
    VIEW.with(|v| v.borrow().height_at(now()))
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
                Event::Promised(_) => "promised",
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
                let old = f.borrow();
                matches!(old.event(now()), Event::Scheduled(..) | Event::Awaiting)
            });
            if feed.event == Event::Offline
                && (keep || VIEW.with(|v| v.borrow().refresh_at(now()).is_some()))
            {
                return;
            }
            KillTimer(h, DEADLINE);
            if let Some(t) = feed.refresh_at(now()) {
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
    if enabled() {
        let at = now();
        let due = VIEW.with(|v| {
            let f = v.borrow();
            matches!(f.event(at), Event::Awaiting)
                || f.rollout.is_some_and(|t| t <= at && at - t < 1800)
        });
        if due {
            refresh(h);
            poll(h);
        }
        // A distinct second reset may follow the current rollout.
        if let Some(t) = VIEW.with(|v| v.borrow().refresh_at(at)) {
            if (1..=1800).contains(&(t - at)) {
                SetTimer(h, DEADLINE, ((t - at) * 1000 + 100) as u32, None);
            }
        }
    }
}
pub(super) unsafe fn draw(c: &Canvas, p: &Palette, y: i32, last_full: Option<i64>) {
    let size = height();
    if size == 0 {
        return;
    }
    let (title, value, extra) = VIEW.with(|v| v.borrow().lines());
    c.rect(14, y, 206, 1, 0, p.line);
    if size >= 72 {
        VIEW.with(|v| {
            let feed = v.borrow();
            if let Some((t, banked, _)) = &feed.previous {
                c.text(
                    14,
                    y + 2,
                    80,
                    12,
                    400,
                    p.dim,
                    0,
                    if feed.rollout.is_some() {
                        "已宣布重置"
                    } else if *banked {
                        "上次发卡"
                    } else {
                        "上次重置"
                    },
                );
                c.text(87, y + 2, 133, 12, 500, p.dim, DT_RIGHT, &local(*t));
                if let Some(due) = feed.rollout {
                    c.text(14, y + 24, 80, 12, 500, p.dim, 0, "最晚同步");
                    c.text(94, y + 24, 126, 12, 600, p.ink, DT_RIGHT, &local(due));
                    let seen = feed.observed_full(last_full);
                    let (text, ink) = match seen {
                        Some(t) => (format!("{} 回满 100%", &local(t)[6..]), p.link),
                        None if due > now() => ("同步中，待确认".into(), p.dim),
                        None => ("暂无回满记录".into(), p.dim),
                    };
                    c.text(14, y + 46, 80, 12, 500, p.dim, 0, "本机观测");
                    c.text(94, y + 46, 126, 12, 600, ink, DT_RIGHT, &text);
                }
            }
        });
    }
    if size >= 50 {
        let line = y + size - 48;
        let inferred = VIEW.with(|v| {
            v.borrow().inferred && matches!(v.borrow().event(now()), Event::Scheduled(..))
        });
        c.text(
            14,
            line,
            85,
            12,
            500,
            p.dim,
            0,
            if inferred {
                "下次重置·推算"
            } else {
                &title
            },
        );
        c.text(99, line, 121, 13, 600, p.ink, DT_RIGHT, &value);
    }
    let row = y + size - 26;
    c.text(14, row, 90, 12, 500, p.link, 0, "GPT Resets ↗");
    let right = if size >= 50 { extra } else { value };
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
pub unsafe fn open(source: bool, row_y: i32) {
    let id = VIEW.with(|f| f.borrow().row_link(row_y, now()));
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
            ..Default::default()
        }
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn clock_on_a_hint_uses_post_date_and_its_own_zone() {
        let t = utc(&json!("2026-12-30T01:45:00Z")).unwrap();
        let end = utc(&json!("2026-12-30T02:00:00Z")).unwrap();
        let read = |text: &str| {
            parse(&serde_json::to_vec(&json!({"data":{
            "scheduled_reset":null,
            "active_watch":{"author":"thsottiaux","reset_type":"full","observed_at":"2026-12-30T01:37:03Z",
                "expires_at":"2026-12-31T01:40:43Z","tweet_url":"https://x.com/thsottiaux/status/2138086935554113935",
                "text":text}
        }})).unwrap(),t).unwrap()
        };
        let current = read("Will be propagated by 6pm PST.");
        assert_eq!(current.rollout, Some(end));
        assert!(!current.inferred);
        assert_eq!(current.full_before(t, end + 86400), None);
        assert_eq!(
            read("Reset at 02:00 UTC").event(t),
            Event::Scheduled(end, false)
        );
        assert_eq!(
            read("Reset by 7 pm PDT").event(t),
            Event::Scheduled(end, true)
        );
        assert_eq!(
            read("Reset tomorrow at 6 pm PST").event(t),
            Event::Scheduled(end + 86400, false)
        );
        assert_eq!(
            read("Reset at 6 PM PST tomorrow").event(t),
            Event::Scheduled(end + 86400, false)
        );
        assert!(matches!(read("OK").event(t), Event::Hint(_)));
        let promise = read("@someone We will reset again tomorrow");
        assert!(matches!(promise.event(t), Event::Promised(_)));
        assert_eq!(promise.lines_at(t).1, "已预告 · 时间待定");
        assert_eq!(promise.refresh_at(t), None);
        assert_eq!(promise.full_before(t, t + 7 * 86400), None);
        assert!(!promise.inferred);
        for msg in [
            "We will not reset",
            "Maybe we will reset",
            "We will reset again tomorrow?",
            "We will reset at 4pm PST.",
        ] {
            assert!(matches!(read(msg).event(t), Event::Hint(_)), "{msg}");
        }
        assert!(matches!(read("Reset at 12pm PST").event(t), Event::Hint(_)));
    }
    #[test]
    fn rollout_is_not_a_second_reset_or_a_watch_expiration() {
        let t = utc(&json!("2026-12-30T01:45:00Z")).unwrap();
        let end = utc(&json!("2026-12-30T02:00:00Z")).unwrap();
        let after = end + 4 * 3600;
        let mut sample = json!({"data":{
            "scheduled_reset":null,
            "latest_reset":{"announced":true,"reset_type":"full","scope":"all",
                "announced_at":"2026-12-30T01:37:03Z",
                "source":{"author":"thsottiaux","url":"https://x.com/thsottiaux/status/2138086935554113935"},
                "text":"OK. We're going, will be propagated by 6pm PST. Last one for a bit."},
            "active_watch":{"author":"thsottiaux","reset_type":"full","observed_at":"2026-12-30T01:40:43Z",
                "expires_at":"2026-12-31T01:40:43Z","tweet_url":"https://x.com/thsottiaux/status/2138087855608275015",
                "text":"@somebody ok"},
            "forecast":{"by":"2027-01-06T06:00:00Z"}
        }});
        let read = |sample: &Value, at| parse(&serde_json::to_vec(sample).unwrap(), at).unwrap();
        let first = read(&sample, t);
        assert_eq!(first.refresh_at(t), Some(end));
        assert_eq!(first.full_before(t, end + 86400), None);
        assert!(!first.inferred);
        let f = read(&sample, after);
        assert_eq!(f.rollout, Some(end));
        assert_eq!(f.height_at(after), 116);
        assert!(f.last_for_now);
        assert_eq!(f.lines_at(after).1, "近期最后一轮");
        assert_eq!(f.observed_full(Some(t)), Some(t));
        assert_eq!(f.observed_full(Some(t - 3600)), None);
        assert_eq!(f.observed_full(Some(end + 1)), None);
        assert_eq!(f.observed_full(None), None);
        assert_eq!(f.refresh_at(after), None);
        assert!(matches!(f.event(after), Event::Recent(_)));
        assert_eq!(f.post.as_deref(), Some("2138086935554113935"));
        assert_eq!(f.row_link(31, after), f.post);
        assert_eq!(f.full_before(after, after + 86400), None);
        let hint = &mut sample["data"]["active_watch"];
        hint["context_text"] = json!("Reset by 9pm PST");
        hint["text"] = json!("Looking into it");
        let f = read(&sample, t);
        assert!(matches!(f.event(t), Event::Hint(_)));
        assert_eq!(f.row_link(31, t).as_deref(), Some("2138086935554113935"));
        assert_eq!(f.row_link(52, t).as_deref(), Some("2138086935554113935"));
        assert_eq!(f.row_link(74, t).as_deref(), Some("2138087855608275015"));
        sample["data"]["active_watch"]["text"] = json!("Next reset by 7:30 pm PST. Thanks!");
        let timed = read(&sample, t);
        assert!(timed.inferred);
        assert_eq!(timed.event(t), Event::Scheduled(end + 5400, true));
        assert_eq!(timed.refresh_at(t), Some(end));
        assert_eq!(timed.refresh_at(end), Some(end + 5400));
        assert!(matches!(read(&sample, after).event(after), Event::Hint(_)));
        for phrase in [
            "No reset at 7pm PST",
            "Reset at 7pm",
            "Reset at 4pm PST",
            "Reset at 7pm PST?",
            "Reset at 7pm PST or 8pm PST",
        ] {
            sample["data"]["active_watch"]["text"] = json!(phrase);
            assert!(matches!(read(&sample, t).event(t), Event::Hint(_)));
        }
        sample["data"]["scheduled_reset"] =
            json!({"status":"pending","scheduled_for":"2026-12-30T05:00:00Z"});
        assert_eq!(
            read(&sample, t).event(t),
            Event::Scheduled(end + 3 * 3600, false)
        );
    }
    #[test]
    #[ignore]
    fn replay_public_feed() {
        let Some(path) = std::env::var_os("QUOTA_PUBLIC_FEED") else {
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        let at = utc(&v["meta"]["generated_at"]).unwrap();
        let f = parse(&bytes, at).unwrap();
        println!("labels={:?}", f.lines_at(at));
        println!(
            "event={:?} announced={:?} rollout={:?} future_schedule={:?}",
            f.event(at),
            f.previous.as_ref().map(|v| local(v.0)),
            f.rollout.map(local),
            f.refresh_at(at).map(local)
        );
    }
    #[test]
    fn original_post_applies_only_to_a_fresh_earlier_budget() {
        let at = now();
        let deadline = at + 3600;
        let mut u = data::parse(json!({"rateLimits":{"primary":{
            "windowDurationMins":10080,"usedPercent":5,"resetsAt":at+6*86400
        }},"rateLimitResetCredits":{"availableCount":0}}))
        .unwrap();
        u.report.budget = 4;
        let old_on = ON.replace(true);
        let old_view = VIEW.replace(Feed {
            event: Event::Scheduled(deadline, true),
            checked: at,
            inferred: true,
            ..Default::default()
        });
        let p = intel::closing_plan(&u, at).unwrap();
        assert!(p.inferred && p.extra && p.by);
        assert_eq!(p.deadline, deadline);
        assert_eq!(p.today + p.reserve, 95);
        assert_eq!(overview::inline(&u), format!("按推算今日可用{}%", p.today));
        assert_eq!(u.report.budget, 4);
        assert!(!check_before_card(at));
        assert!(!upcoming(u.reset));
        assert!(post_estimate(at, deadline).is_none());
        assert!(post_estimate(deadline, u.reset).is_none());
        ON.set(false);
        assert!(intel::closing_plan(&u, at).is_none());
        ON.set(true);
        VIEW.with(|v| v.borrow_mut().banked = true);
        assert!(intel::closing_plan(&u, at).is_none());
        VIEW.with(|v| {
            let mut f = v.borrow_mut();
            f.banked = false;
            f.checked = at - 1801;
        });
        assert!(intel::closing_plan(&u, at).is_none());
        VIEW.set(old_view);
        ON.set(old_on);
    }
    #[test]
    #[ignore]
    fn next_reset_preview() {
        let at = now();
        let last = at - 3 * 3600;
        let next = at + 14 * 3600;
        let old_on = ON.replace(true);
        let old_view = VIEW.replace(Feed {
            event: Event::Scheduled(next, true),
            previous: Some((last, false, None)),
            checked: at,
            inferred: true,
            ..Default::default()
        });
        let mut usage = data::parse(json!({"rateLimits":{"primary":{
            "windowDurationMins":10080,"usedPercent":32,"resetsAt":at+3*86400
        }},"rateLimitResetCredits":{"availableCount":0}}))
        .unwrap();
        usage.report.budget = 18;
        let old_data = DATA.lock().unwrap().replace(usage);
        let old_theme = LIGHT.swap(false, Relaxed);
        assert_eq!(height(), 72);
        assert_eq!(post_estimate(at, at + 3 * 86400), Some((next, true)));
        assert_eq!(full_before(at, at + 3 * 86400), None);
        assert!(!check_before_card(next - 1800));
        assert!(!upcoming(at + 3 * 86400));
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let pixels = smooth::pixels(dc, 2 * TIP_WIDTH, 2 * tip_height(), 192, true);
            assert_eq!(pixels.len(), (4 * TIP_WIDTH * tip_height()) as usize);
            std::fs::write(
                "target/next-reset-demo.bgra",
                pixels
                    .iter()
                    .flat_map(|p| p.to_le_bytes())
                    .collect::<Vec<_>>(),
            )
            .unwrap();
            // A second, synthetic example for the documentation. Do not read
            // the real account history or the live announcement feed here.
            VIEW.set(Feed {
                event: Event::Recent(last),
                previous: Some((last, false, None)),
                checked: at,
                rollout: Some(last + 30 * 60),
                last_for_now: true,
                ..Default::default()
            });
            DATA.lock().unwrap().as_mut().unwrap().report.last_full = Some(last + 11 * 60);
            assert_eq!(height(), 116);
            let example = smooth::pixels(dc, 2 * TIP_WIDTH, 2 * tip_height(), 192, true);
            assert_eq!(example.len(), (4 * TIP_WIDTH * tip_height()) as usize);
            std::fs::write(
                "target/rollout-demo.bgra",
                example
                    .iter()
                    .flat_map(|p| p.to_le_bytes())
                    .collect::<Vec<_>>(),
            )
            .unwrap();
            DeleteDC(dc);
        }
        LIGHT.store(old_theme, Relaxed);
        *DATA.lock().unwrap() = old_data;
        VIEW.set(old_view);
        ON.set(old_on);
    }
    #[test]
    fn post_can_confirm_last_and_announce_next() {
        let at = utc(&json!("2026-12-27T08:00:00Z")).unwrap();
        let due = utc(&json!("2026-12-28T00:00:00Z")).unwrap();
        let sample = json!({"data":{"scheduled_reset":null,"latest_reset":{
            "announced":true,"reset_type":"full","scope":"all",
            "announced_at":"2026-12-27T04:25:00Z",
            "source":{"author":"thsottiaux","url":"https://x.com/thsottiaux/status/2136995950824673692"},
            "text":"Reset complete. Tomorrow there is another one to celebrate the holidays.\nLands by 4pm PST."
        }}});
        let read = |s: &Value, time| parse(&serde_json::to_vec(s).unwrap(), time).unwrap();
        let f = read(&sample, at);
        assert!(f.inferred && f.previous.is_some());
        assert_eq!(f.event(at), Event::Scheduled(due, true));
        assert_eq!(f.full_before(at, due + 86400), None);
        assert_eq!(
            read(&sample, due - 1).event(due - 1),
            Event::Scheduled(due, true)
        );
        assert!(matches!(read(&sample, due).event(due), Event::Recent(_)));
        let mut with_reply = sample.clone();
        with_reply["data"]["active_watch"] =
            json!({"text":"ok","expires_at":"2026-12-28T03:00:00Z"});
        assert_eq!(read(&with_reply, at).event(at), Event::Scheduled(due, true));
        assert_eq!(read(&sample, due - 1).event(due), Event::Awaiting);
        for text in [
            "Reset landing tomorrow by 4pm PST.",
            "No reset landing tomorrow by 4pm PST.",
            "Tomorrow another reset by 4pm",
            "Tomorrow another reset by 14pm PST.",
            "Tomorrow another card by 4pm PST.",
            "Tomorrow another reset by 4pm PST?",
        ] {
            let mut bad = sample.clone();
            bad["data"]["latest_reset"]["text"] = json!(text);
            assert!(!read(&bad, at).inferred);
        }
        let mut override_feed = sample.clone();
        override_feed["data"]["scheduled_reset"] = json!({"scheduled_for":"2026-12-27T23:00:00Z","status":"pending","reset_type":"full","tweet_url":"https://x.com/thsottiaux/status/123"});
        let explicit = read(&override_feed, at);
        assert!(!explicit.inferred && explicit.previous.is_some());
        assert_eq!(explicit.full_before(at, due + 1), Some((due - 3600, false)));
        override_feed["data"]["scheduled_reset"]["status"] = json!("cancelled");
        assert!(matches!(
            read(&override_feed, at).event(at),
            Event::Recent(_)
        ));
        for (k, v) in [
            ("reset_type", "banked"),
            ("scope", "limited"),
            ("source", "missing"),
        ] {
            let mut bad = sample.clone();
            bad["data"]["latest_reset"][k] = json!(v);
            assert!(!read(&bad, at).inferred);
        }
    }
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
                && !f.inferred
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
            !f.banked && !f.inferred && matches!(f.event(now()),Event::Scheduled(t,_) if t<=before)
        })
}
