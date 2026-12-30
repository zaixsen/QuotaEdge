//! All quota measurements come from the account's remaining percentage.
//! Token history only nudges relative day weights, never measured spending.
use super::*;

#[path = "adaptive.rs"]
mod adaptive;

const CONTINUOUS: i64 = 20 * 60;
const HOUR: i64 = 3600;
#[derive(Debug, Default, Clone)]
struct Day {
    used: i64,
    recovered: i64,
    covered: i64,
    hours: [f64; 24],
    seconds: [i64; 24],
}
#[derive(Debug, Default, Clone)]
pub(super) struct Observations {
    days: BTreeMap<i64, Day>,
    unplaced: i64,
    recent: adaptive::Recent,
}
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Confidence {
    #[default]
    Low,
    Medium,
    High,
}
impl Confidence {
    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "低",
            Self::Medium => "中",
            Self::High => "高",
        }
    }
}
fn weekday(day: i64) -> usize {
    (day + 4).rem_euclid(7) as usize
}
// Estimate how much to leave for midnight through tomorrow's reset.
// Never assume that missing intervals are quiet. Use a median so a single
// overnight session doesn't become a standing reservation every morning.
pub(super) fn reserve(r: &Report, today: i64, seconds: i64) -> Option<i64> {
    if seconds == 0 {
        return Some(0);
    }
    let mut past = Vec::new();
    for (_, d) in r.observed.days.range(..today).rev().take(14) {
        let mut seen = 0;
        let mut spent = 0.;
        for i in 0..24 {
            let part = (seconds - i as i64 * HOUR).clamp(0, HOUR);
            if part == 0 {
                break;
            }
            seen += d.seconds[i].min(part);
            spent += d.hours[i] * part as f64 / HOUR as f64;
        }
        if seen * 4 >= seconds * 3 {
            past.push(spent);
        }
    }
    if past.len() < 3 {
        return None;
    }
    past.sort_by(f64::total_cmp);
    Some(past[past.len() / 2].ceil() as i64)
}
fn weekend(day: i64) -> bool {
    matches!(weekday(day), 0 | 6)
}

// Compare like weekdays over four completed weeks. Downweight single-day
// outliers and sparse weekdays. Today's partial bucket must not bias its budget.
#[derive(Debug, Clone)]
pub struct Pattern {
    pub count: usize,
    pub today: f64,
    factors: [f64; 7],
}
impl Pattern {
    fn read(t: &Tokens, at: i64) -> Option<Self> {
        let current = wall(at);
        let today = current / DAY;
        let noon = at - current % DAY + 12 * HOUR;
        let mut values = Vec::new();
        for ago in 1..=28 {
            let date = iso(noon - ago * DAY);
            if let Some(&n) = t.daily.get(&date) {
                values.push((weekday(today - ago), n as f64));
            }
        }
        let count = values.len();
        if count < 14 || values.iter().filter(|(_, v)| *v > 0.).count() < 7 {
            return None;
        }
        let mut positive = values
            .iter()
            .map(|v| v.1)
            .filter(|n| *n > 0.)
            .collect::<Vec<_>>();
        positive.sort_by(f64::total_cmp);
        let cap = positive[(positive.len() - 1) / 2] * 3.;
        let mut sum = [0.; 7];
        let mut counts = [0; 7];
        for (i, n) in values {
            sum[i] += n.min(cap);
            counts[i] += 1;
        }
        let mean = sum.iter().sum::<f64>() / count as f64;
        let mut factors = [1.; 7];
        for i in 0..7 {
            if counts[i] >= 2 {
                // Shrink the weekday's activity towards average. No absolute
                // token-to-quota exchange rate is inferred.
                let rel = sum[i] / (mean * counts[i] as f64);
                factors[i] = 1. + ((rel - 1.) * 0.35).clamp(-0.20, 0.20);
            }
        }
        Some(Self {
            count,
            today: factors[weekday(today)],
            factors,
        })
    }
    pub fn activity(&self) -> &'static str {
        if self.today > 1.05 {
            "通常较忙"
        } else if self.today < 0.95 {
            "通常较闲"
        } else {
            "接近平常"
        }
    }
}

