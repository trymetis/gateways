use proptest::prelude::*;

use super::*;

#[test]
fn a_time_is_cut_to_the_microseconds_a_database_keeps() {
    let at: Timestamp = "2026-12-29T12:39:01.275396935Z".parse().unwrap();
    assert_eq!(storable(at).to_string(), "2026-12-29T12:39:01.275396Z");
}

proptest! {
    #[test]
    fn a_storable_time_survives_the_database(second in -60_000_000_000_i64..250_000_000_000, nanosecond in 0..1_000_000_000) {
        let at = storable(Timestamp::new(second, nanosecond).unwrap());
        prop_assert_eq!(Timestamp::from_microsecond(at.as_microsecond()).unwrap(), at);
    }
}
