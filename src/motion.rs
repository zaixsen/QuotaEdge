use super::*;
use std::cell::Cell;
const LEN: [usize; 12] = [48, 16, 32, 32, 24, 40, 32, 24, 48, 48, 48, 56];
// Each row is a timed path through the new six-drawing action sets.
const KEYS: [&[u8]; 12] = [
    &[24, 25, 26, 27, 28, 29, 29, 28, 27, 26, 25, 24],
    &[
        30, 30, 31, 32, 33, 34, 35, 35, 34, 33, 32, 31, 30, 30, 30, 30,
    ],
    &[18, 19, 20, 21, 22, 23, 23, 22, 21, 20, 19, 18],
    &[
        0, 1, 2, 3, 4, 5, 5, 4, 3, 2, 1, 0, 0, 1, 2, 3, 4, 5, 5, 4, 3, 2, 1, 0,
    ],
    &[38, 37, 36, 37, 38, 39, 40, 39, 38, 41, 41, 38],
    &[
        6, 7, 8, 9, 10, 11, 11, 10, 9, 9, 10, 11, 11, 10, 9, 10, 9, 8, 7, 6,
    ],
    &[44, 43, 42, 42, 43, 44, 45, 46, 47, 47, 46, 45],
    &[12, 12, 13, 14, 14, 15, 16, 16, 16, 17, 17, 17],
    &[48, 49, 50, 51, 52, 53, 53, 52, 51, 50, 49, 48],
    &[54, 55, 56, 57, 57, 57, 58, 59],
    &[60, 61, 62, 63, 64, 65],
    &[66, 67, 67, 68, 69, 69, 70, 70, 70, 71, 71, 24, 24, 24],
];
const N: usize = 288 * 204 * 4;
static ART: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
pub fn sprite(id: usize) -> &'static [u8] {
    let atlas = ART.get_or_init(|| {
        let folder = path().join("skins/actions");
        if folder.join("000.png").exists() {
            let mut out = Vec::with_capacity(72 * N);
            for i in 0..72 {
                if let Some(frame) = skin::decode(&folder.join(format!("{i:03}.png"))) {
                    out.extend_from_slice(&frame)
                } else {
                    break;
                }
            }
            if out.len() == 72 * N {
                return out;
            }
        }
        Vec::new()
    });
    if atlas.is_empty() {
        const SIZE: usize = 192 * 136 * 4;
        if provider::is_antigravity() {
            static GEMINI: &[u8; 72 * SIZE] = include_bytes!("../art/gemini_poses.bin");
            return &GEMINI[id * SIZE..(id + 1) * SIZE];
        }
        static BUILTIN: &[u8; 72 * SIZE] = include_bytes!("../art/poses.bin");
        return &BUILTIN[id * SIZE..(id + 1) * SIZE];
    }
    &atlas[id * N..(id + 1) * N]
}
#[derive(Clone, Copy, Default)]
struct Player {
    a: usize,
    t: usize,
    cycle: usize,
    demo: bool,
    held: bool,
    gaze: Option<u8>,
    tier: u8,
}
thread_local! {static P:Cell<Player>=Cell::new(Player::default());}
fn tier() -> u8 {
    let d = DATA.lock().unwrap();
    match d.as_ref().filter(|u| !intel::stale(u)) {
        Some(u) => intel::mood(u),
        None => 1,
    }
}
impl Player {
    fn start(&mut self, a: usize) {
        self.a = a;
        self.t = 0;
        self.gaze = None;
    }
    fn frame(self) -> (usize, i32) {
        let k = KEYS[self.a];
        let id = self.gaze.unwrap_or(k[self.t * k.len() / LEN[self.a]]);
        let phase = self.t as f32 / LEN[self.a] as f32;
        let bob = |cycles: f32| 0.5 - 0.5 * (phase * cycles * std::f32::consts::TAU).cos();
        let lift = match self.a {
            7 => {
                let y = [6., 3., 0., 0., 0., 2., 5., 6., 4., 2., 0., 0., 0.];
                let i = self.t / 2;
                y[i] + (y[i + 1] - y[i]) * (self.t % 2) as f32 * 0.5
            }
            6 => 3. + 2.8 * (phase * std::f32::consts::TAU).sin(),
            3 | 5 => 4. * bob(2.),
            1 => 1.5 * bob(1.),
            10 | 8 | 9 => 2.5 * bob(1.),
            4 => 0.,
            _ => 4.5 * bob(1.),
        };
        (id as usize, (lift * 256.).round() as i32)
    }
    fn step(&mut self, level: u8) {
        self.t += 1;
        if self.held {
            self.t %= LEN[6];
            return;
        }
        if self.demo {
            if self.t < LEN[self.a] {
                return;
            }
            if self.a < 11 {
                self.start(self.a + 1);
                return;
            }
            self.demo = false;
            self.cycle = 0;
        } else if self.t < LEN[self.a] && !(level != self.tier && matches!(self.a,0..=3|8..=10)) {
            return;
        }
        let entering = level != self.tier;
        self.tier = level;
        let seq: &[usize] = match level {
            2 => {
                if entering {
                    &[9]
                } else {
                    &[10]
                }
            }
            1 => &[8, 8, 2, 8, 3, 8, 8, 1],
            _ => &[0, 1, 0, 2, 0, 0, 1, 3],
        };
        if entering {
            self.cycle = 0
        }
        self.start(seq[self.cycle % seq.len()]);
        self.cycle += 1;
    }
}
pub fn active() -> bool {
    PET.load(Relaxed) && dragon::ANIMATE.load(Relaxed) && skin::picture().is_none()
}
thread_local! {static CLOCK:Cell<Option<std::time::Instant>>=const{Cell::new(None)};}
pub fn reset() {
    CLOCK.set(Some(std::time::Instant::now()));
    let level = tier();
    let mut p = Player::default();
    p.tier = level;
    p.start([0, 8, 9][level as usize]);
    P.set(p)
}
pub fn pose() -> (&'static [u8], i32) {
    let (id, dy) = P.get().frame();
    (sprite(id), dy)
}
unsafe fn look(h: HWND) -> u8 {
    let b = bounds(h);
    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    let x = pt.x - (b.left + b.right) / 2;
    let y = pt.y - b.top - (b.bottom - b.top) / 3;
    if y > x.abs() && y > (b.bottom - b.top) / 6 {
        41
    } else if y < -x.abs() {
        38
    } else if x.abs() < (b.right - b.left) / 5 {
        if x < 0 {
            37
        } else {
            39
        }
    } else if x < 0 {
        36
    } else {
        40
    }
}
fn turn(from: u8, to: u8) -> u8 {
    if from == to {
        return to;
    }
    if from == 41 {
        return 38;
    }
    if to == 41 && from == 38 {
        return 41;
    }
    let target = if to == 41 { 38 } else { to };
    if target > from {
        from + 1
    } else {
        from - 1
    }
}
pub unsafe fn play(h: HWND, a: usize) {
    if !active() || IsWindowVisible(h) == 0 {
        return;
    }
    let mut p = P.get();
    if p.held && a != 7 || a == 4 && (p.demo || matches!(p.a, 5..=7 | 11)) {
        return;
    }
    p.demo = a == 12;
    p.held = a == 6;
    p.start(a % 12);
    if a == 4 {
        p.gaze = Some(38)
    }
    P.set(p);
    smooth::draw(h, false);
}
pub unsafe fn tick(h: HWND) {
    if !active() || IsWindowVisible(h) == 0 {
        KillTimer(h, 10);
        return;
    }
    let mut p = P.get();
    let now = std::time::Instant::now();
    let last = CLOCK.get().unwrap_or(now);
    let dt = std::time::Duration::from_nanos(1_000_000_000 / 24);
    let steps = (now.duration_since(last).as_nanos() / dt.as_nanos()) as u32;
    if steps == 0 {
        return;
    }
    CLOCK.set(Some(if steps > 3 { now } else { last + dt * steps }));
    let before = p.frame();
    if !p.demo && !p.held && IsWindowVisible(TIP.load(Relaxed)) != 0 && matches!(p.a,0..=4|8..=10) {
        let old = p.gaze.unwrap_or(38);
        p.start(4);
        p.gaze = Some(turn(old, look(h)))
    } else {
        if p.gaze.is_some() {
            p.t = LEN[4] - 1;
        }
        let level = tier();
        for _ in 0..steps.min(3) {
            p.step(level)
        }
    }
    P.set(p);
    if p.frame() != before && !dragon::cheering() {
        smooth::draw(h, false);
    }
}
#[test]
fn turns() {
    for a in 36..=41 {
        for b in 36..=41 {
            let mut c = a;
            for _ in 0..5 {
                c = turn(c, b)
            }
            assert_eq!(c, b)
        }
    }
}
#[test]
fn playlist() {
    let mut p = Player {
        demo: true,
        ..Default::default()
    };
    let mut seen = [false; 72];
    for i in 0..448 {
        assert!(p.demo, "{i}");
        seen[p.frame().0] = true;
        p.step(0)
    }
    assert!(!p.demo);
    assert!(seen.iter().all(|v| *v));
    p.step(2);
    assert_eq!(p.a, 9);
    for _ in 0..48 {
        p.step(2)
    }
    assert_eq!(p.a, 10);
    p.start(6);
    p.held = true;
    for _ in 0..130 {
        p.step(1);
        assert_eq!(p.a, 6);
    }
}
#[test]
#[ignore]
fn gallery() {
    use std::io::{BufWriter, Write};
    if !std::path::Path::new("labels.bgra").exists() {
        return;
    }
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        RING.store(true, Relaxed);
        LIGHT.store(false, Relaxed);
        let mut file = BufWriter::new(std::fs::File::create("preview.bgra").unwrap());
        let labels = std::fs::read("labels.bgra").unwrap();
        let mut clips = Vec::new();
        for a in 0..12 {
            let pct = [91, 86, 79, 73, 66, 96, 83, 75, 45, 19, 8, 100][a];
            *DATA.lock().unwrap() = Some(Usage {
                profile: None,
                report: Default::default(),
                pct,
                reset: now() + 7200,
                updated: now(),
                has_week: true,
                short: None,
                credits: String::new(),
                cards: Default::default(),
            });
            clips.push(
                (0..LEN[a])
                    .map(|t| {
                        P.set(Player {
                            a,
                            t,
                            ..Default::default()
                        });
                        dragon::compose(dc, 176, 220, 192)
                    })
                    .collect::<Vec<_>>(),
            );
        }
        for i in 0..144 {
            let mut bg = labels.clone();
            for a in 0..12 {
                let frame = &clips[a][i % LEN[a]];
                for (j, &fg) in frame.iter().enumerate() {
                    let idx =
                        ((a / 4 * 264 + 10 + j / 176) * 768 + (a % 4 * 192 + 8 + j % 176)) * 4;
                    bg[idx..idx + 4].copy_from_slice(&dragon::over(0xff19182b, fg).to_le_bytes());
                }
            }
            file.write_all(&bg).unwrap();
        }
        P.set(Player::default());
        *DATA.lock().unwrap() = None;
        DeleteDC(dc);
    }
}
