use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use metis_gateway_api::admin_key_sha256;
use metis_gateway_config::settings;
use metis_gateway_contract::backend::BackendError;

const DEFAULT_ADMIN_KEY: &str = "mgk_test";
const DEFAULT_DOMAIN: &str = "gateway.test";
const KEY_BYTES: usize = 32;

#[settings(prefix = "TEST_")]
#[derive(Debug)]
pub struct TestSettings {
    #[setting(default = SocketAddr::from((Ipv4Addr::LOCALHOST, 8080)))]
    pub listen: SocketAddr,
}

fn random_key() -> Result<String, BackendError> {
    let mut key = [0_u8; KEY_BYTES];
    getrandom::fill(&mut key).map_err(BackendError::new)?;
    Ok(URL_SAFE_NO_PAD.encode(key))
}

pub fn with_defaults(
    mut vars: HashMap<String, String>,
    listen: SocketAddr,
) -> Result<HashMap<String, String>, BackendError> {
    for (name, value) in [
        ("GATEWAY_DOMAIN", DEFAULT_DOMAIN.to_owned()),
        ("GATEWAY_URL", format!("http://localhost:{}", listen.port())),
        (
            "GATEWAY_ADMIN_KEY_SHA256",
            admin_key_sha256(DEFAULT_ADMIN_KEY),
        ),
        ("GATEWAY_TOKEN_KEY", random_key()?),
        ("GATEWAY_SIGNING_KEYS", random_key()?),
    ] {
        let set = vars.entry(name.to_owned()).or_default();
        if set.trim().is_empty() {
            *set = value;
        }
    }
    Ok(vars)
}

#[cfg(test)]
mod tests;
