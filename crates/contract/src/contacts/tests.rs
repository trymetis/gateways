use super::*;

#[test]
fn an_empty_etag_is_refused() {
    assert_eq!("".parse::<ETag>(), Err(ETagError));
}

#[test]
fn an_etag_with_a_space_is_refused() {
    assert_eq!("\"v 2\"".parse::<ETag>(), Err(ETagError));
}
