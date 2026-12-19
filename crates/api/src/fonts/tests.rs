use super::{FONTS, Font};
use crate::fakes::{call, gateway, json_request};

#[test]
fn a_font_file_is_named_after_its_content() {
    assert_eq!(
        (Font::new("inter", b"a").file, Font::new("inter", b"b").file),
        (
            "inter-ca978112ca1b.woff2".to_owned(),
            "inter-3e23e8160039.woff2".to_owned()
        )
    );
}

#[test]
fn a_named_font_is_served_and_cached_for_a_year() {
    let (gateway, _) = gateway();
    let answer = call(&gateway, json_request("GET", &FONTS.mono.url, None, None));
    assert_eq!(
        (
            answer.status.as_u16(),
            answer.header("content-type"),
            answer.header("cache-control"),
            answer.body.get(..4).map(<[u8]>::to_vec),
        ),
        (
            200,
            Some("font/woff2".to_owned()),
            Some("public, max-age=31536000, immutable".to_owned()),
            Some(b"wOF2".to_vec()),
        )
    );
}

#[test]
fn a_font_name_without_its_stamp_is_not_found() {
    let (gateway, _) = gateway();
    let answer = call(
        &gateway,
        json_request("GET", "/fonts/inter.woff2", None, None),
    );
    assert_eq!(answer.status.as_u16(), 404);
}
