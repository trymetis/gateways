use metis_gateway_blob_r2::R2Signer;
use metis_gateway_config::{Secret, settings};
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SignerError {
    #[error("presigning needs all of R2_ACCOUNT_ID, R2_BUCKET, R2_ACCESS_KEY and R2_SECRET")]
    Partial,
    #[error("R2_ACCOUNT_ID makes no address")]
    Account(#[source] url::ParseError),
}

#[settings(prefix = "R2_")]
#[derive(Debug, Clone)]
pub struct R2Settings {
    pub account_id: Option<String>,
    pub bucket: Option<String>,
    pub access_key: Option<String>,
    pub secret: Option<Secret>,
    pub endpoint: Option<Url>,
}

impl R2Settings {
    pub fn signer(self) -> Result<Option<R2Signer>, SignerError> {
        match (self.account_id, self.bucket, self.access_key, self.secret) {
            (Some(account_id), Some(bucket), Some(access_key), Some(secret)) => {
                let endpoint = match self.endpoint {
                    Some(endpoint) => endpoint,
                    None => format!("https://{account_id}.r2.cloudflarestorage.com")
                        .parse()
                        .map_err(SignerError::Account)?,
                };
                Ok(Some(R2Signer {
                    endpoint,
                    bucket,
                    access_key,
                    secret: secret.expose().to_owned(),
                }))
            }
            (None, None, None, None) if self.endpoint.is_none() => Ok(None),
            _ => Err(SignerError::Partial),
        }
    }
}

#[cfg(test)]
mod tests;
