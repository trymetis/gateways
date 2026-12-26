use std::error::Error;

use aws_config::{BehaviorVersion, Region, SdkConfig};
use aws_sdk_sts::config::ProvideCredentials as _;
use metis_gateway_contract::backend::BackendError;

#[derive(Debug, thiserror::Error)]
pub enum AwsError {
    #[error("AWS did not {step}")]
    Refused {
        step: &'static str,
        #[source]
        reason: BackendError,
    },
    #[error("AWS answered without {0}")]
    Missing(&'static str),
}

pub fn refused<E: Error + Send + Sync + 'static>(step: &'static str) -> impl FnOnce(E) -> AwsError {
    move |error| AwsError::Refused {
        step,
        reason: BackendError::new(error),
    }
}

pub async fn load(region: Option<String>) -> SdkConfig {
    let loader = aws_config::defaults(BehaviorVersion::latest());
    match region {
        Some(region) => loader.region(Region::new(region)).load().await,
        None => loader.load().await,
    }
}

pub async fn has_credentials(config: &SdkConfig) -> bool {
    match config.credentials_provider() {
        Some(provider) => provider.provide_credentials().await.is_ok(),
        None => false,
    }
}
