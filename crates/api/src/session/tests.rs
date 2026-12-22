use proptest::prelude::*;

use super::*;
use crate::fakes::{at, id};

fn key() -> TokenKey {
    TokenKey::new([5; 32])
}

fn sign_in(account: &str) -> SignIn {
    SignIn {
        account: id(account),
        expires_at: at("2026-03-11T12:00:00Z"),
    }
}

const NOW: &str = "2026-03-04T12:00:00Z";

#[test]
fn a_sign_in_signed_under_an_older_stamp_is_refused() {
    let value = sign_in_value(
        &key(),
        &sign_in("account-ana"),
        &CredentialStamp::new([1; 32]),
    );
    let claim = SignInClaim::read(&value, at(NOW)).unwrap();
    assert_eq!(
        claim.verify(&key(), &CredentialStamp::new([2; 32])),
        Err(SessionError::Signature)
    );
}

#[test]
fn a_sign_in_with_a_later_expiry_written_in_is_refused() {
    let stamp = CredentialStamp::new([1; 32]);
    let value = sign_in_value(&key(), &sign_in("account-ana"), &stamp);
    let mut parts: Vec<&str> = value.split('.').collect();
    let later = at("2027-01-01T00:00:00Z").as_second().to_string();
    parts[1] = &later;
    let claim = SignInClaim::read(&parts.join("."), at(NOW)).unwrap();
    assert_eq!(claim.verify(&key(), &stamp), Err(SessionError::Signature));
}

#[test]
fn an_expired_sign_in_is_refused_before_its_signature_is_checked() {
    let value = sign_in_value(
        &key(),
        &sign_in("account-ana"),
        &CredentialStamp::new([1; 32]),
    );
    assert_eq!(
        SignInClaim::read(&value, at("2026-03-12T00:00:00Z")).map(|_| ()),
        Err(SessionError::Expired)
    );
}

fn consent() -> Consent {
    Consent {
        client: id("client-lantern"),
        account: id("account-ana"),
        redirect_uri: id("https://metis.lanternworks.net/api/connect/gateway"),
        state: "kiln-state-81".to_owned(),
        scopes: "mail drive".parse().unwrap(),
        expires_at: at("2026-03-04T12:05:00Z"),
    }
}

fn stamp(byte: u8) -> CredentialStamp {
    CredentialStamp::new([byte; 32])
}

#[test]
fn a_consent_field_reads_back_as_written() {
    let value = consent_value(&key(), &consent(), &stamp(1));
    let claim = ConsentClaim::read(&value, at(NOW)).unwrap();
    assert_eq!(claim.verify(&key(), &stamp(1)), Ok(consent()));
}

#[test]
fn a_consent_field_signed_by_another_key_is_refused() {
    let value = consent_value(&TokenKey::new([6; 32]), &consent(), &stamp(1));
    let claim = ConsentClaim::read(&value, at(NOW)).unwrap();
    assert_eq!(
        claim.verify(&key(), &stamp(1)),
        Err(SessionError::Signature)
    );
}

#[test]
fn a_consent_field_signed_under_an_older_stamp_is_refused() {
    let value = consent_value(&key(), &consent(), &stamp(1));
    let claim = ConsentClaim::read(&value, at(NOW)).unwrap();
    assert_eq!(
        claim.verify(&key(), &stamp(2)),
        Err(SessionError::Signature)
    );
}

#[test]
fn an_expired_consent_field_is_refused() {
    let value = consent_value(&key(), &consent(), &stamp(1));
    assert_eq!(
        ConsentClaim::read(&value, at("2026-03-04T12:06:00Z")).map(|_| ()),
        Err(SessionError::Expired)
    );
}

proptest! {
    #[test]
    fn a_sign_in_reads_back_for_any_account(account in "[a-z][a-z0-9.~-]{0,40}") {
        let stamp = CredentialStamp::new([1; 32]);
        let written = sign_in(&account);
        let value = sign_in_value(&key(), &written, &stamp);
        let claim = SignInClaim::read(&value, at(NOW)).unwrap();
        prop_assert_eq!(claim.verify(&key(), &stamp), Ok(written));
    }
}
