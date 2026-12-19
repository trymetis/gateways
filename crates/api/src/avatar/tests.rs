use proptest::prelude::*;

use super::*;
use crate::fakes::id;

#[test]
fn initials_come_from_the_first_two_parts_of_the_name() {
    assert_eq!(
        [
            initials(&id("ana.rivas")),
            initials(&id("kiln")),
            initials(&id("odile-marchetti_b"))
        ],
        ["AR", "K", "OM"]
    );
}

#[test]
fn a_generated_avatar_is_an_svg_data_url_holding_the_initials() {
    let url = generated(&id("ana.rivas"));
    let svg = STANDARD
        .decode(url.strip_prefix("data:image/svg+xml;base64,").unwrap())
        .unwrap();
    assert!(String::from_utf8(svg).unwrap().contains(">AR</text>"));
}

#[test]
fn an_uploaded_avatar_is_a_webp_data_url_of_its_bytes() {
    let mut bytes = b"RIFF\x16\x00\x00\x00WEBPVP8 \x0a\x00\x00\x00".to_vec();
    bytes.extend_from_slice(&[0x10, 0x02, 0x00, 0x9d, 0x01, 0x2a, 0x80, 0x00, 0x80, 0x00]);
    let avatar = Avatar::try_from(bytes::Bytes::from(bytes.clone())).unwrap();
    assert_eq!(
        uploaded(&avatar),
        format!("data:image/webp;base64,{}", STANDARD.encode(bytes))
    );
}

proptest! {
    #[test]
    fn the_two_colours_of_any_name_meet_the_contrast_minimum(name in "[a-z0-9]([a-z0-9_-]{0,30}[a-z0-9])?") {
        let name: AccountName = name.parse().unwrap();
        let (background, text) = colours(&name);
        prop_assert!(contrast(background, text) >= MIN_CONTRAST);
    }
}
