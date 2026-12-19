#[path = "../src/colors.rs"]
mod colors;
#[path = "../src/data.rs"]
mod data;

use std::ffi::{c_char, CString};

#[no_mangle]
pub extern "C" fn qe_color(percent: i32, light: bool) -> u32 {
    if light {
        colors::light_color(percent)
    } else {
        colors::quota_color(percent)
    }
}

#[no_mangle]
pub extern "C" fn qe_query() -> *mut c_char {
    let json = match data::read() {
        Some(u) => serde_json::json!({
            "remaining":u.pct, "reset":u.reset, "credits":u.credits,
            "cards":u.cards, "short":u.short, "updated":u.updated
        }),
        None if data::executable().is_none() => {
            serde_json::json!({"error":"请先安装 Codex 或 Codex CLI"})
        }
        None => serde_json::json!({"error":"请检查网络、Codex 登录状态和周额度"}),
    };
    CString::new(json.to_string()).unwrap().into_raw()
}

/// # Safety
/// The pointer must come from qe_query and be released exactly once.
#[no_mangle]
pub unsafe extern "C" fn qe_free(p: *mut c_char) {
    if !p.is_null() {
        drop(CString::from_raw(p));
    }
}
