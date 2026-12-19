use jiff::SignedDuration;
use proptest::prelude::*;

use super::{Policy, Throttle};

const fn throttle() -> Throttle {
    Throttle {
        free_attempts: 3,
        first_wait: SignedDuration::from_secs(30),
        longest_wait: SignedDuration::from_secs(600),
    }
}

#[test]
fn failures_within_the_free_attempts_wait_nothing() {
    assert_eq!((throttle().wait(0), throttle().wait(3)), (None, None));
}

#[test]
fn the_first_failure_past_the_free_attempts_waits_the_first_wait() {
    assert_eq!(throttle().wait(4), Some(SignedDuration::from_secs(30)));
}

#[test]
fn each_further_failure_doubles_the_wait() {
    assert_eq!(
        (throttle().wait(5), throttle().wait(6), throttle().wait(7)),
        (
            Some(SignedDuration::from_secs(60)),
            Some(SignedDuration::from_secs(120)),
            Some(SignedDuration::from_secs(240)),
        )
    );
}

#[test]
fn the_wait_stops_at_the_longest_wait() {
    assert_eq!(
        (throttle().wait(9), throttle().wait(u32::MAX)),
        (
            Some(SignedDuration::from_secs(600)),
            Some(SignedDuration::from_secs(600)),
        )
    );
}

#[test]
fn the_defaults_are_ten_free_attempts_one_minute_to_one_hour_and_day_long_links() {
    assert_eq!(
        Policy::default(),
        Policy {
            throttle: Throttle {
                free_attempts: 10,
                first_wait: SignedDuration::from_secs(60),
                longest_wait: SignedDuration::from_secs(3600),
            },
            link_lifetime: SignedDuration::from_secs(86_400),
        }
    );
}

proptest! {
    #[test]
    fn the_wait_never_shrinks_and_never_passes_the_longest(failures in 0_u32..200) {
        let throttle = throttle();
        let now = throttle.wait(failures);
        let next = throttle.wait(failures + 1);
        prop_assert!(next >= now);
        prop_assert!(next.is_none_or(|wait| wait <= throttle.longest_wait));
    }
}
