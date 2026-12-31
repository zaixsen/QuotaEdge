use super::*;
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    sync::atomic::{AtomicI32, AtomicU32},
};
use windows_sys::Win32::{
    System::Registry::*,
    UI::{Input::KeyboardAndMouse::*, Shell::*},
};
pub const TRAY: u32 = WM_APP + 1;
pub static TASKBAR: AtomicU32 = AtomicU32::new(0);
pub static SIZE: AtomicI32 = AtomicI32::new(100);
pub static PET: AtomicBool = AtomicBool::new(false);
pub static RING: AtomicBool = AtomicBool::new(true);
pub const DIAMETER: i32 = 54;
static LEFT: AtomicBool = AtomicBool::new(false);
static LOCK: AtomicBool = AtomicBool::new(false);
static Y: AtomicI32 = AtomicI32::new(500);
static X: AtomicI32 = AtomicI32::new(0);
thread_local! {static DRAG:Cell<Option<(i32,i32,i32,i32,bool)>>=const{Cell::new(None)};}
pub fn path() -> PathBuf {
    let base = if cfg!(test) {
        std::env::current_dir()
            .unwrap()
            .join(format!("test-config-{}", std::process::id()))
    } else {
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default());
        storage_dir(std::env::current_exe().ok().as_deref(), &local)
    };
    match provider::storage_subdir() {
        Some(sub) => base.join(sub),
        None => base,
    }
}

fn storage_dir(executable: Option<&Path>, local: &Path) -> PathBuf {
    if let Some(directory) = executable.and_then(Path::parent) {
        // Keep an installation on another drive self-contained, including
        // settings, skin files, usage history and the update cache.
        if directory.has_root()
            && local.has_root()
            && directory
                .components()
                .next()
                .zip(local.components().next())
                .is_some_and(|(program, profile)| {
                    !program
                        .as_os_str()
                        .eq_ignore_ascii_case(profile.as_os_str())
                })
        {
            return directory.join("data");
        }
    }
    local.join("QuotaEdge")
}

