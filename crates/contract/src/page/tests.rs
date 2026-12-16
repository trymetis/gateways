use proptest::prelude::*;

use super::*;

#[test]
fn a_cursor_with_a_space_is_refused() {
    assert_eq!("page 2".parse::<Cursor>(), Err(PageError::CursorCharacter));
}

#[test]
fn a_cursor_with_non_ascii_text_is_refused() {
    assert_eq!("pagé".parse::<Cursor>(), Err(PageError::CursorCharacter));
}

#[test]
fn a_cursor_over_the_limit_is_refused() {
    assert_eq!(
        "c".repeat(MAX_CURSOR_BYTES + 1).parse::<Cursor>(),
        Err(PageError::CursorTooLong)
    );
}

#[test]
fn a_limit_of_zero_is_refused() {
    assert_eq!(Limit::try_from(0), Err(PageError::LimitZero));
}

#[test]
fn a_limit_over_the_maximum_is_refused() {
    assert_eq!(
        Limit::try_from(MAX_LIMIT + 1),
        Err(PageError::LimitTooLarge)
    );
}

proptest! {
    #[test]
    fn every_limit_up_to_the_maximum_is_accepted(value in 1..=MAX_LIMIT) {
        prop_assert_eq!(Limit::try_from(value).map(Limit::get), Ok(value));
    }
}
