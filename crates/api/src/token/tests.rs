use proptest::prelude::*;

use super::*;
use crate::fakes::{FakePlatform, at};

#[test]
fn a_token_is_stored_as_the_sha256_of_its_whole_text() {
    assert_eq!(
        hash("mga_kiln-shift-token").bytes(),
        &[
            229, 136, 19, 176, 166, 248, 131, 85, 179, 201, 139, 131, 227, 6, 145, 224, 219, 214,
            23, 119, 85, 217, 6, 139, 225, 40, 2, 119, 33, 148, 234, 209
        ]
    );
}

#[test]
fn a_random_token_starts_with_its_prefix_and_carries_32_bytes() {
    let platform = FakePlatform::new(at("2026-03-04T12:00:00Z"));
    let token = random(&platform, REFRESH_PREFIX).unwrap();
    let encoded = token.strip_prefix(REFRESH_PREFIX).unwrap();
    assert_eq!(URL_SAFE_NO_PAD.decode(encoded).unwrap().len(), 32);
}

#[test]
fn a_new_id_is_a_version_7_uuid() {
    let platform = FakePlatform::new(at("2026-03-04T12:00:00Z"));
    let id = new_id(&platform).unwrap();
    assert_eq!(
        (id.len(), id.chars().nth(14), id.starts_with("019cb")),
        (36, Some('7'), true)
    );
}

#[test]
fn a_time_far_in_the_future_saturates() {
    assert_eq!(
        after(Timestamp::MAX, SignedDuration::from_hours(1)),
        Timestamp::MAX
    );
}

proptest! {
    #[test]
    fn a_derived_token_depends_only_on_the_key_label_and_source(source in "mgr_[A-Za-z0-9_-]{43}") {
        let key = TokenKey::new([3; 32]);
        let access = derived(&key, ACCESS_PREFIX, ACCESS_LABEL, &source);
        prop_assert_eq!(&access, &derived(&key, ACCESS_PREFIX, ACCESS_LABEL, &source));
        let refresh = derived(&key, REFRESH_PREFIX, REFRESH_LABEL, &source);
        prop_assert_ne!(access.strip_prefix(ACCESS_PREFIX), refresh.strip_prefix(REFRESH_PREFIX));
        prop_assert_ne!(access, derived(&TokenKey::new([4; 32]), ACCESS_PREFIX, ACCESS_LABEL, &source));
    }
}

#[test]
fn the_admin_key_hash_is_the_lowercase_hex_sha256_of_the_key() {
    assert_eq!(
        admin_key_sha256("mga_kiln-shift-token"),
        "e58813b0a6f88355b3c98b83e30691e0dbd6177755d9068be12802772194ead1"
    );
}
