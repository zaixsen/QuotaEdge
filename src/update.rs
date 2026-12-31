use super::*;
use std::{
    fs,
    io::{Read, Write},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::PathBuf,
    process::Command,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetCapture, IsWindowEnabled};
use windows_sys::Win32::{
    Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE},
    System::SystemInformation::GetSystemDirectoryW,
};
pub const NOTIFY: u32 = WM_APP + 42;
const MANIFEST: &str =
    "https://github.com/zaixsen/QuotaEdge/releases/latest/download/QuotaEdge-update.json";
const ROOT: &str = "https://github.com/zaixsen/QuotaEdge/releases/download";
const VERSION: &str = env!("CARGO_PKG_VERSION");
static ACTIVE: AtomicBool = AtomicBool::new(false);
static RESULT: Mutex<Option<Event>> = Mutex::new(None);
#[derive(Clone, Debug)]
struct Release {
    v: String,
    size: usize,
    hash: String,
}
impl Release {
    fn filename(&self) -> String {
        format!("QuotaEdge-{}-x64-Setup.exe", self.v)
    }
    fn url(&self) -> String {
        format!("{ROOT}/v{}/{}", self.v, self.filename())
    }
}
enum Event {
    Check(bool, Result<Option<Release>, String>),
    Downloaded(bool, Release, Result<PathBuf, String>),
}
fn version(s: &str) -> Option<[u32; 3]> {
    let mut fields = s.split('.');
    let mut nums = [0; 3];
    for v in &mut nums {
        let text = fields.next()?;
        *v = text.parse().ok()?;
        if v.to_string() != text {
            return None;
        }
    }
    fields.next().is_none().then_some(nums)
}
fn unhex<const N: usize>(input: &str) -> Option<[u8; N]> {
    if input.len() != N * 2 || !input.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; N];
    for (n, v) in out.iter_mut().enumerate() {
        *v = u8::from_str_radix(&input[n * 2..n * 2 + 2], 16).ok()?;
    }
    Some(out)
}
fn authentic(r: &Release, signature: &str) -> bool {
    use windows_sys::Win32::Security::Cryptography::{
        BCryptDestroyKey, BCryptImportKeyPair, BCryptVerifySignature, BCRYPT_ECCPUBLIC_BLOB,
        BCRYPT_ECDSA_P256_ALG_HANDLE,
    };
    let Some(public) = unhex::<72>(include_str!("update-public.hex").trim()) else {
        return false;
    };
    let Some(sig) = unhex::<64>(signature) else {
        return false;
    };
    let msg = format!("QuotaEdge-Windows-x64\n{}\n{}\n{}\n", r.v, r.size, r.hash);
    let Some(hash) = digest(msg.as_bytes()) else {
        return false;
    };
    unsafe {
        let mut key = null_mut();
        if BCryptImportKeyPair(
            BCRYPT_ECDSA_P256_ALG_HANDLE,
            null_mut(),
            BCRYPT_ECCPUBLIC_BLOB,
            &mut key,
            public.as_ptr(),
            72,
            0,
        ) != 0
        {
            return false;
        }
        let result = BCryptVerifySignature(key, null(), hash.as_ptr(), 32, sig.as_ptr(), 64, 0);
        BCryptDestroyKey(key);
        result == 0
    }
}
// All URLs are derived from the pinned repository and canonical version.
// The detached signature binds the product, platform, version, size and digest.
fn parse(raw: &[u8], current: &str) -> Result<Option<Release>, String> {
    let j: serde_json::Value = serde_json::from_slice(raw).map_err(|_| "无法读取更新清单。")?;
    let v = j["version"].as_str().ok_or("缺少更新版本。")?;
    let latest = version(v).ok_or("更新版本无效。")?;
    let r = Release {
        v: v.to_owned(),
        size: j["size"]
            .as_u64()
            .filter(|n| (1..=64 * 1024 * 1024).contains(n))
            .ok_or("安装包大小异常。")? as usize,
        hash: j["sha256"]
            .as_str()
            .filter(|s| unhex::<32>(s).is_some())
            .ok_or("缺少有效的 SHA-256 校验值。")?
            .to_owned(),
    };
    if !authentic(&r, j["signature"].as_str().unwrap_or_default()) {
        return Err("更新清单签名无效，已停止更新。".into());
    }
    let current = version(current.split('+').next().unwrap()).ok_or("当前版本号无效。")?;
    Ok((latest > current).then_some(r))
}
fn latest(current: &str) -> Result<Option<Release>, String> {
    let raw = get(MANIFEST, 4096)?;
    parse(&raw, current)
}
pub(super) fn get(url: &str, max: usize) -> Result<Vec<u8>, String> {
    let mut dir = [0u16; 1024];
    let n = unsafe { GetSystemDirectoryW(dir.as_mut_ptr(), 1024) } as usize;
    if n == 0 || n >= dir.len() {
        return Err("无法定位 Windows 系统目录。".into());
    }
    let curl = PathBuf::from(String::from_utf16_lossy(&dir[..n])).join("curl.exe");
    let mut child = Command::new(curl)
        .args([
            "-q",
            "--fail",
            "--silent",
            "--location",
            "--max-redirs",
            "5",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--connect-timeout",
            "12",
            "--max-time",
            if url.starts_with(ROOT) { "120" } else { "25" },
            "--max-filesize",
            &max.to_string(),
            "-A",
            "QuotaEdge-Windows",
            url,
        ])
        .creation_flags(0x08000000)
        .stdout(std::process::Stdio::piped())
        .stdin(std::process::Stdio::null())
        .spawn()
        .map_err(|_| "无法启动 Windows 自带的 curl。")?;
    let mut buf = Vec::new();
    let result = child
        .stdout
        .take()
        .unwrap()
        .take(max as u64 + 1)
        .read_to_end(&mut buf);
    if !child.wait().is_ok_and(|s| s.success()) || result.is_err() || buf.len() > max {
        return Err("连接 GitHub 失败或请求受限，请稍后重试。".into());
    }
    Ok(buf)
}
fn valid(bytes: &[u8], r: &Release) -> bool {
    if bytes.len() != r.size || !bytes.starts_with(b"MZ") {
        return false;
    }
    digest(bytes)
        .is_some_and(|hash| hash.iter().map(|v| format!("{v:02x}")).collect::<String>() == r.hash)
}
pub(crate) fn digest(bytes: &[u8]) -> Option<[u8; 32]> {
    let mut hash = [0u8; 32];
    unsafe {
        if BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            null(),
            0,
            bytes.as_ptr(),
            bytes.len() as u32,
            hash.as_mut_ptr(),
            32,
        ) != 0
        {
            return None;
        }
    }
    Some(hash)
}
fn download(r: &Release, root: PathBuf) -> Result<PathBuf, String> {
    let bytes = get(&r.url(), r.size)?;
    if !valid(&bytes, r) {
        return Err("安装包大小或 SHA-256 校验失败，未运行安装包。".into());
    }
    fs::create_dir_all(&root).map_err(|_| "无法创建更新目录。")?;
    let dir = root.join(format!("{}-{}", now(), std::process::id()));
    fs::create_dir(&dir).map_err(|_| "无法创建更新暂存目录。")?;
    let file = dir.join(r.filename());
    fs::File::create_new(&file)
        .and_then(|mut f| f.write_all(&bytes))
        .map_err(|_| "无法保存安装包。")?;
    Ok(file)
}
// If setup restores the previous build, don't immediately try it again
// every time that build starts. A new release and manual checks bypass this.
fn recent_attempt(record: &str, hash: &str, at: i64) -> bool {
    record.split_once(' ').is_some_and(|(ts, prev)| {
        prev == hash
            && ts
                .parse::<i64>()
                .is_ok_and(|t| (0..6 * 3600).contains(&at.saturating_sub(t)))
    })
}
fn attempt_path() -> PathBuf {
    path().join(if installed() {
        "last-install"
    } else {
        "last-portable-install"
    })
}
fn installed() -> bool {
    let Ok(executable) = std::env::current_exe() else {
        return false;
    };
    if executable
        .parent()
        .is_some_and(|directory| directory.join(".quota-edge-installed").is_file())
    {
        return true;
    }
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return false;
    };
    let default = PathBuf::from(local)
        .join("Programs")
        .join("Quota Edge")
        .join("quota-edge.exe");
    executable
        .as_os_str()
        .eq_ignore_ascii_case(default.as_os_str())
}
fn enabled() -> bool {
    !path().join("no-autoupdate").exists()
        && (installed() || path().join("portable-autoupdate").exists())
}
pub fn toggle() {
    let dir = path();
    let _ = fs::create_dir_all(&dir);
    if enabled() {
        let _ = fs::write(dir.join("no-autoupdate"), b"off");
    } else {
        if !installed() {
            let _ = fs::write(dir.join("portable-autoupdate"), b"on");
        }
        let _ = fs::remove_file(dir.join("no-autoupdate"));
    }
}
fn status(label: &str) {
    let _ = fs::create_dir_all(path());
    let _ = fs::write(
        path().join("update-status.txt"),
        format!("{} {} {label}", now(), VERSION),
    );
}
pub unsafe fn menu(m: HMENU) {
    let busy = ACTIVE.load(Relaxed);
    AppendMenuW(
        m,
        if busy { MF_GRAYED } else { MF_STRING },
        20,
        if busy {
            w!("正在检查或更新…")
        } else {
            w!("检查更新…")
        },
    );
    AppendMenuW(
        m,
        if enabled() { MF_CHECKED } else { MF_STRING },
        21,
        w!("自动下载并安装更新"),
    );
}
fn run(h: HWND, job: impl FnOnce() -> Event + Send + 'static) {
    let hwnd = h as usize;
    thread::spawn(move || {
        *RESULT.lock().unwrap() = Some(job());
        unsafe {
            PostMessageW(hwnd as HWND, NOTIFY, 0, 0);
        }
    });
}
pub fn check(h: HWND, manual: bool) {
    if (!manual && !enabled()) || ACTIVE.swap(true, Relaxed) {
        return;
    }
    run(h, move || Event::Check(manual, latest(VERSION)));
}
unsafe fn message(h: HWND, s: &str, flags: u32) -> i32 {
    let text: Vec<_> = s.encode_utf16().chain(Some(0)).collect();
    MessageBoxW(
        h,
        text.as_ptr(),
        w!("Quota Edge · 软件更新"),
        flags | MB_TOPMOST,
    )
}
fn launch(r: &Release, file: &PathBuf) -> Result<(), String> {
    // Keep the verified installer locked against replacement until Windows creates the process.
    let mut f = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(file)
        .map_err(|_| "无法打开下载文件。")?;
    let mut bytes = Vec::new();
    (&mut f)
        .take(r.size as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "无法读取安装包。")?;
    if !valid(&bytes, r) {
        return Err("磁盘文件校验不一致，已取消更新。".into());
    }
    let me = std::env::current_exe().map_err(|_| "无法定位当前程序。")?;
    let backup = path().join("backup").join(VERSION);
    fs::create_dir_all(&backup)
        .and_then(|_| fs::copy(&me, backup.join("quota-edge.exe")))
        .map_err(|_| "无法备份当前程序，已停止安装。")?;
    for key in ["shape", "position", "portrait", "tone"] {
        let src = path().join(key);
        if src.exists() {
            fs::copy(src, backup.join(key)).map_err(|_| "无法保存设置备份。")?;
        }
    }
    let mut command = Command::new(file);
    command
        .current_dir(file.parent().ok_or("安装包路径异常。")?)
        .args(["/S", "/UPDATE"]);
    let parent = me.parent().ok_or("无法定位程序目录。")?;
    if !installed() {
        if me.file_name() != Some(std::ffi::OsStr::new("quota-edge.exe")) {
            return Err("便携版请保留 quota-edge.exe 文件名后再更新。".into());
        }
        command.arg("/PORTABLE");
    }
    let storage = path();
    if storage.parent() == Some(parent) {
        let temp = storage.join("temp");
        fs::create_dir_all(&temp).map_err(|_| "无法创建更新临时目录。")?;
        command.env("TEMP", &temp).env("TMP", &temp);
    }
    // Pass the current installation directory even for a registered
    // installation. NSIS expects the unquoted /D argument to come last.
    let mut dest = std::ffi::OsString::from("/D=");
    dest.push(parent);
    command.raw_arg(dest);
    fs::write(attempt_path(), format!("{} {}", now(), r.hash)).map_err(|_| "无法保存更新状态。")?;
    if command.spawn().is_err() {
        let _ = fs::remove_file(attempt_path());
        return Err("启动更新失败，原程序将继续运行。".into());
    }
    Ok(())
}
const RETRY_MS: u32 = 15 * 60 * 1000;
pub const APPLY: usize = 16;
unsafe fn failed(h: HWND, manual: bool, e: &str) {
    status("retry");
    if manual {
        message(h, e, MB_OK | MB_ICONWARNING);
    } else if enabled() {
        SetTimer(h, 7, RETRY_MS, None);
    }
}
unsafe fn can_restart(h: HWND, manual: bool) -> bool {
    !BUSY.load(Relaxed)
        && !redeem::busy_for_update()
        && !slider::active()
        && (manual || !overview::visible())
        && IsWindowEnabled(h) != 0
        && GetCapture().is_null()
        && (manual || IsWindowVisible(TIP.load(Relaxed)) == 0)
        && !desktop::menu_active()
}
pub unsafe fn finish(h: HWND) {
    KillTimer(h, APPLY);
    let Some(ev) = RESULT.lock().unwrap().take() else {
        return;
    };
    match ev {
        Event::Check(manual, res) => {
            if manual || enabled() {
                match res {
                    Ok(Some(r))
                        if !manual
                            && fs::read_to_string(attempt_path())
                                .is_ok_and(|s| recent_attempt(&s, &r.hash, now())) =>
                    {
                        status("retry-later");
                    }
                    Ok(Some(r)) => {
                        status("available");
                        let note=format!("发现 Windows 正式版 v{}，当前为 v{}。\n\n立即下载、校验并自动重启 Quota Edge？设置和记录将保留。",r.v,VERSION);
                        if !manual || message(h, &note, MB_YESNO | MB_ICONINFORMATION) == IDYES {
                            status("downloading");
                            run(h, move || {
                                let res = download(&r, path().join("updates"));
                                Event::Downloaded(manual, r, res)
                            });
                            return;
                        }
                    }
                    Ok(None) => {
                        status("current");
                        if manual {
                            message(
                                h,
                                &format!("当前版本 v{}\n未发现更新的 Windows 正式版。", VERSION),
                                MB_OK | MB_ICONINFORMATION,
                            );
                        }
                    }
                    Err(e) => failed(h, manual, &e),
                }
            }
        }
        Event::Downloaded(manual, r, res) => match res {
            Err(e) => failed(h, manual, &e),
            Ok(file) => {
                if !manual && !enabled() {
                    status("cancelled");
                    let _ = fs::remove_file(file);
                } else if !can_restart(h, manual) {
                    status("waiting");
                    *RESULT.lock().unwrap() = Some(Event::Downloaded(manual, r, Ok(file)));
                    SetTimer(h, APPLY, 5000, None);
                    return;
                } else {
                    match launch(&r, &file) {
                        Ok(()) => {
                            status("installing");
                            DestroyWindow(h);
                            return;
                        }
                        Err(e) => failed(h, manual, &e),
                    }
                }
            }
        },
    }
    ACTIVE.store(false, Relaxed);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        assert!(version("1.10.0") > version("1.9.99"));
        for s in ["../1.2", "1.2.3-beta", "1.02.1", "1.2", "1.2.3.4"] {
            assert_eq!(version(s), None)
        }
    }
    #[test]
    fn rollback_cooldown() {
        assert!(recent_attempt("1234 abc", "abc", 1240));
        assert!(!recent_attempt("1234 abc", "xyz", 1240));
        assert!(!recent_attempt("1234 abc", "abc", 1234 + 6 * 3600));
        assert!(!recent_attempt("broken", "abc", 1234));
    }
    #[test]
    fn release_rules() {
        let mut j = serde_json::json!({"version":"1.5.0","size":132,"sha256":"0".repeat(64),"signature":"0".repeat(128)});
        for field in ["1.5.0", "../2.0.0", "1.5.0-beta", "3.2.1", "9.0.1+dev"] {
            j["version"] = field.into();
            assert!(parse(&serde_json::to_vec(&j).unwrap(), "1.4.0").is_err());
        }
        assert!(unhex::<32>(&"aa".repeat(32)).is_some());
        assert!(unhex::<32>(&"gg".repeat(32)).is_none());
        assert!(unhex::<32>(&"11".repeat(31)).is_none());
    }
    // Accept the actual release artifact with the pinned production key. This
    // uses local files only and never launches an installer.
    #[test]
    fn signed_package() {
        let Some(dir) = std::env::var_os("QUOTA_TEST_PACKAGE").map(PathBuf::from) else {
            return;
        };
        let raw = fs::read(dir.join("QuotaEdge-update.json")).unwrap();
        let r = parse(&raw, "1.4.0").unwrap().unwrap();
        assert_eq!(r.v, VERSION);
        assert!(parse(&raw, VERSION).unwrap().is_none());
        assert!(parse(&raw, "99.0.0").unwrap().is_none());
        let mut installer = fs::read(dir.join(r.filename())).unwrap();
        assert!(valid(&installer, &r));
        installer[66] ^= 1;
        assert!(!valid(&installer, &r));
        for (key, bad) in [
            ("version", "2.9.1".into()),
            ("sha256", "a".repeat(64).into()),
            ("size", serde_json::json!(r.size + 1)),
            ("signature", "e".repeat(128).into()),
        ] {
            let mut v: serde_json::Value = serde_json::from_slice(&raw).unwrap();
            v[key] = bad;
            assert!(parse(&serde_json::to_vec(&v).unwrap(), "1.0.0").is_err());
        }
        println!(
            "Verified signed local update {} and rejected modified payloads",
            r.v
        );
    }
    #[test]
    #[ignore]
    fn live_download() {
        let r = latest("0.0.0").unwrap().unwrap();
        let file = download(&r, std::env::current_dir().unwrap().join("test-download")).unwrap();
        let mut b = fs::read(file).unwrap();
        assert!(valid(&b, &r));
        b[42] ^= 1;
        assert!(!valid(&b, &r));
        println!("verified {} {}", r.v, r.hash);
    }
}
#[test]
fn update_toggle() {
    let before = enabled();
    toggle();
    assert_ne!(before, enabled());
    toggle();
    assert_eq!(before, enabled());
}
