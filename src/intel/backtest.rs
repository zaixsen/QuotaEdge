//! Offline walk-forward diagnostics. Only an explicit CSV is read. No network,
//! token history, account identifier, saved setting, or live alert is involved.
use super::{iso, model, Boundary, Sample, DAY};
use std::collections::BTreeSet;

#[path = "baseline.rs"]
mod baseline;

const HOUR: i64 = 3600;
const JITTER: i64 = 2;

// This is label validation only. Neither model receives a future row, nor is
// its horizon changed to fit a slightly early/late observed endpoint.
fn endpoint(future: &[Sample], end: i64, natural: bool) -> Option<Sample> {
    endpoint_with_gaps(future, end, natural, false)
}
fn endpoint_with_gaps(
    future: &[Sample],
    end: i64,
    natural: bool,
    allow_flat_gaps: bool,
) -> Option<Sample> {
    let first = future[0];
    let i = future.partition_point(|s| s.at < end);
    let last = if natural {
        // Require a bracket around the scheduled rollover. An isolated final
        // balance, a reset card, or the end of the file cannot prove sufficiency.
        let next = future.get(i)?;
        let prev = future[i - 1];
        if next.at - end > 6 * 60
            || next.reset <= end + JITTER
            || next.boundary != Boundary::Normal
            || end - prev.at > 60
        {
            return None;
        }
        i - 1
    } else {
        let idx = if i < future.len() && future[i].at - end <= end - future[i - 1].at {
            i
        } else {
            i - 1
        };
        // Up to half a normal five-minute polling interval.
        if (future[idx].at - end).abs() > 150 || end >= first.reset {
            return None;
        }
        idx
    };
    if last == 0 || first.pct == 0 {
        return None;
    }
    for pair in future[..=last].windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if b.at - a.at > 20 * 60
            || (b.boundary != Boundary::Normal
                && !(allow_flat_gaps && b.boundary == Boundary::Gap && a.pct == b.pct))
            || (b.reset - first.reset).abs() > JITTER
            || b.at >= a.reset
            || b.at >= first.reset
            || b.pct > a.pct
        {
            return None;
        }
    }
    Some(future[last])
}

#[derive(Default)]
struct Errors {
    n: usize,
    days: BTreeSet<String>,
    mae: [f64; 2],
    bias: [f64; 2],
    wins: [usize; 3],
}
impl Errors {
    fn add(&mut self, at: i64, actual: f64, predicted: [f64; 2]) {
        self.days.insert(iso(at));
        self.n += 1;
        let errors = predicted.map(|p| p - actual);
        for (i, e) in errors.iter().enumerate() {
            self.mae[i] += e.abs();
            self.bias[i] += e;
        }
        let diff = errors[0].abs() - errors[1].abs();
        self.wins[if diff.abs() < 1e-8 {
            1
        } else if diff > 0. {
            0
        } else {
            2
        }] += 1;
    }
    fn summary(&self) -> String {
        if self.n == 0 {
            return "n=0".into();
        }
        let n = self.n as f64;
        format!(
            "n={} days={} mae={:.3}/{:.3} bias={:+.3}/{:+.3} W/T/L={}/{}/{}",
            self.n,
            self.days.len(),
            self.mae[0] / n,
            self.mae[1] / n,
            self.bias[0] / n,
            self.bias[1] / n,
            self.wins[0],
            self.wins[1],
            self.wins[2]
        )
    }
}

fn compare(rows: &[Sample], hours: Option<i64>, allow_flat_gaps: bool) {
    let mut all = Errors::default();
    let mut disjoint = Errors::default();
    let mut active = Errors::default();
    let (mut eligible, mut old_n, mut new_n, mut censored) = (0, 0, 0, 0);
    let mut until = 0;
    let mut outcomes = [[0usize; 4]; 2];
    let mut last_reset = 0;
    for (i, &last) in rows.iter().enumerate() {
        // At most one forecast per clock hour. Do not give extra weight to
        // manual refreshes or repeatedly sample the same quiet five minutes.
        if i > 0 && rows[i - 1].at / HOUR == last.at / HOUR {
            continue;
        }
        let end = hours.map_or(last.reset, |h| last.at + h * HOUR);
        if end <= last.at || end - last.at > 7 * DAY {
            continue;
        }
        let Some(final_row) = endpoint_with_gaps(&rows[i..], end, hours.is_none(), allow_flat_gaps)
        else {
            continue;
        };
        let exhausted = final_row.pct == 0;
        if exhausted {
            censored += 1;
            if hours.is_some() {
                continue;
            }
        }
        let start = rows[..=i].partition_point(|s| s.at < last.at - 35 * DAY);
        let history = &rows[start..=i];
        let old = baseline::project(history, last, end);
        let current = if hours.is_none() {
            Some(model::analyze(history, last, None))
        } else {
            None
        };
        let new = match &current {
            Some(r) => r.demand,
            None => model::project_for_test(history, last, end),
        };
        if !exhausted {
            eligible += 1;
            old_n += old.is_some() as usize;
            new_n += new.is_some() as usize;
        }
        let (Some(old), Some(new)) = (old, new) else {
            continue;
        };
        if let Some(r) = current {
            // One paired risk decision per completed cycle, at the first
            // available origin in its final day. Count a zero as exhaustion,
            // never as measured uncapped demand. No card / notification replay.
            if end - last.at <= DAY && end > last_reset + JITTER {
                for (j, flag) in [old.warning, confirmed(history, &r)]
                    .into_iter()
                    .enumerate()
                {
                    let bin = match (flag, exhausted) {
                        (true, true) => 0,
                        (true, false) => 1,
                        (false, true) => 2,
                        (false, false) => 3,
                    };
                    outcomes[j][bin] += 1;
                }
                last_reset = end;
            }
        }
        if exhausted {
            continue;
        }
        let actual = (last.pct - final_row.pct) as f64;
        let pair = [old.demand, new];
        if std::env::var_os("QUOTA_BACKTEST_TRACE").is_some() {
            println!(
                "  {:?} {} observed {:.0} | {:.2} {:.2}",
                hours,
                crate::local(last.at),
                actual,
                pair[0],
                pair[1]
            );
        }
        all.add(last.at, actual, pair);
        if actual > 0. {
            active.add(last.at, actual, pair);
        }
        if last.at >= until {
            disjoint.add(last.at, actual, pair);
            until = final_row.at;
        }
    }
    let label = hours.map_or_else(|| "reset".to_owned(), |h| format!("{h}h"));
    println!(
        "{label} eligible={eligible} old={old_n} new={new_n} censored={censored} paired {}",
        all.summary()
    );
    println!(
        "  disjoint {} | nonzero {}",
        disjoint.summary(),
        active.summary()
    );
    if hours.is_none() {
        println!(
            "risk in final 24h eligible cycles={} TP/FP/FN/TN old={:?} new={:?}",
            outcomes[0].iter().sum::<usize>(),
            outcomes[0],
            outcomes[1]
        );
    }
}

