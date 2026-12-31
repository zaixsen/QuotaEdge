use crate::data::{self, Cards, ReadError, Usage, Window};
use serde_json::Value;
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicU8, Ordering::Relaxed},
        mpsc,
    },
    thread,
    time::Duration,
};
use windows_sys::{
    w,
    Win32::{
        Foundation::HWND,
        UI::Shell::ShellExecuteW,
        UI::WindowsAndMessaging::{FindWindowW, PostMessageW, SW_SHOWNORMAL, WM_APP},
    },
};

pub const SYNC_VISIBILITY: u32 = WM_APP + 11;
pub const SYNC_EXIT: u32 = WM_APP + 12;
pub const SYNC_TRAY: u32 = WM_APP + 13;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Provider {
    Codex = 0,
    Antigravity = 1,
}

static ACTIVE: AtomicU8 = AtomicU8::new(Provider::Codex as u8);

pub fn init_from_args() {
    let agy = std::env::args().skip(1).any(|a| {
        let lower = a.to_ascii_lowercase();
        matches!(
            lower.as_str(),
            "--antigravity" | "--gemini" | "--agy" | "--provider=antigravity" | "--provider=gemini"
        )
    });
    set(if agy {
        Provider::Antigravity
    } else {
        Provider::Codex
    });
}

pub fn set(p: Provider) {
    ACTIVE.store(p as u8, Relaxed);
}

pub fn current() -> Provider {
    if ACTIVE.load(Relaxed) == Provider::Antigravity as u8 {
        Provider::Antigravity
    } else {
        Provider::Codex
    }
}

pub fn is_antigravity() -> bool {
    current() == Provider::Antigravity
}

pub fn name() -> &'static str {
    match current() {
        Provider::Codex => "Codex",
        Provider::Antigravity => "Gemini",
    }
}

pub fn full_name() -> &'static str {
    match current() {
        Provider::Codex => "Quota Edge",
        Provider::Antigravity => "Quota Edge · Gemini",
    }
}

pub fn window_class() -> *const u16 {
    if cfg!(test) {
        if is_antigravity() {
            w!("QuotaEdgeTestAgy02")
        } else {
            w!("QuotaEdgeTest02")
        }
    } else if is_antigravity() {
        w!("QuotaEdgeAntigravity1")
    } else {
        w!("QuotaEdge1")
    }
}

pub fn storage_subdir() -> Option<&'static str> {
    if is_antigravity() {
        Some("antigravity")
    } else {
        None
    }
}

pub fn default_y() -> i32 {
    if is_antigravity() {
        680
    } else {
        500
    }
}

pub fn default_tone() -> i32 {
    if is_antigravity() {
        1
    } else {
        0
    }
}

pub fn pet_label() -> &'static str {
    if is_antigravity() {
        "Gemini 星灵圆环"
    } else {
        "龙娘圆环"
    }
}

pub fn companion_menu_label() -> *const u16 {
    if is_antigravity() {
        w!("同时开启 Codex 监控")
    } else {
        w!("同时开启 Gemini 监控")
    }
}

pub fn exit_menu_label() -> *const u16 {
    if is_antigravity() {
        w!("退出 Gemini 监控")
    } else {
        w!("退出 Quota Edge")
    }
}

pub fn startup_value_name() -> *const u16 {
    if is_antigravity() {
        w!("Quota Edge Gemini")
    } else {
        w!("Quota Edge")
    }
}

pub fn startup_command(exe: &Path) -> String {
    if is_antigravity() {
        format!("\"{}\" --antigravity", exe.display())
    } else {
        format!("\"{}\"", exe.display())
    }
}

pub unsafe fn open_usage_page() {
    let url = if is_antigravity() {
        w!("https://antigravity.google/docs/plans#check-your-usage-and-quota")
    } else {
        w!("https://chatgpt.com/codex/settings/usage")
    };
    ShellExecuteW(
        std::ptr::null_mut(),
        w!("open"),
        url,
        std::ptr::null(),
        std::ptr::null(),
        SW_SHOWNORMAL,
    );
}

pub fn companion_window_class() -> *const u16 {
    if cfg!(test) {
        if is_antigravity() {
            w!("QuotaEdgeTest02")
        } else {
            w!("QuotaEdgeTestAgy02")
        }
    } else if is_antigravity() {
        w!("QuotaEdge1")
    } else {
        w!("QuotaEdgeAntigravity1")
    }
}

