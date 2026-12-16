use super::*;

#[test]
fn an_empty_id_is_refused() {
    assert_eq!("".parse::<MessageId>(), Err(IdError::Empty));
}

#[test]
fn an_id_over_the_limit_is_refused() {
    assert_eq!(
        "x".repeat(MAX_ID_BYTES + 1).parse::<EntryId>(),
        Err(IdError::TooLong)
    );
}

#[test]
fn an_id_at_the_limit_is_accepted() {
    assert!("x".repeat(MAX_ID_BYTES).parse::<EntryId>().is_ok());
}

#[test]
fn an_id_with_a_newline_is_refused() {
    assert_eq!("msg\n42".parse::<MessageId>(), Err(IdError::Control));
}
