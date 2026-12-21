use metis_gateway_blob_r2::R2Signer;
use metis_gateway_config::{Secret, settings};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("presigning needs all of R2_ACCOUNT_ID, R2_BUCKET, R2_ACCESS_KEY and R2_SECRET")]
pub struct PartialSigner;

#[settings(prefix = "R2_")]
#[derive(Debug, Clone)]
pub struct R2Settings {
    pub account_id: Option<String>,
    pub bucket: Option<String>,
    pub access_key: Option<String>,
    pub secret: Option<Secret>,
}

impl R2Settings {
    pub fn signer(self) -> Result<Option<R2Signer>, PartialSigner> {
        match (self.account_id, self.bucket, self.access_key, self.secret) {
            (Some(account_id), Some(bucket), Some(access_key), Some(secret)) => {
                Ok(Some(R2Signer {
                    account_id,
                    bucket,
                    access_key,
                    secret: secret.expose().to_owned(),
                }))
            }
            (None, None, None, None) => Ok(None),
            _ => Err(PartialSigner),
        }
    }
}
