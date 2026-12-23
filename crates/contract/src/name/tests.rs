use super::*;

#[test]
fn a_name_is_one_trimmed_line_of_at_most_a_hundred_characters() {
    let long = "é".repeat(101);
    assert_eq!(
        ["  Kiln crew ", " ", "Kiln\ncrew", &long, &long[2..]]
            .map(|name| name.parse::<ShortName>().map(|name| name.to_string())),
        [
            Ok("Kiln crew".to_owned()),
            Err(ShortNameError::Blank),
            Err(ShortNameError::Control),
            Err(ShortNameError::TooLong),
            Ok("é".repeat(100)),
        ]
    );
}
