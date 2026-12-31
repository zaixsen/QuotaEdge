use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub pct: i64,
    pub reset: Option<i64>,
}
impl Window {
    fn read(v: &Value, mins: i64) -> Option<Self> {
        if v["windowDurationMins"].as_i64() != Some(mins) {
            return None;
        }
        let reset = v["resetsAt"]
            .as_i64()
            .filter(|t| *t > 0 && *t < 253402300800);
        if mins == 10080 && reset.is_none() {
            return None;
        }
        Some(Self {
            pct: left(v)?,
            reset,
        })
    }
    pub fn current(self, at: i64) -> bool {
        self.reset.is_none_or(|t| t > at)
    }
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Meters {
    pub five: Option<i64>,
    pub week: Option<i64>,
}
impl Meters {
    pub fn focus(self) -> Option<i64> {
        self.five.or(self.week)
    }
    pub fn dual(self) -> bool {
        self.five.is_some() && self.week.is_some()
    }
}
#[derive(Debug)]
pub struct Usage {
    pub profile: Option<u64>,
    pub report: crate::intel::Report,
    pub pct: i64,
    pub reset: i64,
    pub credits: String,
    pub cards: Cards,
    pub has_week: bool,
    pub short: Option<Window>,
    pub updated: i64,
}
impl Usage {
    // pct/reset describe the weekly window when available. Never store the
    // fallback five-hour reading in the weekly history or use it for card plans.
    pub fn week(&self) -> Option<Window> {
        self.has_week.then_some(Window {
            pct: self.pct,
            reset: Some(self.reset),
        })
    }
    pub fn next_reset(&self, at: i64) -> Option<i64> {
        [self.short, self.week()]
            .into_iter()
            .flatten()
            .filter_map(|w| w.reset)
            .filter(|&t| t > at)
            .min()
    }
    pub fn meters(&self, at: i64) -> Meters {
        if at - self.updated > 600 {
            return Meters::default();
        }
        self.valid_windows(at)
    }
    // Display only. Never extend the freshness window for alerts or card use.
    pub fn display_meters(&self, at: i64) -> Meters {
        if at - self.updated > 1800 {
            return Meters::default();
        }
        self.valid_windows(at)
    }
    fn valid_windows(&self, at: i64) -> Meters {
        Meters {
            five: self.short.filter(|w| w.current(at)).map(|w| w.pct),
            week: self.week().filter(|w| w.current(at)).map(|w| w.pct),
        }
    }
}
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
fn left(v: &Value) -> Option<i64> {
    Some((100. - v["usedPercent"].as_f64()?).clamp(0., 100.).round() as i64)
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Expiry {
    Timed(i64),
    Unlimited,
    Unknown,
}
#[derive(Debug, Default)]
pub struct Cards {
    count: Option<u64>,
    pub target: Option<crate::redeem::Card>,
    pub prefs: crate::redeem::Prefs,
    // Expiry and optional grant time, ordered by expiry. No redemption IDs.
    deadlines: Vec<(i64, i64)>,
    permanent: u64,
}
#[derive(Debug, PartialEq)]
pub struct CardView {
    pub count: Option<u64>,
    pub next: Option<Expiry>,
    pub partial: bool,
}
impl Cards {
    pub fn read(summary: &Value, at: i64) -> Self {
        let mut cards = Self {
            count: summary["availableCount"].as_u64(),
            ..Self::default()
        };
        if cards.count.unwrap_or(0) == 0 {
            return cards;
        }
        for row in summary["credits"].as_array().into_iter().flatten() {
            if row["status"] != "available" {
                continue;
            }
            match row.get("expiresAt") {
                Some(Value::Null) => cards.permanent += 1,
                Some(v) => {
                    if let Some(t) = v.as_i64().filter(|t| *t > at) {
                        let grant = row["grantedAt"]
                            .as_i64()
                            .filter(|g| (1..=at).contains(g))
                            .unwrap_or(0);
                        cards.deadlines.push((t, grant))
                    }
                }
                None => {}
            }
        }
        cards.deadlines.sort_unstable();
        cards.target = crate::redeem::candidate(summary, at).map(|(card, _)| card);
        cards
    }
    pub fn grant_for(&self, expires: i64) -> i64 {
        self.deadlines
            .iter()
            .find(|d| d.0 == expires)
            .map_or(0, |d| d.1)
    }
    // The service can return fewer details than availableCount. Keep only
    // timestamps and counts so an open popup can advance without another query.
    pub fn view(&self, at: i64) -> CardView {
        let elapsed = self.deadlines.partition_point(|&(t, _)| t <= at);
        let count = self.count.map(|n| n.saturating_sub(elapsed as u64));
        let partial = self.count.unwrap_or(0) > self.deadlines.len() as u64 + self.permanent;
        let next = match count {
            None | Some(0) => None,
            _ => Some(match self.deadlines.get(elapsed) {
                Some(&(t, _)) => Expiry::Timed(t),
                None if partial => Expiry::Unknown,
                None => Expiry::Unlimited,
            }),
        };
        CardView {
            count,
            next,
            partial,
        }
    }
}
#[test]
fn card_expiry_rollover() {
    use serde_json::json;
    let cards = Cards::read(
        &json!({"availableCount":4,"credits":[
            {"status":"redeemed","expiresAt":11},
            {"status":"available","expiresAt":5},
            {"status":"available","expiresAt":40},
            {"status":"available","expiresAt":20},
            {"status":"available","expiresAt":20},
            {"status":"available","expiresAt":null}
        ]}),
        10,
    );
    assert_eq!(
        cards.view(10),
        CardView {
            count: Some(4),
            next: Some(Expiry::Timed(20)),
            partial: false
        }
    );
    assert_eq!(
        cards.view(20),
        CardView {
            count: Some(2),
            next: Some(Expiry::Timed(40)),
            partial: false
        }
    );
    assert_eq!(
        cards.view(40),
        CardView {
            count: Some(1),
            next: Some(Expiry::Unlimited),
            partial: false
        }
    );
}
#[test]
fn card_expiry_partial() {
    use serde_json::json;
    let c = Cards::read(
        &json!({"availableCount":2,"credits":[{"status":"available","expiresAt":30}]}),
        10,
    );
    assert!(c.view(10).partial);
    assert_eq!(c.view(10).next, Some(Expiry::Timed(30)));
    assert_eq!(c.view(30).next, Some(Expiry::Unknown));
    assert_eq!(
        Cards::read(&json!({"availableCount":0}), 10).view(10).next,
        None
    );
    assert_eq!(
        Cards::read(&json!({"availableCount":1}), 10).view(10).next,
        Some(Expiry::Unknown)
    );
}
pub(super) fn parse(r: Value) -> Option<Usage> {
    // Some clients split the two windows between the named and legacy
    // Codex views. Never mix in unrelated model-specific buckets.
    let named = &r["rateLimitsByLimitId"]["codex"];
    let legacy = &r["rateLimits"];
    let same_bucket = legacy["limitId"].as_str().is_none_or(|id| id == "codex");
    let b = if named.is_object() {
        named
    } else if same_bucket {
        legacy
    } else {
        return None;
    };
    let updated = now();
    let window = |mins| {
        let find = |bucket: &Value| {
            ["primary", "secondary"]
                .into_iter()
                .filter_map(|slot| Window::read(&bucket[slot], mins))
                .find(|w| w.current(updated))
        };
        find(b).or_else(|| {
            if named.is_object() && same_bucket {
                find(legacy)
            } else {
                None
            }
        })
    };
    let week = window(10080);
    let short = window(300);
    let primary = week.or(short)?;
    let c = &b["credits"];
    let credits = if c["unlimited"] == true {
        "不限".into()
    } else {
        c["balance"].as_str().unwrap_or("—").to_string()
    };
    let mut cards = Cards::read(&r["rateLimitResetCredits"], updated);
    let profile = r["accountId"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(|id| {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (id, b["planType"].as_str()).hash(&mut h);
            h.finish()
        });
    if let Some(owner) = profile {
        cards.prefs = crate::redeem::load(owner);
    }
    Some(Usage {
        profile,
        report: Default::default(),
        pct: primary.pct,
        reset: primary.reset.unwrap_or_default(),
        has_week: week.is_some(),
        credits,
        cards,
        short,
        updated,
    })
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadError {
    Start,
    Connection,
    Timeout,
    Login,
    Limited,
    Service,
    Unusable,
}
impl ReadError {
    fn from_rpc(error: &Value) -> Self {
        let message = error["message"].as_str().unwrap_or("").to_ascii_lowercase();
        let has = |terms: &[&str]| terms.iter().any(|t| message.contains(t));
        let status = |code: i64| {
            [
                &error["code"],
                &error["data"]["status"],
                &error["data"]["statusCode"],
            ]
            .iter()
            .any(|v| {
                v.as_i64() == Some(code)
                    || v.as_str().and_then(|s| s.parse::<i64>().ok()) == Some(code)
            })
        };
        if status(401)
            || has(&[
                "401 unauthorized",
                "status 401",
                "http 401",
                "sign-in required",
                "not signed in",
                "requires authentication",
                "requires a chatgpt",
                "not logged in",
                "login required",
                "authentication required",
                "please log in",
                "sign in again",
                "token expired",
                "not authenticated",
                "invalid_grant",
            ])
        {
            Self::Login
        } else if status(429)
            || has(&[
                "429 too many",
                "too many requests",
                "http 429",
                "status 429",
                "status: 429",
            ])
        {
            Self::Limited
        } else if has(&["timed out", "timeout", "deadline exceeded"]) {
            Self::Timeout
        } else if has(&["connect", "network", "sending request", "dns"]) {
            Self::Connection
        } else {
            Self::Service
        }
    }
    pub fn retry_immediately(self) -> bool {
        matches!(self, Self::Timeout | Self::Connection | Self::Service)
    }
    pub fn message(self) -> &'static str {
        crate::provider::error_message(self)
    }
    pub(crate) fn codex_message(self) -> &'static str {
        match self {
            Self::Start => "无法启动 Codex",
            Self::Login => "请重新登录 Codex",
            Self::Connection => "连接中断，自动重试",
            Self::Timeout => "读取超时，自动重试",
            Self::Unusable => "暂无有效额度，自动重试",
            Self::Service => "读取失败，自动重试",
            Self::Limited => "请求受限，稍后重试",
        }
    }
}
fn reply(lines: &mut std::io::Lines<impl BufRead>, id: i32) -> Result<Value, ReadError> {
    for line in lines.by_ref() {
        let line = line.map_err(|_| ReadError::Connection)?;
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if v["id"] == id {
            if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
                return Err(ReadError::from_rpc(e));
            }
            return v.get("result").cloned().ok_or(ReadError::Unusable);
        }
    }
    Err(ReadError::Connection)
}
pub(super) fn receive(lines: &mut std::io::Lines<impl BufRead>, id: i32) -> Option<Value> {
    reply(lines, id).ok()
}
pub(super) fn read_limits(
    input: &mut impl Write,
    lines: &mut std::io::Lines<impl BufRead>,
) -> Option<Value> {
    request_limits(input, lines).ok()
}
fn request_limits(
    input: &mut impl Write,
    lines: &mut std::io::Lines<impl BufRead>,
) -> Result<Value, ReadError> {
    let init = serde_json::json!({
        "id": 1, "method": "initialize",
        "params": {"clientInfo": {"name": "quota-edge", "version": env!("CARGO_PKG_VERSION")}}
    });
    writeln!(input, "{init}").map_err(|_| ReadError::Connection)?;
    reply(lines, 1)?;
    input
        .write_all(
            br#"{"method":"initialized","params":{}}
{"id":2,"method":"account/rateLimits/read","params":{}}
"#,
        )
        .map_err(|_| ReadError::Connection)?;
    reply(lines, 2)
}
fn protocol(
    mut input: impl Write,
    output: impl std::io::Read,
    quota: mpsc::Sender<Result<Usage, ReadError>>,
    force_tokens: bool,
) -> Option<crate::intel::Tokens> {
    let mut lines = BufReader::new(output).lines();
    let current = match request_limits(&mut input, &mut lines)
        .and_then(|r| parse(r).ok_or(ReadError::Unusable))
    {
        Ok(u) => u,
        Err(e) => {
            let _ = quota.send(Err(e));
            return None;
        }
    };
    let needs_tokens = force_tokens || crate::intel::need_tokens(current.profile);
    quota.send(Ok(current)).ok()?;
    if !needs_tokens {
        return None;
    }
    input
        .write_all(b"{\"id\":3,\"method\":\"account/usage/read\",\"params\":{}}\n")
        .ok()?;
    crate::intel::Tokens::parse(receive(&mut lines, 3)?)
}
#[cfg(windows)]
pub fn executable() -> Option<std::path::PathBuf> {
    std::env::var_os("QUOTA_EDGE_CODEX")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            let root = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
                .join(r"OpenAI\Codex\bin");
            std::fs::read_dir(root)
                .ok()?
                .flatten()
                .map(|x| x.path().join("codex.exe"))
                .filter(|p| p.is_file())
                .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
        })
        .or_else(|| {
            let path = std::env::var_os("PATH")?;
            std::env::split_paths(&path)
                .filter(|dir| dir.is_absolute())
                .map(|dir| dir.join("codex.exe"))
                .find(|exe| exe.is_file())
        })
        .filter(|exe| exe.is_absolute() && exe.is_file())
}
#[cfg(target_os = "macos")]
pub fn executable() -> Option<std::path::PathBuf> {
    use std::{os::unix::fs::PermissionsExt, path::PathBuf};
    let runnable = |p: &PathBuf| {
        p.is_absolute()
            && p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if let Some(path) = std::env::var_os("QUOTA_EDGE_CODEX") {
        return Some(PathBuf::from(path)).filter(runnable);
    }
    let mut candidates = vec![
        PathBuf::from("/Applications/Codex.app/Contents/Resources/codex"),
        PathBuf::from("/Applications/ChatGPT.app/Contents/Resources/codex"),
        PathBuf::from("/opt/homebrew/bin/codex"),
        PathBuf::from("/usr/local/bin/codex"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        candidates.push(home.join("Applications/Codex.app/Contents/Resources/codex"));
        candidates.push(home.join(".local/bin/codex"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|d| d.join("codex")));
    }
    candidates.into_iter().find(runnable)
}
pub(super) fn connect() -> Option<std::process::Child> {
    let exe = executable()?;
    let mut command = Command::new(exe);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    #[cfg(target_os = "macos")]
    command.current_dir("/").env(
        "PATH",
        format!(
            "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:{}",
            std::env::var("PATH").unwrap_or_default()
        ),
    );
    command
        .arg("app-server")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}
// A valid quota is a success even if the optional statistics fail.
pub fn read(
    force_tokens: bool,
    publish: impl FnOnce(Usage),
) -> Result<Option<crate::intel::Tokens>, ReadError> {
    if crate::provider::is_antigravity() {
        return crate::provider::read_antigravity(publish);
    }
    let mut child = connect().ok_or(ReadError::Start)?;
    let (tx, rx) = mpsc::channel();
    let (stats, extra) = mpsc::channel();
    let (i, o) = (
        child.stdin.take().ok_or(ReadError::Start)?,
        child.stdout.take().ok_or(ReadError::Start)?,
    );
    thread::spawn(move || {
        let _ = stats.send(protocol(i, o, tx, force_tokens));
    });
    let result = rx
        .recv_timeout(Duration::from_secs(18))
        .map_err(|e| match e {
            mpsc::RecvTimeoutError::Timeout => ReadError::Timeout,
            mpsc::RecvTimeoutError::Disconnected => ReadError::Connection,
        })
        .and_then(|value| value)
        .map(|current| {
            publish(current);
            let until = std::time::Instant::now() + Duration::from_secs(30);
            loop {
                let left = until.saturating_duration_since(std::time::Instant::now());
                if left.is_zero() || crate::polling::interrupt_stats() {
                    break extra.try_recv().ok().flatten();
                }
                match extra.recv_timeout(left.min(Duration::from_millis(200))) {
                    Ok(stats) => break stats,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break None,
                }
            }
        });
    let _ = child.kill();
    let _ = child.wait();
    result
}
#[test]
fn supports_week_in_either_slot() {
    for key in ["primary", "secondary"] {
        let v = serde_json::json!({"rateLimits":{key:{"windowDurationMins":10080,"usedPercent":89,"resetsAt":now()+1000}}});
        let u = parse(v).unwrap();
        assert_eq!(u.pct, 11);
        assert!(u.short.is_none());
        assert_eq!(u.cards.view(now()).count, None);
    }
    assert!(parse(Value::Null).is_none());
}
#[test]
fn quota_survives_missing_statistics() {
    let (tx, rx) = mpsc::channel();
    let responses = br#"{"id":1,"result":{}}
{"id":2,"result":{"rateLimits":{"secondary":{"windowDurationMins":10080,"usedPercent":7,"resetsAt":4102444800}}}}
{"id":3,"error":{"code":-32601}}
"#;
    let mut out = Vec::new();
    assert!(protocol(&mut out, &responses[..], tx, true).is_none());
    assert_eq!(rx.recv().unwrap().unwrap().pct, 93);
    assert!(String::from_utf8(out)
        .unwrap()
        .contains("account/usage/read"));
}
#[test]
fn only_display_can_reuse_unexpired_quota() {
    let t = now();
    let u = parse(serde_json::json!({"rateLimits":{
        "primary":{"windowDurationMins":300,"usedPercent":30,"resetsAt":t+720},
        "secondary":{"windowDurationMins":10080,"usedPercent":10,"resetsAt":t+3600}
    }}))
    .unwrap();
    assert_eq!(u.meters(t + 610), Meters::default());
    assert_eq!(
        u.display_meters(t + 610),
        Meters {
            five: Some(70),
            week: Some(90)
        }
    );
    assert_eq!(
        u.display_meters(t + 720),
        Meters {
            five: None,
            week: Some(90)
        }
    );
    assert_eq!(u.display_meters(t + 1810), Meters::default());
}
#[test]
fn expired_reply_is_not_a_success_and_fresh_alias_wins() {
    let old = serde_json::json!({"windowDurationMins":10080,"usedPercent":99,"resetsAt":now()-10});
    let current =
        serde_json::json!({"windowDurationMins":10080,"usedPercent":32,"resetsAt":now()+7200});
    let bad = serde_json::json!({"rateLimits":{"primary":old}});
    assert!(parse(bad.clone()).is_none());
    let u=parse(serde_json::json!({"rateLimitsByLimitId":{"codex":{"primary":old}},"rateLimits":{"primary":current}})).unwrap();
    assert_eq!(u.meters(now()).week, Some(68));
    let mut out = Vec::new();
    let (tx, rx) = mpsc::channel();
    let wire = format!(
        "{}\n{}\n",
        serde_json::json!({"id":1,"result":{}}),
        serde_json::json!({"id":2,"result":bad})
    );
    assert!(protocol(&mut out, wire.as_bytes(), tx, false).is_none());
    assert_eq!(rx.recv().unwrap().unwrap_err(), ReadError::Unusable);
}
#[test]
fn rpc_failures_have_safe_categories() {
    for (message, expected) in [
        ("connection timed out", ReadError::Timeout),
        ("network unreachable", ReadError::Connection),
        ("401 Unauthorized", ReadError::Login),
        ("Too many requests", ReadError::Limited),
        ("HTTP status 429", ReadError::Limited),
        ("other service issue", ReadError::Service),
    ] {
        let s = serde_json::json!({"id":2,"error":{"message":message}}).to_string();
        let mut lines = s.as_bytes().lines();
        assert_eq!(reply(&mut lines, 2).unwrap_err(), expected);
    }
}
#[test]
fn rpc_status_is_respected_before_retry() {
    for field in [
        serde_json::json!({"status":429}),
        serde_json::json!({"statusCode":"429"}),
    ] {
        let e = ReadError::from_rpc(
            &serde_json::json!({"code":-32000,"message":"request failed","data":field}),
        );
        assert_eq!(e, ReadError::Limited);
        assert!(!e.retry_immediately());
    }
    assert!(!ReadError::Unusable.retry_immediately());
    assert!(!ReadError::Login.retry_immediately());
    assert!(ReadError::Timeout.retry_immediately());
}
#[test]
fn plus_uses_durations_and_independent_resets() {
    use serde_json::json;
    let at = now();
    let short = json!({"windowDurationMins":300,"usedPercent":68,"resetsAt":at+90});
    let week = json!({"windowDurationMins":10080,"usedPercent":22,"resetsAt":at+420});
    for payload in [
        json!({"rateLimits":{"planType":"plus","primary":short,"secondary":week}}),
        json!({"rateLimitsByLimitId":{"codex":{"primary":week,"secondary":short}}}),
        json!({"rateLimitsByLimitId":{"codex":{"primary":week}},
               "rateLimits":{"limitId":"codex","primary":short}}),
    ] {
        let mut u = parse(payload).unwrap();
        assert_eq!(
            u.meters(at),
            Meters {
                five: Some(32),
                week: Some(78)
            }
        );
        assert_eq!(u.pct, 78);
        assert_eq!(u.next_reset(at), Some(at + 90));
        assert_eq!(
            u.meters(at + 90),
            Meters {
                five: None,
                week: Some(78)
            }
        );
        assert_eq!(u.next_reset(at + 90), Some(at + 420));
        assert_eq!(u.next_reset(at + 420), None);
        assert_eq!(u.meters(at + 420), Meters::default());
        u.reset = at + 10;
        assert_eq!(
            u.meters(at + 10),
            Meters {
                five: Some(32),
                week: None
            }
        );
        u.reset = at + 86400;
        assert_eq!(u.meters(u.updated + 601), Meters::default());
    }
    let other = parse(json!({"rateLimitsByLimitId":{"codex":{"primary":week}},
                "rateLimits":{"limitId":"other","primary":short}}))
    .unwrap();
    assert_eq!(other.meters(at).focus(), Some(78));
    assert!(other.short.is_none());
}
#[test]
fn five_hours_without_week_has_no_weekly_advice() {
    use serde_json::json;
    for used in [0, 100] {
        let mut u = parse(json!({"rateLimits":{"secondary":{
            "windowDurationMins":300,"usedPercent":used,"resetsAt":null}},
            "rateLimitResetCredits":{"availableCount":1,"credits":[
            {"status":"available","expiresAt":now()+900}]}}))
        .unwrap();
        assert_eq!(
            u.meters(now()),
            Meters {
                five: Some(100 - used),
                week: None
            }
        );
        assert!(!u.has_week);
        assert!(u.next_reset(now()).is_none());
        crate::intel::update(&mut u, false);
        assert!(!u.report.saved);
        assert!(crate::intel::plan(&u, now()).is_none());
        assert!(crate::intel::take_alert(&mut u).is_none());
    }
    assert!(
        parse(json!({"rateLimits":{"primary":{"windowDurationMins":60,"usedPercent":20}}}))
            .is_none()
    );
    assert!(parse(json!({"rateLimits":{"primary":{"windowDurationMins":300}}})).is_none());
}
