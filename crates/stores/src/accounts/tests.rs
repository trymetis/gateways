use metis_gateway_contract::account::CREDENTIAL_STAMP_BYTES;
use metis_gateway_db::{Database, DatabaseError, Statement};

use super::*;
use crate::test_store::{TestStore, id};

struct Plain;

#[async_trait]
impl PasswordHasher for Plain {
    async fn hash(&self, password: &Password) -> Result<PasswordHash, BackendError> {
        Ok(PasswordHash::new(password.expose().to_owned()))
    }

    async fn verify(
        &self,
        password: &Password,
        stored: &PasswordHash,
    ) -> Result<bool, BackendError> {
        Ok(password.expose() == stored.as_str())
    }
}

fn local(test_store: &TestStore) -> LocalAccounts {
    LocalAccounts::new(
        test_store.sql.clone(),
        Arc::new(Plain),
        test_store.platform.clone(),
        Policy::default(),
    )
}

#[tokio::test]
async fn setting_a_password_ends_every_other_link() {
    let test_store = TestStore::open().await;
    let accounts = local(&test_store);
    let name: AccountName = id("odile.marchetti");
    accounts.create(name.clone(), None, None).await.unwrap();
    let older = accounts.issue_link(&name).await.unwrap().token;
    let newer = accounts.issue_link(&name).await.unwrap().token;
    accounts
        .set_password(
            &name,
            &PasswordToken::Link(newer),
            id("tidepool-lantern-kiln"),
        )
        .await
        .unwrap();
    assert!(matches!(
        accounts
            .set_password(
                &name,
                &PasswordToken::Link(older),
                id("saffron-harbour-loom")
            )
            .await,
        Err(AccountsError::InvalidToken)
    ));
}

const OF_AN_ACCOUNT: [&str; 7] = [
    "INSERT INTO changes (account, resource, item, kind, at)
        VALUES ('account-ana.rivas', 'contacts', 'contact-3', 'created', 5)",
    "INSERT INTO deleted_messages (account, thread, date, deleted_at)
        VALUES ('account-ana.rivas', 'thread-3', 5, 6)",
    "INSERT INTO pending_deliveries (account, provider_id, at, delivery)
        VALUES ('account-ana.rivas', 'send-3', 5, '{}')",
    "INSERT INTO calendar_groups (account, slug, name)
        VALUES ('account-ana.rivas', 'family', 'Family')",
    "INSERT INTO contact_groups (account, id, name)
        VALUES ('account-ana.rivas', 'group-3', 'Guild')",
    "INSERT INTO account_recovery_codes (account, hash)
        SELECT id, stamp FROM accounts WHERE id = 'account-ana.rivas'",
    "INSERT INTO account_links (account, hash, expires_at)
        SELECT id, stamp, 5 FROM accounts WHERE id = 'account-ana.rivas'",
];

const FILE: &str = "INSERT INTO drive_files (account, id, blob_key, size, refs)
    VALUES ('account-ana.rivas', 'file-3', 'files/3', 5, 1)";

async fn run(test_store: &TestStore, sql: &'static str) -> Result<u64, DatabaseError> {
    test_store
        .database
        .execute(Statement::new(sql, Vec::new()))
        .await
}

async fn purge(test_store: &TestStore) -> Result<AccountId, AccountsError> {
    let stamp = CredentialStamp::new([8; CREDENTIAL_STAMP_BYTES]);
    let accounts = test_store.sql.accounts();
    let _ = accounts.delete(&id("ana.rivas"), stamp).await;
    accounts.purge(&id("ana.rivas")).await
}

#[tokio::test]
async fn a_purged_account_leaves_no_row_behind() {
    let test_store = TestStore::open().await;
    for sql in OF_AN_ACCOUNT {
        assert_eq!(run(&test_store, sql).await.unwrap(), 1, "{sql}");
    }
    purge(&test_store).await.unwrap();
    for sql in OF_AN_ACCOUNT {
        let table = sql.split(' ').nth(2).unwrap();
        assert_eq!(test_store.rows(table).await, 0, "{table}");
    }
}

#[tokio::test]
async fn an_account_whose_files_are_still_stored_cannot_be_purged() {
    let test_store = TestStore::open().await;
    run(&test_store, FILE).await.unwrap();
    let refused = purge(&test_store).await;
    run(&test_store, "DELETE FROM drive_files").await.unwrap();
    assert!(refused.is_err());
    assert!(purge(&test_store).await.is_ok());
}

#[tokio::test]
async fn a_repeated_row_and_a_missing_parent_are_told_apart() {
    let test_store = TestStore::open().await;
    run(&test_store, FILE).await.unwrap();
    let repeated = run(&test_store, FILE).await;
    let orphan = run(
        &test_store,
        "INSERT INTO calendar_groups (account, slug, name)
            VALUES ('account-odile', 'family', 'Family')",
    )
    .await;
    assert!(matches!(repeated, Err(DatabaseError::Unique)));
    assert!(matches!(orphan, Err(DatabaseError::Reference)));
}

#[tokio::test]
async fn a_restored_account_signs_in_with_the_password_it_had() {
    let test_store = TestStore::open().await;
    let accounts = local(&test_store);
    let name: AccountName = id("odile.marchetti");
    let password: Password = id("tidepool-lantern-kiln");
    let created = accounts
        .create(name.clone(), None, Some(password.clone()))
        .await
        .unwrap()
        .identity
        .id;
    assert!(matches!(
        accounts.restore(&name).await,
        Err(AccountsError::NotDeleted)
    ));
    accounts.delete(&name).await.unwrap();
    let refused = accounts.sign_in(&name, &password).await;
    let restored = accounts.restore(&name).await.unwrap();
    assert!(matches!(refused, Err(AccountsError::Deleted)));
    assert_eq!(
        (
            restored,
            accounts.sign_in(&name, &password).await.unwrap(),
            accounts.profile(&created).await.unwrap().identity.name,
        ),
        (created.clone(), created, name)
    );
}

#[tokio::test]
async fn an_account_nobody_created_cannot_be_restored() {
    let test_store = TestStore::open().await;
    assert!(matches!(
        local(&test_store).restore(&id("nobody")).await,
        Err(AccountsError::NotFound)
    ));
}

#[tokio::test]
async fn unlocking_forgets_the_failed_attempts() {
    let test_store = TestStore::open().await;
    let accounts = local(&test_store);
    let name: AccountName = id("odile.marchetti");
    let password: Password = id("tidepool-lantern-kiln");
    let account = accounts
        .create(name.clone(), None, Some(password.clone()))
        .await
        .unwrap()
        .identity
        .id;
    let guess: Password = id("saffron-harbour-loom");
    let mut tries = 0;
    while matches!(
        accounts.sign_in(&name, &guess).await,
        Err(AccountsError::WrongPassword)
    ) {
        tries += 1;
    }
    assert!(matches!(
        accounts.sign_in(&name, &password).await,
        Err(AccountsError::Throttled { .. })
    ));
    accounts.unlock(&account).await.unwrap();
    assert_eq!(accounts.sign_in(&name, &password).await.unwrap(), account);
    let mut again = 0;
    while matches!(
        accounts.sign_in(&name, &guess).await,
        Err(AccountsError::WrongPassword)
    ) {
        again += 1;
    }
    assert_eq!(tries, again);
}
