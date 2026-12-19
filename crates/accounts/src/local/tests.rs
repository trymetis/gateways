use std::sync::Arc;

use futures_executor::block_on;
use jiff::SignedDuration;
use metis_gateway_contract::account::{
    AccountName, Accounts, AccountsError, Password, PasswordToken, RecoveryCodes,
};
use sha2::{Digest, Sha256};

use super::LocalAccounts;
use crate::fakes::{FakeHasher, FakePlatform, FakeStore, at};
use crate::policy::{Policy, Throttle};

const PASSWORD: &str = "glaze-and-fire-2026";
const NEW_PASSWORD: &str = "a-new-kiln-password-26";

struct Setup {
    accounts: LocalAccounts,
    store: Arc<FakeStore>,
    hasher: Arc<FakeHasher>,
    platform: Arc<FakePlatform>,
}

fn setup() -> Setup {
    let store = Arc::new(FakeStore::default());
    let hasher = Arc::new(FakeHasher::default());
    let platform = Arc::new(FakePlatform::new(at("2026-04-09T08:15:00Z")));
    let accounts = LocalAccounts::new(
        store.clone(),
        hasher.clone(),
        platform.clone(),
        Policy {
            throttle: Throttle {
                free_attempts: 2,
                first_wait: SignedDuration::from_secs(30),
                longest_wait: SignedDuration::from_secs(300),
            },
            link_lifetime: SignedDuration::from_hours(2),
        },
    );
    Setup {
        accounts,
        store,
        hasher,
        platform,
    }
}

fn name(text: &str) -> AccountName {
    text.parse().unwrap()
}

fn password(text: &str) -> Password {
    text.parse().unwrap()
}

fn create(setup: &Setup, with_password: bool) -> Option<RecoveryCodes> {
    block_on(setup.accounts.create(
        name("ana.rivas"),
        Some("Ana Rivas".parse().unwrap()),
        with_password.then(|| password(PASSWORD)),
    ))
    .unwrap()
    .recovery_codes
}

fn sign_in(setup: &Setup, text: &str) -> Result<String, AccountsError> {
    block_on(setup.accounts.sign_in(&name("ana.rivas"), &password(text)))
        .map(|account| account.as_str().to_owned())
}

fn set_password(setup: &Setup, token: &PasswordToken) -> Result<RecoveryCodes, AccountsError> {
    block_on(
        setup
            .accounts
            .set_password(&name("ana.rivas"), token, password(NEW_PASSWORD)),
    )
}

fn first_code(codes: &RecoveryCodes) -> PasswordToken {
    PasswordToken::Recovery(codes.codes()[0].clone())
}

#[test]
fn an_account_created_with_a_password_stores_the_hashes_of_ten_distinct_codes() {
    let setup = setup();
    let codes = create(&setup, true).unwrap();
    let mut shown: Vec<String> = codes.codes().iter().map(ToString::to_string).collect();
    shown.sort();
    shown.dedup();
    let expected: Vec<[u8; 32]> = codes
        .codes()
        .iter()
        .map(|code| Sha256::digest(code.bytes()).into())
        .collect();
    let stored: Vec<[u8; 32]> = setup
        .store
        .record("ana.rivas")
        .recovery
        .iter()
        .map(|hash| *hash.bytes())
        .collect();
    assert_eq!((shown.len(), stored), (10, expected));
}

#[test]
fn an_account_created_without_a_password_has_no_codes_and_cannot_sign_in() {
    let setup = setup();
    let codes = create(&setup, false);
    assert!(matches!(
        (codes, sign_in(&setup, PASSWORD)),
        (None, Err(AccountsError::WrongPassword))
    ));
}

#[test]
fn a_created_account_gets_a_time_ordered_uuid() {
    let setup = setup();
    create(&setup, false);
    let id = setup.store.record("ana.rivas").identity.id;
    assert_eq!(
        (id.as_str().len(), id.as_str().chars().nth(14)),
        (36, Some('7'))
    );
}

#[test]
fn a_taken_name_cannot_be_created_again() {
    let setup = setup();
    create(&setup, false);
    let again = block_on(setup.accounts.create(name("ana.rivas"), None, None));
    assert!(matches!(again, Err(AccountsError::AlreadyExists)));
}

#[test]
fn the_right_password_signs_in_as_the_account() {
    let setup = setup();
    create(&setup, true);
    let id = setup.store.record("ana.rivas").identity.id;
    assert_eq!(sign_in(&setup, PASSWORD).unwrap(), id.as_str());
}

#[test]
fn a_wrong_password_is_refused_and_counted() {
    let setup = setup();
    create(&setup, true);
    let answer = sign_in(&setup, "not-the-glaze-password");
    assert!(matches!(
        (answer, setup.store.record("ana.rivas").failures),
        (Err(AccountsError::WrongPassword), 1)
    ));
}