pub(super) fn analyze(samples: &[Sample], last: Sample, tokens: Option<Tokens>) -> Report {
    analyze_until(samples, last, tokens, last.reset)
}
fn analyze_until(samples: &[Sample], last: Sample, tokens: Option<Tokens>, end: i64) -> Report {
    let mut r = Report {
        tokens,
        ..Report::default()
    };
    let today = wall(last.at) / DAY;
    // Rebuild from ordered, adjacent observations only. Remember the lowest
    // remaining value in a cycle so a stale upward correction cannot be
    // counted as a second spend. Official remaining is never overwritten.
    let mut prev: Option<Sample> = None;
    let mut floor = 100;
    for &b in samples {
        if b.at > last.at || b.reset <= b.at || prev.is_some_and(|a| a.at >= b.at) {
            continue;
        }
        let Some(a) = prev.replace(b) else {
            floor = b.pct;
            continue;
        };
        let dt = b.at - a.at;
        let at = wall(b.at);
        let day = at / DAY;
        let recent = day >= today - 6;
        let gap = dt > CONTINUOUS || b.boundary == Boundary::Gap;
        // The server can round the same deadline to adjacent seconds. A real
        // rollover or explicit pause still breaks the series. Even a correction
        // to 100% must not count the same drop twice within the same cycle.
        let reset = a.reset.abs_diff(b.reset) > 2 || b.at >= a.reset;
        if !gap && b.boundary == Boundary::Normal && reset && a.pct < 100 && b.pct == 100 {
            r.last_full = Some(b.at);
        }
        if gap || reset || b.boundary == Boundary::Pause {
            r.observed.recent = Default::default();
        }
        if b.boundary == Boundary::Pause || reset {
            if b.boundary != Boundary::Pause && recent && gap {
                r.skipped += 1;
            }
            floor = b.pct;
            continue;
        }
        let delta = floor - b.pct;
        if delta < 0 {
            continue;
        }
        floor = b.pct;
        let start = wall(a.at);
        if day != start / DAY {
            r.observed.recent = Default::default();
            // The interval straddles calendar dates. Preserve the difference
            // separately without inventing a day, hour, device or price.
            r.observed.unplaced += delta;
            if recent {
                r.unassigned += delta;
            }
            continue;
        }
        let d = r.observed.days.entry(day).or_default();
        if gap {
            d.recovered += delta;
            if recent {
                r.recovered += delta;
            }
        } else {
            d.covered += dt;
            // Split a crossing interval at the actual clock hour. Spending
            // during a gap is never assigned to any particular hour.
            let first = (HOUR - start % HOUR).min(dt);
            for (slot, secs) in [(start, first), (at, dt - first)] {
                let i = (slot % DAY / HOUR) as usize;
                d.seconds[i] += secs;
                d.hours[i] += delta as f64 * secs as f64 / dt as f64;
            }
            r.observed.recent.observe(last.at, a.at, b.at, delta);
            if a.at >= last.at - HOUR {
                *r.hour.get_or_insert(0) += delta;
            }
        }
        d.used += delta;
    }
    for i in 0..7 {
        if let Some(d) = r.observed.days.get(&(today - 6 + i as i64)) {
            r.daily[i] = Some(d.used);
            r.backfill[i] = d.recovered;
        }
    }
    r.minutes = r.observed.days.get(&today).map_or(0, |d| d.covered / 60);
    forecast(&mut r, last, end);
    r
}

// Reapply the forecast when the asynchronous Token reply arrives. It never
// appends a sample, changes an observed total or queues another notification.
pub fn attach_tokens(u: &mut Usage, tokens: Tokens) {
    u.report.tokens = Some(tokens);
    if !u.has_week || u.reset <= u.updated {
        return;
    }
    let prior = u.report.risk_since;
    forecast(
        &mut u.report,
        Sample {
            at: u.updated,
            pct: u.pct,
            reset: u.reset,
            boundary: Boundary::Normal,
        },
        u.reset,
    );
    u.report.confirm_risk(u.updated, prior);
}

#[cfg(test)]
pub(super) fn project_for_test(samples: &[Sample], last: Sample, end: i64) -> Option<f64> {
    analyze_until(samples, last, None, end).demand
}

