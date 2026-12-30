//! Refreshes are serialized with card redemption. A second click requests
//! one follow-up read, even if optional Token statistics are still loading.
use super::*;
use data::ReadError;
use std::cell::Cell;

pub const RETRY: usize = 18;
pub const DONE: isize = 2;
thread_local! {
    static POLL: Cell<Poll>=Cell::new(Poll::default());
}
#[derive(Default, Clone, Copy)]
struct Poll {
    pending: Option<bool>,
    failures: usize,
}
impl Poll {
    fn queue(&mut self, force: bool) {
        self.pending = Some(force || self.pending.unwrap_or(false));
    }
    fn delay(&mut self, error: Option<ReadError>) -> Option<u32> {
        match error {
            None => {
                self.failures = 0;
                None
            }
            Some(ReadError::Login | ReadError::Start | ReadError::Limited) => {
                self.failures = 0;
                None
            }
            Some(_) => {
                let delay = [15, 30, 60, 120].get(self.failures).copied();
                self.failures = (self.failures + 1).min(4);
                delay
            }
        }
    }
}
static LAST: Mutex<Option<ReadError>> = Mutex::new(None);
// The optional Token reply may lag behind a successful quota response. A
// manual read can end that wait without starting overlapping app servers.
static WAKE: AtomicBool = AtomicBool::new(false);
pub fn interrupt_stats() -> bool {
    WAKE.load(Relaxed)
}
pub fn hint() -> &'static str {
    LAST.lock()
        .unwrap()
        .map_or("等待额度刷新", ReadError::message)
}
pub fn queued() -> bool {
    POLL.get().pending.is_some()
}
pub fn manual(h: HWND, force: bool) {
    if BUSY.load(Relaxed) {
        let mut p = POLL.get();
        p.queue(force);
        POLL.set(p);
        WAKE.store(true, Relaxed);
        unsafe {
            PostMessageW(h, WM_TIMER, 3, 0);
        }
    } else {
        refresh_usage(h, force);
    }
}
pub unsafe fn begin(h: HWND, force: bool) -> bool {
    KillTimer(h, RETRY);
    WAKE.store(false, Relaxed);
    let mut p = POLL.get();
    let queued = p.pending.take();
    POLL.set(p);
    force || queued.unwrap_or(false)
}
pub fn succeeded() {
    *LAST.lock().unwrap() = None;
    FAILED.store(false, Relaxed);
}
pub fn failed(error: ReadError) {
    let mut data = DATA.lock().unwrap();
    // An empty or invalid response can belong to a newly selected account.
    // Discard the old view before a later timeout can mask that transition.
    if matches!(error, ReadError::Login | ReadError::Unusable) {
        *data = None;
    }
    *LAST.lock().unwrap() = Some(error);
    FAILED.store(true, Relaxed);
    drop(data);
    intel::interrupted();
    desktop::status(false);
    // No server payload, account identifiers or credentials in diagnostics.
    let _ = std::fs::write(
        path().join("last-quota-error.txt"),
        format!("{} {error:?}", now()),
    );
}
pub unsafe fn finish(h: HWND) {
    BUSY.store(false, Relaxed);
    let mut p = POLL.get();
    let error = *LAST.lock().unwrap();
    let delay = p.delay(error);
    if error == Some(ReadError::Limited) {
        p.pending = None;
        WAKE.store(false, Relaxed);
    }
    POLL.set(p);
    KillTimer(h, RETRY);
    if FAILED.load(Relaxed) {
        redeem::disarm();
    }
    if p.pending.is_some() {
        refresh(h);
    } else if let Some(seconds) = delay {
        SetTimer(h, RETRY, seconds * 1000, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore]
    fn offline_cache_is_display_only_and_recovery_clears_it() {
        let usage = data::parse(serde_json::json!({"rateLimits":{"primary":{
            "windowDurationMins":10080,"usedPercent":32,"resetsAt":now()+86400
        }}}))
        .unwrap();
        let old = DATA.lock().unwrap().replace(usage);
        let old_failure = FAILED.load(Relaxed);
        let old_error = *LAST.lock().unwrap();
        failed(ReadError::Timeout);
        let cached = smooth::readout();
        assert!(cached.failed && cached.meters.week == Some(68));
        {
            let data = DATA.lock().unwrap();
            let u = data.as_ref().unwrap();
            assert!(intel::stale(u));
            assert!(intel::closing_plan(u, now()).is_none());
        }
        unsafe {
            let (bar, _) = create_pair().unwrap();
            let dc = CreateCompatibleDC(null_mut());
            let ring = RING.swap(true, Relaxed);
            let pixels = smooth::pixels(dc, 108, 108, 192, false);
            let card = smooth::pixels(dc, 2 * TIP_WIDTH, 2 * tip_height(), 192, true);
            for (name, frame) in [("cache-gauge", &pixels), ("cache-details", &card)] {
                std::fs::write(
                    format!("target/{name}.bgra"),
                    frame
                        .iter()
                        .flat_map(|p| p.to_le_bytes())
                        .collect::<Vec<_>>(),
                )
                .unwrap();
            }
            finish(bar);
            assert_ne!(KillTimer(bar, RETRY), 0);
            BUSY.store(true, Relaxed);
            manual(bar, false);
            manual(bar, true);
            assert!(queued());
            assert!(interrupt_stats());
            assert!(begin(bar, false));
            assert!(!queued());
            assert!(!interrupt_stats());
            succeeded();
            finish(bar);
            assert_ne!(pixels, smooth::pixels(dc, 108, 108, 192, false));
            RING.store(ring, Relaxed);
            DeleteDC(dc);
            assert!(!smooth::readout().failed);
            assert_eq!(KillTimer(bar, RETRY), 0);
            DestroyWindow(bar);
        }
        failed(ReadError::Unusable);
        failed(ReadError::Timeout);
        assert_eq!(smooth::readout().meters.focus(), None);
        *DATA.lock().unwrap() = data::parse(serde_json::json!({"rateLimits":{"primary":{
            "windowDurationMins":10080,"usedPercent":17,"resetsAt":now()+86400
        }}}));
        failed(ReadError::Login);
        assert_eq!(smooth::readout().meters.focus(), None);
        *DATA.lock().unwrap() = old;
        *LAST.lock().unwrap() = old_error;
        FAILED.store(old_failure, Relaxed);
    }
    #[test]
    fn queue_keeps_one_followup_and_force_tokens() {
        let mut p = Poll::default();
        p.queue(false);
        p.queue(true);
        p.queue(false);
        assert_eq!(p.pending.take(), Some(true));
        assert_eq!(p.pending, None);
    }
    #[test]
    fn backoff_resets_after_success() {
        let mut p = Poll::default();
        for wait in [Some(15), Some(30), Some(60), Some(120), None, None] {
            assert_eq!(p.delay(Some(ReadError::Timeout)), wait);
        }
        assert_eq!(p.delay(None), None);
        assert_eq!(p.delay(Some(ReadError::Connection)), Some(15));
        assert_eq!(p.delay(Some(ReadError::Limited)), None);
        assert_eq!(p.delay(Some(ReadError::Login)), None);
    }
}
