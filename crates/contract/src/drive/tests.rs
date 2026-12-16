use super::*;

#[test]
fn a_name_with_a_slash_is_refused() {
    assert_eq!(
        "plans/2026".parse::<EntryName>(),
        Err(EntryNameError::Character)
    );
}

#[test]
fn a_name_of_two_dots_is_refused() {
    assert_eq!("..".parse::<EntryName>(), Err(EntryNameError::Dots));
}

#[test]
fn a_name_with_three_dots_is_accepted() {
    assert!("...".parse::<EntryName>().is_ok());
}

#[test]
fn a_name_over_the_limit_is_refused() {
    assert_eq!(
        "n".repeat(MAX_ENTRY_NAME_BYTES + 1).parse::<EntryName>(),
        Err(EntryNameError::TooLong)
    );
}
