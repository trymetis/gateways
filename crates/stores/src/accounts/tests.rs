use metis_gateway_db::PasswordHash;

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
    let name: AccountName = id("ana.rivas");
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
