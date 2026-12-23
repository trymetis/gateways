use super::*;

#[test]
fn an_empty_etag_is_refused() {
    assert_eq!("".parse::<ETag>(), Err(ETagError));
}

#[test]
fn an_etag_with_a_space_is_refused() {
    assert_eq!("\"v 2\"".parse::<ETag>(), Err(ETagError));
}

#[test]
fn a_group_name_is_one_trimmed_line_of_at_most_a_hundred_characters() {
    let long = "é".repeat(101);
    assert_eq!(
        ["  Kiln crew ", " ", "Kiln\ncrew", &long, &long[2..]]
            .map(|name| name.parse::<GroupName>().map(|name| name.to_string())),
        [
            Ok("Kiln crew".to_owned()),
            Err(GroupNameError::Blank),
            Err(GroupNameError::Control),
            Err(GroupNameError::TooLong),
            Ok("é".repeat(100)),
        ]
    );
}
