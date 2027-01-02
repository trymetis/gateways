use std::error::Error;

use aws_sdk_s3::Client;
use aws_sdk_s3::config::{BehaviorVersion, Config, Credentials, Region};
use metis_gateway_contract::backend::BackendError;

const REGION: &str = "auto";

#[derive(Debug, thiserror::Error)]
#[error("R2 did not {step}")]
pub struct UploadsError {
    step: &'static str,
    #[source]
    reason: BackendError,
}

fn refused<E: Error + Send + Sync + 'static>(step: &'static str) -> impl FnOnce(E) -> UploadsError {
    move |error| UploadsError {
        step,
        reason: BackendError::new(error),
    }
}

#[derive(Debug)]
pub struct Uploads {
    client: Client,
    bucket: String,
}

impl Uploads {
    pub fn of(bucket: &str, endpoint: &str, access_key: &str, secret: &str) -> Self {
        let config = Config::builder()
            .behavior_version(BehaviorVersion::latest())
            .region(Region::from_static(REGION))
            .endpoint_url(endpoint)
            .force_path_style(true)
            .credentials_provider(Credentials::new(
                access_key,
                secret,
                None,
                None,
                "Cloudflare token",
            ))
            .build();
        Self {
            client: Client::from_conf(config),
            bucket: bucket.to_owned(),
        }
    }

    pub async fn cancel(&self) -> Result<(), UploadsError> {
        loop {
            let listed = self
                .client
                .list_multipart_uploads()
                .bucket(&self.bucket)
                .send()
                .await
                .map_err(refused("list the unfinished uploads"))?;
            if listed.uploads().is_empty() {
                return Ok(());
            }
            for upload in listed.uploads() {
                self.client
                    .abort_multipart_upload()
                    .bucket(&self.bucket)
                    .set_key(upload.key.clone())
                    .set_upload_id(upload.upload_id.clone())
                    .send()
                    .await
                    .map_err(refused("cancel an unfinished upload"))?;
            }
        }
    }
}

#[cfg(test)]
mod tests;
