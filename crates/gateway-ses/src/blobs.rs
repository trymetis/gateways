use std::collections::HashMap;
use std::sync::Arc;

use metis_gateway_blob::BlobStore;
use metis_gateway_config::SettingError;

#[derive(Debug, thiserror::Error)]
pub enum BlobOpenError {
    #[error(transparent)]
    Setting(#[from] SettingError),
    #[cfg(feature = "blob-s3")]
    #[error("the S3 endpoint for region {0} is not an address")]
    Endpoint(
        String,
        #[source] metis_gateway_contract::backend::BackendError,
    ),
    #[cfg(feature = "blob-s3")]
    #[error("the blob store cannot be opened")]
    Driver(#[source] metis_gateway_blob_s3::S3Error),
}

pub struct Opened {
    pub blobs: Arc<dyn BlobStore>,
    pub bucket: Option<String>,
}

#[cfg(feature = "blob-local")]
mod blob_store {
    use std::path::PathBuf;

    use metis_gateway_blob_local::LocalBlobs;
    use metis_gateway_config::settings;

    use super::{Arc, BlobOpenError, HashMap, Opened};

    #[settings(prefix = "BLOB_")]
    #[derive(Debug)]
    struct BlobSettings {
        #[setting(default = PathBuf::from("/mnt/data/blobs"))]
        directory: PathBuf,
    }

    pub fn open(vars: &HashMap<String, String>) -> Result<Opened, BlobOpenError> {
        let settings = BlobSettings::from_vars(vars)?;
        Ok(Opened {
            blobs: Arc::new(LocalBlobs::new(settings.directory)),
            bucket: None,
        })
    }
}

#[cfg(feature = "blob-s3")]
mod blob_store {
    use metis_gateway_blob_s3::{S3Blobs, S3Settings};
    use metis_gateway_config::{Secret, settings};
    use metis_gateway_contract::backend::BackendError;
    use reqwest::Url;

    use super::{Arc, BlobOpenError, HashMap, Opened};

    #[settings(prefix = "S3_")]
    #[derive(Debug)]
    struct BlobSettings {
        bucket: String,
        endpoint: Option<Url>,
        #[setting(default = false)]
        path_style: bool,
        #[setting(no_prefix, name = "AWS_REGION")]
        region: String,
        #[setting(no_prefix, name = "AWS_ACCESS_KEY_ID")]
        access_key: String,
        #[setting(no_prefix, name = "AWS_SECRET_ACCESS_KEY")]
        secret: Secret,
        #[setting(no_prefix, name = "AWS_SESSION_TOKEN")]
        session_token: Option<Secret>,
    }

    pub fn open(vars: &HashMap<String, String>) -> Result<Opened, BlobOpenError> {
        let settings = BlobSettings::from_vars(vars)?;
        let endpoint = match settings.endpoint {
            Some(endpoint) => endpoint,
            None => Url::parse(&format!("https://s3.{}.amazonaws.com", settings.region)).map_err(
                |error| BlobOpenError::Endpoint(settings.region.clone(), BackendError::new(error)),
            )?,
        };
        let blobs = S3Blobs::new(S3Settings {
            endpoint,
            region: settings.region,
            bucket: settings.bucket.clone(),
            access_key: settings.access_key,
            secret: settings.secret.expose().to_owned(),
            session_token: settings
                .session_token
                .map(|token| token.expose().to_owned()),
            path_style: settings.path_style,
        })
        .map_err(BlobOpenError::Driver)?;
        Ok(Opened {
            blobs: Arc::new(blobs),
            bucket: Some(settings.bucket),
        })
    }
}

pub use blob_store::open;
