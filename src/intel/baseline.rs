//! Frozen quota-only replay of v1.5.2 (50005fd), src/intel/model.rs.
//! The CSV cannot reconstruct historical token replies, so both models run
//! without them. Keep the exact-reset and gap rules of that release here.
use super::super::{wall, Boundary, Sample, DAY};
use std::collections::BTreeMap;

const CONTINUOUS: i64 = 20 * 60;
const HOUR: i64 = 3600;
#[derive(Default)]
struct Day {
    used: i64,
    recovered: i64,
    covered: i64,
    hours: [i64; 24],
}

fn weekday(day: i64) -> usize {
    (day + 4).rem_euclid(7) as usize
}
fn weekend(day: i64) -> bool {
    matches!(weekday(day), 0 | 6)
}

#[derive(Debug)]
pub(super) struct Forecast {
    pub demand: f64,
    pub confidence: &'static str,
    pub warning: bool,
}

pub(super) fn project(samples: &[Sample], last: Sample, end: i64) -> Option<Forecast> {
    let current = wall(last.at);
    let today = current / DAY;
    let horizon = (end - last.at).clamp(0, 7 * DAY);
    let mut days = BTreeMap::<i64, Day>::new();
    let (mut skipped, mut recovered, mut unassigned, mut unplaced) = (0, 0, 0, 0);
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
        if b.boundary == Boundary::Pause || a.reset != b.reset || b.at >= a.reset {
            if b.boundary != Boundary::Pause && recent && gap {
                skipped += 1;
            }
            floor = b.pct;
            continue;
        }
        let delta = floor - b.pct;
        if delta < 0 {
            continue;
        }
        floor = b.pct;
        if day != wall(a.at) / DAY {
            // The interval straddles calendar dates. Preserve the difference
            // separately without inventing a day, hour, device or price.
            unplaced += delta;
            if recent {
                unassigned += delta;
            }
            continue;
        }
        let d = days.entry(day).or_default();
        if gap {
            d.recovered += delta;
            if recent {
                recovered += delta;
            }
        } else {
            d.covered += dt;
            d.hours[(at % DAY / HOUR) as usize] += delta;
        }
        d.used += delta;
    }

    let train = days
        .iter()
        .filter(|(d, v)| **d < today && v.covered >= 6 * HOUR)
        .collect::<Vec<_>>();
    let count = train.len();
    if count < 3 || horizon == 0 {
        return None;
    }
    let mut sum = [0.; 24];
    let mut weight = 0.;
    let mut group = [[0.; 24]; 2];
    let mut weights = [0.; 2];
    let (mut covered, mut known, mut imprecise, mut recent) = (0, 0, unplaced, 0);
    for (&day, d) in train {
        let w = 0.5f64.powf((today - day) as f64 / 14.);
        let g = weekend(day) as usize;
        if today - day <= 7 {
            recent += 1;
        }
        covered += d.covered;
        known += d.used;
        imprecise += d.recovered;
        weight += w;
        weights[g] += w;
        for i in 0..24 {
            // Recovered usage informs the day's total, never a specific hour.
            let v = w * (d.hours[i] as f64 + d.recovered as f64 / 24.);
            sum[i] += v;
            group[g][i] += v;
        }
    }
    let avg = sum.iter().sum::<f64>() / weight;
    if avg < 0.5 || recent == 0 {
        return None;
    }
    let uncertain = imprecise as f64 / (known + unplaced).max(1) as f64;
    let hours = covered / (count as i64 * HOUR);

    let recent_use = days.range(today - 6..).map(|(_, d)| d.used).sum::<i64>() + unassigned;
    let missing_share = (unassigned + recovered) as f64 / recent_use.max(1) as f64;
    let confidence =
        if recent < 2 || uncertain > 0.4 || missing_share > 0.4 || skipped > 1 || hours < 8 {
            "Low"
        } else if count >= 7
            && recent >= 5
            && hours >= 16
            && uncertain <= 0.1
            && recovered == 0
            && skipped == 0
            && unassigned == 0
        {
            "High"
        } else {
            "Medium"
        };

    let mut projected = 0.;
    let mut t = last.at;
    while t < last.at + horizon {
        let w = wall(t);
        let day = w / DAY;
        let bucket = (w % DAY / HOUR) as usize;
        let dt = (HOUR - w % HOUR).min(last.at + horizon - t);
        let g = weekend(day) as usize;
        let rate = (group[g][bucket] + 3. * sum[bucket] / weight) / (weights[g] + 3.);

        projected += (rate * 0.85 + avg * 0.15 / 24.) * dt as f64 / HOUR as f64;
        t += dt;
    }
    Some(Forecast {
        demand: projected,
        confidence,
        warning: projected > last.pct as f64 + 2.,
    })
}

#[test]
fn v152_reference_forecast() {
    // The original learning_and_budget fixture spends 12 points each day.
    // Four short observation days yielded a warning despite low confidence.
    let t = 1_736_942_400;
    let t = t - wall(t) % DAY + HOUR;
    let mut rows = Vec::new();
    for d in 1..=4 {
        let start = t + (d - 5) * DAY;
        for i in 0..=72 {
            rows.push(Sample {
                at: start + i * 300,
                pct: 100 - i / 6,
                reset: start + DAY,
                boundary: Boundary::Normal,
            });
        }
    }
    let last = Sample {
        at: t,
        pct: 10,
        reset: t + 2 * DAY,
        boundary: Boundary::Normal,
    };
    let p = project(&rows, last, last.reset).unwrap();
    assert!((p.demand - 24.).abs() < 0.1);
    assert!(p.warning);
    assert_eq!(p.confidence, "Low");
}
