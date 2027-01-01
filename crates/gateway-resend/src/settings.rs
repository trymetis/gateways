use metis_gateway_macros::DebugCustom;
use std::net::{Ipv4Addr, SocketAddr};
use std::str::FromStr;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jiff::SignedDuration;
use metis_gateway_config::{Seconds, Secret, settings};

const WEBHOOK_SECRET_PREFIX: &str = "whsec_";

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SecretError {
    #[error("it is not a Resend signing secret starting with whsec_")]
    WebhookSecret,
}

#[derive(Clone, DebugCustom)]
pub struct WebhookSecret(#[debug(redact)] Vec<u8>);

impl WebhookSecret {
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl FromStr for WebhookSecret {
    type Err = SecretError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value
            .strip_prefix(WEBHOOK_SECRET_PREFIX)
            .and_then(|encoded| STANDARD.decode(encoded).ok())
            .filter(|bytes| !bytes.is_empty())
            .map(Self)
            .ok_or(SecretError::WebhookSecret)
    }
}

#[settings(prefix = "RESEND_")]
#[derive(Debug, Clone)]
pub struct ResendSettings {
    pub api_key: Secret,
    pub webhook_secret: Option<WebhookSecret>,
    #[setting(name = "POLL_SECONDS", default = Seconds(SignedDuration::from_mins(5)))]
    pub poll_every: Seconds,
    #[setting(default = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 8080)))]
    pub listen: SocketAddr,
}