fn forecast(r: &mut Report, last: Sample, end: i64) {
    r.confidence = Confidence::Low;
    r.peak_hour = None;
    r.demand = None;
    r.light = None;
    r.heavy = None;
    r.next_six = None;
    r.exhaust = None;
    r.warning = false;
    let current = wall(last.at);
    let today = current / DAY;
    let horizon = (end.min(last.reset) - last.at).clamp(0, 7 * DAY);
    let end_day = wall(last.at + (horizon - 1).max(0)) / DAY;
    r.pattern = r.tokens.as_ref().and_then(|t| Pattern::read(t, last.at));
    let factor = |d| r.pattern.as_ref().map_or(1., |p| p.factors[weekday(d)]);
    // With no usable history prorate partial dates instead of assigning
    // half the budget to the five minutes after midnight.
    let mut today_weight = 0.;
    let mut total_weight = 0.;
    let mut t = last.at;
    while t < last.at + horizon {
        let w = wall(t);
        let dt = (HOUR - w % HOUR).min(last.at + horizon - t);
        let part = factor(w / DAY) * dt as f64;
        total_weight += part;
        if w / DAY == today {
            today_weight += part;
        }
        t += dt;
    }
    r.budget = if end_day <= today {
        last.pct
    } else {
        (last.pct as f64 * today_weight / total_weight).round() as i64
    };
    let train = r
        .observed
        .days
        .iter()
        .filter(|(d, v)| **d < today && v.covered >= 6 * HOUR)
        .map(|(&date, d)| (date, d))
        .collect::<Vec<_>>();
    r.days = train.len();
    if r.days < 3 || horizon == 0 {
        return;
    }
    let mut covered = 0;
    let mut known = 0;
    let mut imprecise = r.observed.unplaced;
    let mut recent = 0;
    for &(day, d) in &train {
        recent += (today - day <= 7) as usize;
        covered += d.covered;
        known += d.used;
        imprecise += d.recovered;
    }
    if known == 0 || recent == 0 {
        return;
    }
    let uncertain = imprecise as f64 / (known + r.observed.unplaced).max(1) as f64;
    let hours = covered / (r.days as i64 * HOUR);
    let recent_use = r.daily.iter().flatten().sum::<i64>() + r.unassigned;
    let missing_share = (r.unassigned + r.recovered) as f64 / recent_use.max(1) as f64;
    r.confidence = if recent < 2
        || uncertain > 0.4
        || missing_share > 0.4
        || r.skipped > 1
        || hours < 8
        || (horizon > 2 * DAY && r.days < 7)
    {
        Confidence::Low
    } else if r.days >= 7
        && recent >= 5
        && hours >= 16
        && uncertain <= 0.1
        && r.recovered == 0
        && r.skipped == 0
        && r.unassigned == 0
    {
        Confidence::High
    } else {
        Confidence::Medium
    };
    let Some(p) = adaptive::project(&train, &r.observed.recent, last, horizon, factor) else {
        r.confidence = Confidence::Low;
        return;
    };
    if p.support < 1.0 / 3.0 {
        r.confidence = Confidence::Low;
    }
    if r.confidence == Confidence::Low && horizon > 6 * HOUR {
        // Do not push a poorly supported weekly extrapolation into the UI.
        // Only show the next six hours if those slots have been observed.
        if let Some(near) = adaptive::project(&train, &r.observed.recent, last, 6 * HOUR, factor)
            .filter(|q| q.support >= 1.0 / 3.0)
        {
            r.next_six = Some([near.light, near.typical, near.heavy]);
        }
    } else if r.confidence != Confidence::Low {
        r.peak_hour = p.peak;
        r.exhaust = p.exhaust;
    }
    r.demand = Some(p.typical);
    r.light = Some(p.light);
    r.heavy = Some(p.heavy);
    // Avoid calling a narrow or uncertain miss a likely shortage.
    let margin = 2.0 + 0.15 * (p.heavy - p.light);
    r.warning = last.pct > 0
        && r.confidence != Confidence::Low
        && horizon > cards::GUARD
        && p.typical > last.pct as f64 + margin;
    if p.typical > 0. {
        r.budget = (last.pct as f64 * p.today / p.typical).round() as i64;
    }
}
