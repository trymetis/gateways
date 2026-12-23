use metis_gateway_db::PasswordHash;

use metis_gateway_contract::account::CREDENTIAL_STAMP_BYTES;
use metis_gateway_db::{Database, DatabaseError, Statement};

use super::*;
use crate::studio::{Studio, id};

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

#[tokio::test]
async fn setting_a_password_ends_every_other_link() {
    let studio = Studio::open().await;
    let accounts = LocalAccounts::new(
        studio.sql.clone(),
        Arc::new(Plain),
        studio.platform.clone(),
        Policy::default(),
    );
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

async fn run(studio: &Studio, sql: &'static str) -> Result<u64, DatabaseError> {
    studio
        .database
        .execute(Statement::new(sql, Vec::new()))
        .await
}

async fn purge(studio: &Studio) -> Result<AccountId, AccountsError> {
    let stamp = CredentialStamp::new([8; CREDENTIAL_STAMP_BYTES]);
    let accounts = studio.sql.accounts();
    let _ = accounts.delete(&id("ana.rivas"), stamp).await;
    accounts.purge(&id("ana.rivas")).await
}

#[tokio::test]
async fn a_purged_account_leaves_no_row_behind() {
    let studio = Studio::open().await;
    for sql in OF_AN_ACCOUNT {
        assert_eq!(run(&studio, sql).await.unwrap(), 1, "{sql}");
    }
    purge(&studio).await.unwrap();
    for sql in OF_AN_ACCOUNT {
        let table = sql.split(' ').nth(2).unwrap();
        assert_eq!(studio.rows(table).await, 0, "{table}");
    }
}

#[tokio::test]
async fn an_account_whose_files_are_still_stored_cannot_be_purged() {
    let studio = Studio::open().await;
    run(&studio, FILE).await.unwrap();
    let refused = purge(&studio).await;
    run(&studio, "DELETE FROM drive_files").await.unwrap();
    assert!(refused.is_err());
    assert!(purge(&studio).await.is_ok());
}

#[tokio::test]
async fn a_repeated_row_and_a_missing_parent_are_told_apart() {
    let studio = Studio::open().await;
    run(&studio, FILE).await.unwrap();
    let repeated = run(&studio, FILE).await;
    let orphan = run(
        &studio,
        "INSERT INTO calendar_groups (account, slug, name)
            VALUES ('account-odile', 'family', 'Family')",
    )
    .await;
    assert!(matches!(repeated, Err(DatabaseError::Unique)));
    assert!(matches!(orphan, Err(DatabaseError::Reference)));
}
