pub fn light_color(percent: i32) -> u32 {
    interpolate(
        percent,
        &[
            (0, 0xaf1029),
            (10, 0xbe2827),
            (25, 0xb34400),
            (50, 0x896000),
            (75, 0x447309),
            (100, 0x007447),
        ],
    )
}
pub fn quota_color(percent: i32) -> u32 {
    const STOPS: [(i32, u32); 6] = [
        (0, 0xff525e),
        (10, 0xff6961),
        (25, 0xff9d48),
        (50, 0xffd95a),
        (75, 0xade568),
        (100, 0x50dc8c),
    ];
    interpolate(percent, &STOPS)
}
fn interpolate(percent: i32, stops: &[(i32, u32); 6]) -> u32 {
    let p = percent.clamp(0, 100);
    for pair in stops.windows(2) {
        let (lo, a) = pair[0];
        let (hi, b) = pair[1];
        if p <= hi {
            let channel = |shift: u32| {
                let start = ((a >> shift) & 255) as i32;
                let end = ((b >> shift) & 255) as i32;
                (((start * (hi - p) + end * (p - lo) + (hi - lo) / 2) / (hi - lo)) as u32) << shift
            };
            return channel(16) | channel(8) | channel(0);
        }
    }
    stops[5].1
}
#[test]
fn remaining_color_scale() {
    assert_eq!(quota_color(100), 0x50dc8c);
    assert_eq!(quota_color(50), 0xffd95a);
    assert_eq!(quota_color(10), 0xff6961);
    assert_eq!(quota_color(0), 0xff525e);
    for p in 1..=100 {
        let (a, b) = (quota_color(p - 1), quota_color(p));
        assert_ne!(a, b);
        for shift in [0, 8, 16] {
            assert!(((a >> shift) & 255u32).abs_diff((b >> shift) & 255u32) <= 5);
        }
    }
}
