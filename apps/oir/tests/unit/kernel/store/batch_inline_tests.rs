use super::{CAP, MAX_MS, MIN_MS, delay_ms};
#[test]
fn policy_delay_within_bounds_and_shrinks_with_depth() {
    assert_eq!(delay_ms(0), 0);
    assert_eq!(delay_ms(1), MAX_MS);
    let mut prev = MAX_MS;
    for depth in 1..CAP {
        let d = delay_ms(depth);
        assert!((MIN_MS..=MAX_MS).contains(&d), "depth={depth} delay={d}");
        assert!(d <= prev, "depth={depth} delay={d} prev={prev}");
        prev = d;
    }
    assert_eq!(delay_ms(CAP - 1), MIN_MS);
    assert_eq!(delay_ms(CAP), MIN_MS);
    assert_eq!(delay_ms(CAP + 10), MIN_MS);
}
