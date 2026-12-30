//! Non-modal dashboard. Reuse the native window renderer; no browser runtime.
use super::*;
use std::cell::Cell;
use windows_sys::Win32::Foundation::SIZE as Dimensions;
const W: i32 = 388;
const H: i32 = 486;
#[derive(Debug, Clone, Copy, PartialEq)]
enum Tab {
    Quota,
    Tokens,
    Devices,
}
impl Tab {
    fn at(x: i32) -> Self {
        match x {
            ..=225 => Self::Quota,
            226..=297 => Self::Tokens,
            _ => Self::Devices,
        }
    }
}
thread_local! {
 static WINDOW:Cell<HWND>=const{Cell::new(null_mut())};
 static MODE:Cell<Tab>=const{Cell::new(Tab::Quota)};
}
fn amount(n: Option<u64>) -> String {
    match n {
        None => "—".into(),
        Some(n) if n >= 1000_000_000 => format!("{:.1}B", n as f64 / 1e9),
        Some(n) if n >= 1000_000 => format!("{:.1}M", n as f64 / 1e6),
        Some(n) if n >= 1000 => format!("{:.1}K", n as f64 / 1e3),
        Some(n) => n.to_string(),
    }
}
fn percent(v: Option<i64>) -> String {
    v.map_or("—".into(), |n| format!("{n}%"))
}
// Fit the narrow hover row and the 112 px dashboard column.
fn compact_lead(m: u32) -> String {
    match (m / 60, m % 60) {
        (0, n) => format!("{n}分"),
        (h, 0) => format!("{h}小时"),
        (h, n) => format!("{h}时{n}分"),
    }
}
pub fn inline(u: &Usage) -> String {
    if intel::stale(u) {
        return if polling::queued() {
            "已排队刷新"
        } else if BUSY.load(Relaxed) {
            "正在刷新…"
        } else {
            "等待自动重试"
        }
        .into();
    }
    if redeem::ticket(u, now()).is_some()
        && !matches!(intel::plan(u, now()), Some(intel::Plan::Pace { .. }))
    {
        return format!("提前{}用卡", compact_lead(u.cards.prefs.minutes));
    }
    if u.meters(now()).week.is_none() {
        return "仅 5 小时额度".into();
    }
    if let Some(p) = intel::plan(u, now()) {
        return p.inline();
    }
    if let Some(p) = intel::closing_plan(u, now()) {
        let prefix = if p.inferred {
            "按推算"
        } else if p.extra {
            "按预告"
        } else {
            ""
        };
        return format!("{prefix}今日可用{}%", p.today);
    }
    format!("{} · 今日{}%", intel::state(u), u.report.budget)
}
fn demand_label(n: f64) -> String {
    if n > 0. && n < 1. {
        "<1%".into()
    } else if n > 999. {
        ">999%".into()
    } else {
        format!("{n:.0}%")
    }
}
unsafe fn paint(c: &Canvas, u: Option<&Usage>, tab: Tab) {
    let token = tab == Tab::Tokens;
    SetBkMode(c.0, TRANSPARENT as i32);
    let p = palette();
    let light = LIGHT.load(Relaxed);
    let mint = if light { 0x007666 } else { 0x5fe6c3 };
    let blue = if light { 0x4f59b5 } else { 0xadaaff };
    let fill = if light { 0xf0f4f9 } else { 0x1e2633 };
    let text = |x, y, w, size, bold, col, align, label: &str| {
        c.text(
            x,
            y,
            w,
            size,
            if bold { 650 } else { 400 },
            col,
            align,
            label,
        )
    };
    c.rect(0, 0, W, H, 0, p.border);
    c.rect(1, 1, W - 2, H - 2, 20, p.bg);
    text(19, 13, 130, 17, true, p.ink, 0, "用量分析");
    text(340, 12, 38, 20, false, p.dim, DT_CENTER, "×");
    let Some(u) = u else {
        text(
            20,
            192,
            W - 40,
            14,
            false,
            p.dim,
            DT_CENTER,
            if FAILED.load(Relaxed) {
                polling::hint()
            } else {
                "正在读取额度…"
            },
        );
        text(20, 234, W - 40, 13, true, p.link, DT_CENTER, "点击这里刷新");
        return;
    };
    let r = &u.report;
    let stale = intel::stale(u);
    let at = now();
    let meters = u.display_meters(at);
    let cached = stale && meters.focus().is_some();
    let only_short = !stale && meters.week.is_none();
    let automatic = (!stale).then(|| redeem::ticket(u, at)).flatten();
    let plan = if stale || only_short {
        None
    } else {
        intel::plan(u, at)
    };
    let low = r.confidence == intel::Confidence::Low;
    let closing = intel::closing_plan(u, at);
    let weekly =
        !stale && !only_short && automatic.is_none() && plan.is_none() && closing.is_none();
    let warning = weekly && r.warning && !low;
    let color = if stale {
        p.dim
    } else if warning || (weekly && u.pct == 0) {
        p.warning
    } else if weekly && (low || r.heavy.or(r.demand).is_some_and(|n| n > u.pct as f64)) {
        p.link
    } else {
        mint
    };
    text(
        132,
        13,
        199,
        12,
        false,
        p.dim,
        DT_RIGHT,
        &format!(
            "{} {}",
            local(u.updated),
            if stale { "上次成功" } else { "更新" }
        ),
    );
    c.rect(18, 50, 352, 122, 18, fill);
    for (x, title, pct, win) in [
        (49, "5 小时剩余", meters.five, u.short),
        (223, "本周剩余", meters.week, u.week()),
    ] {
        c.dial(x, 81, 46, pct);
        text(x + 32, 57, 112, 13, true, p.ink, 0, title);
        let status = if cached && pct.is_some() {
            "上次读数 · 待更新".into()
        } else if stale && win.is_some() {
            "等待刷新".into()
        } else {
            gauges::reset_label(win, at)
        };
        let stamp = if !stale && win.is_some_and(|w| w.current(at) && w.reset.is_some()) {
            format!("{status} 重置")
        } else {
            status
        };
        text(x + 32, 79, 112, 11, false, p.dim, 0, &stamp);
    }
    c.rect(194, 62, 1, 38, 0, p.line);
    if only_short {
        let eta_text = u
            .short
            .and_then(|v| v.reset)
            .map_or("重置时间未知".into(), |t| {
                format!("{} 后重置", eta(t))
            });
        text(
            29,
            119,
            330,
            13,
            true,
            p.ink,
            DT_CENTER,
            &format!("5 小时额度  ·  {eta_text}"),
        );
    } else {
        for (i, (label, value)) in [
            (
                if r.backfill[6] > 0 {
                    "今日含补记"
                } else {
                    "今日已观测"
                },
                percent(r.daily[6]),
            ),
            ("近一小时", percent(r.hour)),
            match plan {
                _ if closing.is_some() => {
                    let c = closing.unwrap();
                    (
                        if c.inferred {
                            "按推算今日可用"
                        } else if c.extra {
                            "按预告今日可用"
                        } else {
                            "今日还可用"
                        },
                        format!("{}%", c.today),
                    )
                }
                Some(intel::Plan::Pace { next_day, .. }) => {
                    ("未来 24h 目标", format!("{next_day}%"))
                }
                _ if automatic.is_some() => (
                    "临期自动用卡",
                    format!("提前{}", compact_lead(u.cards.prefs.minutes)),
                ),
                Some(intel::Plan::Prepare(_)) => ("用卡前剩余", format!("{}%", u.pct)),
                Some(intel::Plan::Redeem(_)) => ("下一步", "手动用卡".into()),
                Some(intel::Plan::Hold { .. }) => ("下一步", "等周重置".into()),
                Some(intel::Plan::Verify) => ("下一步", "核对额度".into()),
                None => (
                    "今日剩余预算",
                    if stale {
                        "—".into()
                    } else {
                        format!("约 {}%", r.budget)
                    },
                ),
            },
        ]
        .iter()
        .enumerate()
        {
            let x = 26 + 112 * i as i32;
            if i != 0 {
                c.rect(x, 110, 1, 43, 0, p.line)
            }
            text(x, 102, 112, 12, false, p.dim, DT_CENTER, label);
            text(
                x,
                128,
                112,
                17,
                true,
                if i == 2 { color } else { p.ink },
                DT_CENTER,
                value,
            );
        }
    }
    text(
        20,
        182,
        128,
        14,
        true,
        p.ink,
        0,
        if tab == Tab::Devices {
            "近 7 天补记"
        } else {
            "近 7 天趋势"
        },
    );
    c.rect(152, 180, 218, 28, 12, fill);
    for (i, title) in ["周额度", "Token", "多设备"].iter().enumerate() {
        let x = 153 + i as i32 * 72;
        let active = Tab::at(x + 36) == tab;
        if active {
            c.rect(x + 1, 182, 70, 24, 10, p.track);
        }
        text(
            x,
            182,
            72,
            12,
            true,
            if active { p.ink } else { p.dim },
            DT_CENTER,
            title,
        );
    }
    if only_short && !token {
        text(20, 249, 348, 14, true, p.ink, DT_CENTER, "暂无周额度数据");
        text(
            20,
            277,
            348,
            12,
            false,
            p.dim,
            DT_CENTER,
            "5 小时用量单独显示，不计入周统计。",
        );
    } else if tab == Tab::Devices {
        let tracking = intel::history() && u.profile.is_some() && r.saved;
        let activity = r
            .pattern
            .as_ref()
            .map(|v| {
                let weekday = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"]
                    [intel::calendar(u.updated).wDayOfWeek as usize];
                format!(
                    "参考 {} 天账号 Token 趋势   ·   {weekday}{}",
                    v.count,
                    v.activity()
                )
            })
            .unwrap_or_else(|| {
                if BUSY.load(Relaxed) && r.tokens.is_none() {
                    "正在读取账号趋势…".into()
                } else {
                    "账号趋势样本不足，暂按额度记录估算".into()
                }
            });
        for (i, (name, value, detail, col)) in [
            (
                "日内补记",
                format!("{}%", r.recovered),
                "已计入当天，具体时段未知",
                mint,
            ),
            (
                "跨日消耗",
                format!("{}%", r.unassigned),
                "单独列出，不分配到某一天",
                blue,
            ),
            (
                "跨过重置",
                format!("{} 次", r.skipped),
                "跳过缺失时段，避免误算",
                p.dim,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 217 + i as i32 * 33;
            c.rect(21, y + 9, 6, 6, 6, col);
            text(35, y, 68, 12, false, p.ink, 0, name);
            text(
                101,
                y,
                54,
                14,
                true,
                col,
                DT_RIGHT,
                if tracking { &value } else { "—" },
            );
            text(166, y, 201, 12, false, p.dim, DT_RIGHT, detail);
            if i < 2 {
                c.rect(21, y + 28, 345, 1, 0, p.line);
            }
        }
        text(15, 322, 358, 12, false, p.dim, DT_CENTER, &activity);
    } else {
        let start = u.updated;
        let series: Vec<_> = (0..7)
            .map(|i| {
                let t = start - (6 - i) as i64 * 86400;
                let day = intel::iso(t);
                let v = if token {
                    r.tokens
                        .as_ref()
                        .and_then(|tok| tok.daily.get(&day).copied())
                } else {
                    r.daily[i].map(|n| n as u64)
                };
                (day, v)
            })
            .collect();
        let high = series.iter().filter_map(|s| s.1).max().unwrap_or(0).max(1);
        let accent = if token { blue } else { mint };
        for (i, (date, num)) in series.iter().enumerate() {
            let x = 19 + i as i32 * 50;
            let height = if let Some(n) = num {
                if *n == 0 {
                    2
                } else {
                    (58. * (*n as f64 / high as f64)).round().max(4.) as i32
                }
            } else {
                2
            };
            let shade = if num.is_none() {
                p.line
            } else if i == 6 {
                accent
            } else if token {
                if light {
                    0x969edb
                } else {
                    0x746fbb
                }
            } else if light {
                0x59b5a4
            } else {
                0x328b80
            };
            c.rect(x + 13, 297 - height, 24, height, 6, shade);
            if !token && r.backfill[i] > 0 && height > 0 {
                let part = (height as f64 * r.backfill[i] as f64 / num.unwrap_or(1).max(1) as f64)
                    .round() as i32;
                c.rect(x + 13, 297 - height, 24, part.clamp(2, height), 5, blue);
            }
            let s = if token {
                amount(*num)
            } else {
                percent(num.map(|n| n as i64))
            };
            text(
                x,
                273 - height,
                50,
                11,
                true,
                if i == 6 { accent } else { p.ink },
                DT_CENTER,
                &s,
            );
            text(
                x,
                299,
                50,
                11,
                false,
                p.dim,
                DT_CENTER,
                if i == 6 && !token {
                    "今天"
                } else {
                    &date[5..]
                },
            );
        }
        let note = if token {
            if let Some(t) = &r.tokens {
                format!(
                    "累计 {}   ·   单日最高 {}   ·   连续 {} 天",
                    amount(t.total),
                    amount(t.peak),
                    amount(t.streak)
                )
            } else {
                if BUSY.load(Relaxed) {
                    "正在读取 Token 统计…".into()
                } else {
                    "Codex 暂未返回 Token 统计".into()
                }
            }
        } else if !intel::history() {
            "已暂停记录 · 仅展示当前额度".into()
        } else if r.recovered == 0 && (r.unassigned > 0 || r.skipped > 0) {
            format!(
                "跨日另计 {}%  ·  跳过 {} 段跨重置记录  ·  详见多设备",
                r.unassigned, r.skipped
            )
        } else if r.recovered > 0 {
            format!(
                "紫色为补记 {}%   ·   跨日另计 {}%   ·   详见多设备",
                r.recovered, r.unassigned
            )
        } else {
            format!(
                "今日覆盖 {} 小时 {} 分   ·   昨日 {}   ·   — 表示无数据",
                r.minutes / 60,
                r.minutes % 60,
                percent(r.daily[5])
            )
        };
        text(15, 322, 358, 12, false, p.dim, DT_CENTER, &note);
    }
    c.rect(18, 355, 352, 79, 16, fill);
    let guide = if let Some(c) = closing {
        let day = if c.tomorrow { "明天" } else { "今天" };
        let time = &local(c.deadline)[6..];
        let kind = if c.inferred {
            "原帖推算重置"
        } else if c.extra {
            "额外重置预告"
        } else {
            "周额度重置"
        };
        let by = if c.by { "最晚" } else { "" };
        let summary = format!("{kind} · {by}{day} {time}");
        let (heading, note) = if c.reserve > 0 {
            (
                "用量安排",
                format!("今天还可用 {}%，明天重置前预留 {}%。", c.today, c.reserve),
            )
        } else if c.tomorrow {
            (
                "今天可用完",
                format!("明天重置前若无任务，今天可用完剩余 {}%。", c.today),
            )
        } else {
            (
                "重置前可用",
                format!("今天 {time} 前还可安排 {}%，重置后重新计算。", c.today),
            )
        };
        Some((heading, summary, note))
    } else if let Some(t) = automatic {
        let note = if matches!(plan, Some(intel::Plan::Pace { .. })) && t.due() > at + 3600 {
            format!("预计 {} 用卡，使用前会弹窗提醒。", local(t.due()))
        } else {
            "用卡前会提醒。额度已满会跳过，不会购买重置。".into()
        };
        let summary =
            if let Some(p @ intel::Plan::Pace { .. }) = plan.filter(|_| t.due() > at + 3600) {
                p.guide(at).1
            } else {
                format!(
                    "{} · 提前{}",
                    redeem::status(u, at).unwrap_or_default(),
                    compact_lead(u.cards.prefs.minutes)
                )
            };
        Some(("自动用卡", summary, note))
    } else if only_short {
        Some((
            "5 小时",
            format!("剩余 {}%", meters.five.unwrap_or_default()),
            "当前只有短时额度，周预算和用卡计划已暂停。".into(),
        ))
    } else {
        plan.map(|p| p.guide(at))
    };
    // The three estimates are amounts of the full weekly allowance, not
    // percentages of the remaining balance, and never use the five-hour meter.
    let short_view = low && u.reset - u.updated > 6 * 3600;
    let scenarios = if !weekly || u.pct == 0 {
        None
    } else if short_view {
        r.next_six
    } else {
        r.light
            .zip(r.demand)
            .zip(r.heavy)
            .map(|((a, b), c)| [a, b, c])
    };
    let heading = guide.as_ref().map_or_else(|| intel::state(u), |v| v.0);
    let heading_y = if scenarios.is_some() { 357 } else { 361 };
    text(31, heading_y, 95, 14, true, color, 0, heading);
    let pred = if stale {
        polling::hint().into()
    } else if let Some((_, summary, _)) = &guide {
        summary.clone()
    } else if u.pct == 0 {
        "等待额度重置".into()
    } else if short_view && scenarios.is_some() {
        "未来 6 小时 · 周额度消耗粗估".into()
    } else if short_view && r.demand.is_some() {
        "同一时段的有效记录不足".into()
    } else if scenarios.is_some() {
        let estimate = if low { "粗估" } else { "预计" };
        format!("{} 重置前{estimate}还需的周额度", local(u.reset))
    } else if low && r.demand.is_some() {
        format!("周重置前粗估还需 {:.0}%", r.demand.unwrap_or_default())
    } else if let Some(t) = r.exhaust.filter(|_| warning) {
        format!("预计 {} 用尽", local(t))
    } else if let Some(n) = r.demand {
        format!("周重置前预计还需 {:.0}%", n)
    } else if r.pattern.is_some() {
        "预算已参考账号使用习惯".into()
    } else {
        "均分预算 · 暂无耗尽预测".into()
    };
    text(126, heading_y, 229, 12, true, p.ink, DT_RIGHT, &pred);
    if let Some(amounts) = scenarios {
        for (i, (label, amount)) in ["轻度", "平常", "高强度"]
            .into_iter()
            .zip(amounts)
            .enumerate()
        {
            let x = 31 + 114 * i as i32;
            if i != 0 {
                c.rect(x - 9, 385, 1, 14, 0, p.line);
            }
            text(x, 380, 40, 12, false, p.dim, 0, label);
            text(
                x + 40,
                380,
                56,
                14,
                true,
                if i == 1 { color } else { p.ink },
                DT_RIGHT,
                &demand_label(amount),
            );
        }
    }
    text(
        31,
        if scenarios.is_some() { 403 } else { 391 },
        328,
        12,
        false,
        p.dim,
        0,
        &if cached {
            "正在显示上次读数，已暂停预测和自动用卡。".into()
        } else if stale {
            "正在等待有效的额度数据。".into()
        } else if let Some((_, _, advice)) = guide {
            advice
        } else {
            intel::advice(u)
        },
    );
    let footer = if stale {
        "预测暂不可用".into()
    } else if only_short {
        "等待可用的周额度数据".into()
    } else if closing.is_some_and(|c| c.inferred) {
        format!("到账待确认 · 无额外重置时今日 {}%", r.budget)
    } else if closing.is_some_and(|c| c.extra) {
        format!("预告待兑现 · 常规周预算今日 {}%", r.budget)
    } else if let Some((t, by)) = watch::post_estimate(at, u.reset) {
        let qualifier = if by { "最晚" } else { "" };
        format!("下次额外重置 · 推算{qualifier} {}", local(t))
    } else if closing.is_some() {
        "按本周余额与重置时间安排".into()
    } else if matches!(plan, Some(intel::Plan::Pace { .. })) {
        if u.cards.view(at).partial {
            "仅参考已知的最早到期时间".into()
        } else if let Some(t) = r.exhaust.filter(|_| r.confidence != intel::Confidence::Low) {
            format!(
                "按习惯预计 {} 用完 · 可信度{}",
                local(t),
                r.confidence.label()
            )
        } else {
            format!("优先用临期卡 · 预测可信度{}", r.confidence.label())
        }
    } else if plan.is_some() {
        "用卡前请核对官方用量页".into()
    } else if automatic.is_some() {
        "仅对本机当前账号生效".into()
    } else if token && r.tokens.as_ref().is_some_and(|t| now() - t.at >= 900) {
        "Token 来自缓存，可手动刷新".into()
    } else if !intel::history() || u.profile.is_none() || !r.saved {
        "本机未记录额度变化".into()
    } else if let Some(t) = r.exhaust.filter(|_| warning && scenarios.is_some()) {
        format!("预计 {} 用尽 · 可信度{}", local(t), r.confidence.label())
    } else if tab == Tab::Quota && scenarios.is_some() {
        format!("预测可信度{}  ·  {} 个有效日", r.confidence.label(), r.days)
    } else {
        let detail = if tab == Tab::Devices {
            "按账号统计，不区分设备"
        } else if r.days < 3 {
            "有效日需记录 6 小时"
        } else if r.pattern.is_some() {
            "已参考账号趋势"
        } else {
            "仅参考额度记录"
        };
        format!("预测可信度{}  ·  {detail}", r.confidence.label())
    };
    text(19, 447, 235, 12, false, p.dim, 0, &footer);
    text(
        247,
        447,
        57,
        12,
        true,
        p.link,
        DT_CENTER,
        if polling::queued() {
            "已排队"
        } else if BUSY.load(Relaxed) {
            "刷新中"
        } else {
            "刷新"
        },
    );
    text(308, 447, 66, 12, true, p.link, DT_CENTER, "用量页 ↗");
}
unsafe fn render(h: HWND) {
    let rect = bounds(h);
    let dims = Dimensions {
        cx: rect.right - rect.left,
        cy: rect.bottom - rect.top,
    };
    let dpi = ((dims.cx * 96 / W).min(dims.cy * 96 / H)).max(1);
    let dc = CreateCompatibleDC(null_mut());
    let pix = smooth::render_pixels(dc, dims.cx, dims.cy, dpi, None, |c| {
        let d = DATA.lock().unwrap();
        paint(c, d.as_ref(), MODE.get());
    });
    smooth::present(h, dc, dims, &pix);
    DeleteDC(dc);
}
pub unsafe fn redraw() {
    let h = WINDOW.get();
    if !h.is_null() {
        render(h)
    }
}
pub fn visible() -> bool {
    !WINDOW.get().is_null()
}
pub unsafe fn close() {
    let h = WINDOW.get();
    if !h.is_null() {
        DestroyWindow(h);
    }
}
unsafe extern "system" fn proc(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_CLOSE | WM_RBUTTONUP => {
            DestroyWindow(h);
        }
        WM_KEYDOWN if wp == 27 => {
            DestroyWindow(h);
        }
        WM_DESTROY => {
            WINDOW.set(null_mut());
        }
        WM_LBUTTONUP => {
            let rect = bounds(h);
            let x = (lp as u16 as i32) * W / (rect.right - rect.left).max(1);
            let y = ((lp >> 16) as u16 as i32) * H / (rect.bottom - rect.top).max(1);
            let bar = GetWindow(h, GW_OWNER);
            if x >= 333 && y <= 48 {
                DestroyWindow(h);
            } else if y > 437 && x >= 306 {
                usage_page()
            } else if (y > 437 && x >= 230)
                || ((210..260).contains(&y) && DATA.lock().unwrap().is_none())
            {
                polling::manual(bar, true);
                render(h)
            } else if (174..=212).contains(&y) && (152..=370).contains(&x) {
                MODE.set(Tab::at(x));
                render(h)
            }
        }
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    0
}
pub unsafe fn show(bar: HWND) {
    if IsWindowVisible(bar) == 0 {
        toggle(bar)
    }
    hide_tip(bar);
    if !WINDOW.get().is_null() {
        SetForegroundWindow(WINDOW.get());
        redraw();
        return;
    }
    let b = bounds(bar);
    let area = desktop::work(POINT {
        x: b.left,
        y: b.top,
    });
    let dpi = (GetDpiForWindow(bar) as i32)
        .min((area.bottom - area.top - 16) * 96 / H)
        .min((area.right - area.left - 16) * 96 / W)
        .max(48);
    let px = |v: i32| (v * dpi + 95) / 96;
    let x = if b.left - area.left >= px(W + 8) {
        b.left - px(W + 8)
    } else {
        (b.right + px(8)).min(area.right - px(W))
    };
    let y = ((b.top + b.bottom - px(H)) / 2)
        .min(area.bottom - px(H) - 6)
        .max(area.top + 6);
    let class = w!("QuotaEdgeInsights");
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
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        class,
        w!("Quota Edge · 用量分析"),
        WS_POPUP,
        x,
        y,
        px(W),
        px(H),
        bar,
        null_mut(),
        instance,
        null(),
    );
    if h.is_null() {
        return;
    }
    WINDOW.set(h);
    let refresh_needed = DATA
        .lock()
        .unwrap()
        .as_ref()
        .is_none_or(|u| intel::stale(u) || now() - u.updated >= 60);
    if refresh_needed {
        refresh(bar);
    }
    MODE.set(
        if DATA.lock().unwrap().as_ref().is_some_and(|u| {
            intel::closing_plan(u, now()).is_none()
                && u.report.daily.iter().flatten().count() < 2
                && u.report.recovered == 0
                && u.report.unassigned == 0
                && u.report.skipped == 0
                && (u.report.tokens.is_some() || BUSY.load(Relaxed))
        }) {
            Tab::Tokens
        } else {
            Tab::Quota
        },
    );
    render(h);
    ShowWindow(h, SW_SHOW);
    SetForegroundWindow(h);
}
#[test]
#[ignore]
fn dashboard_preview() {
    unsafe {
        let at = now();
        let mut tok = intel::Tokens {
            total: Some(782_544_700),
            peak: Some(22_155_500),
            streak: Some(18),
            at,
            ..Default::default()
        };
        for (i, n) in [
            2542000, 7100000, 4060000, 10200000, 3300000, 5120000, 3160000,
        ]
        .into_iter()
        .enumerate()
        {
            tok.daily.insert(intel::iso(at - (6 - i as i64) * 86400), n);
        }
        for i in 7..=28 {
            tok.daily.insert(
                intel::iso(at - i * 86400),
                if i % 7 == 0 { 9600000 } else { 3800000 },
            );
        }
        let mut u = Usage {
            profile: Some(9),
            pct: 51,
            reset: at + 3 * 86400 + 7200,
            updated: at,
            credits: "0".into(),
            has_week: true,
            short: Some(data::Window {
                pct: 63,
                reset: Some(at + 6810),
            }),
            cards: Default::default(),
            report: Default::default(),
        };
        intel::attach_tokens(&mut u, tok);
        let r = &mut u.report;
        r.recovered = 9;
        r.backfill = [0, 0, 0, 6, 0, 0, 3];
        r.unassigned = 4;
        r.skipped = 1;
        r.confidence = intel::Confidence::Low;
        r.days = 8;
        r.light = Some(26.);
        r.demand = Some(42.);
        r.heavy = Some(67.);
        r.next_six = Some([2., 5., 9.]);
        r.peak_hour = Some(20);
        r.daily = [
            Some(7),
            Some(15),
            Some(12),
            Some(23),
            None,
            Some(18),
            Some(8),
        ];
        r.hour = Some(4);
        r.budget = 10;
        r.minutes = 456;
        r.saved = true;
        let dc = CreateCompatibleDC(null_mut());
        for (tab, name) in [
            (Tab::Quota, "false"),
            (Tab::Tokens, "true"),
            (Tab::Devices, "devices"),
            (Tab::Quota, "forecast"),
            (Tab::Quota, "extra"),
            (Tab::Quota, "risk"),
            (Tab::Quota, "plan"),
            (Tab::Quota, "ready"),
            (Tab::Quota, "hold"),
        ] {
            if name == "forecast" {
                u.report.confidence = intel::Confidence::Medium;
            } else if name == "extra" {
                watch::demo(true);
                assert!(intel::closing_plan(&u, at).is_some_and(|plan| plan.extra && plan.by));
            } else if name == "risk" {
                watch::demo(false);
                u.report.warning = true;
                u.report.light = Some(43.);
                u.report.demand = Some(68.);
                u.report.heavy = Some(103.);
                u.report.exhaust = Some(at + 2 * 86400);
            } else if name == "plan" {
                u.report.warning = false;
                u.report.exhaust = None;
                u.pct = 90;
                u.reset = at + 7 * 86400;
                u.cards = data::Cards::read(
                    &serde_json::json!({"availableCount":1,"credits":[{"status":"available","expiresAt":at+5*86400}]}),
                    at,
                );
            } else if name == "ready" {
                u.pct = 0;
            } else if name == "hold" {
                u.reset = at + 4 * 3600;
            }
            LIGHT.store(
                matches!(name, "true" | "devices" | "ready" | "forecast"),
                Relaxed,
            );
            let pixels =
                smooth::render_pixels(dc, W * 2, H * 2, 192, None, |c| paint(c, Some(&u), tab));
            assert_eq!(pixels.len(), (W * H * 4) as usize);
            std::fs::write(
                format!("target/panel-{name}.bgra"),
                pixels
                    .iter()
                    .flat_map(|p| p.to_le_bytes())
                    .collect::<Vec<_>>(),
            )
            .unwrap();
        }
        LIGHT.store(false, Relaxed);
        DeleteDC(dc);
        *DATA.lock().unwrap() = Some(u);
        let (h, tip) = create_pair().unwrap();
        reveal(h, tip);
        let initial = bounds(tip);
        assert!(initial.bottom > initial.top);
        show(h);
        let win = WINDOW.get();
        assert!(!win.is_null() && IsWindowVisible(win) != 0);
        let rect = bounds(win);
        SendMessageW(
            win,
            WM_LBUTTONUP,
            0,
            ((rect.right - rect.left) * 319 / W) as isize
                | ((((rect.bottom - rect.top) * 190 / H) as isize) << 16),
        );
        assert_eq!(MODE.get(), Tab::Devices);
        for (x, expected) in [(265, Tab::Tokens), (184, Tab::Quota)] {
            SendMessageW(
                win,
                WM_LBUTTONUP,
                0,
                ((rect.right - rect.left) * x / W) as isize
                    | ((((rect.bottom - rect.top) * 190 / H) as isize) << 16),
            );
            assert_eq!(MODE.get(), expected);
        }
        SendMessageW(win, WM_KEYDOWN, 27, 0);
        assert!(WINDOW.get().is_null());
        DestroyWindow(h);
        *DATA.lock().unwrap() = None;
    }
}
