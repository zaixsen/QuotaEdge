//! Predictions in percentage points of a weekly allowance, never tokens.
//! Refit from the bounded, per-account history so clearing it also resets learning.
use super::*;

type Clock = [f64; 24];
type History<'a> = &'a [(i64, &'a Day)];
#[derive(Default, Debug, Clone)]
pub(super) struct Recent {
    // Last hour and the preceding two hours, from an uninterrupted series.
    seconds: [i64; 2],
    spend: [f64; 2],
    drops: usize,
}
impl Recent {
    pub(super) fn observe(&mut self, now: i64, start: i64, end: i64, delta: i64) {
        if end <= now - 3 * HOUR {
            return;
        }
        if end > now - HOUR && delta > 0 {
            self.drops += 1;
        }
        for (i, (lo, hi)) in [(now - HOUR, now), (now - 3 * HOUR, now - HOUR)]
            .into_iter()
            .enumerate()
        {
            let dt = (end.min(hi) - start.max(lo)).max(0);
            self.seconds[i] += dt;
            self.spend[i] += delta as f64 * dt as f64 / (end - start) as f64;
        }
    }
    fn rate(&self) -> Option<f64> {
        if self.seconds[0] < HOUR / 2 {
            return None;
        }
        let speed = self.spend[0] * HOUR as f64 / self.seconds[0] as f64;
        let prior = self.spend[1] * HOUR as f64 / self.seconds[1].max(HOUR) as f64;
        let blend = 0.3 * (self.seconds[1] as f64 / HOUR as f64).min(1.);
        // A lone step can be rounding or a single long job.
        let sustained = if self.drops >= 2 {
            speed
        } else {
            speed.min(2.)
        };
        Some(sustained * (1. - blend) + prior * blend)
    }
}

fn quality(d: &Day) -> f64 {
    let coverage = (d.covered as f64 / DAY as f64).min(1.);
    let gaps = d.recovered as f64 / d.used.max(1) as f64;
    coverage * (1. - 0.75 * gaps)
}

// Three competing estimates: long-term routine, recent routine and day type.
// Missing hours have no exposure. A recovered delta adjusts volume only, never
// creates fictitious activity in the middle of a quiet night.
fn profiles(history: History, target: i64) -> [Clock; 3] {
    let mut curves = [[0.; 24]; 3];
    let mut seen = [[0.; 24]; 3];
    let mut volume = [0.; 3];
    let mut weight = [0.; 3];
    let mut totals = history.iter().map(|(_, d)| d.used).collect::<Vec<_>>();
    totals.sort_unstable();
    // A partial first day is not enough evidence to clip the only busy day.
    // Wait for a full week's worth of usable examples before winsorizing.
    let cap = if totals.len() >= 7 {
        (totals[totals.len() / 2] as f64 * 2.5).max(8.)
    } else {
        f64::INFINITY
    };
    for &(date, d) in history {
        let age = (target - date) as f64;
        let slow = 0.5f64.powf(age / 14.) * quality(d);
        let affinity = if weekday(date) == weekday(target) {
            3.
        } else if weekend(date) == weekend(target) {
            1.5
        } else {
            0.5
        };
        let weights = [slow, 0.5f64.powf(age / 3.) * quality(d), slow * affinity];
        // Retain a contribution from large days while bounding their leverage.
        let scale = (cap / d.used.max(1) as f64).min(1.);
        for (k, w) in weights.into_iter().enumerate() {
            weight[k] += w;
            volume[k] += w * d.used as f64 * scale;
            for h in 0..24 {
                curves[k][h] += w * d.hours[h] * scale;
                seen[k][h] += w * (d.seconds[h] as f64 / HOUR as f64).min(1.);
            }
        }
    }
    for k in 0..3 {
        for h in 0..24 {
            // Shrink incomplete slots rather than extrapolating a five-minute trace.
            curves[k][h] /= seen[k][h].max(weight[k] * 0.4);
        }
        let raw = curves[k];
        let sum = raw.iter().sum::<f64>();
        if sum > 0. {
            // Missing morning samples must not dilute a well-measured afternoon.
            // Recovered spending can lift the daily total, never shrink it.
            let mult = (volume[k] / weight[k] / sum).max(1.);
            for h in 0..24 {
                curves[k][h] =
                    (0.9 * raw[h] + 0.05 * (raw[(h + 23) % 24] + raw[(h + 1) % 24])) * mult;
            }
        }
    }
    curves
}

#[derive(Debug)]
struct Fit {
    mix: [f64; 3],
    scale: f64,
}
impl Fit {
    fn blend(&self, v: &[Clock; 3], h: usize) -> f64 {
        (v[0][h] * self.mix[0] + v[1][h] * self.mix[1] + v[2][h] * self.mix[2]) * self.scale
    }
}
fn learn(history: History, today: i64) -> Fit {
    // Walk forward over completed days. Never fit a day's forecast to itself.
    // Score only well-observed three-hour blocks without missing device gaps.
    let mut loss = [0.; 3];
    let mut mass = 0.;
    let mut actual = 0.;
    let mut predicted = [0.; 3];
    for i in 3..history.len() {
        let (date, d) = history[i];
        let curves = profiles(&history[..i], date);
        let w = quality(d) * 0.5f64.powf((today - date) as f64 / 7.);
        for lo in (0..24).step_by(3) {
            let block = lo..lo + 3;
            if d.seconds[block.clone()].iter().sum::<i64>() < 3 * HOUR - 600 {
                continue;
            }
            let y = d.hours[block.clone()].iter().sum::<f64>();
            for k in 0..3 {
                let estimate = curves[k][block.clone()].iter().sum::<f64>();
                loss[k] += w * (y - estimate).abs();
                predicted[k] += w * estimate;
            }
            actual += w * y;
            mass += w;
        }
    }
    let mut mix = [0.5, 0.25, 0.25];
    for k in 0..3 {
        mix[k] /= 1. + loss[k] / (mass + 8.);
    }
    let z = mix.iter().sum::<f64>();
    for v in &mut mix {
        *v /= z;
    }
    let expected = (0..3).map(|k| mix[k] * predicted[k]).sum::<f64>();
    // Shrink bias correction while the validation history is short.
    let scale =
        1. + ((actual - expected) / (expected + 20.)).clamp(-0.2, 0.2) * mass / (mass + 16.);
    Fit { mix, scale }
}

// Compare the same remaining hours on observed days. These are usage scenarios,
// not statistical confidence bounds or probabilities of exhausting the quota.
fn range(history: History, day: i64, slots: &Clock, typical: f64) -> (f64, f64) {
    let total = slots.iter().sum::<f64>();
    let mut comparable = Vec::new();
    for &(date, d) in history {
        let observed = (0..24)
            .map(|i| slots[i] * (d.seconds[i] as f64 / HOUR as f64).min(1.))
            .sum::<f64>();
        if observed < total * 0.75 {
            continue;
        }
        let used = (0..24).map(|i| slots[i] * d.hours[i]).sum::<f64>();
        let w = quality(d)
            * 0.5f64.powf((day - date) as f64 / 14.)
            * if weekend(date) == weekend(day) {
                1.5
            } else {
                1.
            };
        comparable.push((used, w));
    }
    let mut light = typical * 0.75;
    let mut heavy = typical * 1.25;
    if comparable.len() >= 3 {
        comparable.sort_by(|a, b| a.0.total_cmp(&b.0));
        let quantile = |q: f64| {
            let mut left = q * comparable.iter().map(|v| v.1).sum::<f64>();
            for &(v, w) in &comparable {
                left -= w;
                if left <= 0. {
                    return v;
                }
            }
            typical
        };
        light = light.min(quantile(0.2));
        heavy = heavy.max(quantile(0.8));
    }
    (light, heavy)
}

#[derive(Default)]
pub(super) struct Projection {
    pub(super) typical: f64,
    pub(super) light: f64,
    pub(super) heavy: f64,
    pub(super) today: f64,
    pub(super) exhaust: Option<i64>,
    pub(super) peak: Option<i64>,
    pub(super) support: f64,
}
pub(super) fn project(
    history: History,
    recent: &Recent,
    last: Sample,
    horizon: i64,
    factor: impl Fn(i64) -> f64,
) -> Option<Projection> {
    if !history.iter().any(|(_, d)| d.used > d.recovered) {
        return None;
    }
    let today = wall(last.at) / DAY;
    let fit = learn(history, today);
    let normal = (0..7).map(&factor).sum::<f64>() / 7.;
    let mut out = Projection::default();
    let mut t = last.at;
    let end = t + horizon;
    let rate = recent.rate();
    let mut support = [0.; 24];
    for (_, d) in history {
        for (h, v) in support.iter_mut().enumerate() {
            *v += (d.seconds[h] as f64 / HOUR as f64).min(1.);
        }
    }
    while t < end {
        let day = wall(t) / DAY;
        let curves = profiles(history, day);
        if day == today {
            out.peak = (0..24)
                .max_by(|&a, &b| curves[0][a].total_cmp(&curves[0][b]))
                .map(|i| i as i64);
        }
        let mut slots = [0.; 24];
        let mut daily = 0.;
        while t < end {
            let w = wall(t);
            if w / DAY != day {
                break;
            }
            let h = (w % DAY / HOUR) as usize;
            let dt = (HOUR - w % HOUR).min(end - t);
            let portion = dt as f64 / HOUR as f64;
            slots[h] += portion;
            out.support += (support[h] / 3.).min(1.) * dt as f64 / horizon as f64;
            let base = fit.blend(&curves, h) * factor(day) / normal;
            // A busy session changes the next few hours, never the whole week.
            let age = (t - last.at) as f64 / HOUR as f64;
            let strength = 0.55 * ((-age).exp() - (-(age + portion)).exp());
            // Only carry a spike into the next slot in proportion to how
            // active this clock hour normally is. A break just before work
            // is weak evidence that an entire work session will be skipped.
            let change = (rate.unwrap_or(base) - base).clamp(-0.4 * base, base + 1.);
            let step = base * portion + strength * change;
            if out.exhaust.is_none()
                && step > 0.
                && last.pct > 0
                && out.typical + step >= last.pct as f64
            {
                out.exhaust =
                    Some(t + ((last.pct as f64 - out.typical) / step * dt as f64).round() as i64);
            }
            out.typical += step;
            daily += step;
            t += dt;
        }
        if day == today {
            out.today = daily;
        }
        let (low, high) = range(history, day, &slots, daily);
        out.light += low;
        out.heavy += high;
    }
    Some(out)
}

#[test]
fn walk_forward_adjusts_to_a_change_in_routine() {
    let days: Vec<_> = (0..14)
        .map(|i| {
            let mut d = Day {
                covered: DAY,
                seconds: [HOUR; 24],
                used: if i < 8 { 8 } else { 20 },
                ..Default::default()
            };
            d.hours[10] = d.used as f64;
            (i, d)
        })
        .collect();
    let hist: Vec<_> = days.iter().map(|(date, d)| (*date, d)).collect();
    let prior = learn(&hist[..3], 3);
    let learned = learn(&hist, 14);
    assert_eq!(prior.mix, [0.5, 0.25, 0.25]);
    assert!(learned.mix[1] / learned.mix[0] > prior.mix[1] / prior.mix[0]);
    assert!(learned.scale > 1. && learned.scale <= 1.2);
    assert!((learned.mix.iter().sum::<f64>() - 1.).abs() < 1e-8);
}
