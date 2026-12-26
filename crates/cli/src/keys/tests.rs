use super::*;

#[test]
fn an_admin_key_is_hashed_as_a_gateway_hashes_it() {
    assert_eq!(
        hashed("mgk_test"),
        "62a3604c80c1afe8497d6f93c45a61ed9e225ceee3fe382ae6f34e21cd9b6add"
    );
}

#[test]
fn an_admin_key_starts_with_its_prefix_and_carries_32_bytes() {
    let key = admin_key().unwrap();
    let encoded = key.strip_prefix("mgk_").unwrap();
    assert_eq!(URL_SAFE_NO_PAD.decode(encoded).unwrap().len(), 32);
}