#[test]
fn storage_follows_an_installation_on_another_drive() {
    let local = Path::new(r"C:\Users\Example\AppData\Local");
    let elsewhere = Path::new(r"D:\Apps\Quota Edge\quota-edge.exe");
    assert_eq!(
        storage_dir(Some(elsewhere), local),
        Path::new(r"D:\Apps\Quota Edge\data")
    );
    let same_drive = Path::new(r"c:\Apps\Quota Edge\quota-edge.exe");
    assert_eq!(
        storage_dir(Some(same_drive), local),
        local.join("QuotaEdge")
    );
}
pub fn status(ok: bool) {
    let _ = std::fs::create_dir_all(path());
    let _ = std::fs::write(
        path().join("status.txt"),
        format!("{} {}", now(), if ok { "ok" } else { "retry" }),
    );
}
pub fn load() {
    skin::load();
    dragon::ANIMATE.store(
        std::fs::read_to_string(path().join("motion"))
            .ok()
            .as_deref()
            != Some("off"),
        Relaxed,
    );
    let shape = std::fs::read_to_string(path().join("shape")).unwrap_or_else(|_| "dragon".into());
    PET.store(shape == "dragon", Relaxed);
    RING.store(shape != "bar", Relaxed);
    Y.store(provider::default_y(), Relaxed);
    if let Ok(s) = std::fs::read_to_string(path().join("position")) {
        let v: Vec<i32> = s
            .split_whitespace()
            .filter_map(|p| p.parse().ok())
            .collect();
        if let [x, y, left, lock, size] = v[..] {
            X.store(x, Relaxed);
            Y.store(y.clamp(0, 1000), Relaxed);
            LEFT.store(left == 1, Relaxed);
            LOCK.store(lock == 1, Relaxed);
            SIZE.store(size.clamp(70, 180), Relaxed);
        }
    }
}
pub fn save() {
    let _ = std::fs::create_dir_all(path());
    let _ = std::fs::write(
        path().join("position"),
        format!(
            "{} {} {} {} {}",
            X.load(Relaxed),
            Y.load(Relaxed),
            LEFT.load(Relaxed) as u8,
            LOCK.load(Relaxed) as u8,
            SIZE.load(Relaxed)
        ),
    );
}
pub(super) unsafe fn work(p: POINT) -> RECT {
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut info);
    info.rcWork
}
pub unsafe fn position(h: HWND, tip: bool) {
    let left = LEFT.load(Relaxed);
    let a = work(POINT {
        x: X.load(Relaxed),
        y: 0,
    });
    let dpi = GetDpiForWindow(h) as i32;
    let px = |n: i32| (n * dpi + 48) / 96;
    let scale = |n: i32| (n * dpi * SIZE.load(Relaxed) + 4800) / 9600;
    let (width, height) = if tip {
        (px(TIP_WIDTH), px(tip_height()))
    } else if PET.load(Relaxed) {
        (scale(88), scale(110))
    } else if RING.load(Relaxed) {
        (scale(DIAMETER), scale(DIAMETER))
    } else {
        (scale(38), scale(98))
    };
    let (x, center) = if tip {
        let mut bar = bounds(GetWindow(h, GW_OWNER));
        if slider::active() {
            let extent = px(if PET.load(Relaxed) {
                159
            } else if RING.load(Relaxed) {
                98
            } else {
                69
            });
            bar.right = bar.left + extent;
            if !left {
                bar.left = a.right - extent;
            }
        }
        (
            if left {
                bar.right + px(7)
            } else {
                bar.left - px(7) - width
            },
            (bar.top + bar.bottom) / 2,
        )
    } else {
        (
            if left { a.left } else { a.right - width },
            a.top + (a.bottom - a.top) * Y.load(Relaxed) / 1000,
        )
    };
    let top = (center - height / 2).min(a.bottom - height).max(a.top);
    SetWindowPos(h, HWND_TOPMOST, x, top, width, height, SWP_NOACTIVATE);
    smooth::draw(h, tip);
}
pub const RESTORE_TIMER: usize = 17;
pub unsafe fn schedule_restore(bar: HWND) {
    // Coalesce notifications while Windows is changing monitors or desktops.
    SetTimer(bar, RESTORE_TIMER, 400, None);
}
pub unsafe fn restore_display(bar: HWND, tip: HWND) {
    KillTimer(bar, RESTORE_TIMER);
    if IsWindowVisible(bar) == 0 || IsIconic(bar) != 0 {
        return;
    }
    if DRAG.get().is_some() || menu_active() || slider::active() {
        schedule_restore(bar);
        return;
    }
    dragon::sync(bar);
    position(bar, false);
    if IsWindowVisible(tip) != 0 {
        position(tip, true);
    }
}
unsafe fn cursor() -> POINT {
    let mut p = zeroed();
    GetCursorPos(&mut p);
    p
}
pub unsafe fn hide_tip(h: HWND) {
    slider::ACTIVE.store(false, Relaxed);
    KillTimer(h, 5);
    KillTimer(h, 2);
    KillTimer(h, 4);
    ShowWindow(TIP.load(Relaxed), SW_HIDE);
}
pub unsafe fn down(h: HWND) {
    redeem::dismiss_panel();
    if LOCK.load(Relaxed) {
        motion::play(h, 5);
        polling::manual(h, false);
        return;
    }
    let p = cursor();
    let b = bounds(h);
    DRAG.set(Some((p.x, p.y, p.x - b.left, p.y - b.top, false)));
    SetCapture(h);
}
pub unsafe fn motion(h: HWND, tip: HWND) {
    if let Some((x, y, dx, dy, moved)) = DRAG.get() {
        let p = cursor();
        if !moved && (x - p.x).abs() + (y - p.y).abs() < 5 {
            return;
        }
        if !moved {
            motion::play(h, 6)
        }
        DRAG.set(Some((x, y, dx, dy, true)));
        hide_tip(h);
        SetWindowPos(
            h,
            HWND_TOPMOST,
            p.x - dx,
            p.y - dy,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOSIZE,
        );
    } else if IsWindowVisible(tip) == 0 && !redeem::panel_open() {
        SetTimer(h, 4, 130, None);
    }
}
pub unsafe fn up(h: HWND) {
    if let Some((_, _, _, _, moved)) = DRAG.take() {
        ReleaseCapture();
        motion::play(h, if moved { 7 } else { 5 });
        if !moved {
            polling::manual(h, false);
            return;
        }
        let p = cursor();
        let b = bounds(h);
        let a = work(p);
        LEFT.store(p.x < (a.left + a.right) / 2, Relaxed);
        X.store((a.left + a.right) / 2, Relaxed);
        Y.store(
            (((b.top + b.bottom) / 2 - a.top) * 1000 / (a.bottom - a.top).max(1)).clamp(0, 1000),
            Relaxed,
        );
        position(h, false);
        save();
    }
}
pub unsafe fn cancel(h: HWND) {
    if let Some((_, _, _, _, moved)) = DRAG.take() {
        if moved {
            motion::play(h, 7)
        }
        position(h, false)
    }
}
pub unsafe fn hover(h: HWND, tip: HWND) {
    KillTimer(h, 4);
    if redeem::panel_open() {
        return;
    }
    if IsWindowVisible(h) != 0 && PtInRect(&bounds(h), cursor()) != 0 && DRAG.get().is_none() {
        reveal(h, tip);
    }
}
pub unsafe fn tray(h: HWND, op: u32) -> bool {
    let mut n: NOTIFYICONDATAW = zeroed();
    n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    n.hWnd = h;
    n.uID = 1;
    if op == NIM_DELETE {
        return Shell_NotifyIconW(op, &n) != 0;
    }
    if !provider::should_own_tray() {
        Shell_NotifyIconW(NIM_DELETE, &n);
        return true;
    }
    n.uCallbackMessage = TRAY;
    n.uFlags = NIF_TIP | NIF_MESSAGE | NIF_ICON;
    let at = now();
    let data = DATA.lock().unwrap();
    let u = data
        .as_ref()
        .filter(|u| u.display_meters(at).focus().is_some());
    let meters = u.map(|u| u.display_meters(at)).unwrap_or_default();
    let label = u.map_or_else(
        || format!("{} · 等待刷新", provider::full_name()),
        |a| {
            if intel::stale(a) {
                format!("缓存 {} · {}", local(a.updated), gauges::tray_text(a, at))
            } else {
                gauges::tray_text(a, at)
            }
        },
    );
    drop(data);
    for (d, s) in n.szTip.iter_mut().zip(label.encode_utf16()) {
        *d = s
    }
    n.hIcon = badge::icon(meters);
    let ok = Shell_NotifyIconW(op, &n) != 0;
    DestroyIcon(n.hIcon);
    ok
}
unsafe fn startup(toggle: bool) -> bool {
    let mut key = zeroed();
    if RegOpenKeyExW(
        HKEY_CURRENT_USER,
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
        0,
        KEY_QUERY_VALUE | KEY_SET_VALUE,
        &mut key,
    ) != 0
    {
        return false;
    }
    let name = provider::startup_value_name();
    let enabled = RegQueryValueExW(key, name, null(), null_mut(), null_mut(), null_mut()) == 0;
    if toggle {
        let result = if enabled {
            RegDeleteValueW(key, name)
        } else {
            let cmd: Vec<u16> = format!(
                "{}\0",
                provider::startup_command(&std::env::current_exe().unwrap())
            )
            .encode_utf16()
            .collect();
            RegSetValueExW(
                key,
                name,
                0,
                REG_SZ,
                cmd.as_ptr() as _,
                (cmd.len() * 2) as u32,
            )
        };
        if result != 0 {
            MessageBoxW(
                null_mut(),
                w!("无法更新登录启动项"),
                w!("Quota Edge"),
                MB_OK,
            );
        }
    }
    RegCloseKey(key);
    enabled
}
pub unsafe fn toggle(h: HWND) {
    redeem::dismiss_panel();
    overview::close();
    hide_tip(h);
    let show = IsWindowVisible(h) == 0;
    if !show {
        ShowWindow(h, SW_HIDE);
    } else {
        position(h, false);
        ShowWindow(h, SW_SHOWNOACTIVATE);
    }
    dragon::sync(h);
    provider::sync_companion_visibility(show);
}
pub unsafe fn set_visible(h: HWND, show: bool) {
    if (IsWindowVisible(h) != 0) == show {
        return;
    }
    redeem::dismiss_panel();
    overview::close();
    hide_tip(h);
    if !show {
        ShowWindow(h, SW_HIDE);
    } else {
        position(h, false);
        ShowWindow(h, SW_SHOWNOACTIVATE);
    }
    dragon::sync(h);
}
unsafe fn build_menu(visible: bool) -> (HMENU, Vec<String>) {
    let m = CreatePopupMenu();
    let flag = |b| if b { MF_CHECKED } else { MF_STRING };
    let group = |name| {
        let sub = CreatePopupMenu();
        AppendMenuW(m, MF_POPUP, sub as usize, name);
        sub
    };
    AppendMenuW(m, MF_STRING, 1, w!("刷新额度"));
    AppendMenuW(m, MF_STRING, 2, w!("打开用量页"));
    AppendMenuW(m, MF_STRING, 36, provider::companion_menu_label());
    AppendMenuW(m, MF_SEPARATOR, 0, null());

    let appearance = group(w!("外观与动效"));
    let skins = skin::menu(appearance, PET.load(Relaxed));
    AppendMenuW(appearance, MF_SEPARATOR, 0, null());
    AppendMenuW(
        appearance,
        flag(dragon::ANIMATE.load(Relaxed)),
        25,
        w!("开启动画"),
    );
    if motion::active() {
        AppendMenuW(
            appearance,
            MF_STRING,
            26,
            if provider::is_antigravity() {
                w!("预览星灵动作")
            } else {
                w!("预览龙娘动作")
            },
        );
    }
    if PET.load(Relaxed) && dragon::ANIMATE.load(Relaxed) {
        AppendMenuW(appearance, MF_STRING, 35, w!("预览满额庆祝"));
    }
    let position = group(w!("大小与位置"));
    AppendMenuW(position, MF_STRING, 8, w!("调整大小…"));
    AppendMenuW(position, flag(LOCK.load(Relaxed)), 4, w!("锁定位置"));
    AppendMenuW(position, MF_STRING, 5, w!("移到右侧中间"));

    let alerts = group(w!("用量与提醒"));
    AppendMenuW(alerts, MF_STRING, 30, w!("用量分析…"));
    AppendMenuW(alerts, flag(intel::alerts()), 31, w!("智能提醒"));
    if !provider::is_antigravity() {
        let auto = DATA
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|u| u.cards.prefs.enabled);
        AppendMenuW(alerts, flag(auto), 34, w!("临期自动用卡…"));
        AppendMenuW(alerts, MF_SEPARATOR, 0, null());
        let tracking = watch::enabled();
        AppendMenuW(alerts, flag(tracking), 27, w!("跟踪重置公告"));
        AppendMenuW(
            alerts,
            if tracking {
                flag(watch::notice::enabled())
            } else {
                MF_GRAYED
            },
            28,
            w!("新消息弹窗"),
        );
        AppendMenuW(alerts, MF_STRING, 29, w!("预览弹窗"));
    }

    AppendMenuW(alerts, MF_SEPARATOR, 0, null());
    AppendMenuW(alerts, flag(intel::history()), 32, w!("在本机记录账号用量"));
    AppendMenuW(alerts, MF_STRING, 33, w!("清除用量记录…"));
    let system = group(w!("启动与更新"));
    AppendMenuW(system, flag(startup(false)), 6, w!("开机自启"));
    AppendMenuW(system, MF_SEPARATOR, 0, null());
    update::menu(system);
    AppendMenuW(m, MF_SEPARATOR, 0, null());
    AppendMenuW(
        m,
        MF_STRING,
        7,
        if visible {
            w!("隐藏悬浮窗")
        } else {
            w!("显示悬浮窗")
        },
    );
    AppendMenuW(m, MF_STRING, 3, provider::exit_menu_label());
    (m, skins)
}
thread_local! {static MENU_OPEN:Cell<bool>=const{Cell::new(false)};}
pub fn menu_active() -> bool {
    MENU_OPEN.get()
}
pub unsafe fn menu(h: HWND) {
    redeem::dismiss_panel();
    MENU_OPEN.set(true);
    hide_tip(h);
    let (m, skins) = build_menu(IsWindowVisible(h) != 0);
    let pt = cursor();
    SetForegroundWindow(h);
    let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, h, null());
    DestroyMenu(m);
    MENU_OPEN.set(false);
    PostMessageW(h, WM_NULL, 0, 0);
    match id {
        1 => polling::manual(h, false),
        2 => usage_page(),
        36 => provider::launch_companion(),
        3 => {
            DestroyWindow(h);
        }
        4 => {
            LOCK.fetch_xor(true, Relaxed);
            save();
        }
        5 => {
            LEFT.store(false, Relaxed);
            X.store(0, Relaxed);
            Y.store(500, Relaxed);
            position(h, false);
            ShowWindow(h, SW_SHOWNOACTIVATE);
            dragon::sync(h);
            dragon::pulse(h, 0);
            save();
        }
        6 => {
            startup(true);
        }
        7 => toggle(h),
        8 => slider::show(h),
        13 => skin::open_folder(h),
        14 => {
            MessageBoxW(h,w!("在皮肤文件夹中放入自己的首帧，例如 小猫.png。\n建立同名文件夹 小猫.frames，依次放入 001.png、002.png 等后续帧。\n\n重新选择这张皮肤即可循环播放，每秒约 24 帧，最多 60 帧。使用相同尺寸的透明 PNG 效果更好。"),w!("PNG 序列帧"),MB_OK);
        }
        25 => dragon::toggle_fx(h),
        26 => {
            if IsWindowVisible(h) == 0 {
                toggle(h);
            }
            motion::play(h, 12);
        }
        27 => {
            watch::toggle(h);
            overview::redraw();
        }
        28 => watch::notice::toggle(),
        29 => watch::notice::preview(h),
        30 => overview::show(h),
        31 => intel::toggle(false),
        34 => {
            SendMessageW(h, WM_COMMAND, 34, 0);
        }
        35 => {
            if IsWindowVisible(h) == 0 {
                toggle(h);
            }
            SendMessageW(h, WM_COMMAND, 35, 0);
        }
        32 | 33 => {
            if id == 33 {
                if MessageBoxW(h,w!("清除本机所有账号的额度记录和智能提醒历史？这不会删除 Codex 提供的 Token 统计。"),w!("清除用量记录"),MB_YESNO|MB_DEFBUTTON2|MB_ICONWARNING)!=IDYES{return}
                if !intel::clear() {
                    MessageBoxW(h, w!("部分记录无法删除。"), w!("用量分析"), MB_OK);
                    return;
                }
            } else {
                intel::toggle(true)
            }
            if let Some(u) = DATA.lock().unwrap().as_mut() {
                intel::update(u, false)
            }
            overview::redraw();
        }
        20 => update::check(h, true),
        21 => {
            update::toggle();
            update::check(h, false);
        }
        22..=24 => skin::theme(h, id - 22),
        9 | 10 | 11 | 12 | 100..=131 => {
            let id = if id == 9 || id == 10 {
                id
            } else {
                if !skin::choose(h, id, &skins) {
                    return;
                }
                11
            };
            PET.store(id == 11, Relaxed);
            RING.store(id != 10, Relaxed);
            position(h, false);
            ShowWindow(h, SW_SHOWNOACTIVATE);
            dragon::sync(h);
            dragon::pulse(h, 0);
            let _ = std::fs::create_dir_all(path());
            let _ = std::fs::write(
                path().join("shape"),
                if id == 11 {
                    "dragon"
                } else if id == 9 {
                    "ring"
                } else {
                    "bar"
                },
            );
        }
        _ => {}
    }
}
#[test]
fn grouped_menu() {
    unsafe fn commands(m: HMENU, ids: &mut Vec<u32>) {
        for i in 0..GetMenuItemCount(m) {
            let child = GetSubMenu(m, i);
            if !child.is_null() {
                commands(child, ids);
                continue;
            }
            let id = GetMenuItemID(m, i);
            if id != 0 && id != u32::MAX {
                ids.push(id);
            }
        }
    }
    unsafe {
        let old_pet = PET.swap(true, Relaxed);
        let old_ring = RING.swap(true, Relaxed);
        let old_fx = dragon::ANIMATE.swap(true, Relaxed);
        for visible in [true, false] {
            let (m, skins) = build_menu(visible);
            assert_eq!(GetMenuItemCount(m), 11); // 9 entries and 2 separators
            let mut ids = Vec::new();
            commands(m, &mut ids);
            ids.sort_unstable();
            let mut expected: Vec<u32> = (1..=14)
                .chain(20..=36)
                .chain(100..100 + skins.len() as u32)
                .collect();
            expected.sort_unstable();
            assert_eq!(ids, expected);
            let mut buf = [0u16; 64];
            let n = GetMenuStringW(m, 7, buf.as_mut_ptr(), 64, MF_BYCOMMAND);
            assert_eq!(
                String::from_utf16_lossy(&buf[..n as usize]),
                if visible {
                    "隐藏悬浮窗"
                } else {
                    "显示悬浮窗"
                }
            );
            for i in 4..=7 {
                assert!(!GetSubMenu(m, i).is_null());
            }
            let appearance = GetSubMenu(m, 4);
            assert_ne!(GetMenuState(appearance, 11, MF_BYCOMMAND) & MF_CHECKED, 0);
            assert_eq!(GetMenuState(appearance, 9, MF_BYCOMMAND) & MF_CHECKED, 0);
            assert_ne!(
                GetMenuState(GetSubMenu(m, 6), 28, MF_BYCOMMAND) & MF_GRAYED,
                0
            );
            DestroyMenu(m);
        }
        PET.store(old_pet, Relaxed);
        RING.store(old_ring, Relaxed);
        dragon::ANIMATE.store(old_fx, Relaxed);
    }
}
