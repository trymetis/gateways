use async_trait::async_trait;
use metis_gateway_contract::account::Password;
use metis_gateway_contract::backend::BackendError;
use metis_gateway_db::PasswordHash;

#[async_trait]
pub trait PasswordHasher: Send + Sync {
    async fn hash(&self, password: &Password) -> Result<PasswordHash, BackendError>;
    async fn verify(
        &self,
        password: &Password,
        stored: &PasswordHash,
    ) -> Result<bool, BackendError>;
}
