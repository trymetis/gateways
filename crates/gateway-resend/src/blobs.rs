use std::collections::HashMap;
use std::sync::Arc;

use metis_gateway_blob::BlobStore;
use metis_gateway_config::SettingError;

#[derive(Debug, thiserror::Error)]
pub enum BlobOpenError {
    #[error(transparent)]
    Setting(#[from] SettingError),
    #[cfg(feature = "blob-s3")]
    #[error("the blob store cannot be opened")]
    Driver(#[source] metis_gateway_blob_s3::S3Error),
}

#[cfg(feature = "blob-local")]
mod blob_store {
    use std::path::PathBuf;

    use metis_gateway_blob_local::LocalBlobs;
    use metis_gateway_config::settings;

    use super::{Arc, BlobOpenError, BlobStore, HashMap};

    #[settings(prefix = "BLOB_")]
    #[derive(Debug)]
    struct BlobSettings {
        #[setting(default = PathBuf::from("/data/blobs"))]
        directory: PathBuf,
    }

    pub fn open(vars: &HashMap<String, String>) -> Result<Arc<dyn BlobStore>, BlobOpenError> {
        let settings = BlobSettings::from_vars(vars)?;
        Ok(Arc::new(LocalBlobs::new(settings.directory)))
    }
}

#[cfg(feature = "blob-s3")]
mod blob_store {
    use metis_gateway_blob_s3::{S3Blobs, S3Settings};
    use metis_gateway_config::settings;
    use reqwest::Url;

    use super::{Arc, BlobOpenError, BlobStore, HashMap};
    use metis_gateway_config::Secret;

    #[settings(prefix = "S3_")]
    #[derive(Debug)]
    struct BlobSettings {
        endpoint: Url,
        region: String,
        bucket: String,
        access_key: String,
        secret: Secret,
        #[setting(default = false)]
        path_style: bool,
    }

    pub fn open(vars: &HashMap<String, String>) -> Result<Arc<dyn BlobStore>, BlobOpenError> {
        let settings = BlobSettings::from_vars(vars)?;
        let blobs = S3Blobs::new(S3Settings {
            endpoint: settings.endpoint,
            region: settings.region,
            bucket: settings.bucket,
            access_key: settings.access_key,
            secret: settings.secret.expose().to_owned(),
            session_token: None,
            path_style: settings.path_style,
        })
        .map_err(BlobOpenError::Driver)?;
        Ok(Arc::new(blobs))
    }
}

pub use blob_store::open;