// The installed client requires corroboration over five minutes. Recreate
// that state from contiguous earlier samples, not a future outcome.
fn confirmed(history: &[Sample], r: &super::Report) -> bool {
    if !r.warning {
        return false;
    }
    let current = history.last().unwrap();
    for i in (1..history.len()).rev() {
        let (a, b) = (history[i - 1], history[i]);
        if b.boundary != Boundary::Normal
            || b.at - a.at > 1200
            || b.at >= a.reset
            || a.reset.abs_diff(b.reset) > 2
            || !model::analyze(&history[..i], a, None).warning
        {
            return false;
        }
        if current.at - a.at >= 300 {
            return true;
        }
    }
    false
}

#[test]
#[ignore]
fn compare_history() {
    let Some(path) = std::env::var_os("QUOTA_BACKTEST_FILE") else {
        println!("Set QUOTA_BACKTEST_FILE to a single quota history CSV to enable replay.");
        return;
    };
    let until = std::env::var("QUOTA_BACKTEST_UNTIL")
        .map(|s| s.parse::<i64>().expect("Unix seconds"))
        .unwrap_or(i64::MAX);
    let rows: Vec<_> = std::fs::read_to_string(path)
        .expect("Cannot read input CSV")
        .lines()
        .map(|line| Sample::read(line).expect("Bad CSV record"))
        .filter(|s| s.at <= until)
        .collect();
    assert!(
        rows.windows(2).all(|p| p[0].at < p[1].at),
        "Expected increasing sample times"
    );
    let last = *rows.last().expect("No usable records");
    println!(
        "{} rows from {} to {} cutoff={} tokens=none; old/new in points; W/T/L for new",
        rows.len(),
        iso(rows[0].at),
        iso(last.at),
        last.at
    );
    for h in [1, 3, 6, 12, 24] {
        compare(&rows, Some(h), false);
    }
    compare(&rows, None, false);
    println!(
        "Sensitivity only: include <=20 min interruptions with unchanged balances in same cycle"
    );
    for h in [1, 3, 6, 12, 24] {
        compare(&rows, Some(h), true);
    }
    let prefix = &rows[rows.partition_point(|s| s.at < last.at - 35 * DAY)..];
    let old = baseline::project(prefix, last, last.reset);
    let r = model::analyze(prefix, last, None);
    println!(
        "latest remaining={} reset={} old={:?} new light={:?} normal={:?} heavy={:?} confidence={:?} warning={}",
        last.pct,
        last.reset,
        old.as_ref().map(|v| (v.demand, v.confidence, v.warning)),
        r.light,
        r.demand,
        r.heavy,
        r.confidence,
        confirmed(prefix,&r)
    );
    println!("short UI estimates {:?}", r.next_six);
}

#[test]
fn replay_labels_require_same_cycle_and_full_observation() {
    let mut rows: Vec<_> = (0..=12)
        .map(|n| Sample {
            at: 3600 + n * 300,
            pct: 75 - n,
            reset: 7205 + n % 2,
            boundary: Boundary::Normal,
        })
        .collect();
    assert_eq!(endpoint(&rows, 7200, false).unwrap().pct, 63);
    assert!(endpoint(&rows, 7205, true).is_none());
    rows.push(Sample {
        at: 7500,
        pct: 100,
        reset: 7205 + 7 * DAY,
        boundary: Boundary::Normal,
    });
    assert_eq!(endpoint(&rows, 7205, true).unwrap().pct, 63);
    let saved = rows[5];
    rows[5].reset += HOUR;
    assert!(endpoint(&rows, 7200, false).is_none());
    rows[5] = saved;
    rows[5].pct = 100;
    assert!(endpoint(&rows, 7200, false).is_none());
    rows[5] = saved;
    rows[5].boundary = Boundary::Gap;
    assert!(endpoint(&rows, 7200, false).is_none());
    assert!(endpoint_with_gaps(&rows, 7200, false, true).is_none());
    rows[5].pct = rows[4].pct;
    assert!(endpoint(&rows, 7200, false).is_none());
    assert!(endpoint_with_gaps(&rows, 7200, false, true).is_some());
    rows[5] = saved;
    assert!(endpoint(&rows[..10], 7200, false).is_none());
}