pub unsafe fn companion_window() -> HWND {
    FindWindowW(companion_window_class(), std::ptr::null())
}

/// Keep a single system tray icon when both Codex and Gemini widgets run together.
pub unsafe fn should_own_tray() -> bool {
    !is_antigravity() || companion_window().is_null()
}

pub unsafe fn sync_companion_visibility(visible: bool) {
    if !is_antigravity() {
        let other = companion_window();
        if !other.is_null() {
            PostMessageW(other, SYNC_VISIBILITY, visible as usize, 0);
        }
    }
}

pub unsafe fn notify_companion_tray() {
    if !is_antigravity() {
        let other = companion_window();
        if !other.is_null() {
            PostMessageW(other, SYNC_TRAY, 0, 0);
        }
    }
}

pub unsafe fn close_companion() {
    if !is_antigravity() {
        let other = companion_window();
        if !other.is_null() {
            PostMessageW(other, SYNC_EXIT, 0, 0);
        }
    }
}

pub fn launch_companion() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut cmd = Command::new(exe);
    if !is_antigravity() {
        cmd.arg("--antigravity");
    }
    let _ = cmd.spawn();
}

pub fn error_message(err: ReadError) -> &'static str {
    if !is_antigravity() {
        return err.codex_message();
    }
    match err {
        ReadError::Start => "未找到 agy CLI",
        ReadError::Login => "请先运行 agy 登录",
        ReadError::Connection => "连接中断，自动重试",
        ReadError::Timeout => "读取超时，自动重试",
        ReadError::Unusable => "暂无有效额度，自动重试",
        ReadError::Service => "读取失败，自动重试",
        ReadError::Limited => "请求受限，稍后重试",
    }
}

#[cfg(windows)]
pub fn agy_executable() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("QUOTA_EDGE_AGY").map(PathBuf::from) {
        return Some(p).filter(|e| e.is_absolute() && e.is_file());
    }
    let mut candidates = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        candidates.push(local.join(r"agy\bin\agy.exe"));
        candidates.push(local.join(r"agy\bin\agy.cmd"));
        candidates.push(local.join(r"Programs\antigravity-cli\agy.exe"));
        candidates.push(local.join(r"Programs\antigravity\bin\agy.exe"));
        // Also check MSIX/AppContainer virtualized LocalCache (e.g. installed from Codex/Store shells).
        if let Ok(pkgs) = std::fs::read_dir(local.join("Packages")) {
            let mut virtualized: Vec<PathBuf> = pkgs
                .flatten()
                .map(|e| e.path().join(r"LocalCache\Local\agy\bin\agy.exe"))
                .filter(|p| p.is_file())
                .collect();
            virtualized.sort_by_key(|p| {
                std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok())
            });
            candidates.extend(virtualized);
        }
    }
    if let Some(roaming) = std::env::var_os("APPDATA").map(PathBuf::from) {
        candidates.push(roaming.join(r"npm\agy.cmd"));
        candidates.push(roaming.join(r"Antigravity\bin\agy.exe"));
        candidates.push(roaming.join(r"Antigravity\bin\agy.cmd"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path).filter(|d| d.is_absolute()) {
            candidates.push(dir.join("agy.exe"));
            candidates.push(dir.join("agy.cmd"));
        }
    }
    candidates
        .into_iter()
        .find(|exe| exe.is_absolute() && exe.is_file())
}

#[cfg(not(windows))]
pub fn agy_executable() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("QUOTA_EDGE_AGY").map(PathBuf::from) {
        return Some(p).filter(|e| e.is_absolute() && e.is_file());
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|d| d.is_absolute())
        .map(|d| d.join("agy"))
        .find(|e| e.is_file())
}

