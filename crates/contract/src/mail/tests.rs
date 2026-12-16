use super::*;

#[test]
fn a_message_id_header_keeps_its_angle_brackets() {
    assert_eq!(
        "<CAF7x2@mail.lanternworks.net>"
            .parse::<MessageIdHeader>()
            .map(String::from),
        Ok("<CAF7x2@mail.lanternworks.net>".to_owned())
    );
}

#[test]
fn a_message_id_without_angle_brackets_is_refused() {
    assert_eq!(
        "CAF7x2@mail.lanternworks.net".parse::<MessageIdHeader>(),
        Err(MessageIdHeaderError)
    );
}

#[test]
fn a_message_id_with_a_space_is_refused() {
    assert_eq!(
        "<CAF7 x2@lanternworks.net>".parse::<MessageIdHeader>(),
        Err(MessageIdHeaderError)
    );
}

#[test]
fn a_message_id_with_an_inner_bracket_is_refused() {
    assert_eq!(
        "<a>b@lanternworks.net>".parse::<MessageIdHeader>(),
        Err(MessageIdHeaderError)
    );
}

#[test]
fn an_empty_message_id_is_refused() {
    assert_eq!("<>".parse::<MessageIdHeader>(), Err(MessageIdHeaderError));
}

#[test]
fn a_header_name_is_lowercased() {
    assert_eq!(
        "List-Unsubscribe".parse::<HeaderName>().map(String::from),
        Ok("list-unsubscribe".to_owned())
    );
}

#[test]
fn an_empty_header_name_is_refused() {
    assert_eq!("".parse::<HeaderName>(), Err(HeaderNameError::Empty));
}

#[test]
fn a_header_name_with_a_colon_is_refused() {
    assert_eq!(
        "List-Id:".parse::<HeaderName>(),
        Err(HeaderNameError::Character)
    );
}

#[test]
fn a_header_name_with_a_space_is_refused() {
    assert_eq!(
        "List Id".parse::<HeaderName>(),
        Err(HeaderNameError::Character)
    );
}

#[test]
fn a_header_name_has_no_length_limit() {
    let name = format!("x-{}", "k".repeat(4096));
    assert_eq!(
        name.parse::<HeaderName>().map(String::from),
        Ok(name.clone())
    );
}
