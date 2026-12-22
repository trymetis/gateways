use crate::number;

#[test]
fn the_open_start_of_a_newest_first_listing_binds_as_two_to_the_53rd() {
    assert_eq!(number(i64::MAX).ok(), Some(9_007_199_254_740_992.0));
}

#[test]
fn the_open_start_of_an_oldest_first_listing_binds_as_minus_two_to_the_53rd() {
    assert_eq!(number(i64::MIN).ok(), Some(-9_007_199_254_740_992.0));
}

#[test]
fn an_integer_beyond_two_to_the_53rd_is_refused() {
    assert!(number(9_007_199_254_740_993).is_err());
}

#[test]
fn an_integer_within_two_to_the_53rd_binds_exactly() {
    assert_eq!(number(-1_234_567_890_123).ok(), Some(-1_234_567_890_123.0));
}