pub fn read_antigravity(
    publish: impl FnOnce(Usage),
) -> Result<Option<crate::intel::Tokens>, ReadError> {
    let exe = agy_executable().ok_or(ReadError::Start)?;
    let mut cmd = if exe
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
    {
        let mut c = Command::new("cmd.exe");
        c.arg("/C").arg(&exe).args(["usage", "--json"]);
        c
    } else {
        let mut c = Command::new(&exe);
        c.args(["usage", "--json"]);
        c
    };
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| ReadError::Start)?;
    let mut out = child.stdout.take().ok_or(ReadError::Start)?;
    let mut err = child.stderr.take().ok_or(ReadError::Start)?;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut stdout = String::new();
        let mut stderr = String::new();
        let _ = out.read_to_string(&mut stdout);
        let _ = err.read_to_string(&mut stderr);
        let _ = tx.send((stdout, stderr));
    });
    let received = rx.recv_timeout(Duration::from_secs(18));
    let _ = child.kill();
    let status = child.wait().ok();
    let (stdout, stderr) = received.map_err(|e| match e {
        mpsc::RecvTimeoutError::Timeout => ReadError::Timeout,
        mpsc::RecvTimeoutError::Disconnected => ReadError::Connection,
    })?;
    let usage = parse_cli_output(&stdout, &stderr, status.is_some_and(|s| s.success()), data::now())?;
    publish(usage);
    Ok(None)
}

fn classify_text_error(text: &str) -> ReadError {
    let lower = text.to_ascii_lowercase();
    let has = |terms: &[&str]| terms.iter().any(|t| lower.contains(t));
    if has(&[
        "401",
        "unauthorized",
        "not signed in",
        "not logged in",
        "sign in",
        "login required",
        "authentication required",
        "unauthenticated",
        "invalid_grant",
        "api key",
    ]) {
        ReadError::Login
    } else if has(&["429", "too many requests", "rate limit"]) {
        ReadError::Limited
    } else if has(&["timed out", "timeout", "deadline exceeded"]) {
        ReadError::Timeout
    } else if has(&["connect", "network", "dns", "unreachable", "offline"]) {
        ReadError::Connection
    } else {
        ReadError::Service
    }
}

pub(crate) fn parse_cli_output(
    stdout: &str,
    stderr: &str,
    ok: bool,
    at: i64,
) -> Result<Usage, ReadError> {
    if let Some(json) = extract_json(stdout) {
        if let Some(err) = json.get("error").filter(|e| !e.is_null()) {
            let msg = err
                .as_str()
                .or_else(|| err["message"].as_str())
                .unwrap_or("");
            return Err(classify_text_error(msg));
        }
        return parse_antigravity(&json, at).ok_or_else(|| {
            if !stderr.trim().is_empty() {
                classify_text_error(stderr)
            } else {
                ReadError::Unusable
            }
        });
    }
    if !ok || !stderr.trim().is_empty() {
        let combined = format!("{stderr}\n{stdout}");
        return Err(classify_text_error(&combined));
    }
    Err(ReadError::Unusable)
}

fn extract_json(raw: &str) -> Option<Value> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return Some(v);
    }
    // Some CLIs print a non-JSON prefix line or NDJSON stream; try last valid JSON object/array.
    for line in trimmed.lines().rev() {
        let l = line.trim();
        if (l.starts_with('{') || l.starts_with('[')) && serde_json::from_str::<Value>(l).is_ok() {
            return serde_json::from_str::<Value>(l).ok();
        }
    }
    let start = trimmed.find(['{', '['])?;
    serde_json::from_str::<Value>(&trimmed[start..]).ok()
}

pub fn parse_antigravity(root: &Value, at: i64) -> Option<Usage> {
    let preferred_group = std::env::var("QUOTA_EDGE_AGY_GROUP")
        .ok()
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let mut groups: Vec<(String, Option<Window>, Option<Window>)> = Vec::new();
    collect_groups(root, "", at, &mut groups);

    if groups.is_empty() {
        return None;
    }

    let score = |name: &str, short: &Option<Window>, week: &Option<Window>| -> i32 {
        let lower = name.to_ascii_lowercase();
        let mut s = 0;
        if let Some(pref) = preferred_group.as_deref() {
            if lower.contains(pref) {
                s += 1000;
            }
        }
        if lower.contains("gemini") {
            s += 200;
        }
        if lower.contains("neon") || lower.contains("pro") || lower.contains("carbon") {
            s += 80;
        }
        if lower.contains("flash") || lower.contains("hydrogen") {
            s += 40;
        }
        if lower.contains("claude") || lower.contains("gpt") || lower.contains("third") {
            s -= 100;
        }
        if week.is_some() {
            s += 20;
        }
        if short.is_some() {
            s += 20;
        }
        s
    };

    let (group_name, short, week) = groups
        .into_iter()
        .max_by_key(|(name, short, week)| score(name, short, week))?;

    let primary = week.or(short)?;
    let credits = read_credits(root);
    let profile = compute_profile(root, &group_name);

    Some(Usage {
        profile,
        report: Default::default(),
        pct: primary.pct,
        reset: primary.reset.unwrap_or_default(),
        credits,
        cards: Cards::default(),
        has_week: week.is_some(),
        short,
        updated: at,
    })
}

