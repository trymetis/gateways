use argon2::{Argon2, PasswordHasher as _, PasswordVerifier as _};
use async_trait::async_trait;
use metis_gateway_contract::account::Password;
use metis_gateway_contract::backend::BackendError;
use metis_gateway_hasher::{PasswordHash, PasswordHasher};

#[derive(Debug, thiserror::Error)]
pub enum HashError {
    #[error("the password cannot be hashed")]
    Argon2(#[source] BackendError),
}

fn failure(error: impl std::error::Error + Send + Sync + 'static) -> BackendError {
    BackendError::new(HashError::Argon2(BackendError::new(error)))
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Argon2Hasher;

#[async_trait]
impl PasswordHasher for Argon2Hasher {
    async fn hash(&self, password: &Password) -> Result<PasswordHash, BackendError> {
        let password = password.expose().to_owned();
        tokio::task::spawn_blocking(move || {
            Argon2::default()
                .hash_password(password.as_bytes())
                .map(|hash| PasswordHash::new(hash.to_string()))
                .map_err(failure)
        })
        .await
        .map_err(failure)?
    }

    async fn verify(
        &self,
        password: &Password,
        stored: &PasswordHash,
    ) -> Result<bool, BackendError> {
        let password = password.expose().to_owned();
        let stored = stored.as_str().to_owned();
        tokio::task::spawn_blocking(move || {
            match Argon2::default().verify_password(password.as_bytes(), stored.as_str()) {
                Ok(()) => Ok(true),
                Err(argon2::password_hash::Error::PasswordInvalid) => Ok(false),
                Err(error) => Err(failure(error)),
            }
        })
        .await
        .map_err(failure)?
    }
}
