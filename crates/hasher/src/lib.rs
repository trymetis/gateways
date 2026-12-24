use async_trait::async_trait;
use metis_gateway_contract::account::Password;
use metis_gateway_contract::backend::BackendError;
use metis_gateway_macros::DebugCustom;

#[derive(Clone, PartialEq, Eq, DebugCustom)]
pub struct PasswordHash(#[debug(redact)] String);

impl PasswordHash {
    #[must_use]
    pub const fn new(phc: String) -> Self {
        Self(phc)
    }

    #[must_use]
    pub const fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl From<PasswordHash> for String {
    fn from(hash: PasswordHash) -> Self {
        hash.0
    }
}

#[async_trait]
pub trait PasswordHasher: Send + Sync {
    async fn hash(&self, password: &Password) -> Result<PasswordHash, BackendError>;
    async fn verify(
        &self,
        password: &Password,
        stored: &PasswordHash,
    ) -> Result<bool, BackendError>;
}