fn collect_groups(
    val: &Value,
    hint: &str,
    at: i64,
    out: &mut Vec<(String, Option<Window>, Option<Window>)>,
) {
    // 1. Check if `val` itself has direct 5h/weekly windows or a flat array of limit rows.
    if let Some(obj) = val.as_object() {
        let name = obj
            .get("modelGroup")
            .or_else(|| obj.get("model_group"))
            .or_else(|| obj.get("group"))
            .or_else(|| obj.get("model"))
            .or_else(|| obj.get("name"))
            .or_else(|| obj.get("label"))
            .or_else(|| obj.get("id"))
            .and_then(Value::as_str)
            .unwrap_or(hint);

        let (mut short, mut week) = extract_windows_from_object(obj, at);

        // Also check nested `limits` / `windows` / `buckets` array inside a group object.
        for key in ["limits", "windows", "buckets", "rateLimits", "rate_limits"] {
            if let Some(arr) = obj.get(key).and_then(Value::as_array) {
                for row in arr {
                    merge_row_window(row, at, &mut short, &mut week);
                }
            } else if let Some(sub) = obj.get(key).and_then(Value::as_object) {
                let (s2, w2) = extract_windows_from_object(sub, at);
                short = short.or(s2);
                week = week.or(w2);
            }
        }

        if short.is_some() || week.is_some() {
            out.push((name.to_string(), short, week));
        }

        // Recurse into collection fields.
        for key in [
            "command",
            "quotas",
            "modelQuotas",
            "model_quotas",
            "models",
            "modelGroups",
            "model_groups",
            "groups",
            "usage",
            "data",
            "result",
        ] {
            if let Some(child) = obj.get(key) {
                collect_groups(child, name, at, out);
            }
        }
    } else if let Some(arr) = val.as_array() {
        // Could be an array of group objects OR a flat array of (group, window) rows.
        let mut by_group: Vec<(String, Option<Window>, Option<Window>)> = Vec::new();
        for item in arr {
            if let Some(obj) = item.as_object() {
                let gname = obj
                    .get("modelGroup")
                    .or_else(|| obj.get("model_group"))
                    .or_else(|| obj.get("group"))
                    .or_else(|| obj.get("model"))
                    .or_else(|| obj.get("name"))
                    .or_else(|| obj.get("label"))
                    .and_then(Value::as_str)
                    .unwrap_or(hint);

                // First try treating the item as a single limit row (e.g. {group: "Gemini Pro", limit: "5h", remainingPercent: 82, resetsAt: ...})
                let mut rs = None;
                let mut rw = None;
                merge_row_window(item, at, &mut rs, &mut rw);
                if rs.is_some() || rw.is_some() {
                    if let Some(entry) = by_group.iter_mut().find(|e| e.0 == gname) {
                        entry.1 = entry.1.or(rs);
                        entry.2 = entry.2.or(rw);
                    } else {
                        by_group.push((gname.to_string(), rs, rw));
                    }
                    continue;
                }
            }
            collect_groups(item, hint, at, out);
        }
        out.extend(by_group);
    }
}

