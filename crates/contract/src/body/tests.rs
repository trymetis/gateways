use super::*;

#[test]
fn a_media_type_without_a_subtype_is_refused() {
    assert_eq!("text/".parse::<MediaType>(), Err(MediaTypeError));
}
