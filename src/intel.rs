//! Local quota trends. Token totals are a separate series, never a conversion factor.
use super::*;
use std::{collections::BTreeMap, fmt::Write, fs, path::PathBuf};
#[cfg(test)]
mod backtest;
mod cards;
mod model;
pub use cards::{plan, Plan};
#[cfg(test)]
mod scenarios;
use model::analyze;
pub use model::{attach_tokens, Confidence};
const DAY: i64 = 86400;
static STORAGE: Mutex<()> = Mutex::new(());
static INTERRUPTED: AtomicBool = AtomicBool::new(false);
pub fn interrupted() {
    INTERRUPTED.store(true, Relaxed);
}
static HISTORY: AtomicBool = AtomicBool::new(true);
static ALERTS: AtomicBool = AtomicBool::new(true);
pub fn history() -> bool {
    HISTORY.load(Relaxed)
}
pub fn alerts() -> bool {
    ALERTS.load(Relaxed)
}
pub fn init() {
    interrupted();
    HISTORY.store(!path().join("no-history").exists(), Relaxed);
    ALERTS.store(!path().join("no-coach").exists(), Relaxed);
}
fn folder() -> PathBuf {
    path().join("usage-local")
}
pub fn toggle(store: bool) {
    let (flag, file) = if store {
        (&HISTORY, "no-history")
    } else {
        (&ALERTS, "no-coach")
    };
    let _guard = STORAGE.lock().unwrap();
    let _ = fs::create_dir_all(path());
    if flag.fetch_xor(true, Relaxed) {
        let _ = fs::write(path().join(file), "off");
    } else {
        if store {
            // Keep an explicit boundary for every account, even across restarts.
            let _ = fs::create_dir_all(folder());
            let _ = fs::write(folder().join("resume"), now().to_string());
        }
        let _ = fs::remove_file(path().join(file));
    }
}
pub fn clear() -> bool {
    let _guard = STORAGE.lock().unwrap();
    let Ok(entries) = fs::read_dir(folder()) else {
        return !folder().exists();
    };
    for f in entries.flatten() {
        let file = f.path();
        let name = file
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if (file.file_name().is_some_and(|n| n == "resume")
            || (name.len() == 16
                && name.bytes().all(|b| b.is_ascii_hexdigit())
                && matches!(
                    file.extension().and_then(|s| s.to_str()),
                    Some("csv" | "tmp" | "alert")
                )))
            && fs::remove_file(file).is_err()
        {
            return false;
        }
    }
    true
}
#[derive(Debug, Default, Clone)]
pub struct Tokens {
    pub daily: BTreeMap<String, u64>,
    pub total: Option<u64>,
    pub streak: Option<u64>,
    pub peak: Option<u64>,
    pub at: i64,
}
impl Tokens {
    pub fn parse(v: serde_json::Value) -> Option<Self> {
        let sum = &v["summary"];
        let mut out = Self {
            total: sum["lifetimeTokens"].as_u64(),
            streak: sum["currentStreakDays"].as_u64(),
            peak: sum["peakDailyTokens"].as_u64(),
            at: now(),
            ..Default::default()
        };
        for b in v["dailyUsageBuckets"].as_array().into_iter().flatten() {
            if let (Some(d), Some(n)) = (b["startDate"].as_str(), b["tokens"].as_u64()) {
                if d.len() == 10 && d.is_ascii() {
                    out.daily.insert(d.to_owned(), n);
                }
            }
        }
        (!out.daily.is_empty() || out.total.is_some() || out.streak.is_some()).then_some(out)
    }
}
pub fn need_tokens(id: Option<u64>) -> bool {
    !DATA.lock().unwrap().as_ref().is_some_and(|u| {
        id.is_some()
            && u.profile == id
            && u.report.tokens.as_ref().is_some_and(|t| now() - t.at < 900)
    })
}
#[derive(Debug, Default, Clone)]
pub struct Report {
    pub tokens: Option<Tokens>,
    pub daily: [Option<i64>; 7],
    pub backfill: [i64; 7],
    pub recovered: i64,
    pub unassigned: i64,
    pub skipped: usize,
    pub confidence: Confidence,
    pub pattern: Option<model::Pattern>,
    observed: model::Observations,
    pub hour: Option<i64>,
    pub minutes: i64,
    // Observed transition in this profile, not an inferred server event.
    pub last_full: Option<i64>,
    pub budget: i64,
    pub days: usize,
    pub demand: Option<f64>,
    pub light: Option<f64>,
    pub heavy: Option<f64>,
    pub next_six: Option<[f64; 3]>,
    // A real warning requires two readings. Model-only reports are also used in offline replay.
    risk_since: Option<i64>,
    pub exhaust: Option<i64>,
    pub peak_hour: Option<i64>,
    pub warning: bool,
    pub saved: bool,
    event: Option<Pending>,
}
impl Report {
    // Repeated refreshes (including a token reweighting of the same reading)
    // cannot turn a single spike into an alert. No persisted account state.
    fn confirm_risk(&mut self, at: i64, prior: Option<i64>) {
        self.risk_since = self.warning.then_some(prior.unwrap_or(at));
        self.warning = self.risk_since.is_some_and(|since| at - since >= 300);
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Boundary {
    Normal,
    Gap,
    Pause,
}
#[derive(Clone, Copy, Debug)]
struct Sample {
    boundary: Boundary,
    at: i64,
    pct: i64,
    reset: i64,
}
impl Sample {
    fn read(line: &str) -> Option<Self> {
        let mut it = line.split(',');
        let s = Self {
            at: it.next()?.parse().ok()?,
            pct: it.next()?.parse().ok()?,
            reset: it.next()?.parse().ok()?,
            boundary: match it.next() {
                Some("break") => Boundary::Pause,
                Some("gap") => Boundary::Gap,
                None => Boundary::Normal,
                _ => return None,
            },
        };
        (s.at > 0 && (0..=100).contains(&s.pct) && s.reset > s.at).then_some(s)
    }
}
pub fn calendar(at: i64) -> SYSTEMTIME {
    unsafe {
        let ticks = (at as u64 + 11644473600) * 10_000_000;
        let f = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut utc: SYSTEMTIME = zeroed();
        let mut result: SYSTEMTIME = zeroed();
        FileTimeToSystemTime(&f, &mut utc);
        SystemTimeToTzSpecificLocalTime(null(), &utc, &mut result);
        result
    }
}
pub fn iso(at: i64) -> String {
    let s = calendar(at);
    format!("{:04}-{:02}-{:02}", s.wYear, s.wMonth, s.wDay)
}
fn wall(at: i64) -> i64 {
    let s = calendar(at);
    let mut f = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    unsafe {
        SystemTimeToFileTime(&s, &mut f);
    }
    (((f.dwHighDateTime as i64) << 32) | f.dwLowDateTime as i64) / 10_000_000 - 11644473600
}
#[derive(Debug, Clone, Copy)]
pub struct ClosingPlan {
    pub today: i64,
    pub reserve: i64,
    pub deadline: i64,
    pub tomorrow: bool,
    pub extra: bool,
    pub inferred: bool,
    pub by: bool,
}
pub fn closing_plan(u: &Usage, at: i64) -> Option<ClosingPlan> {
    if stale(u)
        || !u.has_week
        || u.pct <= 0
        || u.reset <= at
        || redeem::ticket(u, at).is_some()
        || plan(u, at).is_some()
    {
        return None;
    }
    // Only the spending recommendation can fall back to a time inferred
    // from a post. Keep the account deadline and redemption logic intact.
    let official = watch::full_before(at, u.reset);
    let deadline = official.or_else(|| watch::post_estimate(at, u.reset));
    let mut result = closing_at(u, at, deadline)?;
    result.inferred = result.extra && official.is_none();
    Some(result)
}
fn closing_at(u: &Usage, at: i64, extra: Option<(i64, bool)>) -> Option<ClosingPlan> {
    let extra = extra.filter(|&(t, _)| at < t && t < u.reset);
    let (deadline, by) = extra.unwrap_or((u.reset, false));
    let now_local = wall(at);
    let end = wall(deadline);
    let today = now_local / DAY;
    if deadline <= at || end / DAY > today + 1 {
        return None;
    }
    let tomorrow = end / DAY > today;
    let reserve = if tomorrow {
        let seconds = end % DAY;
        model::reserve(&u.report, today, seconds)
            .unwrap_or_else(|| {
                // For early bonus resets, offer the full balance conditionally
                // on having no early work. Don't count sleep as working time.
                if extra.is_some() && seconds <= 8 * 3600 {
                    return 0;
                }
                // For later resets, prorate when there are too few similar mornings.
                (u.pct as f64 * seconds as f64 / (DAY - now_local % DAY + seconds) as f64).round()
                    as i64
            })
            .clamp(0, u.pct)
    } else {
        0
    };
    Some(ClosingPlan {
        today: u.pct - reserve,
        reserve,
        deadline,
        tomorrow,
        extra: extra.is_some(),
        inferred: false,
        by,
    })
}
pub fn advice(u: &Usage) -> String {
    let r = &u.report;
    let at = now();
    let card = u.cards.view(at);
    let gap = u.reset - at;
    if let Some(p) = plan(u, at) {
        return p.guide(at).2;
    }
    if !u.has_week || gap <= 0 {
        return "等待新的周额度数据。".into();
    }
    if gap <= cards::GUARD && r.demand.is_some_and(|n| n < u.pct as f64) && u.pct > 0 {
        return "周额度即将自然恢复。".into();
    }
    if r.warning || u.pct == 0 {
        if super::watch::upcoming(u.reset) {
            return "已有重置预告，用卡前先核对到账情况。".into();
        }
        if card.count.unwrap_or(0) > 0 {
            return "额度可能不够，接近用完时再考虑重置卡。".into();
        }
        return "额度偏紧，建议把大任务分到下一周期。".into();
    }
    if r.demand.is_some() && r.confidence == Confidence::Low {
        return if r.hour.is_some_and(|n| n >= 10) {
            "近一小时用量较大，暂难判断整周是否够用。"
        } else {
            "可比记录有限，暂不判断是否够用。"
        }
        .into();
    }
    if let Some(need) = r.demand {
        let spare = u.pct as f64 - need;
        return if spare < 0. {
            "按平常节奏余量偏紧，留意后续变化。".into()
        } else if r.heavy.is_some_and(|n| n > u.pct as f64) {
            "按平常节奏够用，持续高强度时可能不足。".into()
        } else {
            format!("按平常节奏，周重置前预计还剩约 {:.0}%。", spare)
        };
    }
    if r.hour.is_some_and(|n| n >= 10) {
        return "近一小时消耗较快，留意剩余预算。".into();
    }
    if !history() {
        return "已暂停本机记录，恢复后从当前额度重新计算。".into();
    }
    if u.profile.is_none() {
        return "未获取账户标识，不保存本次用量。".into();
    }
    if !r.saved {
        return "本次记录未能保存，预算仅作参考。".into();
    }
    if r.days < 3 {
        return format!("正在学习 · 已积累 {} / 3 个有效日。", r.days);
    }
    "近期可用样本偏少，暂不预测。".into()
}
pub fn stale(u: &Usage) -> bool {
    FAILED.load(Relaxed) || u.meters(now()).focus().is_none()
}
pub fn state(u: &Usage) -> &'static str {
    if stale(u) {
        return "待刷新";
    }
    if let Some(p) = plan(u, now()) {
        return p.guide(now()).0;
    }
    if !u.has_week || u.reset <= now() {
        return "待刷新";
    }
    if u.pct == 0 {
        return "已用完";
    }
    if u.report.demand.is_some() && u.report.confidence == Confidence::Low {
        return "样本偏少";
    }
    if u.report.warning {
        return "可能不足";
    }
    if let Some(need) = u.report.demand {
        if need > u.pct as f64 {
            return "余量偏紧";
        }
        if u.report.heavy.is_some_and(|n| n > u.pct as f64) {
            return "高强度偏紧";
        }
        if need < u.pct as f64 * 0.72 {
            return "余量充足";
        }
        return "平常够用";
    }
    if u.pct <= 10 && u.reset - now() > DAY {
        return "偏紧";
    }
    if u.report.hour.unwrap_or(0) >= 10 {
        return "消耗较快";
    }
    if history() && u.profile.is_some() && u.report.saved {
        "学习中"
    } else if u.report.pattern.is_some() {
        "参考预算"
    } else {
        "均分预算"
    }
}
pub fn mood(u: &Usage) -> u8 {
    if let Some(n) = u.meters(now()).five {
        if n <= 10 {
            return 2;
        }
        if !u.has_week || u.reset <= now() {
            return if n < 60 { 1 } else { 0 };
        }
    }
    if matches!(plan(u, now()), Some(Plan::Pace { .. })) {
        return if u.pct > 20 { 0 } else { 1 };
    }
    if closing_plan(u, now()).is_some_and(|p| p.today > 0) {
        return if u.pct > 20 { 0 } else { 1 };
    }
    if u.pct == 0 {
        return 2;
    }
    if let Some(need) = u.report.demand {
        if u.report.confidence == Confidence::Low {
            return 1;
        }
        return if u.report.warning {
            2
        } else if need > 0.72 * u.pct as f64 {
            1
        } else {
            0
        };
    }
    if u.pct <= 19 {
        2
    } else if u.pct < 60 || u.report.hour.unwrap_or(0) >= 10 {
        1
    } else {
        0
    }
}
// Only mark an event as seen after the native popup was actually shown.
#[derive(Debug, Clone, Default)]
pub struct Pending {
    key: String,
    file: PathBuf,
    record: String,
}
impl Pending {
    pub fn shown(self) {
        let _guard = STORAGE.lock().unwrap();
        let _ = fs::create_dir_all(folder());
        let _ = fs::write(self.file, self.record);
    }
}
// The public announcement feed is owned by the UI thread. Recheck it, the
// six-hour guard and the current card when taking a background notification.
pub fn take_alert(u: &mut Usage) -> Option<(Pending, &'static str, String)> {
    let pending = u.report.event.take()?;
    if stale(u) || !alerts() {
        return None;
    }
    let (key, title, body) = alert_at(u, now())?;
    if (key.starts_with("risk-") || key.starts_with("fast-"))
        && closing_plan(u, now()).is_some_and(|p| p.today > 0 && p.extra)
    {
        return None;
    }
    (pending.key == key).then_some((pending, title, body))
}
fn alert(u: &Usage) -> Option<(String, &'static str, String)> {
    alert_at(u, u.updated)
}
fn alert_at(u: &Usage, at: i64) -> Option<(String, &'static str, String)> {
    if !u.has_week || u.reset <= at {
        return None;
    }
    let gap = u.reset - at;
    let strategy = plan(u, at);
    if let Some(message) = strategy.and_then(|p| p.notice(u)) {
        return Some(message);
    }
    if gap <= cards::GUARD && u.pct >= 30 {
        return Some((
            format!("reset-{}", u.reset),
            "周额度即将重置",
            format!("还剩 {}% · {} 重置", u.pct, local(u.reset)),
        ));
    }
    // A planned spending window must not trigger a contradictory slow-down alert.
    if strategy.is_some() {
        return None;
    }
    let day = iso(at);
    if u.report.warning && u.report.confidence != Confidence::Low && gap > cards::GUARD {
        return Some((
            format!("risk-{day}"),
            "周额度可能不够用",
            format!("剩余 {}% · 预计需要约 {:.0}%", u.pct, u.report.demand?),
        ));
    }
    if let Some(n) = u.report.hour.filter(|v| *v >= 12 && *v >= u.report.budget) {
        return Some((
            format!("fast-{day}"),
            "用量增长较快",
            format!("最近一小时已观测消耗 {n}% 周额度"),
        ));
    }
    None
}
fn save_samples(file: &std::path::Path, rows: &[Sample]) -> bool {
    let mut s = String::new();
    for a in rows {
        let _ = writeln!(
            s,
            "{},{},{}{}",
            a.at,
            a.pct,
            a.reset,
            match a.boundary {
                Boundary::Pause => ",break",
                Boundary::Gap => ",gap",
                Boundary::Normal => "",
            }
        );
    }
    let temp = file.with_extension("tmp");
    fs::write(&temp, s)
        .and_then(|_| fs::rename(temp, file))
        .is_ok()
}
pub fn update(u: &mut Usage, append: bool) {
    let at = u.updated;
    let mut tokens = u.report.tokens.take();
    let mut gap = append && INTERRUPTED.swap(false, Relaxed);
    let mut prior_risk = None;
    if append {
        if let Some(old) = DATA.lock().unwrap().as_ref() {
            if old.profile != u.profile || u.profile.is_none() {
                gap = true;
            } else {
                if !gap
                    && old.reset.abs_diff(u.reset) <= 2
                    && old.reset > at
                    && (0..=1200).contains(&(at - old.updated))
                {
                    prior_risk = old.report.risk_since;
                }
                tokens = tokens.or_else(|| {
                    old.report
                        .tokens
                        .as_ref()
                        .filter(|t| (0..3600).contains(&(at - t.at)))
                        .cloned()
                });
            }
        }
    }
    if !u.has_week || u.reset <= at {
        u.report = Report {
            tokens,
            ..Default::default()
        };
        if append {
            interrupted();
        }
        return;
    }
    let _guard = STORAGE.lock().unwrap();
    let mut last = Sample {
        boundary: Boundary::Normal,
        at,
        pct: u.pct,
        reset: u.reset,
    };
    let mut rows = Vec::new();
    let mut saved = false;
    if let Some(key) = u.profile.filter(|_| history() && u.reset > at) {
        let file = folder().join(format!("{key:016x}.csv"));
        if let Ok(text) = fs::read_to_string(&file) {
            rows.extend(
                text.lines()
                    .filter_map(Sample::read)
                    .filter(|s| s.at >= at - 35 * DAY && s.at <= at),
            );
        }
        let resume = fs::read_to_string(folder().join("resume"))
            .ok()
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        if rows.last().is_some_and(|s| s.at == at) {
            last.boundary = rows.pop().unwrap().boundary;
        } else if gap && !rows.is_empty() {
            last.boundary = Boundary::Gap;
        }
        if rows.last().is_some_and(|s| s.at < resume) {
            last.boundary = Boundary::Pause;
        }
        // Preserve the first observation even on frequent manual refreshes.
        let unchanged = last.boundary == Boundary::Normal
            && rows
                .last()
                .is_some_and(|s| at - s.at < 60 && s.pct == u.pct && s.reset == u.reset);
        if !unchanged {
            rows.push(last);
        }
        saved = !append
            || unchanged
            || fs::create_dir_all(folder()).is_ok() && save_samples(&file, &rows);
    }
    let mut report = analyze(&rows, last, tokens);
    report.confirm_risk(at, prior_risk);
    report.saved = saved;
    u.report = report;
    // This new sample has not replaced DATA yet. FAILED describes the old
    // observation until publication; the UI checks it again before delivery.
    if !append || !alerts() || u.meters(now()).focus().is_none() {
        return;
    }
    if let (Some(id), Some((key, _, _))) = (u.profile, alert(u)) {
        let file = folder().join(format!("{id:016x}.alert"));
        let prior = fs::read_to_string(&file).unwrap_or_default();
        let mut lines = prior.lines();
        let last = lines
            .next()
            .and_then(|t| t.parse::<i64>().ok())
            .unwrap_or(0);
        let seen = lines.take(20).collect::<Vec<_>>();
        let newly_empty = key.starts_with("card-use")
            && !seen.iter().any(|k| {
                k.starts_with("card-use")
                    && k.rsplit_once('-').map(|v| v.1) == key.rsplit_once('-').map(|v| v.1)
            });
        if seen.contains(&key.as_str()) || (!newly_empty && at - last < 2 * 3600) {
            return;
        }
        let record = format!("{at}\n{key}\n{}", seen.join("\n"));
        u.report.event = Some(Pending { file, record, key });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn point(at: i64, pct: i64, reset: i64) -> Sample {
        Sample {
            at,
            pct,
            reset,
            boundary: Boundary::Normal,
        }
    }
    fn analyze(samples: &[Sample], last: Sample) -> Report {
        model::analyze(samples, last, None)
    }
    #[test]
    fn separate_reset_gap_and_recovery() {
        let t = now() - wall(now()) % DAY + 3600;
        let end = t + DAY;
        let rows = [
            point(t, 87, end),
            point(t + 300, 82, end),
            point(t + 600, 99, end),
            point(t + 900, 76, end + DAY),
            point(t + 4500, 40, end + DAY),
            point(t + 4800, 36, end + DAY),
        ];
        let r = analyze(&rows, rows[5]);
        assert_eq!(r.daily[6], Some(45));
        assert_eq!(r.recovered, 36);
        assert_eq!(r.backfill[6], 36);
        assert_eq!(r.hour, Some(4));
        assert_eq!(r.minutes, 10);
        assert!(r.demand.is_none());
        assert_eq!(analyze(&[rows[0]], rows[0]).daily[6], None);
    }
    #[test]
    fn no_cross_midnight_attribution() {
        let t = now() - wall(now()) % DAY;
        let rows = [point(t - 30, 56, t + DAY), point(t + 30, 51, t + DAY)];
        assert_eq!(analyze(&rows, rows[1]).daily[6], None)
    }
    #[test]
    fn learning_and_budget() {
        let t = now() - wall(now()) % DAY + 3600;
        let mut rows = Vec::new();
        for d in 1..=4 {
            let start = t + (d - 5) * DAY;
            for i in 0..=72 {
                rows.push(point(start + i * 300, 100 - i / 6, start + DAY));
            }
        }
        let r = analyze(&rows, point(t, 10, t + 2 * DAY));
        assert_eq!(r.days, 4);
        // Six hours a day is enough for a rough estimate, not a risk verdict.
        assert_eq!(r.confidence, Confidence::Low);
        assert!(!r.warning);
        assert!(r.exhaust.is_none());
        assert!((r.demand.unwrap() - 24.).abs() < 0.1);
        let safe = analyze(&rows, point(t, 60, t + 2 * DAY));
        assert!(safe.exhaust.is_none() && !safe.warning);
        assert!(safe.budget > 20 && safe.budget <= 30);
        assert_eq!(analyze(&[], point(t, 65, t + 300)).budget, 65);
    }
    #[test]
    fn token_and_quota_separation() {
        let v = serde_json::json!({"summary":{"currentStreakDays":5},"dailyUsageBuckets":[{"startDate":"2026-10-11","tokens":4000000}]});
        let tok = Tokens::parse(v).unwrap();
        assert_eq!(tok.daily.len(), 1);
        assert_eq!(tok.streak, Some(5));
        assert_eq!(tok.total, None);
        assert!(Tokens::parse(serde_json::json!({})).is_none());
    }
    #[test]
    fn separated_files_and_cooldown() {
        let create = |id| Usage {
            pct: 80,
            reset: now() + 3600,
            credits: "".into(),
            cards: Default::default(),
            has_week: true,
            short: None,
            updated: now(),
            profile: Some(id),
            report: Default::default(),
        };
        let mut u = create(72);
        update(&mut u, true);
        assert!(u.report.event.is_some());
        take_alert(&mut u).unwrap().0.shown();
        update(&mut u, true);
        assert!(u.report.event.is_none());
        u.updated += 30;
        update(&mut u, true);
        assert!(u.report.daily[6].is_none());
        u.updated += 31;
        update(&mut u, true);
        assert_eq!(
            u.report.minutes,
            if iso(u.updated) == iso(u.updated - 61) {
                1
            } else {
                0
            }
        );
        let mut other = create(73);
        update(&mut other, true);
        assert!(other.report.event.is_some());
        assert!(other.report.daily[6].is_none());
        // A busy popup must not consume a reminder. Empty quota should break
        // through the previous reminder's cooldown exactly once.
        let mut card = create(75);
        card.reset = card.updated + 7 * DAY;
        card.cards = data::Cards::read(
            &serde_json::json!({"availableCount":1,"credits":[{"status":"available","expiresAt":card.updated+5*DAY}]}),
            card.updated,
        );
        update(&mut card, true);
        assert!(take_alert(&mut card).is_some());
        update(&mut card, true);
        take_alert(&mut card).unwrap().0.shown();
        update(&mut card, true);
        assert!(take_alert(&mut card).is_none());
        card.pct = 0;
        update(&mut card, true);
        let (pending, title, _) = take_alert(&mut card).unwrap();
        assert_eq!(title, "周额度已用完");
        pending.shown();
        update(&mut card, true);
        assert!(take_alert(&mut card).is_none());
        // Load a legacy three-column history as after an in-place upgrade.
        let mut first = create(74);
        let t = now() - wall(now()) % DAY + 4 * 3600;
        first.updated = t;
        first.reset = t + 2 * DAY;
        let csv = folder().join(format!("{:016x}.csv", 74));
        fs::write(&csv, format!("{},93,{}\n", t - 180, first.reset)).unwrap();
        interrupted();
        update(&mut first, true);
        assert_eq!(first.report.recovered, 13);
        assert_eq!(first.report.hour, None);
        // Refresh/restart, then resume recording after an explicit pause.
        first.updated += 300;
        update(&mut first, true);
        assert_eq!(first.report.recovered, 13);
        fs::write(folder().join("resume"), (t + 400).to_string()).unwrap();
        first.updated += 3600;
        first.pct = 51;
        update(&mut first, true);
        assert_eq!(first.report.recovered, 13);
        first.updated += 300;
        first.pct = 48;
        update(&mut first, true);
        assert_eq!(first.report.daily[6], Some(16));
        assert_eq!(first.report.hour, Some(3));
        assert_eq!(first.report.recovered, 13);
        assert!(clear());
        assert!(!csv.exists() && !folder().join("resume").exists());
    }
}