#[test]
fn a_failure_past_the_free_attempts_refuses_even_the_right_password() {
    let setup = setup();
    create(&setup, true);
    for _ in 0..3 {
        let _ = sign_in(&setup, "not-the-glaze-password");
    }
    let answer = sign_in(&setup, PASSWORD);
    assert!(matches!(
        answer,
        Err(AccountsError::Throttled { until }) if until == at("2026-04-09T08:15:30Z")
    ));
}

#[test]
fn a_refusal_ends_when_its_time_passes_and_a_success_clears_the_count() {
    let setup = setup();
    create(&setup, true);
    for _ in 0..3 {
        let _ = sign_in(&setup, "not-the-glaze-password");
    }
    setup.platform.advance(SignedDuration::from_secs(31));
    let answer = sign_in(&setup, PASSWORD);
    let record = setup.store.record("ana.rivas");
    assert_eq!(
        (answer.is_ok(), record.failures, record.refused_until),
        (true, 0, None)
    );
}

#[test]
fn an_unknown_name_spends_a_hash_and_is_refused_as_a_wrong_password() {
    let setup = setup();
    let answer = sign_in(&setup, PASSWORD);
    assert!(matches!(
        (answer, setup.hasher.hashes()),
        (Err(AccountsError::WrongPassword), 1)
    ));
}

#[test]
fn a_deleted_account_cannot_sign_in() {
    let setup = setup();
    create(&setup, true);
    block_on(setup.accounts.delete(&name("ana.rivas"))).unwrap();
    assert!(matches!(
        sign_in(&setup, PASSWORD),
        Err(AccountsError::Deleted)
    ));
}

#[test]
fn deleting_gives_each_account_a_fresh_credential_stamp() {
    let setup = setup();
    create(&setup, true);
    block_on(setup.accounts.create(name("odile.marchetti"), None, None)).unwrap();
    let before = setup.store.record("ana.rivas").stamp;
    block_on(setup.accounts.delete(&name("ana.rivas"))).unwrap();
    block_on(setup.accounts.delete(&name("odile.marchetti"))).unwrap();
    let (ana, odile) = (
        setup.store.record("ana.rivas").stamp,
        setup.store.record("odile.marchetti").stamp,
    );
    assert_eq!((ana != before, ana != odile), (true, true));
}

#[test]
fn a_recovery_code_sets_the_new_password() {
    let setup = setup();
    let codes = create(&setup, true).unwrap();
    set_password(&setup, &first_code(&codes)).unwrap();
    assert!(sign_in(&setup, NEW_PASSWORD).is_ok());
}

#[test]
fn a_recovery_code_works_once() {
    let setup = setup();
    let codes = create(&setup, true).unwrap();
    set_password(&setup, &first_code(&codes)).unwrap();
    assert!(matches!(
        set_password(&setup, &first_code(&codes)),
        Err(AccountsError::InvalidToken)
    ));
}

#[test]
fn setting_a_password_changes_the_credential_stamp() {
    let setup = setup();
    let codes = create(&setup, true).unwrap();
    let before = setup.store.record("ana.rivas").stamp;
    set_password(&setup, &first_code(&codes)).unwrap();
    assert_ne!(setup.store.record("ana.rivas").stamp, before);
}

#[test]
fn a_link_lasts_the_configured_lifetime() {
    let setup = setup();
    create(&setup, false);
    let link = block_on(setup.accounts.issue_link(&name("ana.rivas"))).unwrap();
    assert_eq!(link.expires_at, at("2026-04-09T10:15:00Z"));
}

#[test]
fn an_expired_link_is_refused() {
    let setup = setup();
    create(&setup, false);
    let link = block_on(setup.accounts.issue_link(&name("ana.rivas"))).unwrap();
    setup.platform.advance(SignedDuration::from_secs(7201));
    assert!(matches!(
        set_password(&setup, &PasswordToken::Link(link.token)),
        Err(AccountsError::InvalidToken)
    ));
}

#[test]
fn a_link_works_once() {
    let setup = setup();
    create(&setup, false);
    let link = block_on(setup.accounts.issue_link(&name("ana.rivas"))).unwrap();
    set_password(&setup, &PasswordToken::Link(link.token.clone())).unwrap();
    assert!(matches!(
        set_password(&setup, &PasswordToken::Link(link.token)),
        Err(AccountsError::InvalidToken)
    ));
}

#[test]
fn a_link_for_an_unknown_name_is_refused() {
    let setup = setup();
    let answer = block_on(setup.accounts.issue_link(&name("odile.marchetti")));
    assert!(matches!(answer, Err(AccountsError::NotFound)));
}

#[test]
fn wrong_tokens_count_toward_the_refusal() {
    let setup = setup();
    let codes = create(&setup, true).unwrap();
    let wrong = PasswordToken::Recovery("0000000000000".parse().unwrap());
    for _ in 0..3 {
        let _ = set_password(&setup, &wrong);
    }
    assert!(matches!(
        set_password(&setup, &first_code(&codes)),
        Err(AccountsError::Throttled { .. })
    ));
}
