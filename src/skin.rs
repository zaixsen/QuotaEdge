use super::*;
use std::{
    cell::RefCell,
    fs,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::AtomicI32,
};
use windows_sys::Win32::{Graphics::GdiPlus::*, UI::Controls::Dialogs::*};
pub static TONE: AtomicI32 = AtomicI32::new(0);
thread_local! {static CURRENT:RefCell<Option<(String,Rc<[u8]>)>>=const{RefCell::new(None)};}
pub fn picture() -> Option<Rc<[u8]>> {
    if dragon::ANIMATE.load(Relaxed) {
        if let Some(frame) = SEQ.with(|v| {
            let seq = v.borrow();
            seq.1.checked_sub(1).and_then(|i| seq.0.get(i).cloned())
        }) {
            return Some(frame);
        }
    }
    CURRENT.with(|v| v.borrow().as_ref().map(|p| p.1.clone()))
}
thread_local! {
 static SEQ:RefCell<(Vec<Rc<[u8]>>,usize)>=RefCell::new((Vec::new(),0));
}
fn load_frames(name: Option<&str>) {
    let mut frames = Vec::new();
    if let Some(name) = name {
        let folder = dir().join(name).with_extension("frames");
        for i in 1..=59 {
            let p = folder.join(format!("{i:03}.png"));
            let Some(pic) = decode(&p) else { break };
            frames.push(pic);
        }
    }
    SEQ.with(|v| *v.borrow_mut() = (frames, 0));
}
pub fn sequence_len() -> usize {
    SEQ.with(|v| v.borrow().0.len())
}
pub fn advance() {
    SEQ.with(|v| {
        let mut v = v.borrow_mut();
        v.1 = (v.1 + 1) % (v.0.len() + 1);
    });
    dragon::invalidate();
}
fn dir() -> PathBuf {
    path().join("skins")
}
fn names() -> Vec<String> {
    let mut list: Vec<_> = dir()
        .read_dir()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|f| f.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|s| s.to_ascii_lowercase().ends_with(".png"))
        .collect();
    list.sort();
    list.truncate(32);
    list
}
pub fn load() {
    TONE.store(
        fs::read_to_string(path().join("tone"))
            .ok()
            .and_then(|s| s.parse::<i32>().ok())
            .unwrap_or_else(provider::default_tone)
            .clamp(0, 2),
        Relaxed,
    );
    if let Result::Ok(name) = fs::read_to_string(path().join("portrait")) {
        if names().contains(&name) {
            if let Some(data) = decode(&dir().join(&name)) {
                load_frames(Some(&name));
                CURRENT.with(|v| *v.borrow_mut() = Some((name, data)));
            }
        }
    }
}
pub unsafe fn theme(h: HWND, i: i32) {
    TONE.store(i, Relaxed);
    let _ = fs::create_dir_all(path());
    let _ = fs::write(path().join("tone"), i.to_string());
    dragon::invalidate();
    smooth::draw(h, false);
    tray(h, NIM_MODIFY);
}
pub unsafe fn menu(m: HMENU, pet: bool) -> Vec<String> {
    let custom = CreatePopupMenu();
    let colors = CreatePopupMenu();
    let selected = CURRENT.with(|v| v.borrow().as_ref().map(|p| p.0.clone()));
    let item = |sub: HMENU, id, checked: bool, label: &str| {
        let text: Vec<_> = label
            .replace('&', "&&")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        AppendMenuW(
            sub,
            if checked { MF_CHECKED } else { MF_STRING },
            id,
            text.as_ptr(),
        );
    };
    let ring = RING.load(Relaxed);
    item(m, 11, pet && selected.is_none(), provider::pet_label());
    item(m, 9, ring && !pet, "空心圆环");
    item(m, 10, !ring, "竖向进度条");
    AppendMenuW(m, MF_SEPARATOR, 0, null());
    let list = names();
    for (i, n) in list.iter().enumerate() {
        item(
            custom,
            100 + i,
            pet && selected.as_ref() == Some(n),
            &n[..n.len() - 4],
        );
    }
    if !list.is_empty() {
        AppendMenuW(custom, MF_SEPARATOR, 0, null());
    }
    item(custom, 12, false, "导入 PNG 皮肤…");
    item(custom, 13, false, "打开皮肤文件夹");
    item(custom, 14, false, "动画皮肤说明");
    AppendMenuW(
        m,
        MF_POPUP
            | if pet && selected.is_some() {
                MF_CHECKED
            } else {
                0
            },
        custom as usize,
        w!("自定义皮肤"),
    );
    for (i, title) in ["经典 · 绿金红", "星云 · 紫粉", "海盐 · 蓝青"]
        .iter()
        .enumerate()
    {
        item(colors, 22 + i, TONE.load(Relaxed) == i as i32, title);
    }
    AppendMenuW(m, MF_POPUP, colors as usize, w!("额度配色"));
    list
}
pub unsafe fn open_folder(h: HWND) {
    let _ = fs::create_dir_all(dir());
    let p: Vec<_> = dir().as_os_str().encode_wide().chain(Some(0)).collect();
    ShellExecuteW(h, w!("open"), p.as_ptr(), null(), null(), SW_SHOWNORMAL);
}
unsafe fn pick(h: HWND) -> Option<PathBuf> {
    let mut buf = vec![0u16; 32768];
    let mut f: OPENFILENAMEW = zeroed();
    f.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    f.hwndOwner = h;
    f.lpstrFile = buf.as_mut_ptr();
    f.nMaxFile = buf.len() as u32;
    f.lpstrTitle = w!("选择皮肤 · 推荐透明 PNG，比例约 7:5");
    f.lpstrFilter = w!("PNG 图片\0*.png\0\0");
    f.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER;
    if GetOpenFileNameW(&mut f) == 0 {
        return None;
    }
    Some(std::ffi::OsString::from_wide(&buf[..buf.iter().position(|&n| n == 0)?]).into())
}
fn import(p: &Path) -> Option<String> {
    let stem = p
        .file_stem()?
        .to_str()?
        .chars()
        .take(60)
        .collect::<String>();
    if names().len() >= 32 || fs::metadata(p).ok()?.len() > 12 * 1024 * 1024 {
        return None;
    }
    fs::create_dir_all(dir()).ok()?;
    let name = (1..=33)
        .map(|n| {
            if n == 1 {
                format!("{stem}.png")
            } else {
                format!("{stem} ({n}).png")
            }
        })
        .find(|n| !dir().join(n).exists())?;
    let target = dir().join(&name);
    fs::copy(p, &target).ok()?;
    if decode(&target).is_none() {
        let _ = fs::remove_file(&target);
        return None;
    }
    Some(name)
}
pub unsafe fn choose(h: HWND, id: i32, list: &[String]) -> bool {
    let selected = match id {
        11 => None,
        12 => {
            let Some(p) = pick(h) else { return false };
            let Some(n) = import(&p) else {
                MessageBoxW(
                    h,
                    w!("请选择有效的 PNG（最大 12 MB、4096 × 4096），最多保存 32 张。"),
                    w!("导入失败"),
                    MB_OK,
                );
                return false;
            };
            Some(n)
        }
        _ => list.get((id - 100) as usize).cloned(),
    };
    let next = if let Some(n) = selected {
        let Some(data) = decode(&dir().join(&n)) else {
            MessageBoxW(h, w!("无法加载图片，请重新导入。"), w!("Quota Edge"), MB_OK);
            return false;
        };
        Some((n, data))
    } else {
        None
    };
    let _ = fs::create_dir_all(path());
    let _ = fs::write(
        path().join("portrait"),
        next.as_ref().map_or("", |v| v.0.as_str()),
    );
    load_frames(next.as_ref().map(|p| p.0.as_str()));
    CURRENT.with(|v| *v.borrow_mut() = next);
    dragon::invalidate();
    true
}
pub(super) fn decode(p: &Path) -> Option<Rc<[u8]>> {
    use std::io::Read;
    let mut f = fs::File::open(p).ok()?;
    let mut head = [0u8; 24];
    f.read_exact(&mut head).ok()?;
    if f.metadata().ok()?.len() > 12 * 1024 * 1024
        || &head[..8] != b"\x89PNG\r\n\x1a\n"
        || &head[12..16] != b"IHDR"
    {
        return None;
    }
    let w = u32::from_be_bytes(head[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(head[20..24].try_into().ok()?);
    if w.min(h) == 0 || w.max(h) > 4096 {
        return None;
    }
    let ratio = (288. / w as f64).min(204. / h as f64);
    let (dw, dh) = (
        (w as f64 * ratio).round() as i32,
        (h as f64 * ratio).round() as i32,
    );
    let wide: Vec<u16> = p.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let mut token = 0;
        let cfg = GdiplusStartupInput {
            GdiplusVersion: 1,
            SuppressExternalCodecs: 1,
            ..zeroed()
        };
        if GdiplusStartup(&mut token, &cfg, null_mut()) != 0 {
            return None;
        }
        let (mut src, mut dst, mut g) = (null_mut(), null_mut(), null_mut());
        let mut out = vec![0u8; 288 * 204 * 4];
        let ok = GdipLoadImageFromFile(wide.as_ptr(), &mut src) == 0
            && GdipCreateBitmapFromScan0(288, 204, 288 * 4, 0xE200B, out.as_mut_ptr(), &mut dst)
                == 0
            && GdipGetImageGraphicsContext(dst.cast(), &mut g) == 0
            && GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic) == 0
            && GdipDrawImageRectI(g, src, (288 - dw) / 2, 204 - dh, dw, dh) == 0;
        if !g.is_null() {
            GdipDeleteGraphics(g);
        }
        if !dst.is_null() {
            GdipDisposeImage(dst.cast());
        }
        if !src.is_null() {
            GdipDisposeImage(src);
        }
        GdiplusShutdown(token);
        (ok && out.chunks_exact(4).any(|p| p[3] != 0)).then(|| Rc::from(out))
    }
}
#[test]
fn png_import() {
    let p = std::env::current_dir().unwrap().join("art/happy.png");
    let pic = decode(&p).unwrap();
    assert_eq!(pic.len(), 288 * 204 * 4);

    assert!(pic.chunks_exact(4).any(|p| p[3] > 200));
    assert!(decode(Path::new("Cargo.toml")).is_none());
}
#[test]
fn saved_selection() {
    let name = import(&std::env::current_dir().unwrap().join("art/happy.png")).unwrap();
    let list = names();
    let id = 100 + list.iter().position(|n| *n == name).unwrap() as i32;
    unsafe {
        assert!(choose(null_mut(), id, &list));
        let imported = picture().unwrap();
        CURRENT.with(|c| *c.borrow_mut() = None);
        load();
        assert_eq!(picture().unwrap(), imported);
        let parent = CreatePopupMenu();
        menu(parent, true);
        let sub = GetSubMenu(parent, 4);
        assert!(!sub.is_null());
        assert!(GetMenuState(sub, id as u32, MF_BYCOMMAND) & MF_CHECKED != 0);
        DestroyMenu(parent);
        assert!(choose(null_mut(), 11, &list));
        assert!(picture().is_none());
    }
}
#[test]
fn numbered_frames() {
    let folder = dir().join("test.frames");
    fs::create_dir_all(&folder).unwrap();
    fs::copy("art/happy.png", folder.join("001.png")).unwrap();
    fs::copy("art/happy.png", folder.join("003.png")).unwrap();
    load_frames(Some("test.png"));
    assert_eq!(sequence_len(), 1);
    advance();
    assert!(picture().is_some());
    advance();
    assert!(picture().is_none());
    load_frames(None);
}