fn extract_windows_from_object(
    obj: &serde_json::Map<String, Value>,
    at: i64,
) -> (Option<Window>, Option<Window>) {
    let mut short = None;
    let mut week = None;

    for (k, v) in obj {
        if !v.is_object() {
            continue;
        }
        let kl = k.to_ascii_lowercase();
        let kind = classify_window_key(&kl, v);
        if let Some(w) = parse_window(v, kind == Some(WindowKind::Week), at) {
            match kind {
                Some(WindowKind::FiveHour) => short = short.or(Some(w)),
                Some(WindowKind::Week) => week = week.or(Some(w)),
                None => {}
            }
        }
    }
    (short, week)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WindowKind {
    FiveHour,
    Week,
}

fn classify_window_key(key: &str, v: &Value) -> Option<WindowKind> {
    // Check explicit duration first.
    if let Some(mins) = v
        .get("windowDurationMins")
        .or_else(|| v.get("window_duration_mins"))
        .or_else(|| v.get("durationMinutes"))
        .or_else(|| v.get("duration_minutes"))
        .and_then(Value::as_i64)
    {
        if mins == 300 {
            return Some(WindowKind::FiveHour);
        }
        if mins == 10080 {
            return Some(WindowKind::Week);
        }
    }
    if let Some(secs) = v
        .get("windowSeconds")
        .or_else(|| v.get("window_seconds"))
        .or_else(|| v.get("durationSeconds"))
        .and_then(Value::as_i64)
    {
        if secs == 18000 {
            return Some(WindowKind::FiveHour);
        }
        if secs == 604800 {
            return Some(WindowKind::Week);
        }
    }
    let label = v
        .get("window")
        .or_else(|| v.get("limit"))
        .or_else(|| v.get("period"))
        .or_else(|| v.get("type"))
        .or_else(|| v.get("name"))
        .and_then(Value::as_str)
        .unwrap_or(key)
        .to_ascii_lowercase();
    let combined = format!("{key} {label}");
    if combined.contains("week") || combined.contains("7d") || combined.contains("10080") {
        Some(WindowKind::Week)
    } else if combined.contains("5h")
        || combined.contains("five")
        || combined.contains("short")
        || combined.contains("300")
        || combined.contains("5 hour")
        || combined.contains("5-hour")
    {
        Some(WindowKind::FiveHour)
    } else {
        None
    }
}

fn merge_row_window(row: &Value, at: i64, short: &mut Option<Window>, week: &mut Option<Window>) {
    let Some(kind) = classify_window_key("", row) else {
        return;
    };
    if let Some(w) = parse_window(row, kind == WindowKind::Week, at) {
        match kind {
            WindowKind::FiveHour => *short = short.or(Some(w)),
            WindowKind::Week => *week = week.or(Some(w)),
        }
    }
}

fn parse_window(v: &Value, is_week: bool, at: i64) -> Option<Window> {
    let pct = extract_remaining_pct(v)?;
    let reset = extract_timestamp(v);
    if is_week && reset.is_none() {
        // Still allow if reset is missing? QuotaEdge's intel weekly requires reset > 0,
        // so fall back to None for weekly if reset is missing or expired.
        return None;
    }
    let w = Window { pct, reset };
    if !w.current(at) {
        return None;
    }
    Some(w)
}

fn extract_remaining_pct(v: &Value) -> Option<i64> {
    for key in [
        "remainingPercent",
        "remaining_percent",
        "percentRemaining",
        "percent_remaining",
        "leftPercent",
        "left_percent",
        "remainingPct",
    ] {
        if let Some(n) = as_f64_flexible(v.get(key)) {
            return Some(n.clamp(0.0, 100.0).round() as i64);
        }
    }
    for key in ["remainingFraction", "remaining_fraction"] {
        if let Some(f) = as_f64_flexible(v.get(key)) {
            let pct = if f <= 1.0 { f * 100.0 } else { f };
            return Some(pct.clamp(0.0, 100.0).round() as i64);
        }
    }
    for key in [
        "usedPercent",
        "used_percent",
        "percentUsed",
        "percent_used",
        "usedPct",
    ] {
        if let Some(u) = as_f64_flexible(v.get(key)) {
            return Some((100.0 - u).clamp(0.0, 100.0).round() as i64);
        }
    }
    for key in ["usedFraction", "used_fraction"] {
        if let Some(f) = as_f64_flexible(v.get(key)) {
            let pct = if f <= 1.0 { 100.0 - f * 100.0 } else { 100.0 - f };
            return Some(pct.clamp(0.0, 100.0).round() as i64);
        }
    }
    if let (Some(rem), Some(lim)) = (
        as_f64_flexible(v.get("remaining")),
        as_f64_flexible(v.get("limit").or_else(|| v.get("total"))),
    ) {
        if lim > 0.0 {
            return Some((rem * 100.0 / lim).clamp(0.0, 100.0).round() as i64);
        }
    }
    None
}

fn as_f64_flexible(v: Option<&Value>) -> Option<f64> {
    let v = v?;
    v.as_f64().or_else(|| {
        v.as_str()
            .and_then(|s| s.trim().trim_end_matches('%').parse::<f64>().ok())
    })
}

fn extract_timestamp(v: &Value) -> Option<i64> {
    for key in [
        "resetsAt",
        "resets_at",
        "resetAt",
        "reset_at",
        "resetTime",
        "reset_time",
        "nextReset",
        "next_reset",
    ] {
        let Some(field) = v.get(key) else { continue };
        if let Some(n) = field.as_i64() {
            let secs = if n > 10_000_000_000 { n / 1000 } else { n };
            if secs > 0 && secs < 253402300800 {
                return Some(secs);
            }
        }
        if let Some(s) = field.as_str() {
            if let Some(secs) = parse_iso8601(s) {
                return Some(secs);
            }
        }
    }
    None
}

/// Zero-dependency RFC3339 / ISO-8601 UTC & offset timestamp parser.
pub(crate) fn parse_iso8601(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Ok(n) = s.parse::<i64>() {
        let secs = if n > 10_000_000_000 { n / 1000 } else { n };
        return (secs > 0 && secs < 253402300800).then_some(secs);
    }
    let bytes = s.as_bytes();
    if bytes.len() < 19 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    if bytes[10] != b'T' && bytes[10] != b't' && bytes[10] != b' ' {
        return None;
    }
    let year: i64 = s[0..4].parse().ok()?;
    let month: u32 = s[5..7].parse().ok()?;
    let day: u32 = s[8..10].parse().ok()?;
    let hour: i64 = s[11..13].parse().ok()?;
    let min: i64 = s[14..16].parse().ok()?;
    let sec: i64 = s[17..19].parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || min > 59
        || sec > 60
    {
        return None;
    }
    let mut rest = &s[19..];
    if rest.starts_with('.') {
        let end = rest[1..]
            .find(|c: char| !c.is_ascii_digit())
            .map_or(rest.len(), |i| i + 1);
        rest = &rest[end..];
    }
    let offset_secs: i64 = if rest.is_empty() || rest == "Z" || rest == "z" {
        0
    } else if rest.starts_with('+') || rest.starts_with('-') {
        let sign = if rest.starts_with('-') { -1 } else { 1 };
        let r = &rest[1..];
        let (oh, om): (i64, i64) = if r.len() >= 5 && r.as_bytes()[2] == b':' {
            (r[0..2].parse().ok()?, r[3..5].parse().ok()?)
        } else if r.len() >= 4 {
            (r[0..2].parse().ok()?, r[2..4].parse().ok()?)
        } else {
            return None;
        };
        sign * (oh * 3600 + om * 60)
    } else {
        return None;
    };
    let days = days_from_civil(year, month, day);
    let secs = days * 86400 + hour * 3600 + min * 60 + sec - offset_secs;
    (secs > 0 && secs < 253402300800).then_some(secs)
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn read_credits(root: &Value) -> String {
    for key in ["credits", "modelCredits", "model_credits", "aiCredits", "ai_credits"] {
        let Some(c) = root.get(key) else { continue };
        if c["unlimited"] == true {
            return "不限".into();
        }
        if let Some(s) = c.as_str().filter(|s| !s.is_empty()) {
            return s.to_string();
        }
        if let Some(n) = c.as_f64() {
            return if n.fract() == 0.0 {
                format!("{}", n as i64)
            } else {
                format!("{n:.2}")
            };
        }
        for sub in ["balance", "remaining", "available", "amount"] {
            if let Some(s) = c.get(sub).and_then(Value::as_str).filter(|s| !s.is_empty()) {
                return s.to_string();
            }
            if let Some(n) = c.get(sub).and_then(Value::as_f64) {
                return if n.fract() == 0.0 {
                    format!("{}", n as i64)
                } else {
                    format!("{n:.2}")
                };
            }
        }
    }
    "—".into()
}

fn compute_profile(root: &Value, group: &str) -> Option<u64> {
    let account = root
        .get("account")
        .or_else(|| root.get("email"))
        .or_else(|| root.get("accountId"))
        .or_else(|| root.get("user"))
        .and_then(|v| {
            v.as_str()
                .or_else(|| v.get("email").and_then(Value::as_str))
                .or_else(|| v.get("id").and_then(Value::as_str))
        });
    let plan = root
        .get("plan")
        .or_else(|| root.get("planType"))
        .or_else(|| root.get("tier"))
        .and_then(|v| {
            v.as_str()
                .or_else(|| v.get("name").and_then(Value::as_str))
                .or_else(|| v.get("type").and_then(Value::as_str))
        });
    if account.is_none() && plan.is_none() && group.is_empty() {
        return None;
    }
    let mut h = DefaultHasher::new();
    ("antigravity", account.unwrap_or("default"), plan, group).hash(&mut h);
    Some(h.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn iso8601_parses_utc_and_offsets() {
        assert_eq!(parse_iso8601("1970-01-01T00:00:01Z"), Some(1));
        assert_eq!(parse_iso8601("2026-12-31T12:00:00Z"), Some(1798718400));
        assert_eq!(
            parse_iso8601("2026-12-31T20:00:00+08:00"),
            Some(1798718400)
        );
        assert_eq!(
            parse_iso8601("2026-12-31T12:00:00.500Z"),
            Some(1798718400)
        );
    }

    #[test]
    fn parses_grouped_antigravity_quotas_preferring_gemini() {
        let at = 1798718400;
        let payload = json!({
            "account": {"email": "dev@example.com"},
            "plan": "Google AI Pro",
            "modelCredits": {"balance": 120},
            "quotas": [
                {
                    "modelGroup": "Claude & GPT",
                    "fiveHour": {"remainingPercent": 15, "resetsAt": at + 3600},
                    "weekly": {"remainingPercent": 20, "resetsAt": at + 86400}
                },
                {
                    "modelGroup": "Gemini Pro",
                    "fiveHour": {"remainingPercent": 72, "resetsAt": "2026-12-31T15:00:00Z"},
                    "weekly": {"remainingPercent": 88, "resetsAt": "2027-01-05T12:00:00Z"}
                }
            ]
        });
        let u = parse_antigravity(&payload, at).unwrap();
        assert!(u.has_week);
        assert_eq!(u.pct, 88);
        assert_eq!(u.short.unwrap().pct, 72);
        assert_eq!(u.credits, "120");
        assert!(u.profile.is_some());
    }

    #[test]
    fn parses_flat_row_array_output() {
        let at = 1798718400;
        let payload = json!([
            {"group": "Gemini", "limit": "5-hour", "usedPercent": 35, "resetsAt": at + 7200},
            {"group": "Gemini", "limit": "weekly", "usedPercent": 12, "resetsAt": at + 172800}
        ]);
        let u = parse_antigravity(&payload, at).unwrap();
        assert_eq!(u.short.unwrap().pct, 65);
        assert_eq!(u.pct, 88);
    }

    #[test]
    fn parses_real_agy_cli_usage_json() {
        let at = parse_iso8601("2026-12-31T13:00:00Z").unwrap();
        let payload = json!({
            "conversation_id": "",
            "status": "SUCCESS",
            "command": {
                "name": "usage",
                "data": {
                    "groups": [
                        {
                            "name": "Gemini Models",
                            "buckets": [
                                {
                                    "id": "gemini-weekly",
                                    "name": "Weekly Limit Remaining",
                                    "window": "weekly",
                                    "remaining_fraction": 0.95363426,
                                    "reset_time": "2027-01-05T01:55:17Z"
                                },
                                {
                                    "id": "gemini-5h",
                                    "name": "Five Hour Limit Remaining",
                                    "window": "5h",
                                    "remaining_fraction": 0.8978583,
                                    "reset_time": "2026-12-31T16:43:32Z"
                                }
                            ]
                        },
                        {
                            "name": "Claude and GPT models",
                            "buckets": [
                                {"id": "3p-weekly", "window": "weekly", "remaining_fraction": 1},
                                {"id": "3p-5h", "window": "5h", "remaining_fraction": 1}
                            ]
                        }
                    ]
                }
            }
        });
        let u = parse_antigravity(&payload, at).unwrap();
        assert!(u.has_week);
        assert_eq!(u.pct, 95);
        assert_eq!(u.short.unwrap().pct, 90);
        assert_eq!(u.reset, parse_iso8601("2027-01-05T01:55:17Z").unwrap());
        assert_eq!(
            u.short.unwrap().reset,
            Some(parse_iso8601("2026-12-31T16:43:32Z").unwrap())
        );
    }

    #[test]
    fn parses_cli_errors_safely() {
        assert_eq!(
            parse_cli_output("", "Error: Not signed in. Run agy login.", false, 1000).unwrap_err(),
            ReadError::Login
        );
        assert_eq!(
            parse_cli_output("", "HTTP 429 Too Many Requests", false, 1000).unwrap_err(),
            ReadError::Limited
        );
    }
}
