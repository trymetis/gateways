use proptest::prelude::*;

use super::*;

fn riff(chunk: [u8; 4], payload: &[u8]) -> Bytes {
    let size = u32::try_from(4 + 8 + payload.len()).unwrap();
    let mut bytes = b"RIFF".to_vec();
    bytes.extend_from_slice(&size.to_le_bytes());
    bytes.extend_from_slice(b"WEBP");
    bytes.extend_from_slice(&chunk);
    bytes.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_le_bytes());
    bytes.extend_from_slice(payload);
    Bytes::from(bytes)
}

const LOSSY_128: [u8; 10] = [0x10, 0x02, 0x00, 0x9d, 0x01, 0x2a, 0x80, 0x00, 0x80, 0x00];

#[test]
fn an_account_name_is_lowercased() {
    assert_eq!(
        "Ana.Rivas".parse::<AccountName>().unwrap().as_str(),
        "ana.rivas"
    );
}

#[test]
fn an_account_name_with_a_plus_is_refused() {
    assert_eq!(
        "ana+news".parse::<AccountName>(),
        Err(AccountNameError::Character)
    );
}

#[test]
fn an_account_name_ending_in_a_dot_is_refused() {
    assert_eq!("ana.".parse::<AccountName>(), Err(AccountNameError::Edge));
}

#[test]
fn an_account_name_starting_with_a_hyphen_is_refused() {
    assert_eq!("-ana".parse::<AccountName>(), Err(AccountNameError::Edge));
}

#[test]
fn an_account_name_with_two_dots_in_a_row_is_refused() {
    assert_eq!(
        "ana..rivas".parse::<AccountName>(),
        Err(AccountNameError::Dots)
    );
}

#[test]
fn an_account_name_over_the_limit_is_refused() {
    assert_eq!(
        "a".repeat(MAX_ACCOUNT_NAME_BYTES + 1)
            .parse::<AccountName>(),
        Err(AccountNameError::TooLong)
    );
}

#[test]
fn a_display_name_is_trimmed() {
    assert_eq!(
        "  Ana Rivas ".parse::<DisplayName>().map(String::from),
        Ok("Ana Rivas".to_owned())
    );
}

#[test]
fn a_blank_display_name_is_refused() {
    assert_eq!("   ".parse::<DisplayName>(), Err(DisplayNameError::Blank));
}

#[test]
fn a_display_name_over_the_limit_in_characters_is_refused() {
    assert_eq!(
        "é".repeat(MAX_DISPLAY_NAME_CHARS + 1)
            .parse::<DisplayName>(),
        Err(DisplayNameError::TooLong)
    );
}

#[test]
fn a_display_name_with_a_line_break_is_refused() {
    assert_eq!(
        "Ana\nBcc: x@y.org".parse::<DisplayName>(),
        Err(DisplayNameError::Control)
    );
}

#[test]
fn a_password_one_character_short_is_refused() {
    assert_eq!(
        "p".repeat(MIN_PASSWORD_CHARS - 1).parse::<Password>(),
        Err(PasswordError::TooShort)
    );
}

#[test]
fn a_password_at_the_minimum_in_characters_is_accepted() {
    assert!("é".repeat(MIN_PASSWORD_CHARS).parse::<Password>().is_ok());
}

#[test]
fn a_password_never_shows_in_debug_output() {
    let password: Password = "tidepool-lamp7!".parse().unwrap();
    assert_eq!(format!("{password:?}"), "Password(redacted)");
}

#[test]
fn a_lossy_webp_of_128_pixels_is_an_avatar() {
    assert!(Avatar::try_from(riff(*b"VP8 ", &LOSSY_128)).is_ok());
}

#[test]
fn a_64_pixel_webp_is_refused_with_its_size() {
    let small = [0x10, 0x02, 0x00, 0x9d, 0x01, 0x2a, 0x40, 0x00, 0x40, 0x00];
    assert_eq!(
        Avatar::try_from(riff(*b"VP8 ", &small)),
        Err(AvatarError::WrongSize {
            width: 64,
            height: 64
        })
    );
}

#[test]
fn a_png_is_refused() {
    let png = Bytes::from_static(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x80\0\0\0\x80");
    assert_eq!(Avatar::try_from(png), Err(AvatarError::NotWebp));
}

#[test]
fn a_webp_cut_off_before_its_size_is_refused() {
    let whole = riff(*b"VP8 ", &LOSSY_128);
    assert_eq!(
        Avatar::try_from(whole.slice(..24)),
        Err(AvatarError::Unreadable)
    );
}

#[test]
fn an_image_over_the_size_limit_is_refused() {
    let mut payload = LOSSY_128.to_vec();
    payload.resize(MAX_AVATAR_BYTES, 0);
    assert_eq!(
        Avatar::try_from(riff(*b"VP8 ", &payload)),
        Err(AvatarError::TooLarge)
    );
}

#[test]
fn a_recovery_code_ending_in_a_symbol_with_its_spare_bit_set_is_refused() {
    assert_eq!(
        "008J4CT4ANK7F".parse::<RecoveryCode>(),
        Err(RecoveryCodeError::Character)
    );
}

#[test]
fn a_recovery_code_one_symbol_short_is_refused() {
    assert_eq!(
        "008J4CT4ANK7".parse::<RecoveryCode>(),
        Err(RecoveryCodeError::Length)
    );
}

#[test]
fn a_recovery_code_one_symbol_long_is_refused() {
    assert_eq!(
        "008J4CT4ANK7E0".parse::<RecoveryCode>(),
        Err(RecoveryCodeError::Length)
    );
}

#[test]
fn a_link_token_without_its_prefix_is_refused() {
    assert_eq!("AAAA".parse::<LinkToken>(), Err(LinkTokenError::Prefix));
}

#[test]
fn a_link_token_of_sixteen_bytes_is_refused() {
    assert_eq!(
        "link_AAAAAAAAAAAAAAAAAAAAAA".parse::<LinkToken>(),
        Err(LinkTokenError::Length)
    );
}

#[test]
fn a_token_starting_with_link_is_read_as_a_link() {
    let token = format!("link_{}", "A".repeat(43));
    assert_eq!(
        token.parse::<PasswordToken>(),
        Ok(PasswordToken::Link(LinkToken::from_random([0; 32])))
    );
}

#[test]
fn any_other_token_is_read_as_a_recovery_code() {
    assert!(matches!(
        " 008J4CT4ANK7E ".parse::<PasswordToken>(),
        Ok(PasswordToken::Recovery(_))
    ));
}

proptest! {
    #[test]
    fn a_recovery_code_survives_display(bytes in any::<[u8; 8]>()) {
        let code = RecoveryCode::from_random(bytes);
        prop_assert_eq!(code.to_string().parse::<RecoveryCode>().unwrap(), code);
    }

    #[test]
    fn a_link_token_survives_display(bytes in any::<[u8; 32]>()) {
        let token = LinkToken::from_random(bytes);
        prop_assert_eq!(token.to_string().parse::<LinkToken>().unwrap(), token);
    }
}
